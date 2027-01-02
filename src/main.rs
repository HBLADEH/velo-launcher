#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(any(
    all(feature = "renderer-femtovg", feature = "renderer-software"),
    not(any(feature = "renderer-femtovg", feature = "renderer-software"))
))]
compile_error!("Enable exactly one of renderer-femtovg or renderer-software");

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::rc::Rc;
use std::time::Duration;
use std::time::Instant;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};
use slint::winit_030::winit::platform::windows::{CornerPreference, WindowAttributesExtWindows};
use slint::winit_030::{EventResult, WinitWindowAccessor, winit::event::WindowEvent};
use slint::{ComponentHandle, GraphicsAPI, RenderingState};

slint::include_modules!();

mod business;
mod business_probe;
mod confirmations;
mod context_menu;
mod everything_probe;
mod file_search_ui;
mod fixtures;
mod group_editor;
mod import_preview;
mod input;
mod interaction_probe;
mod lifecycle;
mod measurement;
mod navigation;
mod pages_probe;
use velo_slint::platform::{self, windows::window::NativeWindow};
mod ui;
mod update_window;
mod workspace_preview;
use velo_slint::platform::windows::workspace_input::Button as WorkspaceButton;

const RENDERER: &str = if cfg!(feature = "renderer-femtovg") {
    "femtovg"
} else {
    "software"
};

#[derive(Default)]
struct Probe {
    hwnd: Option<isize>,
    redraw_events: u32,
    opengl_frame: bool,
    dropped_files: u32,
    logical_size_ok: bool,
}

