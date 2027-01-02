//! Native snapshot, placement and activation for Workspace.

use std::{io, time::Instant};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_TRANSITIONS_FORCEDISABLED, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
    DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    CreateEllipticRgn, DeleteObject, MONITOR_DEFAULTTONEAREST, MonitorFromPoint, SetWindowRgn,
};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GUITHREADINFO, GWL_EXSTYLE, GWL_STYLE, GetAncestor, GetClassNameW, GetCursorPos,
    GetDesktopWindow, GetForegroundWindow, GetGUIThreadInfo, GetShellWindow, GetWindowLongPtrW,
    GetWindowThreadProcessId, HTTRANSPARENT, HWND_TOPMOST, IsWindowVisible, MA_NOACTIVATE,
    STYLESTRUCT, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, WINDOWPOS, WM_MOUSEACTIVATE,
    WM_NCDESTROY, WM_NCHITTEST, WM_STYLECHANGING, WM_WINDOWPOSCHANGING, WS_CAPTION,
    WS_EX_NOACTIVATE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_SYSMENU, WindowFromPoint,
};

use super::geometry::{self, Bounds, Layout};
use super::window::NativeWindow;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Foreground {
    hwnd: isize,
    process: u32,
    thread: u32,
}

impl Foreground {
    #[cfg(test)]
    pub(super) const fn synthetic(hwnd: isize, process: u32, thread: u32) -> Self {
        Self {
            hwnd,
            process,
            thread,
        }
    }

    pub(super) fn identify(hwnd: HWND) -> Option<Self> {
        if hwnd.is_null() {
            return None;
        }
        let mut process = 0;
        // SAFETY: process is writable. An invalid or destroyed HWND returns zero.
        let thread = unsafe { GetWindowThreadProcessId(hwnd, &mut process) };
        (thread != 0).then_some(Self {
            hwnd: hwnd as isize,
            process,
            thread,
        })
    }

    pub fn current() -> Option<Self> {
        // SAFETY: querying the foreground yields a borrowed HWND.
        Self::identify(unsafe { GetForegroundWindow() })
    }

    pub(super) fn under(point: (i32, i32)) -> Option<Self> {
        // SAFETY: all HWNDs returned here are borrowed. GetAncestor accepts a window
        // hit by WindowFromPoint, and the snapshot verifies PID and thread below.
        unsafe {
            let hit = WindowFromPoint(POINT {
                x: point.0,
                y: point.1,
            });
            let root = GetAncestor(hit, GA_ROOT);
            Self::identify(root).filter(|window| window.external_application())
        }
    }

    pub fn external_application(self) -> bool {
        if self.process == std::process::id() {
            return false;
        }
        let hwnd = self.hwnd as HWND;
        let mut class = [0u16; 64];
        // SAFETY: class is writable and no borrowed HWND is retained here.
        unsafe {
            if hwnd == GetDesktopWindow() || hwnd == GetShellWindow() {
                return false;
            }
            let len = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
            len > 0
                && ![
                    "WorkerW",
                    "Progman",
                    "Shell_TrayWnd",
                    "Shell_SecondaryTrayWnd",
                ]
                .iter()
                .any(|name| {
                    name.encode_utf16()
                        .eq(class[..len as usize].iter().copied())
                })
        }
    }

    pub fn is_windowed(self) -> bool {
        super::window::fullscreen_state(self.hwnd as HWND) == Some(false)
    }

    pub fn process(self) -> u32 {
        self.process
    }

    pub(super) fn hwnd(self) -> HWND {
        self.hwnd as HWND
    }

    pub fn thread(self) -> u32 {
        self.thread
    }

    pub fn focus(self) -> Option<Self> {
        let mut info = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: the info buffer is writable and the focus handle is borrowed.
        unsafe {
            (GetGUIThreadInfo(self.thread, &mut info) != 0
                && GetAncestor(info.hwndFocus, GA_ROOT) == self.hwnd as HWND)
                .then(|| Self::identify(info.hwndFocus))
                .flatten()
        }
    }

    pub fn exists(self) -> bool {
        Self::identify(self.hwnd as HWND) == Some(self)
    }

    pub fn restore(self, workspace: NativeWindow) -> bool {
        self.request_restore(workspace) && Self::current() == Some(self)
    }

    pub fn request_restore(self, workspace: NativeWindow) -> bool {
        let hwnd = self.hwnd as HWND;
        if hwnd == workspace.hwnd() || Self::identify(hwnd) != Some(self) {
            return false;
        }
        // SAFETY: the target is a still-visible window with the captured identity.
        // The caller currently owns the foreground and never forces activation.
        unsafe { IsWindowVisible(hwnd) != 0 && SetForegroundWindow(hwnd) != 0 }
    }
}

