//! Windows 11 backdrop probe. No app launches, settings, data files or global hotkeys.
//! cargo run --locked --release --example backdrop_spike -- acrylic dark
//! Add --no-default-features --features renderer-femtovg before the separator for GL.
//! Spike 2: use acrylic dark --reveal=cloak and press H. See backdrop_recall.ps1.
//! Spike 3: add --launcher for the actual launcher widgets and in-memory search index.

#[path = "support/backdrop_launcher.rs"]
mod launcher;

#[cfg(any(
    all(feature = "renderer-femtovg", feature = "renderer-software"),
    not(any(feature = "renderer-femtovg", feature = "renderer-software"))
))]
compile_error!("Enable exactly one renderer");

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::winit::event::WindowEvent;
use slint::winit_030::winit::keyboard::{KeyCode, PhysicalKey};
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::{ComponentHandle, Timer};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;
use windows_sys::Win32::Foundation::{E_INVALIDARG, FILETIME, HWND};
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::Graphics::Gdi::GdiFlush;
use windows_sys::Win32::System::ProcessStatus::{
    K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2,
};
use windows_sys::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
use windows_sys::Win32::System::Threading::GetCurrentProcess;
use windows_sys::Win32::UI::Controls::MARGINS;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetWindowLongW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SetWindowLongW, SetWindowPos, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_SYSMENU,
};

const RENDERER: &str = if cfg!(feature = "renderer-femtovg") {
    "femtovg"
} else {
    "software"
};
const USAGE: &str = "backdrop_spike [none|mica|mica-alt|acrylic] [light|dark] [--measure] [--simulate-unsupported] [--opaque-host]
Defaults: mica light. T toggles theme, H hides for 800 ms, Esc exits. Drag the header.
--measure   print private bytes and private working set after 2 s, then exit
--simulate-unsupported   inject E_INVALIDARG for the requested material
--opaque-host   keep the launcher's winit with_transparent(false) even for materials
--reveal=immediate|cloak|flush   H: original show (default), uncloak after redraw, or also wait on DWM
--trace     alternate the foreground marker on H and print recall times and memory
--slow-frame   with --trace, inject 32 ms before the first redraw on each recall
--no-transitions   disable native DWM transitions for this HWND, keep Slint animations
--launcher   10k synthetic apps. F7/F8 hide for 350/80 ms, F9 samples memory, F10 toggles theme.
             Type to search, arrows select, Esc clears/exits. No application is launched.";

