//! Physical work-area placement, separate from Slint's logical content size.
//! Negative monitor coordinates stay signed throughout the conversion.

use std::io;

use super::window::NativeWindow;
use windows_sys::Win32::Foundation::{POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFOEXW, MonitorFromPoint,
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

pub fn content_height(settings: bool, importing: bool, results: usize) -> i32 {
    if settings || importing {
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

#[derive(Clone, Copy)]
pub enum AutomaticPlacement {
    WithModules,
    SearchOnly { header_height: i32 },
}

pub(crate) fn monitor_dpi(monitor: HMONITOR) -> u32 {
    effective_dpi(monitor).unwrap_or(96).max(96)
}

pub(super) fn effective_dpi(monitor: HMONITOR) -> Option<u32> {
    let (mut x, mut y) = (0, 0);
    // SAFETY: borrowed monitor and two writable outputs for this call.
    (unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) } >= 0 && x != 0)
        .then_some(x)
}

#[derive(Clone, Copy)]
pub struct Layout {
    pub bounds: Bounds,
    pub work: Bounds,
    pub dpi: u32,
}

#[derive(Clone, Copy)]
pub struct LauncherPosition {
    applied: Bounds,
    origin: (i32, i32),
    dragged: bool,
}

impl LauncherPosition {
    fn after_native_move(self, current: Bounds) -> Self {
        if current.x != self.applied.x || current.y != self.applied.y {
            Self {
                origin: (current.x, current.y),
                dragged: true,
                ..self
            }
        } else {
            self
        }
    }

    fn place(
        work: Bounds,
        preferred: (i32, i32),
        minimum_height: i32,
        previous: Option<Self>,
        automatic: (i32, i32),
    ) -> Self {
        let (x, y) = previous.map_or(automatic, |last| last.origin);
        let desired = Bounds { x, y, ..work };
        // Keep the top edge anchored and leave overflow to the page's scroller.
        // Clamp the origin only when the page's minimum height cannot fit.
        let mut applied = placement(work, (preferred.0, minimum_height), Some(desired));
        applied.height = preferred
            .1
            .clamp(applied.height, work.y + work.height.max(1) - applied.y);
        Self {
            applied,
            origin: (x, y),
            dragged: previous.is_some_and(|last| last.dragged),
        }
    }
}

impl AutomaticPlacement {
    fn origin(self, work: Bounds, width: i32) -> (i32, i32) {
        let y = match self {
            Self::WithModules => work.height / 5,
            Self::SearchOnly { header_height } => (work.height - header_height).max(0) / 3,
        };
        (work.x + (work.width - width) / 2, work.y + y)
    }
}

pub enum LayoutTarget {
    FirstShow,
    Reveal { follow_cursor: bool },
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
            Self::Reveal { follow_cursor } => {
                let monitor = if follow_cursor {
                    cursor_monitor().unwrap_or(window_monitor)
                } else {
                    window_monitor
                };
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
    let info = monitor_info(monitor)?;
    Some((
        Bounds::from_rect(info.monitorInfo.rcWork),
        monitor_dpi(monitor),
    ))
}

pub(super) fn monitor_info(monitor: HMONITOR) -> Option<MONITORINFOEXW> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: MONITORINFO is the first field; cbSize covers the device name too.
    (unsafe { GetMonitorInfoW(monitor, &mut info.monitorInfo) } != 0).then_some(info)
}

fn window_monitor(native: NativeWindow) -> HMONITOR {
    // SAFETY: native identifies the launcher on this UI thread.
    unsafe { MonitorFromWindow(native.hwnd(), MONITOR_DEFAULTTONEAREST) }
}

pub fn launcher_work_area_for_window(native: NativeWindow) -> Option<Bounds> {
    monitor_work_area(window_monitor(native)).map(|(work, _)| work)
}

/// Center on the visible Settings HWND, even if it was dragged across monitors.
/// Downloads can finish with the launcher hidden. Use the current screen then.
pub fn update_layout(owner: NativeWindow, width: i32, height: i32) -> Option<Layout> {
    let mut rect = RECT::default();
    // SAFETY: GetWindowRect only reads the borrowed HWND and writes our local RECT.
    let visible = owner.visible() && unsafe { GetWindowRect(owner.hwnd(), &mut rect) != 0 };
    let monitor = if visible {
        window_monitor(owner)
    } else {
        monitor_under_cursor()?
    };
    let (work, dpi) = monitor_work_area(monitor)?;
    let anchor = if visible {
        Bounds::from_rect(rect)
    } else {
        work
    };
    let width = (width * dpi as i32 + 48) / 96;
    let height = (height * dpi as i32 + 48) / 96;
    let centered = Bounds {
        x: anchor.x + (anchor.width - width) / 2,
        y: anchor.y + (anchor.height - height) / 2,
        width,
        height,
    };
    Some(Layout {
        work,
        dpi,
        bounds: placement(work, (width, height), Some(centered)),
    })
}

pub fn layout(
    native: NativeWindow,
    logical_widths: (i32, i32),
    logical_heights: impl FnOnce(f32) -> (i32, i32),
    target: LayoutTarget,
    previous: Option<LauncherPosition>,
    automatic: AutomaticPlacement,
) -> Option<(Layout, LauncherPosition)> {
    let mut old = RECT::default();
    // SAFETY: the UI thread owns the HWND and old is a writable output buffer.
    if unsafe { GetWindowRect(native.hwnd(), &mut old) } == 0 {
        return None;
    }
    let reflow = matches!(target, LayoutTarget::CurrentWindow);
    let (monitor, same_monitor) = target.resolve(window_monitor(native), monitor_under_cursor);
    let (work, dpi) = monitor_work_area(monitor)?;
    let physical = |logical: i32| ((i64::from(logical) * i64::from(dpi) + 48) / 96) as i32;
    let to_width = |logical| physical(logical).clamp(1, work.width.max(1));
    let (launcher_width, page_width) = logical_widths;
    let width = to_width(page_width);
    let (height, minimum_height) = logical_heights(width as f32 / (dpi as f32 / 96.0));
    let previous = previous
        .filter(|_| same_monitor)
        .map(|last| last.after_native_move(Bounds::from_rect(old)))
        .filter(|last| reflow || last.dragged);
    let automatic = match automatic {
        AutomaticPlacement::SearchOnly { header_height } => AutomaticPlacement::SearchOnly {
            header_height: physical(header_height),
        },
        AutomaticPlacement::WithModules => AutomaticPlacement::WithModules,
    };
    let position = LauncherPosition::place(
        work,
        (width, physical(height)),
        physical(minimum_height),
        previous,
        automatic.origin(work, to_width(launcher_width)),
    );
    Some((
        Layout {
            bounds: position.applied,
            work,
            dpi,
        },
        position,
    ))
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
            LayoutTarget::Reveal {
                follow_cursor: true
            }
            .resolve(main, || Some(secondary)),
            (secondary, false)
        );
        assert_eq!(
            LayoutTarget::Reveal {
                follow_cursor: true
            }
            .resolve(secondary, || Some(secondary)),
            (secondary, true)
        );
        assert_eq!(
            LayoutTarget::Reveal {
                follow_cursor: true
            }
            .resolve(secondary, || None),
            (secondary, true)
        );
        assert_eq!(
            LayoutTarget::Reveal {
                follow_cursor: false
            }
            .resolve(secondary, || panic!("reveal queried the cursor")),
            (secondary, true)
        );
        assert_eq!(
            LayoutTarget::CurrentWindow.resolve(secondary, || panic!("reflow queried the cursor")),
            (secondary, true)
        );
    }

    #[test]
    fn page_sizes_match_the_vue_list_contract_and_restore_home_from_search() {
        assert_eq!(content_height(true, false, 1), 660);
        assert_eq!(content_height(false, true, 0), 660);
        assert_eq!(content_height(false, false, 0), 210);
        assert_eq!(content_height(false, false, 1), 210);
        assert_eq!(content_height(false, false, 8), 588);
        assert_eq!(content_height(false, false, 28), 720);
    }

    #[test]
    fn settings_use_the_space_below_a_dragged_launcher_and_restore_its_origin() {
        let work = Bounds {
            x: -1600,
            y: 44,
            width: 1600,
            height: 1000,
        };
        let automatic = AutomaticPlacement::SearchOnly { header_height: 79 }.origin(work, 840);
        let compact = LauncherPosition::place(work, (840, 79), 79, None, automatic);
        let dragged = Bounds {
            x: -870,
            y: 800,
            ..compact.applied
        };
        let moved = compact.after_native_move(dragged);
        let settings = LauncherPosition::place(work, (840, 660), 160, Some(moved), automatic);
        assert!(settings.dragged);
        assert_eq!(
            settings.applied,
            Bounds {
                height: 244,
                ..dragged
            }
        );

        let confirmation =
            LauncherPosition::place(work, (840, 304), 304, Some(settings), automatic);
        assert_eq!(confirmation.applied.y, 740);
        let closed = LauncherPosition::place(work, (840, 79), 79, Some(confirmation), automatic);
        assert_eq!(closed.applied, dragged);
    }

    #[test]
    fn both_home_layouts_anchor_search_and_settings_to_their_default_origin() {
        let work = Bounds {
            x: 0,
            y: 0,
            width: 1920,
            height: 1032,
        };
        for (placement, home_height, top) in [
            (
                AutomaticPlacement::SearchOnly { header_height: 79 },
                79,
                317,
            ),
            (AutomaticPlacement::WithModules, 660, 206),
        ] {
            let origin = placement.origin(work, 840);
            let home = LauncherPosition::place(work, (840, home_height), 79, None, origin);
            assert_eq!((home.applied.x, home.applied.y), (540, top));
            assert_eq!(home.applied.height, home_height);
            let mut previous = home;
            for (width, height) in [(840, 210), (840, 720), (840, 660), (898, 900)] {
                let page =
                    LauncherPosition::place(work, (width, height), 160, Some(previous), origin);
                assert_eq!(
                    page.applied,
                    Bounds {
                        x: 540,
                        y: top,
                        width,
                        height: height.min(work.height - top)
                    }
                );
                previous = page;
            }
            let restored =
                LauncherPosition::place(work, (840, home_height), 79, Some(previous), origin);
            assert_eq!(restored.applied, home.applied);
        }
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
