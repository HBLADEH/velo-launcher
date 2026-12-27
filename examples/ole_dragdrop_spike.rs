//! cargo run --locked --example ole_dragdrop_spike [-- --smoke-test]
//! Standalone UI. No launcher runtime, user configuration or Everything IPC.

// The COM macros refer to ::windows_core. Reuse the pinned crate's re-export.
extern crate self as windows_core;
pub use windows::core::*;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::platform::WindowEvent as Pointer;
use slint::winit_030::{EventResult, WinitWindowAccessor, winit::event::WindowEvent};
use slint::{ComponentHandle, Timer};
use std::cell::Cell;
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{
    CO_E_NOTINITIALIZED, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS,
    RPC_E_CHANGED_MODE, S_OK,
};
use windows::Win32::System::Com::{
    APTTYPE, APTTYPE_MAINSTA, APTTYPE_MTA, APTTYPE_STA, CoGetApartmentType, DVASPECT_CONTENT,
    FORMATETC, IDataObject, TYMED_HGLOBAL,
};
use windows::Win32::UI::Shell::{BHID_DataObject, IShellItem, SHCreateItemFromParsingName};
use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetCapture, GetDoubleClickTime, ReleaseCapture, VK_ESCAPE, VK_LBUTTON,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, PostMessageW, SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow,
    WM_KEYDOWN, WindowFromPoint,
};

#[cfg(feature = "renderer-software")]
const RENDERER: &str = "software";
#[cfg(feature = "renderer-femtovg")]
const RENDERER: &str = "femtovg";
const FILES: [&str; 3] = [
    "01 - 旅行清单.txt",
    "02 - Meeting notes.txt",
    "03 - 拖放测试.txt",
];