slint::slint! {
    import { DemoLauncher } from "support/backdrop_launcher.slint";
    export { Demo, LauncherItem } from "support/backdrop_launcher.slint";
    export component Probe inherits Window {
        title: "Velo | Backdrop spike";
        width: 840px; height: 540px;
        no-frame: true; always-on-top: true;
        default-font-family: "Segoe UI";
        in property <bool> dark;
        in property <bool> material;
        in property <bool> alternate;
        in property <bool> launcher;
        in property <string> status;
        callback drag();
        private property <color> base: dark ? #202020 : #f6f8fc;
        private property <color> ink: dark ? #f5f5f5 : #192b43;
        background: material ? transparent : base;

        // Keep the centre entirely unpainted. The header and swatches are controls.
        if root.launcher: DemoLauncher {
            width: parent.width; height: parent.height; material: root.material;
            alternate: root.alternate; status: root.status;
        }
        if !root.launcher: Rectangle {
            x: 0px; y: 0px; height: 70px; width: parent.width; background: root.base;
            Text {
                x: 26px; text: root.status + (root.dark ? "    /    Dark" : "    /    Light");
                color: root.ink; font-size: 19px; font-weight: 600;
            }
            Text {
                x: 550px; width: 262px; horizontal-alignment: right;
                text: "T   Theme       H   Hide / show       Esc   Exit";
                font-size: 13px; color: root.ink;
            }
            TouchArea {
                mouse-cursor: move;
                pointer-event(e) => {
                    if e.kind == PointerEventKind.down && e.button == PointerEventButton.left {
                        root.drag();
                    }
                }
            }
        }
        if !root.launcher: Rectangle {
            x: 24px; y: 462px; width: 792px; height: 54px;
            border-radius: 9px; background: #0078d480;
            Rectangle { x: 0px; width: 132px; height: parent.height; border-radius: 9px;
                background: root.alternate ? #008060 : #0078d4; }
            Text { x: 18px; color: white; text: "100%"; font-size: 15px; }
            Text { x: 150px; color: white; text: "50%"; font-size: 15px; }
        }
        if !root.material: Rectangle {
            width: parent.width; height: parent.height;
            border-width: 1px; border-color: root.dark ? #585858 : #b7c5d6;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Reveal {
    Immediate,
    Cloak,
    Flush,
}

#[derive(Clone, Copy)]
struct Options {
    name: &'static str,
    kind: i32,
    dark: bool,
    measure: bool,
    simulate: bool,
    opaque_host: bool,
    reveal: Reveal,
    trace: bool,
    slow_frame: bool,
    launcher: bool,
    no_transitions: bool,
}

fn options() -> Result<Options, String> {
    let mut mode = None;
    let mut dark = None;
    let mut reveal = Reveal::Immediate;
    let mut trace = false;
    let mut slow_frame = false;
    let mut launcher = false;
    let mut no_transitions = false;
    let (mut measure, mut simulate, mut opaque_host) = (false, false, false);
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            "--measure" => measure = true,
            "--simulate-unsupported" => simulate = true,
            "--opaque-host" => opaque_host = true,
            "--trace" => trace = true,
            "--slow-frame" => slow_frame = true,
            "--launcher" => launcher = true,
            "--no-transitions" => no_transitions = true,
            "--reveal=immediate" => reveal = Reveal::Immediate,
            "--reveal=cloak" => reveal = Reveal::Cloak,
            "--reveal=flush" => reveal = Reveal::Flush,
            "none" if mode.is_none() => mode = Some(("none", DWMSBT_NONE)),
            "mica" if mode.is_none() => mode = Some(("mica", DWMSBT_MAINWINDOW)),
            "mica-alt" if mode.is_none() => mode = Some(("mica-alt", DWMSBT_TABBEDWINDOW)),
            "acrylic" if mode.is_none() => mode = Some(("acrylic", DWMSBT_TRANSIENTWINDOW)),
            "light" | "dark" if dark.is_none() => dark = Some(arg == "dark"),
            _ => return Err(format!("Unexpected argument {arg}\n{USAGE}")),
        }
    }
    let (name, kind) = mode.unwrap_or(("mica", DWMSBT_MAINWINDOW));
    if reveal != Reveal::Immediate && !cfg!(feature = "renderer-software") {
        return Err("The GDI reveal experiment requires renderer-software".into());
    }
    if slow_frame && !trace {
        return Err("--slow-frame is only available with --trace".into());
    }
    Ok(Options {
        name,
        kind,
        dark: dark.unwrap_or(false),
        measure,
        simulate,
        opaque_host,
        reveal,
        trace,
        slow_frame,
        launcher,
        no_transitions,
    })
}

fn attribute(hwnd: HWND, id: i32, value: i32) -> i32 {
    // SAFETY: all attributes used below take a 32-bit BOOL or enum, copied synchronously.
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            id as u32,
            (&raw const value).cast(),
            size_of::<i32>() as u32,
        )
    }
}

fn extend(hwnd: HWND, inset: i32) -> i32 {
    let margins = MARGINS {
        cxLeftWidth: inset,
        cxRightWidth: inset,
        cyTopHeight: inset,
        cyBottomHeight: inset,
    };
    // SAFETY: Slint owns this live HWND. DWM reads the margins during this call.
    unsafe { DwmExtendFrameIntoClientArea(hwnd, &margins) }
}

fn apply(ui: &Probe, options: Options) {
    if options.launcher {
        ui.global::<Demo>().set_dark(ui.get_dark());
    }
    let requested = options.kind != DWMSBT_NONE;
    let active = ui.window().with_winit_window(|native| {
        let RawWindowHandle::Win32(handle) = native.window_handle().ok()?.as_raw() else {
            return None;
        };
        let hwnd = handle.hwnd.get() as HWND;
        if options.no_transitions && attribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, 1) < 0 {
            eprintln!("DWM declined to disable window transitions");
        }
        let dark = attribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, ui.get_dark().into());
        let corner = attribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND);
        let frame = extend(hwnd, if requested { -1 } else { 0 });
        let backdrop = if requested && options.simulate {
            E_INVALIDARG
        } else {
            attribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, options.kind)
        };
        let ok = requested && dark >= 0 && frame >= 0 && backdrop >= 0;
        if requested && !ok {
            // Undo partial success before exposing the opaque Slint fallback on old builds.
            attribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_NONE);
            extend(hwnd, 0);
        }
        println!("renderer={RENDERER} requested={} active={ok} dark={} simulated={} scale={} dark_hr={dark:#010x} corner_hr={corner:#010x} frame_hr={frame:#010x} backdrop_hr={backdrop:#010x}",
            options.name, ui.get_dark(), options.simulate, native.scale_factor());
        Some(ok)
    }).flatten().unwrap_or(false);
    ui.set_material(active);
    let suffix = if requested && !active {
        "  (solid fallback)"
    } else {
        ""
    };
    ui.set_status(format!("{RENDERER}    /    {}{suffix}", options.name).into());
    ui.window().request_redraw();
}