fn main() -> Result<(), Box<dyn Error>> {
    if let Some(code) =
        platform::windows::group_elevation::layout_child_exit_code(std::env::args_os())
    {
        std::process::exit(code);
    }
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--update-progress")) {
        return update_window::run();
    }
    if let Some(code) = platform::windows::group_elevation::child_exit_code(std::env::args_os()) {
        std::process::exit(code);
    }

    let started = Instant::now();
    let mut diagnostics = false;
    let mut smoke_test = false;
    let mut input_smoke_test = false;
    let mut dark_theme = false;
    let mut reduce_motion = false;
    let mut empty_pinned = false;
    let mut initial_query = String::new();
    let mut measurement_log = None;
    let mut measurement_stdio = false;
    let mut measurement_business = false;
    let mut isolated = false;
    let mut fixture_mode = false;
    let mut business_smoke_test = false;
    let mut pages_smoke_test = false;
    let mut pages_restart_test = false;
    let mut pages_measure_resources = false;
    let mut everything_smoke_test = false;
    let mut background = false;
    let mut hotkey = platform::windows::hotkey::Key::parse("Alt+Space")?;
    let mut hotkey_override = false;
    let mut workspace_preview = false;
    let mut workspace_hotkey = None;
    let mut workspace_xbutton = None;
    let mut allow_hotkey_fullscreen = false;
    let mut instance_id = None;
    let mut data_dir = None;
    let mut update_frame = None;
    for argument in std::env::args().skip(1) {
        match argument.as_str() {
            "--diagnostics" => diagnostics = true,
            "--smoke-test" => smoke_test = true,
            "--input-smoke-test" => {
                smoke_test = true;
                input_smoke_test = true;
            }
            "--theme=light" => dark_theme = false,
            "--theme=dark" => dark_theme = true,
            "--reduce-motion" => reduce_motion = true,
            "--empty-pinned" => empty_pinned = true,
            "--measurement-stdio" => measurement_stdio = true,
            "--measurement-business" => measurement_business = true,
            "--isolated" => isolated = true,
            "--fixtures" => fixture_mode = true,
            "--business-smoke-test" => business_smoke_test = true,
            "--everything-smoke-test" => everything_smoke_test = true,
            "--pages-smoke-test" => pages_smoke_test = true,
            "--pages-measure-resources" => pages_measure_resources = true,
            "--pages-restart-test" => {
                pages_smoke_test = true;
                pages_restart_test = true;
            }
            "--background" => background = true,
            "--workspace-preview=dual" => workspace_preview = true,
            "--allow-hotkey-fullscreen" => allow_hotkey_fullscreen = true,
            "--version" => {
                println!(
                    "velo-slint {} slint=1.18.1 backend=winit renderer={RENDERER} target={} identity={}",
                    env!("CARGO_PKG_VERSION"),
                    env!("VELO_BUILD_TARGET"),
                    if cfg!(feature = "product") {
                        "product"
                    } else {
                        "preview"
                    }
                );
                return Ok(());
            }
            "--help" | "-h" => {
                println!(
                    "velo-slint [--background] [--hotkey=Alt+Space] [--allow-hotkey-fullscreen] [--instance-id=ID --data-dir=PATH] [--workspace-preview=dual [--workspace-hotkey=Ctrl+Alt+Space] [--workspace-xbutton=xbutton1|xbutton2]] [--diagnostics] [--isolated|--fixtures] [--smoke-test|--input-smoke-test|--business-smoke-test|--everything-smoke-test] [--theme=light|dark] [--reduce-motion] [--empty-pinned] [--query=TEXT] [--measurement-log=PATH [--measurement-stdio] [--measurement-business]] [--version]"
                );
                return Ok(());
            }
            _ => {
                if let Some(query) = argument.strip_prefix("--query=") {
                    initial_query = query.to_owned();
                } else if let Some(path) = argument.strip_prefix("--measurement-log=") {
                    measurement_log = Some(std::path::PathBuf::from(path));
                } else if let Some(text) = argument.strip_prefix("--hotkey=") {
                    hotkey = platform::windows::hotkey::Key::parse(text)?;
                    hotkey_override = true;
                } else if argument.starts_with("--workspace-preview=") {
                    return Err("--workspace-preview accepts only dual".into());
                } else if let Some(text) = argument.strip_prefix("--workspace-hotkey=") {
                    workspace_hotkey = Some(platform::windows::hotkey::Key::parse(text)?);
                } else if let Some(text) = argument.strip_prefix("--workspace-xbutton=") {
                    workspace_xbutton = Some(
                        WorkspaceButton::parse(text)
                            .ok_or("--workspace-xbutton accepts xbutton1 or xbutton2")?,
                    );
                } else if let Some(id) = argument.strip_prefix("--update-frame=") {
                    // Failure to contact the previous version must not prevent startup.
                    update_frame = platform::windows::updater::FrameSignal::open(id)
                        .ok()
                        .map(|signal| (id.to_owned(), signal));
                } else if let Some(id) = argument.strip_prefix("--instance-id=") {
                    instance_id = Some(id.to_owned());
                } else if let Some(path) = argument.strip_prefix("--data-dir=") {
                    data_dir = Some(std::path::PathBuf::from(path));
                } else {
                    return Err(format!("Unknown argument: {argument}").into());
                }
            }
        }
    }
    if measurement_business
        && (instance_id.is_none() || data_dir.is_none() || isolated || fixture_mode || smoke_test)
    {
        return Err("--measurement-business requires an explicit test identity/data directory and the normal business lifecycle".into());
    }
    if everything_smoke_test
        && (instance_id.is_none() || data_dir.is_none() || isolated || fixture_mode || background)
    {
        return Err("--everything-smoke-test requires a separate instance ID and data directory, without fixture/background modes".into());
    }
    isolated |= smoke_test || (measurement_stdio && !measurement_business);
    fixture_mode |= isolated;
    if workspace_preview && (instance_id.is_none() || data_dir.is_none() || fixture_mode) {
        return Err("--workspace-preview requires a separate instance ID and data directory with the normal launcher lifecycle".into());
    }
    if workspace_hotkey.is_some() && !workspace_preview {
        return Err("--workspace-hotkey requires --workspace-preview=dual".into());
    }
    if workspace_xbutton.is_some() && !workspace_preview {
        return Err("--workspace-xbutton requires --workspace-preview=dual".into());
    }
    if (business_smoke_test || pages_smoke_test)
        && (instance_id.is_none()
            || data_dir.is_none()
            || fixture_mode
            || background
            || initial_query != business_probe::QUERY)
    {
        return Err("--business-smoke-test requires an explicit test identity/data directory and --query=RS10 启动验证, without fixture/background modes".into());
    }
    if pages_measure_resources && !pages_smoke_test {
        return Err("--pages-measure-resources requires a pages smoke test".into());
    }
    if isolated && background {
        return Err("--background cannot be combined with isolated measurement/smoke modes".into());
    }
    if measurement_stdio && measurement_log.is_none() {
        return Err("--measurement-stdio requires --measurement-log=PATH".into());
    }
    if measurement_business && measurement_log.is_none() {
        return Err("--measurement-business requires --measurement-log=PATH".into());
    }
    if measurement_log.is_some() && (smoke_test || !initial_query.is_empty()) {
        return Err(
            "Measurement requires real input; do not combine with smoke tests or --query".into(),
        );
    }
    let identity = platform::windows::instance::Identity::resolve_launch(
        instance_id,
        data_dir,
        !isolated && !smoke_test && !fixture_mode,
    )?;
    let _instance_guard = if isolated {
        None
    } else {
        use platform::windows::instance::Acquisition;
        match identity.acquire()? {
            Acquisition::Primary(guard) => Some(guard),
            Acquisition::Forwarded => return Ok(()),
        }
    };
    let measurement = measurement_log
        .as_deref()
        .map(|path| measurement::Observer::open(path, started))
        .transpose()?;
    measurement::event(
        &measurement,
        "main_started",
        &format!("renderer={RENDERER} backend=winit"),
    );

    // Both variants compile exactly one renderer. BackendSelector alone can fall back
    // in Slint 1.18.1; feature isolation prevents a different renderer being sampled.
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name(RENDERER.into())
        .with_winit_window_attributes_hook(move |attributes| {
            let attributes = attributes
                .with_visible(false)
                .with_resizable(false)
                .with_transparent(false)
                .with_corner_preference(CornerPreference::Round);
            if context_menu::creating_window() {
                return attributes
                    .with_active(false)
                    .with_class_name("VeloSlintContextMenuWindow")
                    .with_skip_taskbar(true)
                    .with_decorations(false);
            }
            if workspace_preview::creating_window() {
                return attributes
                    .with_active(false)
                    .with_class_name("VeloSlintWorkspaceWindow")
                    .with_skip_taskbar(true)
                    .with_decorations(false);
            }
            attributes
                .with_class_name("VeloSlintLauncherWindow")
                .with_skip_taskbar(!isolated)
        })
        .select()?;
    let app = AppWindow::new()?;
    app.set_update_restarting(update_frame.is_some());
    app.set_portable_distribution(identity.is_portable());
    if identity.is_scoop() {
        use platform::windows::instance::SCOOP_PACKAGE;
        app.set_scoop_update_command(format!("scoop update {SCOOP_PACKAGE}").into());
    }
    app.set_product_version(env!("CARGO_PKG_VERSION").into());
    app.on_hotkey_parts(|text| {
        Rc::new(slint::VecModel::from(
            text.split('+')
                .map(slint::SharedString::from)
                .collect::<Vec<_>>(),
        ))
        .into()
    });
    let confirmations = confirmations::Controller::connect(&app);
    let imports = import_preview::Controller::connect(
        &app,
        confirmations.clone(),
        diagnostics,
        measurement.clone(),
    );
    app.set_dark_theme(dark_theme);
    app.set_reduce_motion(reduce_motion);
    app.set_lifecycle_enabled(!isolated);
    app.set_disable_hotkey_fullscreen(!allow_hotkey_fullscreen);
    app.set_renderer_label(format!("Slint 1.18.1 · winit · {RENDERER}（独立构建）").into());
    let probe = Rc::new(RefCell::new(Probe::default()));
    measurement::event(&measurement, "component_created", "");
    let lifecycle = (!isolated).then(|| {
        lifecycle::Controller::connect(
            &app,
            background,
            hotkey,
            !fixture_mode,
            &identity,
            diagnostics,
            measurement.clone(),
        )
    });
    let business = if fixture_mode {
        let fixture = std::thread::spawn(move || fixtures::Snapshot::new(empty_pinned))
            .join()
            .map_err(|_| "fixture startup task failed")??;
        ui::connect(&app, diagnostics, fixture, measurement.clone());
        None
    } else {
        Some(business::Controller::connect(
            &app,
            confirmations.clone(),
            &identity,
            diagnostics,
            lifecycle
                .clone()
                .ok_or("business requires the launcher lifecycle")?,
            hotkey_override,
            measurement.clone(),
        )?)
    };
    let workspace = business.as_ref().map(|business| {
        workspace_preview::Controller::connect(
            &app,
            Rc::downgrade(business),
            workspace_preview.then_some(workspace_preview::Preview {
                key: workspace_hotkey.unwrap_or(workspace_preview::DEFAULT_HOTKEY),
                button: workspace_xbutton,
            }),
            measurement.clone(),
            diagnostics,
        )
    });
    app.set_input_text(initial_query.clone().into());
    app.invoke_input_edited(initial_query.into());

    if cfg!(feature = "renderer-femtovg") {
        let rendering_probe = probe.clone();
        let rendering_measurement = measurement.clone();
        app.window().set_rendering_notifier(move |state, api| {
            if matches!(state, RenderingState::AfterRendering)
                && matches!(api, GraphicsAPI::NativeOpenGL { .. })
                && !rendering_probe.borrow().opengl_frame
            {
                rendering_probe.borrow_mut().opengl_frame = true;
                velo_slint::diagnostic!(
                    "event=renderer_observed renderer=femtovg graphics_api=NativeOpenGL"
                );
                measurement::event(
                    &rendering_measurement,
                    "first_opengl_frame",
                    "graphics_api=NativeOpenGL",
                );
            }
        })?;
    }

    let event_probe = probe.clone();
    let weak_app = app.as_weak();
    let mut composition = input::Composition::default();
    let mut modifiers = ModifiersState::empty();
    let number_shortcuts = ui::NumberShortcuts::connect(&app);
    let event_measurement = measurement.clone();
    let event_lifecycle = lifecycle.clone();
    let event_imports = imports.clone();
    let event_workspace = workspace.as_ref().map(Rc::downgrade);
    app.window().on_winit_window_event(move |_, event| {
        if let Some(app) = weak_app.upgrade() {
            prepare_native_window(&app, &event_probe, &event_measurement);
        }
        match event {
            // This probe sends Slint pointer events directly. Windows can
            // report a stationary cursor as moved when the launcher reflows.
            WindowEvent::CursorMoved { .. } if pages_smoke_test => {
                return EventResult::PreventDefault;
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                if let Some(app) = weak_app.upgrade() {
                    app.invoke_icon_viewport_changed();
                }
                measurement::event(
                    &event_measurement,
                    "native_dpi_changed",
                    &format!("scale={scale_factor}"),
                );
                if diagnostics {
                    velo_slint::diagnostic!("event=native_dpi_changed scale={scale_factor}");
                }
                if let Some(controller) = &event_lifecycle {
                    controller.queue_layout("dpi");
                }
            }
            WindowEvent::Moved(_) | WindowEvent::Resized(_) => {
                if let Some(controller) = &event_lifecycle {
                    controller.queue_layout("native_geometry");
                }
            }
            WindowEvent::RedrawRequested => {
                if update_frame.is_some()
                    && let Some(app) = weak_app.upgrade()
                    && app.get_presented()
                    && app.window().is_visible()
                    && let Some((id, signal)) = update_frame.take()
                {
                    update_window::launcher_painted(&app, id, signal);
                }
                if event_probe.borrow().redraw_events == 0 {
                    measurement::event(
                        &event_measurement,
                        "first_redraw_requested",
                        "completed_frame=false",
                    );
                }
                event_probe.borrow_mut().redraw_events += 1;
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } if event.state.is_pressed() => {
                measurement::event(&event_measurement, "native_key_down", "");
                if let Some(app) = weak_app.upgrade()
                    && let Some(workspace) =
                        event_workspace.as_ref().and_then(std::rc::Weak::upgrade)
                    && workspace.record_action_key(&app, event, modifiers)
                {
                    return EventResult::PreventDefault;
                }
                if event_lifecycle
                    .as_ref()
                    .is_some_and(|controller| controller.record_key(event))
                {
                    return EventResult::PreventDefault;
                }
                if modifiers == ModifiersState::CONTROL
                    && event.physical_key == PhysicalKey::Code(KeyCode::KeyS)
                    && let Some(app) = weak_app.upgrade()
                    && app.invoke_workspace_save_shortcut(event.repeat)
                {
                    return EventResult::PreventDefault;
                }
                // Slint's text is identical for top-row and NumLock digits.
                if modifiers == ModifiersState::CONTROL
                    && !is_synthetic
                    && let Some(app) = weak_app.upgrade()
                    && number_shortcuts.press(&app, event.physical_key, event.repeat)
                {
                    return EventResult::PreventDefault;
                }
            }
            WindowEvent::ModifiersChanged(state) => {
                modifiers = state.state();
                if let Some(controller) = &event_lifecycle {
                    controller.modifiers(modifiers);
                }
                if let Some(app) = weak_app.upgrade() {
                    number_shortcuts.modifiers(&app, modifiers);
                }
            }
            WindowEvent::HoveredFile(_) => {
                if let Some(app) = weak_app.upgrade() {
                    app.set_drop_hovering(
                        app.get_presented()
                            && !app.get_native_dialog_active()
                            && !app.get_alias_open(),
                    );
                }
            }
            WindowEvent::HoveredFileCancelled => {
                if let Some(app) = weak_app.upgrade() {
                    app.set_drop_hovering(false);
                }
            }
            WindowEvent::DroppedFile(path) => {
                event_probe.borrow_mut().dropped_files += 1;
                let count = event_probe.borrow().dropped_files;
                velo_slint::diagnostic!("event=file_dropped count={count}");
                event_imports.add_paths(vec![path.clone()], "ole_drop");
            }
            WindowEvent::Focused(focused) => {
                if !focused {
                    modifiers = ModifiersState::empty();
                }
                measurement::event(
                    &event_measurement,
                    "native_focus",
                    &format!("focused={focused}"),
                );
                if let Some(app) = weak_app.upgrade() {
                    if !focused {
                        number_shortcuts.invalidate(&app);
                    }
                    if !focused
                        && app.get_workspace_recording()
                        && let Some(workspace) =
                            event_workspace.as_ref().and_then(std::rc::Weak::upgrade)
                    {
                        workspace.stop_action_recording(&app);
                    }
                    app.set_native_focused(*focused);
                    if !focused && event_lifecycle.is_some() {
                        app.invoke_group_focus_lost();
                    }
                    if let Some(controller) = &event_lifecycle {
                        controller.focused(*focused);
                    } else if *focused {
                        let focus_app = app.as_weak();
                        // Defer until Slint has processed native activation. Check
                        // state again so a late callback cannot steal focus.
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(app) = focus_app.upgrade()
                                && app.get_native_focused()
                                && app.window().is_visible()
                            {
                                app.invoke_focus_input();
                            }
                        });
                    }
                    if diagnostics {
                        velo_slint::diagnostic!("event=window_focus focused={focused}");
                    }
                }
            }
            WindowEvent::Ime(event) => {
                let active = composition.update(event);
                if let Some(app) = weak_app.upgrade() {
                    if active {
                        number_shortcuts.invalidate(&app);
                    }
                    app.set_native_composing(active);
                }
                // Keep user text and file paths out of diagnostics.
                let kind = match event {
                    slint::winit_030::winit::event::Ime::Enabled => "enabled",
                    slint::winit_030::winit::event::Ime::Disabled => "disabled",
                    slint::winit_030::winit::event::Ime::Preedit(..) => "preedit",
                    slint::winit_030::winit::event::Ime::Commit(..) => "commit",
                };
                if diagnostics {
                    velo_slint::diagnostic!("event=ime kind={kind} composing={active}");
                }
            }
            _ => {}
        }
        EventResult::Propagate
    });
    if isolated {
        app.on_quit_requested(|| {
            let _ = slint::quit_event_loop();
        });
        app.window().on_close_requested(|| {
            let _ = slint::quit_event_loop();
            slint::CloseRequestResponse::KeepWindowShown
        });
    }
    let focus_measurement = measurement.clone();
    app.on_input_focus_changed(move |focused| {
        measurement::event(
            &focus_measurement,
            "input_focus",
            &format!("focused={focused}"),
        );
        if diagnostics {
            velo_slint::diagnostic!("event=input_focus focused={focused}");
        }
    });

    let smoke_result = Rc::new(Cell::new(false));
    if smoke_test {
        let redraw_app = app.as_weak();
        // The first frame can be drawn while showing the window, without a later
        // winit redraw event. Exercise that event path explicitly after startup.
        slint::Timer::single_shot(Duration::from_millis(250), move || {
            if let Some(app) = redraw_app.upgrade() {
                app.window()
                    .with_winit_window(|native| native.request_redraw());
            }
        });
        let result = smoke_result.clone();
        let smoke_probe = probe.clone();
        let weak_app = app.as_weak();
        let confirmations = confirmations.clone();
        let start_delay = Duration::from_millis(if input_smoke_test { 500 } else { 2000 });
        slint::spawn_local(async move {
            interaction_probe::wait(start_delay).await;
            if let Some(app) = weak_app.upgrade() {
                let input_passed = if input_smoke_test {
                    let check = interaction_probe::run(&app, &confirmations).await;
                    velo_slint::diagnostic!(
                        "event=input_smoke_result passed={} error={:?}",
                        check.is_ok(),
                        check.as_ref().err()
                    );
                    check.is_ok()
                } else {
                    true
                };
                let snapshot = app.window().take_snapshot();
                let rendered = snapshot.is_ok_and(|pixels| {
                    pixels.width() > 0
                        && pixels.height() > 0
                        && pixels.as_slice().windows(2).any(|pair| pair[0] != pair[1])
                });
                let state = smoke_probe.borrow();
                let passed = state.hwnd.is_some()
                    && input_passed
                    && state.redraw_events > 0
                    && state.logical_size_ok
                    && rendered
                    && (RENDERER == "software" || state.opengl_frame);
                velo_slint::diagnostic!(
                    "event=smoke_result passed={passed} backend=winit renderer={RENDERER} hwnd={} redraw_events={} logical_size_ok={} nonuniform_snapshot={rendered} opengl_frame={}",
                    state.hwnd.is_some(),
                    state.redraw_events,
                    state.logical_size_ok,
                    state.opengl_frame
                );
                result.set(passed);
            }
            let _ = slint::quit_event_loop();
        })?;
    }

    if let Some(controller) = &lifecycle {
        let controller = controller.clone();
        let weak_app = app.as_weak();
        let ready_probe = probe.clone();
        let ready_measurement = measurement.clone();
        slint::spawn_local(async move {
            let Some(app) = weak_app.upgrade() else {
                return;
            };
            // AppWindow creates its native window hidden. No show/hide flash is
            // needed to acquire HWND, including in --background mode.
            let native = app.window().winit_window().await;
            let hwnd = native.ok().and_then(|native| {
                let RawWindowHandle::Win32(handle) = native.window_handle().ok()?.as_raw() else {
                    return None;
                };
                Some(handle.hwnd.get())
            });
            if let Some(hwnd) = hwnd {
                prepare_native_window(&app, &ready_probe, &ready_measurement);
                // The accessor future can resolve inside native creation,
                // before winit has registered the HWND for focus events.
                slint::Timer::single_shot(Duration::ZERO, move || controller.native_ready(hwnd));
            } else {
                velo_slint::diagnostic!("event=lifecycle_error operation=native_window");
                controller.quit();
            }
        })?;
    } else {
        app.set_presented(true);
        app.show()?;
        app.invoke_focus_input();
        measurement::event(&measurement, "show_returned", "");
    }
    if measurement_stdio {
        measurement::connect_stdio(&app, measurement.as_ref().unwrap().clone());
    }
    let business_probe = business_smoke_test
        .then(|| business_probe::Controller::start(&app, &identity.data_dir))
        .transpose()?;
    let pages_probe = pages_smoke_test
        .then(|| {
            pages_probe::Controller::start(
                &app,
                &identity.data_dir,
                pages_restart_test,
                pages_measure_resources,
            )
        })
        .transpose()?;
    let everything_probe = everything_smoke_test
        .then(|| everything_probe::Controller::start(&app, &identity.data_dir));
    slint::run_event_loop_until_quit()?;
    drop(workspace);
    app.invoke_ctrl_numbers_invalidated();
    app.set_presented(false);
    app.hide()?;
    if let Some(controller) = &business {
        controller.stop();
    }
    app.window()
        .on_winit_window_event(|_, _| EventResult::Propagate);
    drop(lifecycle);
    drop(imports);
    if let Some(probe) = everything_probe
        && !probe.finish()
    {
        return Err("Everything component smoke test failed".into());
    }
    if let Some(probe) = pages_probe
        && !probe.finish()?
    {
        return Err("Complete pages component smoke test failed".into());
    }
    if let Some(probe) = business_probe
        && !probe.finish()?
    {
        return Err("Business component smoke test failed".into());
    }
    if smoke_test && !smoke_result.get() {
        return Err("Window/renderer smoke test failed (or closed before completion)".into());
    }
    Ok(())
}

