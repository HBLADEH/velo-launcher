//! Commands here only receive windows checked by the current restore job.
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::{Candidate, Monitor, RectPx, displays::rect, snapshot};
use crate::core::group_layout::{Frame, ShowState};

mod maximize;
pub(super) use maximize::Pending;

/// Maximizing changes the DWM border. The stored normal rectangle must be
/// decoded using the same normal-state inset that encoded it, at the same DPI.
#[derive(Clone, Copy)]
pub(super) struct NormalFrame {
    dpi: u32,
    bounds: (RECT, RECT),
}

pub(super) fn sample(
    c: Candidate,
    screens: &[Monitor],
    normal: Option<NormalFrame>,
) -> Option<Frame> {
    let hwnd = c.window.hwnd();
    // SAFETY: read-only observations of a borrowed HWND, verified again before commands.
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 {
        return None;
    }
    // SAFETY: iconic DWM frames are not the window's restore rectangle.
    if unsafe { IsIconic(hwnd) } != 0 {
        return Some(Frame {
            monitor: snapshot::monitor(c.window, screens)?,
            visual: rect(snapshot::normal(c.window)?)?,
            show: None,
            dpi,
        });
    }
    let measured = normal.filter(|n| n.dpi == dpi).map(|n| n.bounds);
    let (monitor, visual, show) = snapshot::frame(c.window, screens, measured)?;
    Some(Frame {
        monitor,
        visual,
        show: Some(show),
        dpi,
    })
}

pub(super) enum Command {
    Move(RectPx),
    Restore(RECT),
    Maximize(RECT),
}

pub(super) fn prepare(
    c: Candidate,
    screens: &[Monitor],
    frame: Frame,
    target: RectPx,
    show: ShowState,
    normal: &mut Option<NormalFrame>,
) -> Option<Command> {
    let placement = frame.show != Some(ShowState::Normal) || show == ShowState::Maximized;
    let primary = if placement {
        Some(screens.iter().find(|m| m.primary)?)
    } else {
        None
    };
    let (outer, visual) = snapshot::bounds(c.window).or_else(|| {
        // Some iconic windows expose no DWM frame. Use the available outer
        // placement, then measure the real inset on the stable visible window.
        if frame.show.is_some() {
            return None;
        }
        let normal = snapshot::normal(c.window)?;
        Some((normal, normal))
    })?;
    if frame.show == Some(ShowState::Normal) {
        *normal = Some(NormalFrame {
            dpi: frame.dpi,
            bounds: (outer, visual),
        });
    }
    let (outer, visual) = normal
        .filter(|n| n.dpi == frame.dpi)
        .map_or((outer, visual), |n| n.bounds);
    let RectPx(x, y, w, h) = snapshot::expanded(target, outer, visual, primary)?;
    if !placement {
        return Some(Command::Move(RectPx(x, y, w, h)));
    }
    let rect = RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    };
    Some(match show {
        ShowState::Normal => Command::Restore(rect),
        ShowState::Maximized => Command::Maximize(rect),
    })
}

fn window_placement(show: ShowState, rect: RECT) -> WINDOWPLACEMENT {
    // With ASYNC, the target processes SW_SHOWMAXIMIZED on its own input
    // queue and can take foreground. Keep that call on a separate caller thread.
    let (cmd, flags) = match show {
        ShowState::Normal => (SW_SHOWNOACTIVATE, WPF_ASYNCWINDOWPLACEMENT),
        ShowState::Maximized => (SW_SHOWMAXIMIZED, 0),
    };
    WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        flags,
        showCmd: cmd as u32,
        rcNormalPosition: rect,
        ..Default::default()
    }
}

impl Command {
    pub(super) fn submit(
        self,
        c: Candidate,
        cancel: &super::Cancellation,
        deadline: std::time::Instant,
    ) -> Result<Option<Pending>, super::Outcome> {
        let hwnd = c.window.hwnd();
        let ok = match self {
            Self::Maximize(rect) => return Pending::start(c, rect, cancel, deadline).map(Some),
            Self::Restore(rect) => {
                let wp = window_placement(ShowState::Normal, rect);
                // SAFETY: the verified HWND is borrowed and Windows copies this placement.
                unsafe { SetWindowPlacement(hwnd, &wp) }
            }
            // SAFETY: the verified HWND is borrowed, no pointers are retained.
            Self::Move(RectPx(x, y, w, h)) => unsafe {
                SetWindowPos(
                    hwnd,
                    HWND_TOP,
                    x,
                    y,
                    w,
                    h,
                    SWP_NOACTIVATE | SWP_NOZORDER | SWP_ASYNCWINDOWPOS,
                )
            },
        };
        if ok == 0 {
            Err(super::Outcome::WriteFailed)
        } else {
            Ok(None)
        }
    }
}

pub(super) fn topmost(c: Candidate) -> bool {
    // SAFETY: borrow the handle without changing extended styles.
    unsafe { GetWindowLongPtrW(c.window.hwnd(), GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0 }
}

pub(super) fn insert(c: Candidate, previous: Option<Candidate>) -> bool {
    let after: HWND = previous.map_or(HWND_TOP, |p| p.window.hwnd());
    // SAFETY: both handles were revalidated in the same partition. No geometry or activation.
    unsafe {
        SetWindowPos(
            c.window.hwnd(),
            after,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS,
        ) != 0
    }
}
