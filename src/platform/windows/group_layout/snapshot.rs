//! Convert native placement into the WL02 visual, physical-pixel record.
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_EXTENDED_FRAME_BOUNDS, DWMWA_VISIBLE_FRAME_BORDER_THICKNESS, DwmGetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromWindow};
use windows_sys::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetWindowInfo, GetWindowPlacement, GetWindowRect, IsIconic, IsZoomed,
    SM_CXBORDER, SM_CXPADDEDBORDER, SM_CXSIZEFRAME, SM_CYSIZEFRAME, WINDOWINFO, WINDOWPLACEMENT,
    WS_CAPTION, WS_THICKFRAME,
};

use super::super::{geometry, workspace::Foreground};
use super::{Monitor, RectPx, Skip, WindowPlacementRecord, displays::rect};
use crate::core::group_layout::{RelativeBp, ShowState};

pub(super) fn relative(work: RectPx, normal: RectPx) -> Option<RelativeBp> {
    if !work.valid() || !normal.valid() {
        return None;
    }
    let bp = |value: i32, origin: i32, span: i32| {
        let n = (i64::from(value) - i64::from(origin)) * 10_000;
        let d = i64::from(span);
        i32::try_from((n + n.signum() * (d / 2)) / d).ok()
    };
    let ratios = RelativeBp(
        bp(normal.0, work.0, work.2)?,
        bp(normal.1, work.1, work.3)?,
        bp(normal.2, 0, work.2)?,
        bp(normal.3, 0, work.3)?,
    );
    ratios.valid_for(work).then_some(ratios)
}

pub(super) fn restored(
    placement: RECT,
    outer: RECT,
    visual: RECT,
    primary: &Monitor,
) -> Option<RectPx> {
    convert(placement, outer, visual, Some(primary), 1)
}

pub(super) fn expanded(
    normal: RectPx,
    outer: RECT,
    visual: RECT,
    primary: Option<&Monitor>,
) -> Option<RectPx> {
    let r = RECT {
        left: normal.0,
        top: normal.1,
        right: normal.0.checked_add(normal.2)?,
        bottom: normal.1.checked_add(normal.3)?,
    };
    convert(r, outer, visual, primary, -1)
}

fn convert(
    placement: RECT,
    outer: RECT,
    visual: RECT,
    primary: Option<&Monitor>,
    direction: i64,
) -> Option<RectPx> {
    // rcNormalPosition is an outer frame in workspace coordinates. Each edge
    // needs its own normal-state DWM inset.
    rect(outer)?;
    rect(visual)?;
    rect(placement)?;
    let (dx, dy) = primary.map_or((0, 0), |primary| {
        (
            i64::from(primary.work_px.0) - i64::from(primary.monitor_px.0),
            i64::from(primary.work_px.1) - i64::from(primary.monitor_px.1),
        )
    });
    let edge = |p: i32, o: i32, v: i32, offset: i64| {
        i32::try_from(i64::from(p) + direction * (offset + i64::from(v) - i64::from(o))).ok()
    };
    rect(RECT {
        left: edge(placement.left, outer.left, visual.left, dx)?,
        top: edge(placement.top, outer.top, visual.top, dy)?,
        right: edge(placement.right, outer.right, visual.right, dx)?,
        bottom: edge(placement.bottom, outer.bottom, visual.bottom, dy)?,
    })
}

pub(super) fn monitor(window: Foreground, monitors: &[Monitor]) -> Option<usize> {
    let hwnd = window.hwnd();
    // SAFETY: these read-only queries borrow the verified window and monitor.
    let handle = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL) };
    let info = geometry::monitor_info(handle)?;
    let screen = rect(info.monitorInfo.rcMonitor)?;
    let work = rect(info.monitorInfo.rcWork)?;
    monitors
        .iter()
        .position(|m| m.monitor_px == screen && m.work_px == work)
}

pub(super) fn bounds(window: Foreground) -> Option<(RECT, RECT)> {
    let hwnd = window.hwnd();
    let mut outer = RECT::default();
    let mut visual = RECT::default();
    // SAFETY: visual is a writable RECT, and the HWND is rechecked after sampling.
    if unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            (&raw mut visual).cast(),
            size_of::<RECT>() as u32,
        )
    } < 0
        || unsafe { GetWindowRect(hwnd, &mut outer) } == 0
    {
        return None;
    }
    rect(outer)?;
    rect(visual)?;
    Some((outer, visual))
}

pub(super) fn normal(window: Foreground) -> Option<RECT> {
    let mut placement = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    // SAFETY: placement.length specifies the full structure, no pointers escape.
    (unsafe { GetWindowPlacement(window.hwnd(), &mut placement) } != 0)
        .then_some(placement.rcNormalPosition)
}