fn prepare_native_window(
    app: &AppWindow,
    probe: &Rc<RefCell<Probe>>,
    measurement: &Option<measurement::Observer>,
) {
    if probe.borrow().hwnd.is_some() {
        return;
    }
    let native = app.window().with_winit_window(|native| {
        let RawWindowHandle::Win32(handle) = native.window_handle().ok()?.as_raw() else {
            return None;
        };
        Some((
            handle.hwnd.get(),
            native.scale_factor(),
            native.inner_size(),
        ))
    });
    if let Some(Some((hwnd, scale, size))) = native {
        let mut probe = probe.borrow_mut();
        probe.hwnd = Some(hwnd);
        probe.logical_size_ok =
            (f64::from(size.width) / scale - f64::from(app.get_default_viewport_width())).abs()
                <= 1.0
                && (f64::from(size.height) / scale - 540.0).abs() <= 1.0;
        drop(probe);
        let window = NativeWindow::new(hwnd);
        let apply_border = move |color: slint::Color| {
            window.set_border_color([color.red(), color.green(), color.blue()])
        };
        if apply_border(app.global::<Theme>().get_window_border()) {
            app.set_draw_window_border(false);
            app.on_window_border_changed(move |color| {
                apply_border(color);
            });
        }
        measurement::event(
            measurement,
            "native_window",
            &format!(
                "hwnd={hwnd:X} scale={scale} physical_width={} physical_height={}",
                size.width, size.height
            ),
        );
        velo_slint::diagnostic!(
            "event=native_window backend=winit renderer={RENDERER} hwnd={hwnd:#x} scale={scale} physical_width={} physical_height={}",
            size.width,
            size.height
        );
        app.set_native_status(
            format!(
                "HWND 已取得 · 缩放 {scale} · 客户区 {} × {}",
                size.width, size.height
            )
            .into(),
        );
    }
}
