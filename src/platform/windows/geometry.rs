//! Physical work-area placement, separate from Slint's logical content size.
//! Negative monitor coordinates stay signed throughout the conversion.

use std::io;

use super::window::NativeWindow;
use windows_sys::Win32::Foundation::{POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
    MonitorFromWindow,
};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetWindowRect, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Bounds {
    fn from_rect(rect: RECT) -> Self {
        Self {
            x: rect.left,
            y: rect.top,
            width: rect.right - rect.left,
            height: rect.bottom - rect.top,
        }
    }
}

pub fn content_height(home: bool, settings: bool, importing: bool, results: usize) -> i32 {
    if home || settings || importing {
        660
    } else {
        156usize
            .saturating_add(results.max(1).saturating_mul(54))
            .clamp(160, 720) as i32
    }
}

pub fn placement(work: Bounds, size: (i32, i32), previous: Option<Bounds>) -> Bounds {
    let width = size.0.clamp(1, work.width.max(1));
    let height = size.1.clamp(1, work.height.max(1));
    let (x, y) = previous.map_or(
        (work.x + (work.width - width) / 2, work.y + work.height / 5),
        |old| (old.x, old.y),
    );
    Bounds {
        x: x.clamp(work.x, work.x + work.width.max(1) - width),
        y: y.clamp(work.y, work.y + work.height.max(1) - height),
        width,
        height,
    }
}

pub(crate) fn monitor_dpi(monitor: HMONITOR) -> u32 {
    let (mut x, mut y) = (96, 96);
    if unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) } < 0 {
        96
    } else {
        x.max(96)
    }
}

#[derive(Clone, Copy)]
pub struct Layout {
    pub bounds: Bounds,
    pub work: Bounds,
    pub dpi: u32,
}

pub enum LayoutTarget {
    FirstShow,
    Reveal,
    CurrentWindow,
}

impl LayoutTarget {
    fn resolve(
        self,
        window_monitor: HMONITOR,
        cursor_monitor: impl FnOnce() -> Option<HMONITOR>,
    ) -> (HMONITOR, bool) {
        match self {
            Self::FirstShow => (cursor_monitor().unwrap_or(window_monitor), false),
            Self::Reveal => {
                let monitor = cursor_monitor().unwrap_or(window_monitor);
                (monitor, monitor == window_monitor)
            }
            Self::CurrentWindow => (window_monitor, true),
        }
    }
}

fn monitor_under_cursor() -> Option<HMONITOR> {
    let mut point = POINT::default();
    // SAFETY: point is writable and MonitorFromPoint returns a borrowed monitor.
    if unsafe { GetCursorPos(&mut point) } == 0 {
        return None;
    }
    let monitor = unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) };
    (!monitor.is_null()).then_some(monitor)
}

pub(crate) fn monitor_work_area(monitor: HMONITOR) -> Option<(Bounds, u32)> {
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: info is writable and initialized for GetMonitorInfoW.
    if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
        return None;
    }
    Some((Bounds::from_rect(info.rcWork), monitor_dpi(monitor)))
}

pub fn layout(
    native: NativeWindow,
    logical_width: i32,
    logical_height: impl FnOnce(f32) -> i32,
    target: LayoutTarget,
) -> Option<Layout> {
    let mut old = RECT::default();
    // SAFETY: the UI thread owns the HWND and old is a writable output buffer.
    if unsafe { GetWindowRect(native.hwnd(), &mut old) } == 0 {
        return None;
    }
    let window_monitor = unsafe { MonitorFromWindow(native.hwnd(), MONITOR_DEFAULTTONEAREST) };
    let (monitor, keep_position) = target.resolve(window_monitor, monitor_under_cursor);
    let (work, dpi) = monitor_work_area(monitor)?;
    let physical = |logical: i32| ((i64::from(logical) * i64::from(dpi) + 48) / 96) as i32;
    let width = physical(logical_width).clamp(1, work.width.max(1));
    let height = logical_height(width as f32 / (dpi as f32 / 96.0));
    let bounds = placement(
        work,
        (width, physical(height.clamp(160, 720))),
        keep_position.then(|| Bounds::from_rect(old)),
    );
    Some(Layout { bounds, work, dpi })
}