fn show(ui: &Probe, options: Options) -> Result<(), slint::PlatformError> {
    apply(ui, options);
    if options.launcher {
        ui.global::<Demo>().set_presented(true);
    }
    ui.show()?;
    // winit 0.30 restores WS_SYSMENU on each show even without decorations.
    // With the frame extended, DWM then paints caption buttons over the Slint header.
    ui.window().with_winit_window(|native| {
        let Ok(handle) = native.window_handle() else {
            return;
        };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return;
        };
        let hwnd = handle.hwnd.get() as HWND;
        // SAFETY: synchronous style change on our own live UI-thread window only.
        unsafe {
            let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            let plain = style & !(WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX);
            SetWindowLongW(hwnd, GWL_STYLE, plain as i32);
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
            );
        }
    });
    Ok(())
}

fn memory(ui: &Probe) {
    let focused = ui
        .window()
        .with_winit_window(|w| w.has_focus())
        .unwrap_or(false);
    println!("sample_focused={focused}");
    let size = size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
    let mut info = PROCESS_MEMORY_COUNTERS_EX2 {
        cb: size,
        PrivateWorkingSetSize: usize::MAX,
        ..Default::default()
    };
    // SAFETY: EX2 includes the required prefix and is writable for the supplied byte count.
    if unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut info).cast(), size) } == 0 {
        eprintln!("memory unavailable: {}", std::io::Error::last_os_error());
        return;
    }
    let private_ws = match info.PrivateWorkingSetSize {
        usize::MAX => "NA".to_owned(),
        bytes => bytes.to_string(),
    };
    println!(
        "private_bytes={} private_working_set={private_ws}",
        info.PrivateUsage
    );
}

// Same 100 ns clock as the independent screen observer. Do not include the hidden timer.
fn timestamp() -> u64 {
    let mut time = FILETIME::default();
    // SAFETY: the FILETIME is writable for the call.
    unsafe { GetSystemTimePreciseAsFileTime(&mut time) };
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
}

fn cloak(ui: &Probe, enabled: bool) -> bool {
    let hr = ui
        .window()
        .with_winit_window(|native| {
            let RawWindowHandle::Win32(handle) = native.window_handle().ok()?.as_raw() else {
                return None;
            };
            Some(attribute(
                handle.hwnd.get() as HWND,
                DWMWA_CLOAK,
                enabled.into(),
            ))
        })
        .flatten()
        .unwrap_or(E_INVALIDARG);
    if hr < 0 {
        eprintln!("cloak={enabled} hr={hr:#010x}");
    }
    hr >= 0
}

#[derive(Default)]
struct Recall {
    start: Cell<u64>,
    shown: Cell<u64>,
    redraw: Cell<u64>,
    cloaked: Cell<bool>,
}

impl Recall {
    fn hide(self: &Rc<Self>, ui: &Probe, options: Options, delay: u64) {
        if self.start.get() != 0 || !ui.window().is_visible() {
            return;
        }
        if options.launcher {
            ui.global::<Demo>().set_presented(false);
        }
        if let Err(error) = ui.hide() {
            if options.launcher {
                ui.global::<Demo>().set_presented(true);
            }
            eprintln!("hide: {error}");
            return;
        }
        let weak = ui.as_weak();
        let recall = self.clone();
        Timer::single_shot(Duration::from_millis(delay), move || {
            let Some(ui) = weak.upgrade() else { return };
            let start = timestamp();
            recall.start.set(start);
            recall.redraw.set(0);
            if options.trace {
                ui.set_alternate(!ui.get_alternate());
            }
            recall
                .cloaked
                .set(options.reveal != Reveal::Immediate && cloak(&ui, true));
            if let Err(error) = show(&ui, options) {
                recall.reveal(&ui, options, true);
                eprintln!("show: {error}");
                let _ = slint::quit_event_loop();
                return;
            }
            recall.shown.set(timestamp());
            // A missing redraw must never leave an invisible active window indefinitely.
            let weak = ui.as_weak();
            let pending = recall.clone();
            Timer::single_shot(Duration::from_millis(200), move || {
                if pending.start.get() == start
                    && let Some(ui) = weak.upgrade()
                {
                    pending.reveal(&ui, options, true);
                }
            });
            if options.trace && !options.launcher {
                Timer::single_shot(Duration::from_millis(320), move || memory(&ui));
            }
        });
    }

