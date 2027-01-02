//! Opt-in component verification against a real isolated store. This exercises
//! callbacks and persistence; it is deliberately not native keyboard/IME proof.
use crate::{
    AppWindow, WorkspaceEditorState,
    business_probe::QUERY,
    platform::windows::{geometry, interaction, window::NativeWindow},
};
use image::ImageEncoder;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::platform::Key;
use slint::winit_030::WinitWindowAccessor;
use slint::{ComponentHandle, Model};
use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

type Picture = (String, u32, u32, Vec<u8>);

// Includes a stacked editor toolbar on a narrower display.
const MAX_MINIMAL_EDITOR_HEIGHT: f32 = 435.0;
const MAX_SEARCH_HEADER_HEIGHT: f32 = 80.0;

pub struct Controller {
    app: slint::Weak<AppWindow>,
    workspace: std::rc::Weak<crate::workspace_preview::Controller>,
    timer: slint::Timer,
    stage: Cell<u8>,
    memory_phase: Cell<Option<(&'static str, Instant)>>,
    started: Instant,
    passed: Cell<bool>,
    restart: bool,
    measure_resources: bool,
    selected: RefCell<slint::SharedString>,
    full_layout_height: Cell<f32>,
    partial_layout_height: Cell<f32>,
    minimal_layout_height: Cell<f32>,
    module_launcher_origin: Cell<Option<slint::PhysicalPosition>>,
    minimal_launcher_origin: Cell<Option<slint::PhysicalPosition>>,
    manual: String,
    phase_file: std::path::PathBuf,
    sender: RefCell<Option<SyncSender<Picture>>>,
    pending_picture: RefCell<Option<Picture>>,
    writer: RefCell<Option<JoinHandle<std::io::Result<()>>>>,
}
impl Controller {
    pub fn start(
        app: &AppWindow,
        directory: &Path,
        restart: bool,
        measure_resources: bool,
        workspace: std::rc::Weak<crate::workspace_preview::Controller>,
    ) -> std::io::Result<Rc<Self>> {
        let (sender, receiver) = sync_channel::<Picture>(2);
        let destination = directory.to_owned();
        let writer = std::thread::Builder::new()
            .name("velo-pages-probe-output".into())
            .spawn(move || {
                for (name, width, height, bytes) in receiver {
                    let file = std::fs::File::create(destination.join(name))?;
                    image::codecs::png::PngEncoder::new(std::io::BufWriter::new(file))
                        .write_image(&bytes, width, height, image::ExtendedColorType::Rgba8)
                        .map_err(std::io::Error::other)?;
                }
                Ok(())
            })?;
        let manual = directory
            .parent()
            .unwrap_or(directory)
            .join("manual/RS11 自定义应用.URL")
            .to_string_lossy()
            .into_owned();
        let phase_file = directory.join("pages-memory-phase.txt");
        let controller = Rc::new(Self {
            app: app.as_weak(),
            workspace,
            timer: slint::Timer::default(),
            stage: Cell::new(0),
            memory_phase: Cell::new(None),
            started: Instant::now(),
            passed: Cell::new(false),
            restart,
            measure_resources,
            selected: RefCell::default(),
            full_layout_height: Cell::default(),
            partial_layout_height: Cell::default(),
            minimal_layout_height: Cell::default(),
            module_launcher_origin: Cell::default(),
            minimal_launcher_origin: Cell::default(),
            manual,
            phase_file,
            sender: RefCell::new(Some(sender)),
            pending_picture: RefCell::new(None),
            writer: RefCell::new(Some(writer)),
        });
        let weak = Rc::downgrade(&controller);
        controller.timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(250),
            move || {
                if let Some(controller) = weak.upgrade() {
                    controller.tick();
                }
            },
        );
        Ok(controller)
    }
    fn check(&self, passed: bool, name: &str) -> Result<(), String> {
        velo_slint::diagnostic!("event=pages_smoke_assert name={name} passed={passed}");
        if passed { Ok(()) } else { Err(name.into()) }
    }
    fn hold_memory_phase(&self, phase: &'static str) -> bool {
        if !self.measure_resources {
            return false;
        }
        match self.memory_phase.get() {
            Some((current, started)) if current == phase => {
                if started.elapsed() < Duration::from_millis(1_250) {
                    true
                } else {
                    self.memory_phase.set(None);
                    let _ = std::fs::remove_file(&self.phase_file);
                    false
                }
            }
            _ => {
                velo_slint::diagnostic!("event=pages_memory_phase phase={phase}");
                let _ = std::fs::write(&self.phase_file, phase);
                self.memory_phase.set(Some((phase, Instant::now())));
                true
            }
        }
    }
    fn picture(&self, app: &AppWindow, name: String) -> Result<(), String> {
        let pixels = app
            .window()
            .take_snapshot()
            .map_err(|_| "snapshot failed")?;
        if app.get_confirmation_open() {
            let scale = pixels.width() as f32 / app.get_viewport_width();
            self.check(
                pixels.height() as f32 + 1.0 >= app.get_confirmation_layout_height() * scale,
                "confirmation_snapshot_uses_resized_window",
            )?;
        }
        self.enqueue_picture((
            name,
            pixels.width(),
            pixels.height(),
            pixels.as_bytes().to_vec(),
        ))
    }