slint::slint! {
    import { CheckBox, Button, Palette } from "std-widgets.slint";
    export component Spike inherits Window {
        init => { Palette.color-scheme = ColorScheme.light; }
        title: "Velo  ·  OLE 拖出实验";
        width: 540px; height: 408px; background: #f6f8fc;
        in property <[string]> names;
        in property <string> com;
        in property <string> status: "就绪";
        in-out property <bool> dragging;
        in-out property <int> selected: -1;
        in-out property <int> wheels;
        in-out property <bool> auto-hide <=> toggle.checked;
        out property <bool> blur-allowed: root.auto-hide && !root.dragging;
        callback start(int);
        callback click(int, float, float);
        callback clear-click();
        callback remove-third();

        Text { x: 22px; y: 17px; text: "文件拖出实验"; font-size: 21px; font-weight: 700; color: #182948; }
        toggle := CheckBox { x: 332px; y: 18px; text: "失焦隐藏 2 秒"; }
        Text { x: 22px; y: 53px; text: "单击选中，双击打开，按住左键移动超过 4 px 拖出。Esc 取消。"; font-size: 14px; color: #526480; }
        for name[i] in root.names: Rectangle {
            x: 20px; y: 87px + i * 62px; width: 500px; height: 56px;
            border-radius: 8px; border-width: 1px;
            border-color: root.selected == i ? #3362ce : #dfe5ed;
            background: hit.pressed ? #c1d7ff : hit.has-hover ? #e3ecff : root.selected == i ? #eff4ff : white;
            Text { x: 16px; text: name; font-size: 16px; color: #203557; vertical-alignment: center; }
            Text {
                x: 355px; width: 128px; horizontal-alignment: right; vertical-alignment: center;
                text: hit.pressed ? "按下" : hit.has-hover ? "悬停" : root.selected == i ? "选中" : "TXT";
                color: #4467a4; font-size: 13px;
            }
            hit := TouchArea {
                moved => {
                    if self.pressed && !root.dragging &&
                       (abs(self.mouse-x - self.pressed-x) > 4px || abs(self.mouse-y - self.pressed-y) > 4px) {
                        root.dragging = true;
                        root.start(i);
                    }
                }
                clicked => {
                    if !root.dragging { root.click(i, self.mouse-x / 1px, self.mouse-y / 1px); }
                }
                scroll-event(e) => {
                    if !root.dragging && e.delta-y != 0px {
                        root.clear-click();
                        root.wheels += 1;
                        root.selected = clamp(root.selected + (e.delta-y < 0px ? 1 : -1), 0, 2);
                    }
                    return accept;
                }
            }
        }
        Text { x: 22px; y: 288px; font-size: 14px; color: #526480;
            text: "滚轮切换选中行  ·  " + root.wheels + " 次"; }
        Button { x: 333px; y: 280px; width: 185px; text: "删除第 3 个测试文件";
            enabled: !root.dragging; clicked => { root.remove-third(); } }
        Text { x: 22px; y: 328px; font-size: 13px; color: #526480; text: root.com; }
        Text { x: 22px; y: 350px; width: 496px; height: 48px; font-size: 14px; wrap: word-wrap;
            color: #224ca5; text: root.dragging ? "拖出中，暂时禁止失焦隐藏" : root.status; }
    }
}

// Only these OLE bindings are missing from the root manifest. Keep HRESULT intact.
#[link(name = "ole32")]
unsafe extern "system" {
    fn OleInitialize(reserved: *mut c_void) -> HRESULT;
    fn OleUninitialize();
    fn DoDragDrop(
        data: *mut c_void,
        source: *mut c_void,
        allowed: u32,
        effect: *mut u32,
    ) -> HRESULT;
}
const CF_HDROP: u16 = 15;
const DROPEFFECT_COPY: u32 = 1;
const MK_LBUTTON: u32 = 1;

fn apartment() -> String {
    let mut kind = APTTYPE::default();
    // SAFETY: both out parameters point to stack storage on the calling thread.
    match unsafe { CoGetApartmentType(&mut kind, &mut Default::default()) } {
        Ok(()) => match kind {
            APTTYPE_MAINSTA => "MAINSTA".into(),
            APTTYPE_STA => "STA".into(),
            APTTYPE_MTA => "MTA".into(),
            _ => format!("type={}", kind.0),
        },
        Err(e) if e.code() == CO_E_NOTINITIALIZED => "未初始化".into(),
        Err(e) => format!("{:?}", e.code()),
    }
}

struct Ole(std::marker::PhantomData<Rc<()>>);
impl Ole {
    fn init() -> Result<(Self, HRESULT)> {
        // SAFETY: null is required. Both S_FALSE and S_OK own one uninitialize.
        let hr = unsafe { OleInitialize(std::ptr::null_mut()) };
        hr.ok()?;
        Ok((Self(std::marker::PhantomData), hr))
    }
}
impl Drop for Ole {
    fn drop(&mut self) {
        // SAFETY: !Send, balanced with our own successful UI-thread call.
        unsafe { OleUninitialize() }
    }
}

// IDropSource ABI from oleidl.h. The macros supply IUnknown and reference counting.
#[interface("00000121-0000-0000-c000-000000000046")]
unsafe trait IDropSource: IUnknown {
    fn query_continue_drag(&self, escape: BOOL, keys: u32) -> HRESULT;
    fn give_feedback(&self, effect: u32) -> HRESULT;
}

#[implement(IDropSource)]
struct Source {
    force_cancel: bool,
}
impl IDropSource_Impl for Source_Impl {
    unsafe fn query_continue_drag(&self, escape: BOOL, keys: u32) -> HRESULT {
        if self.force_cancel || escape.as_bool() {
            eprintln!("source cancel escape={}", escape.as_bool());
            DRAGDROP_S_CANCEL
        } else if keys & MK_LBUTTON == 0 {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }
    unsafe fn give_feedback(&self, _: u32) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

fn file_data(path: &Path) -> std::result::Result<IDataObject, String> {
    if !path.is_file() {
        return Err("文件不存在或不可访问，已拦截。".into());
    }
    let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let format = FORMATETC {
        cfFormat: CF_HDROP,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    };
    // SAFETY: one NUL-terminated local path, same STA, no borrowed data escapes.
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None)
            .map_err(|e| format!("Shell 文件项创建失败 {:?}", e.code()))?;
        let data: IDataObject = item
            .BindToHandler(None, &BHID_DataObject)
            .map_err(|e| format!("获取 IDataObject 失败 {:?}", e.code()))?;
        data.QueryGetData(&format)
            .ok()
            .map_err(|e| format!("不支持 CF_HDROP {:?}", e.code()))?;
        Ok(data)
    }
}

fn drag(data: &IDataObject, force_cancel: bool) -> (HRESULT, u32) {
    let source: IDropSource = Source { force_cancel }.into();
    let mut effect = 0;
    eprintln!("enter DoDragDrop");
    // SAFETY: both COM owners outlive the nested OLE loop on this STA.
    let hr = unsafe { DoDragDrop(data.as_raw(), source.as_raw(), DROPEFFECT_COPY, &mut effect) };
    eprintln!("DoDragDrop hr=0x{:08X} effect={effect}", hr.0);
    (hr, effect)
}

fn hwnd(ui: &Spike) -> Option<HWND> {
    ui.window()
        .with_winit_window(|w| {
            let RawWindowHandle::Win32(h) = w.window_handle().ok()?.as_raw() else {
                return None;
            };
            Some(h.hwnd.get() as HWND)
        })
        .flatten()
}

fn check_blur(ui: &Spike) {
    if !ui.get_blur_allowed() {
        eprintln!(
            "blur skipped dragging={} enabled={}",
            ui.get_dragging(),
            ui.get_auto_hide()
        );
        return;
    }
    let weak = ui.as_weak();
    Timer::single_shot(Duration::from_millis(30), move || {
        let Some(ui) = weak.upgrade() else { return };
        let Some(owner) = hwnd(&ui) else { return };
        // SAFETY: only this live winit window is hidden, never a foreign HWND.
        if !ui.get_blur_allowed() || unsafe { GetForegroundWindow() } == owner {
            return;
        }
        // Keep Slint's last window alive. This example has no tray to reopen it.
        eprintln!("blur hide dragging=false");
        unsafe { ShowWindow(owner, SW_HIDE) };
        Timer::single_shot(Duration::from_secs(2), move || {
            if let Some(ui) = weak.upgrade()
                && hwnd(&ui) == Some(owner)
            {
                // SAFETY: same live window, restore without stealing focus from the target.
                unsafe { ShowWindow(owner, SW_SHOWNOACTIVATE) };
            }
        });
    });
}

fn left_down() -> bool {
    // SAFETY: only the high bit describes the current physical button state.
    unsafe { GetAsyncKeyState(VK_LBUTTON.into()) < 0 }
}

fn restore_pointer(ui: &Spike) {
    let window = ui.window();
    window.dispatch_event(Pointer::PointerExited);
    let Some(owner) = hwnd(ui) else { return };
    let mut point = POINT::default();
    // SAFETY: a live UI-thread HWND and writable POINT. A covered window cannot hover.
    if unsafe {
        GetCursorPos(&mut point) != 0
            && WindowFromPoint(point) == owner
            && ScreenToClient(owner, &mut point) != 0
    } {
        let position =
            slint::PhysicalPosition::new(point.x, point.y).to_logical(window.scale_factor());
        window.dispatch_event(Pointer::PointerMoved { position });
    }
}

fn perform_drag(ui: &Spike, path: &Path, smoke: bool) -> String {
    // Exit cancels TouchArea's grab without manufacturing a click or double click.
    ui.window().dispatch_event(Pointer::PointerExited);
    let Some(owner) = hwnd(ui) else {
        return "未找到原生窗口。".into();
    };
    // SAFETY: only release our own capture. winit resets its count on WM_CAPTURECHANGED.
    if unsafe { GetCapture() == owner && ReleaseCapture() == 0 } {
        return "鼠标捕获释放失败，请重试。".into();
    }
    let Ok((_ole, _)) = Ole::init() else {
        return "无法初始化 OLE。".into();
    };
    let data = match file_data(path) {
        Ok(data) => data,
        Err(message) => return message,
    };
    if !smoke && !left_down() {
        return "准备期间左键已松开，取消拖出。".into();
    }
    // Synthetic Slint motion alone does not wake the native OLE loop.
    // SAFETY: queue Esc only to this example's HWND. The test source also vetoes drops.
    if smoke && unsafe { PostMessageW(owner, WM_KEYDOWN, VK_ESCAPE.into(), 0) } == 0 {
        return "无法投递测试 Esc。".into();
    }
    match drag(&data, smoke) {
        (DRAGDROP_S_DROP, DROPEFFECT_COPY) => "目标已接受复制，请核对目标内容。".into(),
        (DRAGDROP_S_CANCEL, _) => "已取消拖出。".into(),
        (DRAGDROP_S_DROP, 0) => "目标未接受文件。".into(),
        (hr, effect) => format!("拖出返回 0x{:08X}，效果 {effect}", hr.0),
    }
}

fn connect(ui: &Spike, paths: Rc<[PathBuf; 3]>, smoke: bool) {
    let weak = ui.as_weak();
    ui.window().on_winit_window_event(move |_, event| {
        if let Some(ui) = weak.upgrade() {
            match event {
                WindowEvent::Focused(false) => {
                    ui.invoke_clear_click();
                    check_blur(&ui);
                }
                // OLE can consume the up, leaving the adapter's private pressed flag set.
                WindowEvent::CursorLeft { .. } if !left_down() => {
                    ui.window().dispatch_event(Pointer::PointerExited);
                }
                _ => {}
            }
        }
        EventResult::Propagate
    });
    let weak = ui.as_weak();
    let files = paths.clone();
    ui.on_start(move |index| {
        let Some(ui) = weak.upgrade() else { return };
        ui.invoke_clear_click();
        let weak = ui.as_weak();
        let path = files[index as usize].clone();
        // Defer until Slint has committed the current pointer grab.
        Timer::single_shot(Duration::ZERO, move || {
            let Some(ui) = weak.upgrade() else { return };
            let result = perform_drag(&ui, &path, smoke);
            eprintln!("drag end {result}");
            restore_pointer(&ui);
            ui.set_status(result.into());
            ui.set_dragging(false);
            // Winit can buffer Focused(false) until the nested loop returns.
            check_blur(&ui);
        });
    });

    let last = Rc::new(Cell::new(None::<(i32, f32, f32, Instant)>));
    let reset = last.clone();
    ui.on_clear_click(move || reset.set(None));
    let weak = ui.as_weak();
    let files = paths.clone();
    ui.on_click(move |i, x, y| {
        let Some(ui) = weak.upgrade() else { return };
        ui.set_selected(i);
        // Count completed clicks only. An aborted drag must break a double click.
        let double =
            last.replace(Some((i, x, y, Instant::now())))
                .is_some_and(|(row, px, py, t)| {
                    // SAFETY: system preference, no pointers.
                    row == i
                        && (x - px).abs() <= 4.
                        && (y - py).abs() <= 4.
                        && t.elapsed()
                            <= Duration::from_millis(unsafe { GetDoubleClickTime() }.into())
                });
        if !double {
            ui.set_status(format!("已选中第 {} 行", i + 1).into());
            return;
        }
        last.set(None);
        let path = &files[i as usize];
        let message = if smoke {
            "冒烟模式禁止外部打开"
        } else if !path.is_file() {
            "文件不存在或不可访问。"
        } else {
            let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
            // SAFETY: Shell borrows a terminated .txt path for this call only.
            let status = unsafe {
                windows_sys::Win32::UI::Shell::ShellExecuteW(
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    wide.as_ptr(),
                    std::ptr::null(),
                    std::ptr::null(),
                    1,
                )
            };
            if status as isize > 32 {
                "已请求系统打开文件。"
            } else {
                "打开失败，请检查 TXT 文件关联。"
            }
        };
        ui.set_status(message.into());
    });
    let weak = ui.as_weak();
    ui.on_remove_third(move || {
        if let Some(ui) = weak.upgrade() {
            ui.invoke_clear_click();
            let message = match std::fs::remove_file(&paths[2]) {
                Ok(()) => "已删除第 3 个临时文件，保留该行供测试。",
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => "第 3 个文件已不存在。",
                Err(_) => "无法删除临时文件，请关闭占用它的应用。",
            };
            ui.set_status(message.into());
        }
    });
}

type Outcome<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> Outcome<()> {
    let smoke = std::env::args().any(|s| s == "--smoke-test");
    let directory = tempfile::Builder::new().prefix("velo-ole-").tempdir()?;
    let paths = Rc::new(FILES.map(|name| directory.path().join(name)));
    for (i, path) in paths.iter().enumerate() {
        std::fs::write(path, format!("Velo OLE Spike 2 / sample {}\r\n", i + 1))?;
    }

    let initial = apartment();
    eprintln!("initial COM={initial}");
    if initial == "MTA" {
        return Err("UI 线程已处于 MTA，停止创建 winit 拖放窗口。".into());
    }
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name(RENDERER.into())
        .select()?;
    let ui = Spike::new()?;
    ui.set_names(
        Rc::new(slint::VecModel::from(
            FILES.map(slint::SharedString::from).to_vec(),
        ))
        .into(),
    );
    connect(&ui, paths.clone(), smoke);
    ui.show()?;
    let passed = Rc::new(Cell::new(false));
    let result = passed.clone();
    let weak = ui.as_weak();
    slint::spawn_local(async move {
        let Some(ui) = weak.upgrade() else { return };
        if ui.window().winit_window().await.is_err() {
            eprintln!("no HWND");
            let _ = slint::quit_event_loop();
            return;
        }
        let before = apartment();
        let Ok((_probe, hr)) = Ole::init().inspect_err(|e| {
            eprintln!(
                "OleInitialize failed {:?} changed_mode={}",
                e.code(),
                e.code() == RPC_E_CHANGED_MODE
            );
        }) else {
            let _ = slint::quit_event_loop();
            return;
        };
        let report = format!(
            "{RENDERER}  ·  {before} → {}  ·  OleInitialize 0x{:08X}",
            apartment(),
            hr.0
        );
        eprintln!("hwnd={} {report}", hwnd(&ui).is_some());
        ui.set_com(report.into());
        if smoke {
            smoke_test(&ui, paths, result);
        } else {
            result.set(true);
        }
    })?;
    slint::run_event_loop()?;
    ui.hide()?;
    directory.close()?;
    if !passed.get() {
        return Err("原生窗口初始化或冒烟检查失败。".into());
    }
    Ok(())
}

fn smoke_test(ui: &Spike, paths: Rc<[PathBuf; 3]>, passed: Rc<Cell<bool>>) {
    use slint::{LogicalPosition, platform::PointerEventButton};
    use windows::Win32::UI::Shell::{DOGIF_ONLY_IF_ONE, SHGetItemFromDataObject};
    let weak = ui.as_weak();
    Timer::single_shot(Duration::from_millis(450), move || {
        let Some(ui) = weak.upgrade() else { return };
        let window = ui.window();
        if let Ok(pixels) = window.take_snapshot()
            && let Err(e) = image::save_buffer(
                "target/ole-spike.png",
                pixels.as_bytes(),
                pixels.width(),
                pixels.height(),
                image::ColorType::Rgba8,
            )
        {
            eprintln!("snapshot failed {e}");
        }
        let files_ok = paths.iter().all(|p| match file_data(p) {
            // SAFETY: ask Shell to reject multiple items on the same STA.
            Ok(data) => unsafe {
                SHGetItemFromDataObject::<_, IShellItem>(&data, DOGIF_ONLY_IF_ONE).is_ok()
            },
            Err(e) => {
                eprintln!("{e}");
                false
            }
        });
        ui.invoke_remove_third();
        let missing = !paths[2].exists() && file_data(&paths[2]).is_err();
        let off = !ui.get_blur_allowed();
        ui.set_auto_hide(true);
        let on = ui.get_blur_allowed();
        let position = LogicalPosition::new(100., 110.);
        let button = PointerEventButton::Left;
        window.dispatch_event(Pointer::PointerMoved { position });
        window.dispatch_event(Pointer::PointerPressed { position, button });
        window.dispatch_event(Pointer::PointerMoved {
            position: LogicalPosition::new(104., 110.),
        });
        let threshold = !ui.get_dragging();
        window.dispatch_event(Pointer::PointerMoved {
            position: LogicalPosition::new(105., 110.),
        });
        let started = ui.get_dragging();
        check_blur(&ui);
        let suppressed = off && on && !ui.get_blur_allowed();
        Timer::single_shot(Duration::from_millis(150), move || {
            let Some(ui) = weak.upgrade() else { return };
            let blur = suppressed && ui.get_blur_allowed();
            ui.set_auto_hide(false);
            let cancelled = !ui.get_dragging() && ui.get_status() == "已取消拖出。";
            let window = ui.window();
            window.dispatch_event(Pointer::PointerReleased { position, button });
            let no_click = ui.get_selected() == -1;
            window.dispatch_event(Pointer::PointerMoved { position });
            window.dispatch_event(Pointer::PointerPressed { position, button });
            window.dispatch_event(Pointer::PointerReleased { position, button });
            let click = ui.get_selected() == 0 && ui.get_status() == "已选中第 1 行";
            window.dispatch_event(Pointer::PointerPressed { position, button });
            window.dispatch_event(Pointer::PointerReleased { position, button });
            let double = ui.get_status() == "冒烟模式禁止外部打开";
            window.dispatch_event(Pointer::PointerScrolled {
                position,
                delta_x: 0.,
                delta_y: -60.,
            });
            let wheel = ui.get_selected() == 1 && ui.get_wheels() == 1;
            eprintln!(
                "single_hdrop={files_ok} missing={missing} threshold={threshold} started={started} cancel={cancelled} no_click={no_click} click={click} double={double} wheel={wheel} blur_gate={blur}"
            );
            passed.set(
                files_ok
                    && missing
                    && threshold
                    && started
                    && cancelled
                    && no_click
                    && click
                    && double
                    && blur
                    && wheel,
            );
            if let Err(e) = slint::quit_event_loop() {
                eprintln!("quit failed {e}");
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_wins_even_on_release() {
        let source: IDropSource = Source {
            force_cancel: false,
        }
        .into();
        // SAFETY: these calls exercise our live COM vtable with value arguments.
        unsafe {
            assert_eq!(source.query_continue_drag(false.into(), MK_LBUTTON), S_OK);
            assert_eq!(source.query_continue_drag(false.into(), 0), DRAGDROP_S_DROP);
            assert_eq!(
                source.query_continue_drag(true.into(), 0),
                DRAGDROP_S_CANCEL
            );
            assert_eq!(
                source.query_continue_drag(true.into(), MK_LBUTTON),
                DRAGDROP_S_CANCEL
            );
        }
    }

    #[test]
    fn ole_rejects_mta_without_uninitializing_it() {
        use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
        std::thread::spawn(|| {
            // SAFETY: use a fresh thread, never change Slint's COM apartment.
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
                .ok()
                .unwrap();
            let rejected = matches!(Ole::init(), Err(e) if e.code() == RPC_E_CHANGED_MODE);
            let after = apartment();
            // SAFETY: paired only with this thread's successful CoInitializeEx.
            unsafe { CoUninitialize() };
            assert!(rejected);
            assert_eq!(after, "MTA");
        })
        .join()
        .unwrap();
    }
}