// A maximized standard window hides its entire resize border. In normal
// state the title bar reaches the top and a thin outline remains visible
// on the other three sides. Chromium draws its own title bar but uses
// the same resize frame and can reserve a small bottom strip when zoomed.
fn captioned_frame(
    info: &WINDOWINFO,
    visual: RECT,
    border: i32,
    (x, y): (i32, i32),
    chromium: bool,
) -> Option<RECT> {
    let style = WS_CAPTION | WS_THICKFRAME;
    let outer = info.rcWindow;
    let client = info.rcClient;
    let standard = client.top > visual.top && client.bottom == visual.bottom;
    let custom_title = chromium
        && client.top == visual.top
        && (0..=2).contains(&visual.bottom.checked_sub(client.bottom)?);
    if info.dwStyle & style != style
        || !(1..=x.min(y)).contains(&border)
        || client.left != visual.left
        || client.right != visual.right
        || !(standard || custom_title)
        || visual.left.checked_sub(outer.left)? != x
        || outer.right.checked_sub(visual.right)? != x
        || visual.top.checked_sub(outer.top)? != y
        || outer.bottom.checked_sub(visual.bottom)? != y
    {
        return None;
    }
    Some(RECT {
        left: visual.left - border,
        top: outer.top,
        right: visual.right + border,
        bottom: visual.bottom + border,
    })
}

fn cold_frame(window: Foreground, outer: RECT, visual: RECT, dpi: u32) -> Option<RECT> {
    let mut info = WINDOWINFO {
        cbSize: size_of::<WINDOWINFO>() as u32,
        ..Default::default()
    };
    let hwnd = window.hwnd();
    // SAFETY: both queries only fill the supplied fixed-size local buffers.
    if unsafe { GetWindowInfo(hwnd, &mut info) } == 0 || rect(info.rcWindow)? != rect(outer)? {
        return None;
    }
    let mut border = 0u32;
    // SAFETY: DWM returns a UINT. Windows 10 lacks this attribute.
    let hr = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_VISIBLE_FRAME_BORDER_THICKNESS as u32,
            (&raw mut border).cast(),
            size_of::<u32>() as u32,
        )
    };
    let border = if hr < 0 {
        // SAFETY: read the thin system border for this display's DPI.
        unsafe { GetSystemMetricsForDpi(SM_CXBORDER, dpi) }
    } else {
        i32::try_from(border).ok()?
    };
    // WINDOWINFO can report system-DPI borders on a different display.
    // Validate all four measured edges against the target display instead.
    // SAFETY: read-only non-client metrics for the sampled monitor DPI.
    let size = unsafe {
        let pad = GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
        (
            GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi).checked_add(pad)?,
            GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi).checked_add(pad)?,
        )
    };
    let mut class = [0u16; 64];
    // SAFETY: the buffer holds the requested number of UTF-16 units.
    let len = unsafe { GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32) };
    let chromium = class[..len as usize]
        .iter()
        .copied()
        .eq("Chrome_WidgetWin_1".encode_utf16());
    captioned_frame(&info, visual, border, size, chromium)
}

pub(super) fn frame(
    window: Foreground,
    monitors: &[Monitor],
    measured: Option<(RECT, RECT)>,
) -> Option<(usize, RectPx, ShowState)> {
    let monitor = monitor(window, monitors)?;
    let hwnd = window.hwnd();
    // SAFETY: IsZoomed borrows the same window.
    if unsafe { IsZoomed(hwnd) } == 0 {
        let (_, visual) = bounds(window)?;
        return Some((monitor, rect(visual)?, ShowState::Normal));
    }
    let primary = monitors.iter().find(|m| m.primary)?;
    let (outer, visual) = match measured {
        Some(bounds) => bounds,
        None => {
            let (outer, visual) = bounds(window)?;
            let normal = cold_frame(window, outer, visual, monitors[monitor].dpi);
            (outer, normal.unwrap_or(visual))
        }
    };
    Some((
        monitor,
        restored(normal(window)?, outer, visual, primary)?,
        ShowState::Maximized,
    ))
}