pub fn apply_layout(native: NativeWindow, layout: Layout) -> io::Result<()> {
    // SAFETY: the HWND is owned by the UI thread during placement.
    let previous_dpi = unsafe { GetDpiForWindow(native.hwnd()) };
    apply_bounds(native, layout.bounds)?;
    // A cross-monitor move can synchronously deliver WM_DPICHANGED. Winit may
    // scale the supplied physical bounds again, so restore them before showing.
    if previous_dpi != layout.dpi {
        apply_bounds(native, layout.bounds)?;
    }
    Ok(())
}

fn apply_bounds(native: NativeWindow, bounds: Bounds) -> io::Result<()> {
    let mut old = RECT::default();
    // SAFETY: the HWND belongs to the UI thread and old is writable.
    if unsafe { GetWindowRect(native.hwnd(), &mut old) } != 0 && Bounds::from_rect(old) == bounds {
        return Ok(());
    }
    // SAFETY: change only the bounds of the UI-owned HWND.
    if unsafe {
        SetWindowPos(
            native.hwnd(),
            std::ptr::null_mut(),
            bounds.x,
            bounds.y,
            bounds.width,
            bounds.height,
            SWP_NOACTIVATE | SWP_NOZORDER,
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
    fn showing_follows_the_cursor_screen_and_reflow_retains_the_window_screen() {
        // Only equality matters to placement policy. These tokens are never used by Win32.
        let main = std::ptr::without_provenance_mut(1);
        let secondary = std::ptr::without_provenance_mut(2);
        assert_eq!(
            LayoutTarget::FirstShow.resolve(main, || Some(main)),
            (main, false)
        );
        assert_eq!(
            LayoutTarget::Reveal.resolve(main, || Some(secondary)),
            (secondary, false)
        );
        assert_eq!(
            LayoutTarget::Reveal.resolve(secondary, || Some(secondary)),
            (secondary, true)
        );
        assert_eq!(
            LayoutTarget::Reveal.resolve(secondary, || None),
            (secondary, true)
        );
        assert_eq!(
            LayoutTarget::CurrentWindow.resolve(secondary, || panic!("reflow queried the cursor")),
            (secondary, true)
        );
    }

    #[test]
    fn page_sizes_match_the_vue_list_contract_and_restore_home_from_search() {
        assert_eq!(content_height(true, false, false, 0), 660);
        assert_eq!(content_height(false, true, false, 1), 660);
        assert_eq!(content_height(false, false, true, 0), 660);
        assert_eq!(content_height(false, false, false, 0), 210);
        assert_eq!(content_height(false, false, false, 1), 210);
        assert_eq!(content_height(false, false, false, 8), 588);
        assert_eq!(content_height(false, false, false, 28), 720);
    }

    #[test]
    fn placement_survives_negative_origins_taskbars_small_screens_and_removal() {
        let work = Bounds {
            x: -1920,
            y: -200,
            width: 1920,
            height: 1040,
        };
        let old = Bounds {
            x: -1700,
            y: -100,
            width: 840,
            height: 660,
        };
        assert_eq!(placement(work, (840, 660), Some(old)), old);
        let primary = Bounds {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        assert_eq!(
            placement(primary, (840, 660), Some(old)),
            Bounds { x: 0, y: 0, ..old }
        );
        let tiny = Bounds {
            x: -600,
            y: -480,
            width: 600,
            height: 440,
        };
        assert_eq!(placement(tiny, (1680, 1320), Some(old)), tiny);
        for dpi in [96, 120, 144, 192] {
            let bounds = placement(work, (840 * dpi / 96, 660 * dpi / 96), None);
            assert!(bounds.x >= work.x && bounds.y >= work.y);
            assert!(bounds.x + bounds.width <= work.x + work.width);
            assert!(bounds.y + bounds.height <= work.y + work.height);
        }
    }
}