pub fn current_input_desktop() -> bool {
    use windows_sys::Win32::System::StationsAndDesktops::{
        CloseDesktop, DESKTOP_READOBJECTS, GetThreadDesktop, GetUserObjectInformationW, HDESK,
        OpenInputDesktop, UOI_NAME,
    };
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;

    fn name(desktop: HDESK) -> Option<[u16; 128]> {
        let mut name = [0u16; 128];
        let mut length = 0;
        // SAFETY: name is a writable UTF-16 buffer and desktop stays open.
        (!desktop.is_null()
            && unsafe {
                GetUserObjectInformationW(
                    desktop,
                    UOI_NAME,
                    name.as_mut_ptr().cast(),
                    std::mem::size_of_val(&name) as u32,
                    &mut length,
                ) != 0
            })
        .then_some(name)
    }
    // SAFETY: the thread desktop is borrowed. Only the opened input desktop is closed.
    unsafe {
        let input = OpenInputDesktop(0, 0, DESKTOP_READOBJECTS);
        if input.is_null() {
            return false;
        }
        let matching = name(input)
            .is_some_and(|expected| name(GetThreadDesktop(GetCurrentThreadId())) == Some(expected));
        CloseDesktop(input);
        matching
    }
}

#[derive(Clone, Copy)]
pub struct Invocation {
    pub at: Instant,
    pub foreground: Option<Foreground>,
    pub anchor: Option<Anchor>,
    pub hovered: Option<Foreground>,
    pub focus: Option<Foreground>,
}

impl Invocation {
    pub fn capture() -> Self {
        let at = Instant::now();
        Self::new(
            at,
            Foreground::current(),
            cursor().and_then(Anchor::capture),
        )
    }

    pub(super) fn new(at: Instant, foreground: Option<Foreground>, anchor: Option<Anchor>) -> Self {
        Self {
            at,
            foreground,
            anchor,
            hovered: anchor.and_then(|anchor| Foreground::under(anchor.point)),
            focus: foreground.and_then(Foreground::focus),
        }
    }

    pub fn after_panel_hides(self) -> Self {
        Self::new(self.at, Foreground::current(), self.anchor)
    }

    pub fn display_unchanged(self) -> bool {
        self.anchor
            .is_some_and(|anchor| Anchor::capture(anchor.point) == Some(anchor))
    }
}

pub fn cursor() -> Option<(i32, i32)> {
    let mut cursor = POINT::default();
    // SAFETY: cursor is a writable screen coordinate in physical pixels.
    (unsafe { GetCursorPos(&mut cursor) } != 0).then_some((cursor.x, cursor.y))
}

pub fn disable_transitions(native: NativeWindow) {
    let hwnd = native.hwnd();
    let disabled = 1i32;
    // Keep winit's window styles so DWM can composite the frame and shadow.
    // SAFETY: this thread owns the HWND. DWM copies the BOOL synchronously.
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_TRANSITIONS_FORCEDISABLED as u32,
            (&raw const disabled).cast(),
            std::mem::size_of_val(&disabled) as u32,
        )
    };
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Activation {
    Normal,
    NoActivate,
    ClickThrough,
}

pub fn set_activation(native: NativeWindow, mode: Activation) -> io::Result<()> {
    let hwnd = native.hwnd();
    // SAFETY: updating subclass data and extended styles happens on the owning thread.
    unsafe {
        if SetWindowSubclass(hwnd, Some(workspace_frame), 0, mode as usize) == 0 {
            return Err(io::Error::other("Popup activation policy unavailable"));
        }
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let no_activate = WS_EX_NOACTIVATE as isize;
        let desired = if mode != Activation::Normal {
            style | no_activate
        } else {
            style & !no_activate
        };
        if desired != style {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, desired);
            if GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & no_activate != desired & no_activate {
                return Err(io::Error::last_os_error());
            }
        }
    }
    Ok(())
}

