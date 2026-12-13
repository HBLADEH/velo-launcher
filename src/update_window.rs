//! Display-only mode of a temporary Velo copy. Never acquire the launcher
//! lock, open its data, register hotkeys or run an installer in this process.
use std::error::Error;
use std::io::{BufRead, Read};
use std::rc::Rc;
use std::time::{Duration, Instant};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::winit::event::WindowEvent;
use slint::winit_030::winit::platform::windows::{CornerPreference, WindowAttributesExtWindows};
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::{CloseRequestResponse, ComponentHandle, Timer, TimerMode};
use velo_slint::core::update::{self, install_failure_detail};
use velo_slint::platform::windows::{geometry, updater::FrameSignal, window::NativeWindow};
use windows_sys::Win32::Graphics::Dwm::DwmFlush;

use crate::{AppWindow, RENDERER, Theme, UpdateWindow};

// Winit's event hook runs *before* Slint draws. Defer until it has returned
// and wait for composition on both Software and FemtoVG.
fn after_redraw(signal: Rc<FrameSignal>) {
    Timer::single_shot(Duration::ZERO, move || {
        // SAFETY: no input buffers. A disabled compositor needs no extra wait.
        unsafe {
            DwmFlush();
        }
        signal.notify();
    });
}

pub fn launcher_painted(app: &AppWindow, id: String, signal: FrameSignal) {
    after_redraw(Rc::new(signal));
    restore_window_level(app.as_weak(), id, Instant::now());
}

// Once our signal is sent, only the progress process keeps this session
// alive. Do not cover its fade or an error waiting for acknowledgement.
fn restore_window_level(weak: slint::Weak<AppWindow>, id: String, start: Instant) {
    Timer::single_shot(Duration::from_millis(150), move || {
        let Some(app) = weak.upgrade() else { return };
        if start.elapsed() < Duration::from_secs(60) && FrameSignal::open(&id).is_ok() {
            restore_window_level(weak, id, start);
        } else {
            app.set_update_restarting(false);
        }
    });
}

pub fn run() -> Result<(), Box<dyn Error>> {
    let args = std::env::args().skip(2).collect::<Vec<_>>();
    let [id, owner, dark, reduce, version] = args.as_slice() else {
        return Err("invalid update window arguments".into());
    };
    let frame = Rc::new(FrameSignal::open(id)?);
    let owner = NativeWindow::new(owner.parse()?);
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name(RENDERER.into())
        .with_winit_window_attributes_hook(|a| {
            a.with_class_name("VeloSlintUpdateWindow")
                .with_visible(false)
                .with_active(false)
                .with_resizable(false)
                .with_decorations(false)
                .with_transparent(false)
                .with_corner_preference(CornerPreference::Round)
        })
        .select()?;
    let ui = UpdateWindow::new()?;
    ui.set_dark_theme(dark.parse()?);
    ui.set_reduce_motion(reduce.parse()?);
    let version = version.trim().trim_start_matches(['v', 'V']);
    ui.set_versions(format!("v{}  →  v{version}", update::CURRENT).into());
    let mut first = Some(frame.clone());
    let weak = ui.as_weak();
    ui.window().on_winit_window_event(move |_, event| {
        if matches!(event, WindowEvent::RedrawRequested)
            && let Some(ui) = weak.upgrade()
            && ui.window().is_visible()
            && let Some(signal) = first.take()
        {
            after_redraw(signal);
        }
        EventResult::Propagate
    });
    let weak = ui.as_weak();
    ui.window().on_close_requested(move || {
        if weak.upgrade().is_some_and(|ui| ui.get_dismissible()) {
            let _ = slint::quit_event_loop();
        }
        CloseRequestResponse::KeepWindowShown
    });
    ui.on_dismiss(|| {
        let _ = slint::quit_event_loop();
    });

    let weak = ui.as_weak();
    slint::spawn_local(async move {
        let Some(ui) = weak.upgrade() else { return };
        let Ok(winit) = ui.window().winit_window().await else {
            let _ = slint::quit_event_loop();
            return;
        };
        if let Ok(handle) = winit.window_handle()
            && let RawWindowHandle::Win32(hwnd) = handle.as_raw()
        {
            let native = NativeWindow::new(hwnd.hwnd.get());
            if let Some(layout) = geometry::update_layout(owner, 420, 198) {
                let _ = geometry::apply_layout(native, layout);
            }
            let color = ui.global::<Theme>().get_window_border();
            ui.set_draw_border(!native.set_border_color([
                color.red(),
                color.green(),
                color.blue(),
            ]));
        }
        if ui.show().is_err() {
            let _ = slint::quit_event_loop();
        } else {
            winit.request_redraw();
        }
    })?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("velo-update-status".into())
        .spawn(move || {
            for line in std::io::stdin()
                .lock()
                .take(4096)
                .lines()
                .map_while(Result::ok)
            {
                if tx.send(line).is_err() {
                    break;
                }
            }
        })?;
    let timer = Timer::default();
    let weak = ui.as_weak();
    let mut state = State::default();
    timer.start(TimerMode::Repeated, Duration::from_millis(50), move || {
        let Some(ui) = weak.upgrade() else { return };
        loop {
            match rx.try_recv() {
                Ok(stage) => state.receive(&ui, &stage),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    if state.restarting.is_none() && ui.get_step() != 3 && !ui.get_dismissible() {
                        ui.set_problem("无法确认更新状态".into());
                        ui.set_detail(
                            "与更新程序的连接已中断。请确认安装是否结束，再打开 Velo 检查版本。"
                                .into(),
                        );
                        ui.set_dismissible(true);
                    }
                    break;
                }
            }
        }
        state.tick(&ui, &frame);
    });
    slint::run_event_loop_until_quit()?;
    ui.hide()?;
    Ok(())
}

