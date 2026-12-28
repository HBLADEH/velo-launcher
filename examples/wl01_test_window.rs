//! Controlled Win32 GUI window helper for WL01 window-layout prototyping.
//! Isolated: writes only to explicitly passed --ready-file and exits on --stop-file
//! or safety timeout. Never touches user data, registry, or external windows.
#![windows_subsystem = "windows"]

use std::cell::RefCell;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{COLOR_WINDOW, HBRUSH};
use windows_sys::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetProcessDpiAwarenessContext,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetMessageW, GetWindowRect, IDC_ARROW, KillTimer, LoadCursorW, MINMAXINFO, MSG, PostMessageW,
    PostQuitMessage, RegisterClassExW, SC_MOVE, SW_SHOWMAXIMIZED, SW_SHOWMINNOACTIVE,
    SW_SHOWNOACTIVATE, SetTimer, ShowWindow, TranslateMessage, WM_CANCELMODE, WM_DESTROY,
    WM_GETMINMAXINFO, WM_KEYDOWN, WM_SYSCOMMAND, WM_TIMER, WNDCLASSEXW, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_OVERLAPPEDWINDOW, WS_POPUP, WS_VISIBLE,
};

const TIMER_POLL: usize = 1;
const TIMER_SPLASH: usize = 2;
const TIMER_DRAG_START: usize = 3;
const TIMER_DRAG_END: usize = 4;

#[derive(Default)]
struct Config {
    tag: String,
    rect: [i32; 4],
    maximized: bool,
    minimized: bool,
    topmost: bool,
    fixed_size: Option<[i32; 2]>,
    splash_ms: u32,
    multi: usize,
    simulate_drag_ms: u32,
    ready_file: Option<PathBuf>,
    stop_file: Option<PathBuf>,
    max_life_ms: u64,
}

struct State {
    config: Config,
    started: Instant,
    class_name: Vec<u16>,
    splash_hwnd: HWND,
    main_hwnds: Vec<HWND>,
    ready_written: bool,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn parse_csv<const N: usize>(text: &str) -> Option<[i32; N]> {
    let parts: Vec<i32> = text
        .split(',')
        .map(|s| s.trim().parse().ok())
        .collect::<Option<_>>()?;
    parts.try_into().ok()
}

fn parse_args() -> Config {
    let mut cfg = Config {
        tag: "wl01-win".into(),
        rect: [200, 160, 640, 420],
        multi: 1,
        max_life_ms: 30_000,
        ..Config::default()
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--tag" => {
                if let Some(v) = args.next() {
                    cfg.tag = v;
                }
            }
            "--rect" => {
                if let Some(v) = args.next().and_then(|s| parse_csv::<4>(&s)) {
                    cfg.rect = v;
                }
            }
            "--maximized" => cfg.maximized = true,
            "--minimized" => cfg.minimized = true,
            "--topmost" => cfg.topmost = true,
            "--fixed-size" => {
                if let Some(v) = args.next().and_then(|s| parse_csv::<2>(&s)) {
                    cfg.fixed_size = Some(v);
                }
            }
            "--splash-ms" => {
                if let Some(v) = args.next().and_then(|s| s.parse().ok()) {
                    cfg.splash_ms = v;
                }
            }
            "--multi" => {
                if let Some(v) = args.next().and_then(|s| s.parse::<usize>().ok()) {
                    cfg.multi = v.clamp(1, 4);
                }
            }
            "--simulate-drag-ms" => {
                if let Some(v) = args.next().and_then(|s| s.parse().ok()) {
                    cfg.simulate_drag_ms = v;
                }
            }
            "--ready-file" => {
                cfg.ready_file = args.next().map(PathBuf::from);
            }
            "--stop-file" => {
                cfg.stop_file = args.next().map(PathBuf::from);
            }
            "--max-life-ms" => {
                if let Some(v) = args.next().and_then(|s| s.parse().ok()) {
                    cfg.max_life_ms = v;
                }
            }
            _ => {}
        }
    }
    cfg
}

fn is_elevated() -> bool {
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut info = TOKEN_ELEVATION::default();
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            (&raw mut info).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        ) != 0;
        CloseHandle(token);
        ok && info.TokenIsElevated != 0
    }
}

fn extended_bounds(hwnd: HWND) -> Option<[i32; 4]> {
    let mut r = RECT::default();
    let hr = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            (&raw mut r).cast(),
            size_of::<RECT>() as u32,
        )
    };
    (hr >= 0).then_some([r.left, r.top, r.right - r.left, r.bottom - r.top])
}