    fn enqueue_picture(&self, picture: Picture) -> Result<(), String> {
        match self
            .sender
            .borrow()
            .as_ref()
            .ok_or("writer closed")?
            .try_send(picture)
        {
            Ok(()) => Ok(()),
            Err(TrySendError::Disconnected(_)) => Err("snapshot writer stopped".into()),
            Err(TrySendError::Full(picture)) => {
                // Preserve the captured frame without blocking the UI on PNG encoding.
                self.pending_picture.replace(Some(picture));
                Ok(())
            }
        }
    }
    fn query(app: &AppWindow, text: &str) {
        app.set_input_text(text.into());
        app.invoke_input_edited(text.into());
    }
    fn key(app: &AppWindow, key: slint::platform::Key) {
        let text: slint::SharedString = key.into();
        app.window()
            .dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.clone() });
        app.window()
            .dispatch_event(slint::platform::WindowEvent::KeyReleased { text });
    }
    fn setting_center(app: &AppWindow, name: &str) -> Result<(f32, f32), String> {
        let bounds = app
            .invoke_settings_geometry()
            .iter()
            .find(|control| control.name == name && control.width > 0.0 && control.height > 0.0)
            .ok_or_else(|| format!("missing visible setting: {name}"))?;
        let center = (
            bounds.x + bounds.width / 2.0,
            bounds.y + bounds.height / 2.0,
        );
        let size = app.window().size().to_logical(app.window().scale_factor());
        if center.0 < 0.0 || center.0 >= size.width || center.1 < 0.0 || center.1 >= size.height {
            return Err(format!("setting outside the window: {name}"));
        }
        Ok(center)
    }
    fn click_setting(app: &AppWindow, name: &str) -> Result<(), String> {
        let (x, y) = Self::setting_center(app, name)?;
        crate::interaction_probe::click(app, x, y);
        Ok(())
    }
    fn window_height(app: &AppWindow) -> f32 {
        app.window()
            .size()
            .to_logical(app.window().scale_factor())
            .height
    }
    fn has_default_launcher_origin(app: &AppWindow) -> Result<bool, String> {
        let work = app
            .window()
            .with_winit_window(|native| {
                let RawWindowHandle::Win32(handle) = native.window_handle().ok()?.as_raw() else {
                    return None;
                };
                geometry::launcher_work_area_for_window(NativeWindow::new(handle.hwnd.get()))
            })
            .flatten()
            .ok_or("could not measure launcher work area")?;
        let window = app.window();
        let size = window.size();
        let x = work.x + (work.width - size.width as i32) / 2;
        let (top, minimum_height) = if app.get_home_has_modules() {
            (work.height / 5, 160.0)
        } else {
            (
                (work.height - size.height as i32) / 3,
                app.get_launcher_header_height(),
            )
        };
        let minimum_height = (minimum_height * window.scale_factor()).round() as i32;
        let y = work.y + top.min((work.height - minimum_height).max(0));
        Ok(window.position() == slint::PhysicalPosition::new(x, y))
    }
    fn home_models_empty(app: &AppWindow) -> bool {
        app.get_pinned_items().row_count() == 0
            && app.get_frequent_items().row_count() == 0
            && app.get_system_items().row_count() == 0
    }
    fn layout_visibility(app: &AppWindow) -> [bool; 3] {
        [
            app.get_show_pinned_projects(),
            app.get_show_frequent_projects(),
            app.get_show_system_shortcuts(),
        ]
    }
    fn layout_draft_visibility(app: &AppWindow) -> [bool; 3] {
        let draft = app.get_settings_draft();
        [
            draft.show_pinned_projects,
            draft.show_frequent_projects,
            draft.show_system_shortcuts,
        ]
    }
    fn tick(&self) {
        let Some(app) = self.app.upgrade() else {
            self.timer.stop();
            return;
        };
        // This opt-in probe drives component callbacks. A desktop focus change
        // may hide its isolated window while an async pin/import completes;
        // resume the synthetic session instead of waiting for physical input.
        // Stage 29 deliberately verifies a hidden draft and must stay hidden.
        if self.stage.get() != 29 && !app.get_presented() {
            app.invoke_desktop_event(1);
            return;
        }
        let result = if self.started.elapsed() > Duration::from_secs(90) {
            Err("pages probe timed out".into())
        } else {
            self.step(&app)
        };
        if let Err(reason) = result {
            velo_slint::diagnostic!("event=pages_smoke_result passed=false reason={reason}");
            self.timer.stop();
            app.invoke_quit_requested();
        }
    }
    fn step(&self, app: &AppWindow) -> Result<(), String> {
        let workspace_editor = || {
            self.workspace
                .upgrade()
                .and_then(|controller| controller.editor_window())
        };
        // Do not repeat the preceding stage's clicks while the writer catches up.
        let pending = self.pending_picture.take();
        if let Some(picture) = pending {
            return self.enqueue_picture(picture);
        }
        match self.stage.get() {
            0 if app.get_business_revision() > 0
                && !app.get_scanning()
                && app.get_presented()
                && app.get_result_items().row_count() == 1 =>
            {
                self.check(app.get_input_text() == QUERY, "isolated_catalog_loaded")?;
                if self.restart {
                    app.invoke_settings_requested();
                    self.check(
                        !app.get_settings_draft().telemetry_enabled,
                        "telemetry_opt_out_reloaded",
                    )?;
                    self.check(
                        app.get_settings_draft().prefer_existing_window,
                        "prefer_existing_window_reloaded",
                    )?;
                    self.check(app.get_grid_results(), "saved_grid_reloaded")?;
                    self.check(
                        app.get_keep_open_on_blur(),
                        "saved_keep_open_on_blur_reloaded",
                    )?;
                    self.check(
                        app.get_show_on_cursor_monitor(),
                        "saved_cursor_monitor_setting_reloaded",
                    )?;
                    self.check(
                        Self::layout_visibility(app) == [false; 3],
                        "saved_minimal_layout_reloaded",
                    )?;
                    self.check(
                        app.get_result_items().row_data(0).is_some_and(|i| i.pinned),
                        "pin_survives_restart",
                    )?;
                    self.check(
                        app.get_custom_items()
                            .iter()
                            .any(|i| i.name == "RS11 自定义应用"),
                        "custom_import_survives_restart",
                    )?;
                    // The default list has less room than the grid for a single result.
                    app.set_grid_results(false);
                    app.invoke_layout_changed();
                    app.invoke_item_chosen(app.get_selected_id());
                    self.stage.set(42);
                } else {
                    self.check(
                        !app.get_settings_panel_mounted(),
                        "settings_content_is_lazy_before_first_open",
                    )?;
                    self.check(
                        app.get_home_has_modules() && Self::has_default_launcher_origin(app)?,
                        "module_launcher_uses_original_default_origin",
                    )?;
                    self.module_launcher_origin
                        .set(Some(app.window().position()));
                    let selected = app.get_selected_id();
                    crate::interaction_probe::click(app, 6.0, 112.0);
                    self.check(
                        app.get_selected_id().is_empty() && app.get_input_text() == QUERY,
                        "search_margin_click_clears_selection",
                    )?;
                    *self.selected.borrow_mut() = selected.clone();
                    app.invoke_item_pin_toggled(selected);
                    self.stage.set(1);
                }
            }
            1 if !app.get_management_busy()
                && app.get_result_items().row_data(0).is_some_and(|i| i.pinned) =>
            {
                if self.hold_memory_phase("launcher_before_settings") {
                    return Ok(());
                }
                self.check(true, "pin_callback_persists_and_publishes")?;
                self.check(
                    app.get_selected_id().is_empty(),
                    "catalog_refresh_keeps_deselected_search_result",
                )?;
                app.invoke_show_appearance(true);
                app.set_settings_tab(0);
                self.check(
                    app.get_settings_draft().keep_open_on_blur == app.get_keep_open_on_blur(),
                    "keep_open_on_blur_draft_matches_saved_setting",
                )?;
                app.set_dark_theme(false);
                self.stage.set(10);
            }
            10 if Self::setting_center(app, "show-on-cursor-monitor").is_err() => {
                // Let Winit apply the settings resize before sending a pointer event.
                app.invoke_layout_changed();
            }
            stage @ 10..=23 => {
                let tab = (stage - 10) % 7;
                let dark = stage >= 17;
                if tab == 0 && dark {
                    self.check(
                        !app.get_telemetry_expanded(),
                        "telemetry_preview_collapses_on_tab_change",
                    )?;
                }
                if tab == 0 && !dark && self.hold_memory_phase("settings_open") {
                    return Ok(());
                }
                if tab == 0 && !dark {
                    self.check(
                        app.get_settings_panel_mounted(),
                        "settings_content_mounts_on_open",
                    )?;
                }
                self.check(
                    app.get_appearance_open() && app.get_settings_tab() == i32::from(tab),
                    &format!("settings_tab_{tab}_{}", if dark { "dark" } else { "light" }),
                )?;
                self.picture(
                    app,
                    format!("settings-{}-{tab}.png", if dark { "dark" } else { "light" }),
                )?;
                if tab == 0 && !dark {
                    self.check(
                        Some(app.window().position()) == self.module_launcher_origin.get(),
                        "module_launcher_settings_keep_origin",
                    )?;
                    let control = app
                        .invoke_settings_geometry()
                        .iter()
                        .find(|control| control.name == "show-on-cursor-monitor")
                        .ok_or("missing cursor monitor switch")?;
                    let previous = app.get_settings_draft().prefer_existing_window;
                    Self::click_setting(app, "prefer-existing-window")?;
                    self.check(
                        app.get_settings_draft().prefer_existing_window != previous,
                        "prefer_existing_window_toggle",
                    )?;
                    let saved = app.get_show_on_cursor_monitor();
                    let x = control.x + control.width / 2.0;
                    let y = control.y + control.height / 2.0;
                    crate::interaction_probe::click(app, x, y);
                    self.check(
                        app.get_settings_draft().show_on_cursor_monitor != saved
                            && app.get_show_on_cursor_monitor() == saved,
                        "cursor_monitor_switch_updates_only_the_draft",
                    )?;
                    if saved {
                        crate::interaction_probe::click(app, x, y);
                    }
                }
                if tab == 6 && !dark {
                    let copy = app
                        .invoke_settings_geometry()
                        .iter()
                        .find(|control| control.name == "copy-qq")
                        .ok_or("missing QQ group copy button")?;
                    // Short work areas can put the contact row below the fixed footer.
                    // Let Slint publish the scrolled bounds before sending the click.
                    let bottom = Self::window_height(app) - 68.0;
                    app.set_settings_scroll_y((bottom - copy.y - copy.height).min(0.0));
                    self.stage.set(99);
                    return Ok(());
                }
                if tab != 6 {
                    app.set_settings_tab(i32::from(tab + 1));
                    self.stage.set(stage + 1);
                    return Ok(());
                }
                self.stage.set(101);
            }
            99 => {
                let copied = Rc::new(Cell::new(false));
                let result = Rc::clone(&copied);
                // Check the product's pointer path without replacing the desktop clipboard.
                app.on_copy_text(move |text| {
                    let correct = text == "953682831";
                    result.set(correct);
                    correct
                });
                Self::click_setting(app, "copy-qq")?;
                self.check(copied.get(), "about_copies_user_qq_group_number")?;
                app.set_settings_scroll_y(0.0);
                self.stage.set(100);
            }
            stage @ (100 | 101) => {
                self.check(
                    Self::setting_center(app, "telemetry").is_err(),
                    "about_only_shows_privacy_link",
                )?;
                Self::click_setting(app, "privacy-link")?;
                self.stage.set(if stage == 101 { 55 } else { 53 });
            }
            stage @ (53 | 55) => {
                self.check(
                    Self::setting_center(app, "telemetry").is_ok() && !app.get_telemetry_expanded(),
                    "privacy_opens_without_preview",
                )?;
                let theme = if stage == 53 { "light" } else { "dark" };
                self.picture(app, format!("experience-{theme}.png"))?;
                if stage == 53 {
                    let draft = app.get_settings_draft();
                    Self::click_setting(app, "telemetry")?;
                    self.check(
                        app.get_settings_draft().telemetry_enabled != draft.telemetry_enabled
                            && app.get_settings_draft().updates == draft.updates,
                        "telemetry_independent_switch",
                    )?;
                    if !draft.telemetry_enabled {
                        Self::click_setting(app, "telemetry")?;
                    }
                }
                Self::click_setting(app, "telemetry-preview")?;
                self.check(app.get_telemetry_expanded(), "telemetry_preview_expanded")?;
                self.stage.set(stage + 1);
            }
            stage @ (54 | 56) if app.get_telemetry_json().starts_with('{') => {
                let payload: serde_json::Value = serde_json::from_str(&app.get_telemetry_json())
                    .map_err(|_| "invalid preview")?;
                self.check(
                    payload["v"] == env!("CARGO_PKG_VERSION")
                        && payload["dist"] == "other"
                        && payload["period"]["d"] == 1,
                    "telemetry_preview_for_isolated_data",
                )?;
                self.picture(
                    app,
                    format!("privacy-{}.png", if stage == 54 { "light" } else { "dark" }),
                )?;
                if stage == 56 {
                    let enabled = app.get_settings_draft().telemetry_enabled;
                    Self::key(app, Key::Escape);
                    self.check(
                        app.get_appearance_open()
                            && app.get_settings_tab() == 6
                            && app.get_settings_draft().telemetry_enabled == enabled,
                        "privacy_escape_preserves_about_draft",
                    )?;
                }
                app.set_settings_tab(0);
                if stage == 54 {
                    app.set_dark_theme(true);
                    self.stage.set(17);
                } else {
                    app.invoke_show_workspace_editor(true);
                    workspace_editor()
                        .ok_or("workspace editor missing")?
                        .global::<WorkspaceEditorState>()
                        .set_section(1);
                    self.stage.set(84);
                }
            }
            84 => {
                if self.hold_memory_phase("workspace_layout_open") {
                    return Ok(());
                }
                let view = workspace_editor().ok_or("workspace editor missing")?;
                let editor = view.global::<WorkspaceEditorState>();
                self.check(
                    editor.get_tiles().row_count() > 0
                        && editor.get_choices().row_count() > 0
                        && editor.get_profiles().row_count() > 0
                        && editor.get_slots().row_count() > 0,
                    "workspace_layout_data_loads_on_entry",
                )?;
                editor.set_section(3);
                self.stage.set(85);
            }
            85 => {
                if self.hold_memory_phase("workspace_layout_exited") {
                    return Ok(());
                }
                let view = workspace_editor().ok_or("workspace editor missing")?;
                let editor = view.global::<WorkspaceEditorState>();
                self.check(
                    editor.get_tiles().row_count() == 0
                        && editor.get_choices().row_count() == 0
                        && editor.get_profiles().row_count() == 0
                        && editor.get_slots().row_count() == 0,
                    "workspace_layout_models_clear_on_exit",
                )?;
                editor.set_section(1);
                self.stage.set(86);
            }
            86 => {
                if self.hold_memory_phase("workspace_layout_reentered") {
                    return Ok(());
                }
                let view = workspace_editor().ok_or("workspace editor missing")?;
                let editor = view.global::<WorkspaceEditorState>();
                self.check(
                    editor.get_tiles().row_count() > 0
                        && editor.get_choices().row_count() > 0
                        && editor.get_profiles().row_count() > 0
                        && editor.get_slots().row_count() > 0,
                    "workspace_layout_reloads_on_reentry",
                )?;
                app.invoke_show_workspace_editor(false);
                self.stage.set(87);
            }
            87 => {
                if self.hold_memory_phase("workspace_editor_closed") {
                    return Ok(());
                }
                self.check(
                    workspace_editor().is_none(),
                    "workspace_editor_releases_data_on_close",
                )?;
                let mut draft = app.get_settings_draft();
                draft.layout = 1;
                draft.theme = 1;
                draft.maximum = "20".into();
                draft.space = false;
                draft.prefer_existing_window = true;
                draft.updates = false;
                draft.startup = false;
                draft.keep_open_on_blur = true;
                app.set_settings_draft(draft);
                app.invoke_settings_save();
                self.stage.set(24);
            }
            24 if !app.get_management_busy()
                && !app.get_appearance_open()
                && app.get_grid_results() =>
            {
                self.check(
                    app.get_hotkey_error().is_empty(),
                    "settings_committed_to_platform_and_store",
                )?;
                self.check(
                    app.get_keep_open_on_blur(),
                    "keep_open_on_blur_applies_after_save",
                )?;
                self.check(
                    app.get_show_on_cursor_monitor(),
                    "cursor_monitor_setting_applies_after_save",
                )?;
                self.check(
                    Some(app.window().position()) == self.module_launcher_origin.get(),
                    "module_launcher_settings_return_keeps_origin",
                )?;
                self.stage.set(88);
            }
            88 if !app.get_settings_panel_mounted() => {
                if self.hold_memory_phase("settings_unmounted") {
                    return Ok(());
                }
                self.check(true, "settings_content_unmounts_after_close_transition")?;
                Self::query(app, "系统");
                self.stage.set(25);
            }
            24 if !app.get_update_busy()
                && !app.get_management_busy()
                && app.get_appearance_open() =>
            {
                app.invoke_settings_save();
            }
            25 if app.get_result_items().row_count() > 6 && !app.get_scanning() => {
                self.check(
                    Some(app.window().position()) == self.module_launcher_origin.get(),
                    "module_launcher_many_results_keep_origin",
                )?;
                Self::query(app, "");
                self.check(
                    app.get_selected_id().is_empty(),
                    "clearing_search_leaves_home_unselected",
                )?;
                self.check(
                    app.get_system_total_count() > 12 && app.get_system_items().row_count() == 12,
                    "home_system_shortcuts_start_with_twelve",
                )?;
                app.set_all_system_tools(true);
                // Slint changed handlers run on the next event-loop turn.
                // Observe the published choices after that turn, as users do.
                self.stage.set(50);
            }
            50 if app.get_system_items().row_count() == app.get_system_total_count() as usize => {
                self.check(
                    app.get_system_items().row_count() > 12,
                    "system_expansion_publishes_all_choices",
                )?;
                self.check(
                    app.get_is_home()
                        && Some(app.window().position()) == self.module_launcher_origin.get(),
                    "module_launcher_home_and_system_expansion_keep_origin",
                )?;
                self.check(
                    app.get_selected_id().is_empty(),
                    "expanding_system_tools_leaves_home_unselected",
                )?;
                app.set_all_system_tools(false);
                Self::query(app, QUERY);
                self.stage.set(80);
            }
            80 if !app.get_is_home() && app.get_result_items().row_count() == 1 => {
                self.check(
                    Some(app.window().position()) == self.module_launcher_origin.get(),
                    "module_launcher_few_results_keep_origin",
                )?;
                Self::query(app, "系统");
                self.stage.set(51);
            }
            51 if app.get_result_items().row_count() > 6 => {
                let first = app.get_selected_id();
                let query = app.get_input_text();
                Self::key(app, slint::platform::Key::RightArrow);
                self.check(
                    app.get_selected_id() != first && app.get_input_text() == query,
                    "grid_horizontal_navigation_keeps_query",
                )?;
                app.set_native_composing(true);
                let selected = app.get_selected_id();
                Self::key(app, slint::platform::Key::LeftArrow);
                self.check(
                    app.get_selected_id() == selected,
                    "grid_composition_protects_navigation",
                )?;
                app.set_native_composing(false);
                self.picture(app, "grid-light.png".into())?;
                app.set_dark_theme(true);
                self.stage.set(26);
            }
            26 => {
                self.picture(app, "grid-dark.png".into())?;
                app.invoke_show_import(true);
                app.invoke_import_path_requested(self.manual.as_str().into());
                self.stage.set(30);
            }
            30 if !app.get_import_busy() && app.get_preview_entries().row_count() == 1 => {
                self.check(
                    app.get_preview_entries()
                        .row_data(0)
                        .is_some_and(|entry| entry.valid),
                    "real_import_preview_callback",
                )?;
                app.invoke_import_native_requested(interaction::CLEAR);
                self.check(app.get_confirmation_open(), "clear_preview_asks_first")?;
                self.stage.set(31);
            }
            31 if app.get_confirmation_layout_ready() => {
                self.picture(app, "confirmation-clear-preview.png".into())?;
                Self::key(app, Key::Escape);
                self.check(
                    !app.get_confirmation_open() && app.get_preview_entries().row_count() == 1,
                    "clear_preview_cancel_keeps_entries",
                )?;
                app.invoke_import_commit();
                self.stage.set(27);
            }
            27 if !app.get_management_busy()
                && app
                    .get_custom_items()
                    .iter()
                    .any(|i| i.name == "RS11 自定义应用") =>
            {
                self.check(
                    app.invoke_icon_visible(4, 0),
                    "custom_first_icon_is_in_viewport",
                )?;
                self.stage.set(52);
            }
            52 => {
                if app
                    .get_custom_items()
                    .iter()
                    .all(|item| item.icon.size().width == 0)
                {
                    // Icon work returns asynchronously; keep the regression tied
                    // to a real imported image instead of accepting a blank tile.
                    return Ok(());
                }
                self.check(true, "import_callback_persists_without_launch_or_pin")?;
                self.check(
                    app.get_custom_items()
                        .iter()
                        .any(|i| i.icon.size().width > 0),
                    "custom_list_visible_icons_loaded",
                )?;
                self.picture(app, "custom-applications.png".into())?;
                app.invoke_show_import(false);
                app.invoke_show_appearance(true);
                app.set_settings_tab(5);
                app.invoke_backup_requested(false);
                self.stage.set(28);
            }
            28 if !app.get_management_busy() && !app.get_backup_path().is_empty() => {
                self.check(true, "backup_callback_returns_saved_original")?;
                self.picture(app, "backup-created.png".into())?;
                let mut draft = app.get_settings_draft();
                draft.maximum = "17".into();
                app.set_settings_draft(draft);
                app.invoke_hide_requested();
                self.stage.set(29);
            }
            29 => {
                self.check(
                    !app.get_presented()
                        && app.get_appearance_open()
                        && app.get_settings_draft().maximum == "17",
                    "hide_preserves_settings_draft",
                )?;
                let toggle = crate::platform::windows::desktop::Event::Toggle as i32;
                app.invoke_desktop_event(toggle);
                self.check(
                    app.get_presented()
                        && app.get_appearance_open()
                        && app.get_settings_draft().maximum == "17",
                    "tray_show_preserves_settings_draft",
                )?;
                app.invoke_desktop_event(toggle);
                self.check(!app.get_presented(), "tray_second_activation_hides")?;
                app.set_native_dialog_active(true);
                app.invoke_desktop_event(toggle);
                self.check(!app.get_presented(), "tray_defers_to_native_dialog")?;
                app.set_native_dialog_active(false);
                let open = crate::platform::windows::desktop::Event::Open as i32;
                app.invoke_desktop_event(open);
                app.invoke_desktop_event(open);
                self.check(app.get_presented(), "tray_open_menu_always_shows")?;
                app.invoke_show_groups(true);
                self.stage.set(89);
            }
            89 if !app.get_settings_panel_mounted() => {
                self.check(
                    app.get_groups_open() && !app.get_appearance_open(),
                    "group_management_releases_settings_content",
                )?;
                app.invoke_show_groups(false);
                self.stage.set(90);
            }
            90 => {
                self.check(
                    app.get_appearance_open()
                        && app.get_settings_panel_mounted()
                        && app.get_settings_tab() == 5
                        && app.get_settings_draft().maximum == "17",
                    "group_management_returns_to_settings_tab_and_draft",
                )?;
                app.invoke_show_appearance(false);
                Self::query(app, QUERY);
                app.set_dark_theme(false);
                app.set_reduce_motion(true);
                app.invoke_show_appearance(true);
                app.set_settings_tab(2);
                self.stage.set(60);
            }
            60 | 67 if Self::setting_center(app, "layout-open").is_err() => {
                app.invoke_layout_changed();
            }
            60 => {
                if self.hold_memory_phase("appearance_before_home_layout") {
                    return Ok(());
                }
                self.check(
                    !app.get_is_home() && Self::home_models_empty(app),
                    "settings_over_results_defers_home_models",
                )?;
                self.check(
                    Self::layout_draft_visibility(app) == [true; 3],
                    "legacy_settings_keep_home_sections_visible",
                )?;
                Self::click_setting(app, "layout-open")?;
                self.stage.set(61);
            }
            61 if Self::setting_center(app, "layout-module-0").is_err() => {
                app.invoke_layout_changed();
            }
            61 => {
                if self.hold_memory_phase("home_layout_full") {
                    return Ok(());
                }
                self.check(
                    app.get_pinned_items().row_count() > 0 && app.invoke_icon_visible(0, 0),
                    "layout_preview_includes_visible_pinned_row",
                )?;
                self.picture(app, "layout-editor-full-light.png".into())?;
                let (x, y) = Self::setting_center(app, "layout-module-0")?;
                app.window()
                    .dispatch_event(slint::platform::WindowEvent::PointerMoved {
                        position: slint::LogicalPosition::new(x, y),
                    });
                self.stage.set(73);
            }
            73 => {
                self.picture(app, "layout-editor-hover-light.png".into())?;
                app.set_dark_theme(true);
                self.stage.set(74);
            }
            74 => {
                self.picture(app, "layout-editor-hover-dark.png".into())?;
                self.full_layout_height.set(Self::window_height(app));
                app.set_dark_theme(false);
                Self::click_setting(app, "layout-module-0")?;
                self.check(
                    Self::layout_draft_visibility(app) == [false, true, true]
                        && Self::layout_visibility(app) == [true; 3],
                    "layout_click_hides_only_pinned_in_draft",
                )?;
                self.stage.set(62);
            }
            62 => {
                self.check(
                    !app.invoke_icon_visible(0, 0) && app.invoke_icon_visible(1, 0),
                    "layout_preview_tracks_first_row_after_hiding_pins",
                )?;
                Self::click_setting(app, "layout-module-1")?;
                self.check(
                    Self::layout_draft_visibility(app) == [false, false, true],
                    "layout_click_hides_frequent",
                )?;
                self.stage.set(63);
            }
            63 if Self::window_height(app)
                <= app
                    .invoke_layout_height_for_width(app.get_viewport_width())
                    .min(self.full_layout_height.get())
                    + 1.0 =>
            {
                self.partial_layout_height.set(Self::window_height(app));
                let preferred = app.invoke_layout_height_for_width(app.get_viewport_width());
                self.check(
                    self.partial_layout_height.get() <= self.full_layout_height.get() + 1.0
                        && (preferred + 1.0 >= self.full_layout_height.get()
                            || self.partial_layout_height.get() + 1.0
                                < self.full_layout_height.get()),
                    "layout_editor_fits_partial_preview",
                )?;
                self.picture(app, "layout-editor-partial-light.png".into())?;
                Self::click_setting(app, "layout-module-2")?;
                self.check(
                    Self::layout_draft_visibility(app) == [false; 3],
                    "layout_click_hides_system_shortcuts",
                )?;
                self.stage.set(64);
            }
            64 if Self::window_height(app) <= MAX_MINIMAL_EDITOR_HEIGHT => {
                if self.hold_memory_phase("home_layout_minimal") {
                    return Ok(());
                }
                self.check(
                    (0..3).all(|group| !app.invoke_icon_visible(group, 0)),
                    "minimal_layout_has_no_preview_icons",
                )?;
                self.minimal_layout_height.set(Self::window_height(app));
                self.check(
                    self.minimal_layout_height.get() <= self.partial_layout_height.get() + 1.0,
                    "layout_editor_fits_minimal_preview",
                )?;
                self.picture(app, "layout-editor-minimal-light.png".into())?;
                Self::click_setting(app, "layout-toggle-1")?;
                self.check(
                    Self::layout_draft_visibility(app) == [false, true, false],
                    "layout_restores_individual_module",
                )?;
                self.stage.set(75);
            }
            75 => {
                Self::click_setting(app, "layout-restore")?;
                self.check(
                    Self::layout_draft_visibility(app) == [true; 3],
                    "layout_restores_default_modules",
                )?;
                self.stage.set(76);
            }
            76 if Self::window_height(app) + 1.0 >= self.full_layout_height.get() => {
                self.check(
                    app.invoke_icon_visible(0, 0),
                    "layout_preview_restores_pins_after_minimal",
                )?;
                // A short work area can cap multiple layouts at the same native height.
                self.check(
                    self.full_layout_height.get() <= MAX_MINIMAL_EDITOR_HEIGHT
                        || Self::window_height(app) > self.minimal_layout_height.get(),
                    "layout_editor_grows_when_modules_return",
                )?;
                Self::click_setting(app, "layout-minimal")?;
                self.check(
                    Self::layout_draft_visibility(app) == [false; 3],
                    "layout_minimal_preset_updates_draft",
                )?;
                Self::key(app, Key::Escape);
                self.stage.set(65);
            }
            65 if Self::setting_center(app, "layout-open").is_ok() => {
                if self.hold_memory_phase("home_layout_exited") {
                    return Ok(());
                }
                self.check(
                    Self::home_models_empty(app)
                        && app.get_input_text() == QUERY
                        && app.get_result_items().row_count() == 1,
                    "layout_exit_releases_preview_and_keeps_results",
                )?;
                self.check(
                    app.get_appearance_open()
                        && !app.get_layout_editing()
                        && Self::layout_draft_visibility(app) == [false; 3],
                    "layout_escape_returns_to_appearance_with_draft",
                )?;
                Self::click_setting(app, "layout-open")?;
                self.stage.set(77);
            }
            77 if Self::window_height(app) <= MAX_MINIMAL_EDITOR_HEIGHT => {
                Self::click_setting(app, "cancel")?;
                self.check(
                    !app.get_appearance_open() && Self::layout_visibility(app) == [true; 3],
                    "layout_cancel_keeps_committed_home",
                )?;
                self.stage.set(66);
            }
            66 if !app.get_settings_panel_mounted() => {
                if self.hold_memory_phase("home_layout_settings_unmounted") {
                    return Ok(());
                }
                app.invoke_show_appearance(true);
                self.check(
                    Self::layout_draft_visibility(app) == [true; 3],
                    "layout_reopen_discards_cancelled_draft",
                )?;
                self.stage.set(67);
            }
            67 => {
                self.check(
                    app.get_settings_panel_mounted()
                        && app.get_settings_tab() == 2
                        && !app.get_layout_editing(),
                    "settings_reopens_on_appearance_with_layout_editor_closed",
                )?;
                Self::click_setting(app, "layout-open")?;
                self.stage.set(68);
            }
            68 => {
                Self::click_setting(app, "layout-minimal")?;
                self.stage.set(78);
            }
            78 if Self::window_height(app) <= MAX_MINIMAL_EDITOR_HEIGHT => {
                // A tray reveal can follow the cursor to another monitor. Compare
                // the saved layout with the position of this visible window.
                self.module_launcher_origin
                    .set(Some(app.window().position()));
                Self::click_setting(app, "save")?;
                self.stage.set(69);
            }
            69 if !app.get_management_busy() && !app.get_appearance_open() => {
                self.check(
                    Self::layout_visibility(app) == [false; 3] && app.get_input_text() == QUERY,
                    "layout_save_keeps_current_query",
                )?;
                Self::query(app, "");
                self.stage.set(70);
            }
            70 if Self::window_height(app) <= MAX_SEARCH_HEADER_HEIGHT => {
                self.check(
                    app.get_search_only_home()
                        && app.get_input_has_focus()
                        && Self::window_height(app) >= 78.0,
                    "empty_query_compacts_live_home_with_focused_search",
                )?;
                Self::key(app, Key::DownArrow);
                self.check(
                    app.get_selected_id().is_empty(),
                    "minimal_layout_skips_hidden_tiles_in_navigation",
                )?;
                self.check(
                    Some(app.window().position()) == self.module_launcher_origin.get(),
                    "saving_minimal_layout_keeps_current_origin",
                )?;
                app.invoke_hide_requested();
                // The next tick reopens the window with the saved layout.
                self.stage.set(81);
            }
            81 if Self::window_height(app) <= MAX_SEARCH_HEADER_HEIGHT => {
                self.check(
                    Self::has_default_launcher_origin(app)?,
                    "minimal_launcher_uses_compact_default_origin",
                )?;
                self.picture(app, "layout-launcher-minimal-light.png".into())?;
                self.minimal_launcher_origin
                    .set(Some(app.window().position()));
                Self::query(app, QUERY);
                self.stage.set(71);
            }
            71 if !app.get_is_home()
                && app.get_result_items().row_count() == 1
                && Self::window_height(app) >= 160.0 =>
            {
                self.check(
                    Some(app.window().position()) == self.minimal_launcher_origin.get(),
                    "minimal_launcher_few_results_keep_origin",
                )?;
                self.check(
                    app.get_result_items()
                        .row_data(0)
                        .is_some_and(|item| item.pinned),
                    "minimal_layout_search_expands_and_retains_pins",
                )?;
                Self::query(app, "系统");
                self.stage.set(72);
            }
            72 if app.get_result_items().row_count() > 6 => {
                self.check(
                    Some(app.window().position()) == self.minimal_launcher_origin.get(),
                    "minimal_launcher_many_results_keep_origin",
                )?;
                self.picture(app, "layout-launcher-search-light.png".into())?;
                self.check(true, "hidden_system_shortcuts_remain_searchable")?;
                Self::query(app, "");
                self.stage.set(79);
            }
            79 if Self::window_height(app) <= MAX_SEARCH_HEADER_HEIGHT => {
                self.check(
                    Some(app.window().position()) == self.minimal_launcher_origin.get(),
                    "minimal_launcher_clear_keeps_origin",
                )?;
                // Hit the outer edge of the standalone settings button in the full header.
                let width = app
                    .window()
                    .size()
                    .to_logical(app.window().scale_factor())
                    .width;
                crate::interaction_probe::click(app, width - 22.0, 51.0);
                self.check(
                    app.get_appearance_open(),
                    "minimal_home_keeps_settings_button",
                )?;
                self.stage.set(82);
            }
            82 if Self::window_height(app) > MAX_SEARCH_HEADER_HEIGHT => {
                self.check(
                    app.get_appearance_open()
                        && Some(app.window().position()) == self.minimal_launcher_origin.get(),
                    "minimal_launcher_settings_expand_downward",
                )?;
                Self::click_setting(app, "layout-back")?;
                self.stage.set(83);
            }
            83 if Self::window_height(app) <= MAX_SEARCH_HEADER_HEIGHT => {
                self.check(
                    app.get_search_only_home()
                        && !app.get_appearance_open()
                        && Some(app.window().position()) == self.minimal_launcher_origin.get(),
                    "minimal_launcher_settings_return_keeps_origin",
                )?;
                // Supply a release locally. The hint must never start a download.
                app.set_update_version("v1.2.3".into());
                app.set_update_release_label("v1.2.3 · 2026-12-15".into());
                app.set_update_message("发现新版本 v1.2.3".into());
                app.set_update_notes("改进启动台的更新提示。".into());
                app.set_update_available(true);
                self.stage.set(91);
            }
            91 => {
                self.picture(app, "update-hint-compact.png".into())?;
                app.set_everything_enabled(true);
                app.set_update_version("v1.2.3-preview.123456789".into());
                self.stage.set(95);
            }
            95 => {
                self.picture(app, "update-hint-compact-files.png".into())?;
                crate::interaction_probe::click(app, app.get_viewport_width() - 182.0, 39.0);
                self.check(
                    app.get_appearance_open()
                        && app.get_settings_tab() == 6
                        && !app.get_file_mode(),
                    "compact_update_hint_opens_about",
                )?;
                app.set_everything_enabled(false);
                app.set_update_version("v1.2.3".into());
                self.stage.set(92);
            }
            92 if Self::window_height(app) > MAX_SEARCH_HEADER_HEIGHT => {
                self.picture(app, "update-hint-about.png".into())?;
                app.set_settings_scroll_y(-300.0);
                app.invoke_go_back_settings();
                Self::query(app, QUERY);
                self.stage.set(93);
            }
            93 if !app.get_settings_panel_mounted() && Self::window_height(app) >= 160.0 => {
                self.picture(app, "update-hint-footer.png".into())?;
                app.set_dark_theme(true);
                app.set_reduce_motion(false);
                self.stage.set(96);
            }
            96 => {
                self.picture(app, "update-hint-dark.png".into())?;
                app.window()
                    .dispatch_event(slint::platform::WindowEvent::PointerMoved {
                        position: slint::LogicalPosition::new(
                            52.0,
                            Self::window_height(app) - 21.0,
                        ),
                    });
                self.stage.set(97);
            }
            97 => {
                self.picture(app, "update-hint-hover.png".into())?;
                app.set_update_progress_visible(true);
                app.set_update_progress(42);
                self.stage.set(98);
            }
            98 => {
                self.picture(app, "update-hint-progress.png".into())?;
                app.set_reduce_motion(true);
                app.set_update_progress_visible(false);
                crate::interaction_probe::click(app, 52.0, Self::window_height(app) - 21.0);
                self.check(
                    app.get_appearance_open()
                        && app.get_settings_tab() == 6
                        && app.get_settings_scroll_y() == 0.0
                        && !app.get_confirmation_open()
                        && !app.get_update_busy(),
                    "footer_update_hint_reopens_about_without_downloading",
                )?;
                app.invoke_go_back_settings();
                app.set_update_available(false);
                self.stage.set(94);
            }
            94 if !app.get_settings_panel_mounted() => {
                crate::interaction_probe::click(app, 52.0, Self::window_height(app) - 21.0);
                self.check(
                    !app.get_appearance_open() && app.get_input_text() == QUERY,
                    "cleared_update_hint_preserves_search_and_releases_footer",
                )?;
                self.complete(app);
            }
            40 => {
                self.check(
                    app.get_result_items().row_count() == 1,
                    "import_is_searchable_after_restart",
                )?;
                app.invoke_application_delete(app.get_selected_id());
                self.check(app.get_confirmation_open(), "custom_removal_asks_first")?;
                self.stage.set(46);
            }
            41 if !app.get_management_busy() => {
                self.check(
                    app.get_custom_items()
                        .iter()
                        .all(|i| i.name != "RS11 自定义应用")
                        && app.get_result_items().row_count() == 0,
                    "delete_callback_commits_without_revival",
                )?;
                Self::query(app, "关机");
                app.invoke_item_chosen("system:shutdown".into());
                self.stage.set(47);
            }
            42 if app.get_confirmation_open() && app.get_confirmation_layout_ready() => {
                self.check(
                    app.get_confirmation().title == "取消固定应用？" && app.get_presented(),
                    "missing_pinned_target_opens_themed_confirmation",
                )?;
                self.check(
                    app.get_viewport_height() + 1.0 >= app.get_confirmation_minimum_height(),
                    "compact_list_makes_room_for_confirmation",
                )?;
                self.picture(app, "confirmation-unpin-light.png".into())?;
                app.set_dark_theme(true);
                self.stage.set(43);
            }
            43 => {
                self.picture(app, "confirmation-unpin-dark.png".into())?;
                Self::key(app, Key::Escape);
                self.check(
                    !app.get_confirmation_open()
                        && app.get_input_has_focus()
                        && app.get_input_text() == QUERY
                        && app
                            .get_result_items()
                            .row_data(0)
                            .is_some_and(|item| item.pinned),
                    "missing_target_cancel_keeps_pin_and_search",
                )?;
                app.invoke_item_chosen(app.get_selected_id());
                self.stage.set(44);
            }
            44 if app.get_confirmation_open() && app.get_confirmation_layout_ready() => {
                Self::key(app, Key::Tab);
                Self::key(app, Key::Return);
                self.stage.set(45);
            }
            45 if !app.get_management_busy() => {
                self.check(
                    !app.get_confirmation_open() && app.get_result_items().row_count() == 0,
                    "missing_target_unpin_commits",
                )?;
                Self::query(app, "RS11 自定义应用");
                self.stage.set(40);
            }
            46 if app.get_confirmation_layout_ready() => {
                self.picture(app, "confirmation-remove-dark.png".into())?;
                Self::key(app, Key::Return);
                self.check(
                    !app.get_confirmation_open() && app.get_result_items().row_count() == 1,
                    "custom_removal_default_keeps_record",
                )?;
                app.invoke_application_delete(app.get_selected_id());
                self.check(app.get_confirmation_open(), "custom_removal_reopens")?;
                self.stage.set(49);
            }
            49 if app.get_confirmation_layout_ready() => {
                Self::key(app, Key::Tab);
                Self::key(app, Key::Return);
                self.check(app.get_management_busy(), "custom_removal_keyboard_submits")?;
                self.stage.set(41);
            }
            47 if app.get_confirmation_open() && app.get_confirmation_layout_ready() => {
                self.check(
                    app.get_confirmation().title == "关闭电脑？" && app.get_presented(),
                    "power_confirmation_stays_in_launcher",
                )?;
                self.picture(app, "confirmation-shutdown-dark.png".into())?;
                Self::key(app, Key::Escape);
                self.stage.set(48);
            }
            48 if !app.get_native_dialog_active() => {
                self.check(
                    app.get_presented() && app.get_input_text() == "关机",
                    "power_confirmation_cancel_restores_search",
                )?;
                self.complete(app);
            }
            _ => {}
        }
        Ok(())
    }
    fn complete(&self, app: &AppWindow) {
        self.timer.stop();
        self.passed.set(true);
        velo_slint::diagnostic!(
            "event=pages_smoke_result passed=true restart={}",
            self.restart
        );
        app.invoke_quit_requested();
    }
    pub fn finish(&self) -> std::io::Result<bool> {
        self.timer.stop();
        self.sender.borrow_mut().take();
        if let Some(writer) = self.writer.borrow_mut().take() {
            writer
                .join()
                .map_err(|_| std::io::Error::other("pages writer panicked"))??;
        }
        Ok(self.passed.get())
    }
}
