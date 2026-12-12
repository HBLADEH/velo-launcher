//! Keep Explorer's hidden-icons flyout active while its Velo menu is open.

use super::{geometry::Bounds, window::NativeWindow};
use std::{cell::Cell, io, ptr::null_mut};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LBUTTON, VK_LWIN,
    VK_MBUTTON, VK_MENU, VK_RBUTTON, VK_RETURN, VK_RWIN, VK_SPACE, VK_TAB, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GA_ROOT, GetAncestor, GetClassNameW, GetCursorPos, GetForegroundWindow,
    HC_ACTION, HHOOK, IsWindowVisible, KBDLLHOOKSTRUCT, LLKHF_EXTENDED, PostMessageW,
    SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WindowFromPoint,
};

#[derive(Clone, Copy)]
pub struct TrayMenuRequest {
    pub bounds: Bounds,
    pub overflow: Option<TrayOverflow>,
}

#[derive(Clone, Copy)]
pub struct TrayOverflow {
    panel: isize,
    foreground: isize,
}

fn root_at(point: POINT) -> HWND {
    // SAFETY: both calls only return borrowed window handles.
    unsafe { GetAncestor(WindowFromPoint(point), GA_ROOT) }
}

fn has_class(root: HWND, names: &[&str]) -> bool {
    let mut class = [0; 64];
    // SAFETY: the buffer is writable for this call. An invalid HWND returns zero.
    let len = unsafe { GetClassNameW(root, class.as_mut_ptr(), class.len() as i32) };
    names.iter().any(|name| {
        name.encode_utf16()
            .eq(class[..len as usize].iter().copied())
    })
}

fn overflow_at(point: POINT) -> Option<HWND> {
    let root = root_at(point);
    has_class(
        root,
        &[
            "TopLevelWindowForOverflowXamlIsland",
            "NotifyIconOverflowWindow",
        ],
    )
    .then_some(root)
}

impl TrayMenuRequest {
    pub fn locate(icon: Option<RECT>, point: POINT) -> Self {
        Self::locate_with(icon, point, overflow_at)
    }

    fn locate_with(icon: Option<RECT>, point: POINT, hit: impl Fn(POINT) -> Option<HWND>) -> Self {
        let panel = icon.and_then(|rect| {
            hit(POINT {
                x: rect.left + (rect.right - rect.left) / 2,
                y: rect.top + (rect.bottom - rect.top) / 2,
            })
        });
        // Some shell versions report the chevron's rect for a hidden icon.
        // In that case anchor to the notification point inside the flyout.
        let clicked = panel.or_else(|| hit(point));
        let bounds = match icon {
            Some(rect) if panel.is_some() || clicked.is_none() => Bounds {
                x: rect.left,
                y: rect.top,
                width: rect.right - rect.left,
                height: rect.bottom - rect.top,
            },
            _ => Bounds {
                x: point.x,
                y: point.y,
                width: 0,
                height: 0,
            },
        };
        let overflow = clicked.map(|panel| TrayOverflow {
            panel: panel as isize,
            // SAFETY: snapshot identity only, never activate or modify Explorer.
            foreground: unsafe { GetForegroundWindow() } as isize,
        });
        Self { bounds, overflow }
    }
}

impl TrayOverflow {
    pub fn active(self) -> bool {
        // SAFETY: destroyed handles are treated as a dismissed panel.
        unsafe {
            IsWindowVisible(self.panel as HWND) != 0
                && GetForegroundWindow() as isize == self.foreground
        }
    }

    pub fn should_dismiss(self, menu: NativeWindow) -> bool {
        if !self.active() {
            return true;
        }
        // A click elsewhere inside the flyout need not change the foreground.
        // SAFETY: only read button state and the current pointer location.
        let mut point = POINT::default();
        unsafe {
            [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]
                .iter()
                .any(|&key| GetAsyncKeyState(key.into()) < 0)
                && GetCursorPos(&mut point) != 0
                && root_at(point) != menu.hwnd()
        }
    }