unsafe extern "system" fn workspace_frame(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    if data != Activation::Normal as usize {
        match message {
            WM_STYLECHANGING if wparam as i32 == GWL_EXSTYLE && lparam != 0 => {
                // SAFETY: the style change belongs to this HWND until the callback returns.
                unsafe { (*(lparam as *mut STYLESTRUCT)).styleNew |= WS_EX_NOACTIVATE };
            }
            WM_STYLECHANGING
                if data == Activation::ClickThrough as usize
                    && wparam as i32 == GWL_STYLE
                    && lparam != 0 =>
            {
                // SAFETY: winit may reapply frame bits when showing the shared HWND.
                unsafe { (*(lparam as *mut STYLESTRUCT)).styleNew &= !FRAME_BITS };
            }
            WM_WINDOWPOSCHANGING if lparam != 0 => {
                // Winit shows its window through Win32. Prevent activation even
                // when it reapplies its own visibility flags on a reused HWND.
                // SAFETY: WINDOWPOS is writable for WM_WINDOWPOSCHANGING.
                unsafe { (*(lparam as *mut WINDOWPOS)).flags |= SWP_NOACTIVATE };
            }
            WM_NCHITTEST if data == Activation::ClickThrough as usize => {
                return HTTRANSPARENT as LRESULT;
            }
            WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
            _ => {}
        }
    }
    if message == WM_NCDESTROY {
        // SAFETY: the subclass is installed on this window and thread until destruction.
        unsafe { RemoveWindowSubclass(hwnd, Some(workspace_frame), id) };
    }
    // SAFETY: DefSubclassProc forwards the current message on this thread.
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Anchor {
    pub point: (i32, i32),
    monitor: isize,
    work: Bounds,
    dpi: u32,
}

impl Anchor {
    pub(super) fn capture(point: (i32, i32)) -> Option<Self> {
        let position = POINT {
            x: point.0,
            y: point.1,
        };
        // SAFETY: MonitorFromPoint returns a borrowed monitor for these screen coordinates.
        let monitor = unsafe { MonitorFromPoint(position, MONITOR_DEFAULTTONEAREST) };
        let (work, dpi) = geometry::monitor_work_area(monitor)?;
        Some(Self {
            point,
            monitor: monitor as isize,
            work,
            dpi,
        })
    }

    pub fn layout(self, width: i32, height: i32, center_y: i32) -> Option<Layout> {
        let physical = |dip| ((i64::from(dip) * i64::from(self.dpi) + 48) / 96) as i32;
        let (width, height) = (physical(width), physical(height));
        if width > self.work.width || height > self.work.height {
            return None;
        }
        let centered = Bounds {
            x: self.point.0 - width / 2,
            y: self.point.1 - physical(center_y),
            width,
            height,
        };
        Some(Layout {
            work: self.work,
            dpi: self.dpi,
            bounds: geometry::placement(self.work, (width, height), Some(centered)),
        })
    }

    pub fn dpi(self) -> u32 {
        self.dpi
    }
}

const FRAME_BITS: u32 = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX;

/// Winit keeps a caption on borderless windows for Windows 11 rounding.
/// On an elliptic window that can leave a title strip and a square shadow.
#[derive(Clone, Copy)]
pub struct PanelFrame(u32);

impl PanelFrame {
    pub fn capture(native: NativeWindow) -> Self {
        // SAFETY: the UI thread just acquired this live Workspace HWND.
        Self(unsafe { GetWindowLongPtrW(native.hwnd(), GWL_STYLE) } as u32 & FRAME_BITS)
    }

    pub fn apply(self, native: NativeWindow, wheel: Option<Bounds>) -> io::Result<()> {
        let hwnd = native.hwnd();
        // SAFETY: these style changes run on the UI thread. The region uses physical
        // client pixels and transfers to Windows only if SetWindowRgn succeeds.
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
            let desired = (style & !FRAME_BITS) | if wheel.is_some() { 0 } else { self.0 };
            if desired != style {
                SetWindowLongPtrW(hwnd, GWL_STYLE, desired as isize);
                if GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & FRAME_BITS != desired & FRAME_BITS {
                    return Err(io::Error::last_os_error());
                }
            }
            // This optional preference has no effect on Windows 10.
            let corners = if wheel.is_some() {
                DWMWCP_DONOTROUND
            } else {
                DWMWCP_ROUND
            };
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                (&raw const corners).cast(),
                std::mem::size_of_val(&corners) as u32,
            );
            let region = if let Some(bounds) = wheel {
                let region = CreateEllipticRgn(0, 0, bounds.width + 1, bounds.height + 1);
                if region.is_null() {
                    return Err(io::Error::last_os_error());
                }
                region
            } else {
                std::ptr::null_mut()
            };
            if SetWindowRgn(hwnd, region, 1) == 0 {
                let error = io::Error::last_os_error();
                if !region.is_null() {
                    DeleteObject(region);
                }
                return Err(error);
            }
            if desired != style
                && SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
                ) == 0
            {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    }
}

pub fn raise_wheel(native: NativeWindow) -> io::Result<()> {
    // SAFETY: restoring z-order after show must not take focus from the target.
    if unsafe {
        SetWindowPos(
            native.hwnd(),
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_anchors_its_controls_and_clamps_to_a_signed_work_area() {
        let anchor = Anchor {
            point: (-760, 330),
            monitor: 0,
            work: Bounds {
                x: -1600,
                y: -120,
                width: 1600,
                height: 900,
            },
            dpi: 120,
        };
        let panel = anchor.layout(300, 348, 172).unwrap();
        assert_eq!(
            panel.bounds,
            Bounds {
                x: -947,
                y: 115,
                width: 375,
                height: 435
            }
        );

        let corner = Anchor {
            point: (-1, 779),
            ..anchor
        };
        let pad = corner.layout(278, 218, 109).unwrap();
        assert_eq!(
            pad.bounds,
            Bounds {
                x: -348,
                y: 507,
                width: 348,
                height: 273
            }
        );

        let tiny = Anchor {
            work: Bounds {
                width: 350,
                ..anchor.work
            },
            ..anchor
        };
        assert!(tiny.layout(300, 348, 172).is_none());
    }
}