fn window_rect(hwnd: HWND) -> Option<[i32; 4]> {
    let mut r = RECT::default();
    (unsafe { GetWindowRect(hwnd, &mut r) } != 0).then_some([
        r.left,
        r.top,
        r.right - r.left,
        r.bottom - r.top,
    ])
}

fn write_ready(state: &mut State) {
    if state.ready_written {
        return;
    }
    state.ready_written = true;
    let Some(path) = &state.config.ready_file else {
        return;
    };
    let windows: Vec<_> = state
        .main_hwnds
        .iter()
        .map(|&hwnd| {
            serde_json::json!({
                "hwnd": hwnd as isize,
                "window_rect": window_rect(hwnd),
                "extended_rect": extended_bounds(hwnd),
                "dpi": unsafe { GetDpiForWindow(hwnd) },
            })
        })
        .collect();
    let payload = serde_json::json!({
        "pid": std::process::id(),
        "tag": state.config.tag,
        "elevated": is_elevated(),
        "windows": windows,
    });
    let tmp = path.with_extension("tmp");
    if std::fs::write(
        &tmp,
        serde_json::to_vec_pretty(&payload).unwrap_or_default(),
    )
    .is_ok()
    {
        let _ = std::fs::rename(&tmp, path);
    }
}

#[allow(clippy::too_many_arguments)]
fn create_main_windows_detached(
    class_name: &[u16],
    tag: &str,
    rect: [i32; 4],
    multi: usize,
    maximized: bool,
    minimized: bool,
    topmost: bool,
    simulate_drag_ms: u32,
) -> Vec<HWND> {
    let hinstance = unsafe { GetModuleHandleW(null()) };
    let ex_style = if topmost { WS_EX_TOPMOST } else { 0 };
    let show_cmd = if maximized {
        SW_SHOWMAXIMIZED
    } else if minimized {
        SW_SHOWMINNOACTIVE
    } else {
        SW_SHOWNOACTIVATE
    };
    let mut created = Vec::new();
    for idx in 0..multi {
        let title = wide(&format!("{tag}#{idx}"));
        let [x, y, w, h] = rect;
        let offset = (idx as i32) * 36;
        let hwnd = unsafe {
            CreateWindowExW(
                ex_style,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_OVERLAPPEDWINDOW,
                x + offset,
                y + offset,
                w,
                h,
                null_mut(),
                null_mut(),
                hinstance,
                null(),
            )
        };
        if !hwnd.is_null() {
            unsafe {
                ShowWindow(hwnd, show_cmd);
            }
            created.push(hwnd);
        }
    }
    if let Some(&first) = created.first() {
        unsafe {
            SetTimer(first, TIMER_POLL, 30, None);
            if simulate_drag_ms > 0 {
                SetTimer(first, TIMER_DRAG_START, simulate_drag_ms, None);
            }
        }
    }
    created
}