    fn on_redraw(self: &Rc<Self>, ui: &Probe, options: Options) {
        let start = self.start.get();
        if start == 0 || self.redraw.get() != 0 {
            return;
        }
        self.redraw.set(timestamp());
        if options.slow_frame {
            // Fault injection only: widen the gap before painting without changing the UI.
            std::thread::sleep(Duration::from_millis(32));
        }
        // The winit filter runs BEFORE Slint's synchronous software draw. Propagate the
        // event and defer until control returns to the loop, never uncloak in the filter.
        let pending = self.clone();
        let weak = ui.as_weak();
        Timer::single_shot(Duration::ZERO, move || {
            if pending.start.get() == start
                && let Some(ui) = weak.upgrade()
            {
                pending.reveal(&ui, options, false);
            }
        });
    }

    fn reveal(&self, ui: &Probe, options: Options, timeout: bool) {
        let start = self.start.replace(0);
        let after_draw = timestamp();
        let cloaked = self.cloaked.replace(false);
        if timeout {
            eprintln!("reveal timeout, releasing cloak");
        }
        if cloaked {
            // SAFETY: flush only this UI thread's GDI work. DwmFlush is a separate
            // blocking experiment and does not certify that a GDI frame was displayed.
            if !timeout && unsafe { GdiFlush() } == 0 {
                eprintln!("GdiFlush failed");
            }
            if !timeout && options.reveal == Reveal::Flush && unsafe { DwmFlush() } < 0 {
                eprintln!("DwmFlush failed");
            }
            if !cloak(ui, false) {
                let _ = slint::quit_event_loop();
            }
        }
        let end = timestamp();
        if options.trace {
            println!(
                "recall={start} shown={} redraw={} deferred={after_draw} end={end} cloaked={cloaked} timeout={timeout}",
                self.shown.get(),
                self.redraw.get()
            );
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let options = options()?;
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name(RENDERER.into())
        .with_winit_window_attributes_hook(move |attrs| {
            attrs
                .with_visible(false)
                .with_resizable(false)
                .with_decorations(false)
                .with_transparent(options.kind != DWMSBT_NONE && !options.opaque_host)
        })
        .select()?;
    let ui = Probe::new()?;
    ui.set_dark(options.dark);
    if options.launcher {
        launcher::setup(&ui, options);
    }
    let weak = ui.as_weak();
    ui.on_drag(move || {
        if let Some(ui) = weak.upgrade() {
            ui.window().with_winit_window(|native| {
                if let Err(error) = native.drag_window() {
                    eprintln!("drag: {error}");
                }
            });
        }
    });
    ui.window().on_close_requested(|| {
        let _ = slint::quit_event_loop();
        slint::CloseRequestResponse::HideWindow
    });
    let weak = ui.as_weak();
    let recall = Rc::new(Recall::default());
    ui.window().on_winit_window_event(move |_, event| {
        match event {
            WindowEvent::RedrawRequested => {
                if let Some(ui) = weak.upgrade() {
                    recall.on_redraw(&ui, options);
                }
            }
            WindowEvent::Focused(focus) => println!("focused={focus}"),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                println!("scale={scale_factor}")
            }
            WindowEvent::Resized(size) => println!("size={}x{}", size.width, size.height),
            WindowEvent::KeyboardInput { event, .. }
                if event.state.is_pressed() && !event.repeat =>
            {
                if let Some(ui) = weak.upgrade() {
                    if options.launcher {
                        return launcher::key(&ui, options, &recall, event.physical_key);
                    }
                    match event.physical_key {
                        PhysicalKey::Code(KeyCode::KeyT) => {
                            ui.set_dark(!ui.get_dark());
                            apply(&ui, options);
                        }
                        PhysicalKey::Code(KeyCode::KeyH) => recall.hide(&ui, options, 800),
                        PhysicalKey::Code(KeyCode::Escape) => {
                            let _ = slint::quit_event_loop();
                        }
                        _ => return EventResult::Propagate,
                    }
                    return EventResult::PreventDefault;
                }
            }
            _ => {}
        }
        EventResult::Propagate
    });

    // Configure the hidden HWND before the first frame. Keep the loop alive across hide/show.
    let initial = ui.clone_strong();
    slint::spawn_local(async move {
        if let Err(error) = initial.window().winit_window().await {
            eprintln!("native window: {error}");
            let _ = slint::quit_event_loop();
            return;
        }
        Timer::single_shot(Duration::ZERO, move || {
            if let Err(error) = show(&initial, options) {
                eprintln!("show: {error}");
                let _ = slint::quit_event_loop();
            } else if options.measure {
                Timer::single_shot(Duration::from_secs(2), move || {
                    memory(&initial);
                    let _ = slint::quit_event_loop();
                });
            }
        });
    })?;
    slint::run_event_loop_until_quit()?;
    Ok(())
}