    pub fn route_keys(self, menu: NativeWindow) -> io::Result<Option<MenuKeys>> {
        // Only the flyout or its taskbar can lend us navigation keys. Never
        // redirect keys from an application that retained the foreground.
        if self.foreground != self.panel
            && !has_class(
                self.foreground as HWND,
                &["Shell_TrayWnd", "Shell_SecondaryTrayWnd"],
            )
        {
            return Ok(None);
        }
        // SAFETY: the callback runs on the installing UI message thread.
        let hook = unsafe {
            SetWindowsHookExW(
                WH_KEYBOARD_LL,
                Some(menu_key),
                GetModuleHandleW(null_mut()),
                0,
            )
        };
        if hook.is_null() {
            return Err(io::Error::last_os_error());
        }
        KEY_TARGET.set(Some((self, menu)));
        Ok(Some(MenuKeys(hook)))
    }
}

thread_local! {
    static KEY_TARGET: Cell<Option<(TrayOverflow, NativeWindow)>> = const { Cell::new(None) };
}

pub struct MenuKeys(HHOOK);

impl Drop for MenuKeys {
    fn drop(&mut self) {
        KEY_TARGET.set(None);
        // SAFETY: the session owns this registration until it closes.
        unsafe { UnhookWindowsHookEx(self.0) };
    }
}

fn navigation_key(key: u32) -> bool {
    matches!(
        key as u16,
        VK_ESCAPE | VK_TAB | VK_HOME | VK_END | VK_DOWN | VK_UP | VK_RETURN | VK_SPACE
    )
}

unsafe extern "system" fn menu_key(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let message = wparam as u32;
    if code == HC_ACTION as i32 && lparam != 0 && matches!(message, WM_KEYDOWN | WM_KEYUP) {
        // SAFETY: HC_ACTION provides a read-only event for the duration of this call.
        let key = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        if navigation_key(key.vkCode)
            && let Some((panel, menu)) = KEY_TARGET.get()
            && panel.active()
            && menu.visible()
            && ![VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN]
                .iter()
                .any(|&vk| unsafe { GetAsyncKeyState(vk.into()) < 0 })
        {
            // Deliver only menu keys to the existing winit/Slint key handler.
            let flags = 1
                | ((key.scanCode & 0xff) << 16)
                | ((key.flags & LLKHF_EXTENDED) << 24)
                | if message == WM_KEYUP { 0xc000_0000 } else { 0 };
            // SAFETY: the target is our own live popup. No pointers are posted.
            if unsafe { PostMessageW(menu.hwnd(), message, key.vkCode as usize, flags as isize) }
                != 0
            {
                return 1;
            }
        }
    }
    // SAFETY: leave all other input untouched.
    unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_keeps_icon_bounds_except_when_only_the_click_hits_the_flyout() {
        let icon = RECT {
            left: -230,
            top: 800,
            right: -198,
            bottom: 832,
        };
        let center = POINT { x: -214, y: 816 };
        let click = POINT { x: -226, y: 745 };
        let hit = |point: POINT| (point.y == click.y).then_some(std::ptr::dangling_mut());

        let pinned = TrayMenuRequest::locate_with(Some(icon), center, hit);
        assert!(pinned.overflow.is_none());
        assert_eq!((pinned.bounds.x, pinned.bounds.width), (-230, 32));

        for rect in [Some(icon), None] {
            let hidden = TrayMenuRequest::locate_with(rect, click, hit);
            assert!(hidden.overflow.is_some());
            assert_eq!((hidden.bounds.x, hidden.bounds.y), (-226, 745));
        }

        let hidden = TrayMenuRequest::locate_with(Some(icon), click, |p| {
            (p.x == center.x && p.y == center.y).then_some(std::ptr::dangling_mut())
        });
        assert!(hidden.overflow.is_some());
        assert_eq!(hidden.bounds, pinned.bounds);
    }

    #[test]
    fn only_menu_navigation_keys_are_eligible_for_forwarding() {
        for key in [
            VK_ESCAPE, VK_TAB, VK_UP, VK_DOWN, VK_HOME, VK_END, VK_SPACE, VK_RETURN,
        ] {
            assert!(navigation_key(u32::from(key)));
        }
        for key in [0x41, 0x31, VK_LWIN, VK_MENU, VK_CONTROL, VK_LBUTTON] {
            assert!(!navigation_key(u32::from(key)));
        }
    }
}