fn create_main_windows(state: &mut State) {
    let created = create_main_windows_detached(
        &state.class_name,
        &state.config.tag,
        state.config.rect,
        state.config.multi,
        state.config.maximized,
        state.config.minimized,
        state.config.topmost,
        state.config.simulate_drag_ms,
    );
    state.main_hwnds.extend(created);
    write_ready(state);
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_GETMINMAXINFO => {
            let fixed = STATE.with_borrow(|s| {
                s.as_ref().and_then(|st| {
                    st.main_hwnds
                        .contains(&hwnd)
                        .then_some(st.config.fixed_size)
                        .flatten()
                })
            });
            if let Some([w, h]) = fixed {
                let info = unsafe { &mut *(lparam as *mut MINMAXINFO) };
                info.ptMinTrackSize.x = w;
                info.ptMinTrackSize.y = h;
                info.ptMaxTrackSize.x = w;
                info.ptMaxTrackSize.y = h;
                return 0;
            }
        }
        WM_TIMER => match wparam {
            TIMER_POLL => {
                let should_quit = STATE.with_borrow(|s| {
                    s.as_ref().is_some_and(|st| {
                        st.started.elapsed() >= Duration::from_millis(st.config.max_life_ms)
                            || st
                                .config
                                .stop_file
                                .as_ref()
                                .is_some_and(|path| path.is_file())
                    })
                });
                if should_quit {
                    let hwnds: Vec<HWND> = STATE.with_borrow(|s| {
                        s.as_ref()
                            .map(|st| {
                                let mut all = st.main_hwnds.clone();
                                if !st.splash_hwnd.is_null() {
                                    all.push(st.splash_hwnd);
                                }
                                all
                            })
                            .unwrap_or_default()
                    });
                    for h in hwnds {
                        unsafe { DestroyWindow(h) };
                    }
                    unsafe { PostQuitMessage(0) };
                }
                return 0;
            }
            TIMER_SPLASH => {
                unsafe { KillTimer(hwnd, TIMER_SPLASH) };
                let params = STATE.with_borrow_mut(|s| {
                    s.as_mut().map(|st| {
                        let splash = st.splash_hwnd;
                        st.splash_hwnd = null_mut();
                        (
                            splash,
                            st.class_name.clone(),
                            st.config.tag.clone(),
                            st.config.rect,
                            st.config.multi,
                            st.config.maximized,
                            st.config.minimized,
                            st.config.topmost,
                            st.config.simulate_drag_ms,
                        )
                    })
                });
                if let Some((
                    splash,
                    class_name,
                    tag,
                    rect,
                    multi,
                    maximized,
                    minimized,
                    topmost,
                    simulate_drag_ms,
                )) = params
                {
                    let created = create_main_windows_detached(
                        &class_name,
                        &tag,
                        rect,
                        multi,
                        maximized,
                        minimized,
                        topmost,
                        simulate_drag_ms,
                    );
                    STATE.with_borrow_mut(|s| {
                        if let Some(st) = s.as_mut() {
                            st.main_hwnds.extend(created);
                            write_ready(st);
                        }
                    });
                    if !splash.is_null() {
                        unsafe { DestroyWindow(splash) };
                    }
                }
                return 0;
            }
            TIMER_DRAG_START => {
                unsafe {
                    KillTimer(hwnd, TIMER_DRAG_START);
                    SetTimer(hwnd, TIMER_DRAG_END, 150, None);
                    // Triggers genuine Win32 modal move/size loop -> EVENT_SYSTEM_MOVESIZESTART.
                    PostMessageW(hwnd, WM_SYSCOMMAND, SC_MOVE as WPARAM, 0);
                }
                return 0;
            }
            TIMER_DRAG_END => {
                unsafe {
                    KillTimer(hwnd, TIMER_DRAG_END);
                    PostMessageW(hwnd, WM_CANCELMODE, 0, 0);
                    PostMessageW(hwnd, WM_KEYDOWN, VK_ESCAPE as WPARAM, 0);
                }
                return 0;
            }
            _ => {}
        },
        WM_DESTROY => {
            let all_closed = STATE.with_borrow_mut(|s| {
                if let Some(st) = s.as_mut() {
                    if st.splash_hwnd == hwnd {
                        st.splash_hwnd = null_mut();
                    }
                    st.main_hwnds.retain(|&h| h != hwnd);
                    st.splash_hwnd.is_null() && st.main_hwnds.is_empty()
                } else {
                    true
                }
            });
            if all_closed {
                unsafe { PostQuitMessage(0) };
            }
            return 0;
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn main() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let config = parse_args();
    let class_name = wide("VeloWl01TestWindowClass");
    let hinstance = unsafe { GetModuleHandleW(null()) };
    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinstance,
        hCursor: unsafe { LoadCursorW(null_mut(), IDC_ARROW) },
        hbrBackground: (COLOR_WINDOW + 1) as HBRUSH,
        lpszClassName: class_name.as_ptr(),
        ..Default::default()
    };
    if unsafe { RegisterClassExW(&wc) } == 0 {
        return;
    }

    let mut state = State {
        config,
        started: Instant::now(),
        class_name,
        splash_hwnd: null_mut(),
        main_hwnds: Vec::new(),
        ready_written: false,
    };

    if state.config.splash_ms > 0 {
        let title = wide(&format!("{}-splash", state.config.tag));
        let splash = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                state.class_name.as_ptr(),
                title.as_ptr(),
                WS_POPUP | WS_VISIBLE,
                300,
                300,
                320,
                180,
                null_mut(),
                null_mut(),
                hinstance,
                null(),
            )
        };
        if !splash.is_null() {
            state.splash_hwnd = splash;
            unsafe {
                ShowWindow(splash, SW_SHOWNOACTIVATE);
                SetTimer(splash, TIMER_SPLASH, state.config.splash_ms, None);
                SetTimer(splash, TIMER_POLL, 30, None);
            }
        } else {
            create_main_windows(&mut state);
        }
    } else {
        create_main_windows(&mut state);
    }

    STATE.with_borrow_mut(|slot| *slot = Some(state));

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } > 0 {
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
