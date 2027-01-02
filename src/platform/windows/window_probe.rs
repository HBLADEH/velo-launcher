//! Read-only top-level filtering shared by switching and layout capture.
use super::workspace::Foreground;
use std::sync::atomic::{AtomicBool, Ordering};
use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Keep EnumWindows order. Unknown visibility must not make another candidate unique.
pub(super) fn enumerate(
    matches: &dyn Fn(u32) -> bool,
    cancelled: &AtomicBool,
) -> Option<Vec<(Foreground, Option<bool>)>> {
    let mut snapshot = Windows {
        matches,
        windows: Vec::new(),
        cancelled,
    };
    // SAFETY: the callback borrows this stack frame synchronously on this thread.
    (unsafe { EnumWindows(Some(visit_window), (&raw mut snapshot) as LPARAM) } != 0)
        .then_some(snapshot.windows)
}

struct Windows<'a> {
    matches: &'a dyn Fn(u32) -> bool,
    windows: Vec<(Foreground, Option<bool>)>,
    cancelled: &'a AtomicBool,
}

unsafe extern "system" fn visit_window(hwnd: HWND, data: LPARAM) -> i32 {
    // SAFETY: data points to the caller's exclusive stack snapshot for this enumeration.
    let snapshot = unsafe { &mut *(data as *mut Windows<'_>) };
    if snapshot.cancelled.load(Ordering::Acquire) {
        return 0;
    }
    if let Some(window) = Foreground::identify(hwnd)
        && (snapshot.matches)(window.process())
    {
        snapshot.windows.push((window, eligible(window)));
    }
    1
}

pub(super) fn eligible(window: Foreground) -> Option<bool> {
    let hwnd = window.hwnd();
    // SAFETY: these queries borrow the HWND. The DWORD output is live and
    // correctly sized. A failed DWM query is not evidence of visibility.
    unsafe {
        if !window.external_application()
            || IsWindowVisible(hwnd) == 0
            || IsWindowEnabled(hwnd) == 0
            || GetAncestor(hwnd, GA_ROOT) != hwnd
            || !GetWindow(hwnd, GW_OWNER).is_null()
            || GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE)
                != 0
        {
            return Some(false);
        }
        let mut cloaked = 0u32;
        let status = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED as u32,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        );
        if !window.exists() {
            return None;
        }
        visible_on_desktop(status, cloaked)
    }
}

pub(super) fn visible_on_desktop(status: i32, cloaked: u32) -> Option<bool> {
    (status >= 0).then_some(cloaked == 0)
}