#[derive(Default)]
struct State {
    installing: Option<Instant>,
    restarting: Option<Instant>,
}

impl State {
    fn receive(&mut self, ui: &UpdateWindow, stage: &str) {
        match stage {
            "authorize" => ui.set_authorizing(true),
            "install" => {
                ui.set_step(1);
                self.installing = Some(Instant::now());
            }
            "restart" => {
                ui.set_step(2);
                self.restarting = Some(Instant::now());
            }
            _ => {
                let Some(code) = stage.strip_prefix("failed:") else {
                    return;
                };
                ui.set_problem(
                    match code {
                        "cancelled" => "更新已取消",
                        "restart" => "新版已安装",
                        _ => "更新未完成",
                    }
                    .into(),
                );
                let message = install_failure_detail(code)
                    .unwrap_or_else(|| "请重新打开 Velo 检查版本。".into());
                ui.set_detail(message.into());
                self.restarting = Some(Instant::now());
            }
        }
    }

    fn tick(&mut self, ui: &UpdateWindow, frame: &FrameSignal) {
        if self
            .installing
            .is_some_and(|start| start.elapsed() >= Duration::from_secs(30))
        {
            self.installing = None;
            ui.set_slow(true);
        }
        let Some(start) = self.restarting else { return };
        if frame.wait(0).unwrap_or(false) {
            self.restarting = None;
            if !ui.get_problem().is_empty() {
                ui.set_dismissible(true);
                return;
            }
            ui.set_step(3);
            let weak = ui.as_weak();
            Timer::single_shot(Duration::from_millis(280), move || {
                if let Some(ui) = weak.upgrade()
                    && !ui.get_reduce_motion()
                {
                    ui.window().with_winit_window(|window| {
                        if let Ok(handle) = window.window_handle()
                            && let RawWindowHandle::Win32(hwnd) = handle.as_raw()
                        {
                            NativeWindow::new(hwnd.hwnd.get()).fade_out();
                        }
                    });
                }
                let _ = slint::quit_event_loop();
            });
        } else if start.elapsed() >= Duration::from_secs(30) {
            self.restarting = None;
            if ui.get_problem().is_empty() {
                ui.set_problem("新版已安装".into());
                ui.set_detail("暂时无法确认 Velo 是否已启动。请从开始菜单手动打开 Velo。".into());
            }
            ui.set_dismissible(true);
        }
    }
}