pub(super) fn read(
    app_id: &str,
    window: Foreground,
    monitors: &[Monitor],
) -> Result<WindowPlacementRecord, Skip> {
    // SAFETY: the caller validates the owner around these read-only queries.
    if unsafe { IsIconic(window.hwnd()) } != 0 {
        return Err(Skip::Minimized);
    }
    let (index, normal_px, show) = frame(window, monitors, None).ok_or(Skip::BoundsUnavailable)?;
    let m = &monitors[index];
    // SAFETY: do not mix two show states during an in-flight transition.
    if unsafe {
        IsIconic(window.hwnd()) != 0
            || (IsZoomed(window.hwnd()) != 0) != (show == ShowState::Maximized)
    } {
        return Err(Skip::Unverified);
    }
    Ok(WindowPlacementRecord {
        app_id: app_id.to_owned(),
        monitor_key: m.monitor_key.clone(),
        primary: m.primary,
        work_px: m.work_px,
        dpi: m.dpi,
        normal_px,
        relative_bp: relative(m.work_px, normal_px).ok_or(Skip::BoundsUnavailable)?,
        show,
        z_rank: 0,
        unknown: Default::default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negative_origins_spanning_frames_and_overflow() {
        let work = RectPx(-1920, -500, 1920, 1000);
        assert_eq!(
            relative(work, RectPx(-2020, -550, 2112, 300)),
            Some(RelativeBp(-521, -500, 11000, 3000))
        );
        assert_eq!(
            relative(RectPx(0, 0, 32, 32), RectPx(-1, 1, 3, 3)),
            Some(RelativeBp(-313, 313, 938, 938))
        );
        assert_eq!(relative(work, RectPx(0, 0, 0, 1)), None);
        assert_eq!(
            relative(RectPx(i32::MIN, 0, 1, 1), RectPx(1, 1, 2, 2)),
            None
        );
    }

    #[test]
    fn cold_caption_uses_scaled_outline_only_for_matching_nonclient_edges() {
        let visual = RECT {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1080,
        };
        let mut info = WINDOWINFO {
            dwStyle: WS_CAPTION | WS_THICKFRAME,
            cxWindowBorders: 8,
            cyWindowBorders: 8,
            rcWindow: RECT {
                left: -1932,
                top: -11,
                right: 12,
                bottom: 1091,
            },
            rcClient: RECT { top: 35, ..visual },
            ..Default::default()
        };
        assert!(captioned_frame(&info, visual, 2, (8, 8), false).is_none());
        let normal = captioned_frame(&info, visual, 2, (12, 11), false).unwrap();
        assert_eq!(rect(normal), Some(RectPx(-1922, -11, 1924, 1093)));
        assert!(captioned_frame(&info, visual, 13, (12, 11), false).is_none());
        info.rcClient.top = visual.top;
        assert!(captioned_frame(&info, visual, 2, (12, 11), false).is_none());
        info.rcClient.top = 35;
        info.rcWindow.left += 1;
        assert!(captioned_frame(&info, visual, 2, (12, 11), false).is_none());
        info.rcWindow.left -= 1;
        info.dwStyle = WS_THICKFRAME;
        assert!(captioned_frame(&info, visual, 2, (12, 11), false).is_none());
    }

    #[test]
    fn chromium_title_requires_matching_class_and_client_edges() {
        let visual = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1032,
        };
        let mut info = WINDOWINFO {
            dwStyle: WS_CAPTION | WS_THICKFRAME,
            rcWindow: RECT {
                left: -8,
                top: -8,
                right: 1928,
                bottom: 1040,
            },
            rcClient: RECT {
                bottom: 1030,
                ..visual
            },
            ..Default::default()
        };
        let frame = |info: &WINDOWINFO, chromium| {
            captioned_frame(info, visual, 1, (8, 8), chromium).and_then(rect)
        };
        assert_eq!(frame(&info, false), None);
        assert_eq!(frame(&info, true), Some(RectPx(-1, -8, 1922, 1041)));
        info.rcClient.bottom -= 1;
        assert_eq!(frame(&info, true), None);
        info.rcClient = visual;
        assert_eq!(frame(&info, true), Some(RectPx(-1, -8, 1922, 1041)));
        info.rcClient.left += 1;
        assert_eq!(frame(&info, true), None);
    }

    #[test]
    fn maximized_on_left_display_uses_primary_taskbar_and_each_live_edge() {
        let primary = Monitor {
            monitor_key: "a".into(),
            primary: true,
            monitor_px: RectPx(0, 0, 1920, 1080),
            work_px: RectPx(40, 30, 1880, 1050),
            dpi: 144,
        };
        let placement = RECT {
            left: -1400,
            top: 50,
            right: -400,
            bottom: 750,
        };
        let outer = RECT {
            left: -1610,
            top: -12,
            right: 9,
            bottom: 908,
        };
        let visual = RECT {
            left: -1600,
            top: 0,
            right: 0,
            bottom: 900,
        };
        assert_eq!(
            restored(placement, outer, visual, &primary),
            Some(RectPx(-1350, 92, 981, 680))
        );
        assert_eq!(restored(RECT::default(), outer, visual, &primary), None);
        assert_eq!(
            expanded(RectPx(-1350, 92, 981, 680), outer, visual, Some(&primary)),
            rect(placement)
        );
    }
}
