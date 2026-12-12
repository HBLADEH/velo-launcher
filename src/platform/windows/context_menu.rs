//! Position and configure the app-owned menu HWND in physical screen pixels.

use super::geometry::{Bounds, monitor_work_area, placement};
use super::window::NativeWindow;
use std::io;
use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::Graphics::Gdi::{
    ClientToScreen, CreateRoundRectRgn, DeleteObject, MONITOR_DEFAULTTONEAREST, MonitorFromPoint,
    SetWindowRgn,
};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CS_DROPSHADOW, GCL_STYLE, GWLP_HWNDPARENT, GetClassLongPtrW, GetCursorPos, SetClassLongPtrW,
    SetWindowLongPtrW,
};

#[derive(Clone, Copy)]
pub enum Alignment {
    Left,
    Right,
    Tray,
}

#[derive(Clone, Copy)]
pub struct Anchor {
    pub bounds: Bounds,
    pub alignment: Alignment,
}

impl Anchor {
    pub fn cursor() -> Option<Self> {
        let mut point = POINT::default();
        // SAFETY: Win32 writes into a live POINT on the calling thread.
        (unsafe { GetCursorPos(&mut point) } != 0).then_some(Self {
            bounds: Bounds {
                x: point.x,
                y: point.y,
                width: 0,
                height: 0,
            },
            alignment: Alignment::Left,
        })
    }

    pub fn control(
        owner: NativeWindow,
        x: f32,
        y: f32,
        height: f32,
        align_right: bool,
    ) -> Option<Self> {
        // SAFETY: owner is the UI-owned launcher HWND and point is writable.
        let dpi = unsafe { GetDpiForWindow(owner.hwnd()) }.max(96);
        let px = |dip: f32| (dip * dpi as f32 / 96.0).round() as i32;
        let mut point = POINT { x: px(x), y: px(y) };
        (unsafe { ClientToScreen(owner.hwnd(), &mut point) } != 0).then_some(Self {
            bounds: Bounds {
                x: point.x,
                y: point.y,
                width: 0,
                height: px(height),
            },
            alignment: if align_right {
                Alignment::Right
            } else {
                Alignment::Left
            },
        })
    }

    pub fn monitor(self) -> Option<(Bounds, u32)> {
        let point = POINT {
            x: self.bounds.x + self.bounds.width / 2,
            y: self.bounds.y + self.bounds.height / 2,
        };
        // SAFETY: MonitorFromPoint returns a borrowed, nearest monitor handle.
        let monitor = unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) };
        monitor_work_area(monitor)
    }
}

pub fn place(
    anchor: Anchor,
    work: Bounds,
    size: (i32, i32),
    inset: i32,
    gap: i32,
) -> (Bounds, bool) {
    let safe = Bounds {
        x: work.x + inset,
        y: work.y + inset,
        width: (work.width - 2 * inset).max(1),
        height: (work.height - 2 * inset).max(1),
    };
    let Bounds {
        x,
        y,
        width,
        height,
    } = anchor.bounds;
    let below = y + height + gap;
    let above = y - gap - size.1;
    let prefer_above = matches!(anchor.alignment, Alignment::Tray);
    let above_fits = above >= safe.y;
    let below_fits = below + size.1 <= safe.y + safe.height;
    let opens_above = above_fits && (prefer_above || !below_fits)
        || !below_fits && y - safe.y > safe.y + safe.height - below;
    let x = match anchor.alignment {
        Alignment::Left if x + size.0 + gap <= safe.x + safe.width => x + gap,
        Alignment::Left => x - size.0 - gap,
        Alignment::Right | Alignment::Tray => x + width - size.0,
    };
    let desired = Bounds {
        x,
        y: if opens_above { above } else { below },
        width: size.0,
        height: size.1,
    };
    (placement(safe, size, Some(desired)), opens_above)
}

pub fn prepare(
    popup: NativeWindow,
    owner: Option<NativeWindow>,
    shape: Option<(Bounds, i32)>,
    keep_foreground: bool,
) -> io::Result<()> {
    // SAFETY: both handles, when present, are UI-thread Slint top-level HWNDs.
    unsafe {
        SetWindowLongPtrW(
            popup.hwnd(),
            GWLP_HWNDPARENT,
            owner.map_or(0, |w| w.hwnd() as isize),
        );
    }
    super::workspace::prepare_frame(popup)?;
    if keep_foreground {
        super::workspace::set_activation(popup, super::workspace::Activation::NoActivate)?;
    }
    if let Some((bounds, diameter)) = shape {
        // SAFETY: the HWND is live. SetWindowRgn takes ownership on success.
        unsafe {
            // Software uses an opaque blit. Let Windows draw the optional system
            // shadow for this dedicated popup class rather than blitting alpha.
            let style = GetClassLongPtrW(popup.hwnd(), GCL_STYLE);
            if style & CS_DROPSHADOW as usize == 0 {
                SetClassLongPtrW(
                    popup.hwnd(),
                    GCL_STYLE,
                    (style | CS_DROPSHADOW as usize) as isize,
                );
            }
            let region = CreateRoundRectRgn(
                0,
                0,
                bounds.width + 1,
                bounds.height + 1,
                diameter,
                diameter,
            );
            if region.is_null() {
                return Err(io::Error::last_os_error());
            }
            if SetWindowRgn(popup.hwnd(), region, 1) == 0 {
                let error = io::Error::last_os_error();
                DeleteObject(region);
                return Err(error);
            }
        }
    }
    Ok(())
}

pub fn exact_foreground(window: NativeWindow) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    // SAFETY: only compare the borrowed foreground HWND.
    unsafe { GetForegroundWindow() == window.hwnd() }
}

pub fn foreground() -> HWND {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    // SAFETY: the result is used for handle identity only.
    unsafe { GetForegroundWindow() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flips_at_the_lower_right_of_a_negative_origin_monitor() {
        let work = Bounds {
            x: -1920,
            y: -200,
            width: 1920,
            height: 1040,
        };
        let anchor = Anchor {
            bounds: Bounds {
                x: -10,
                y: 815,
                width: 0,
                height: 0,
            },
            alignment: Alignment::Left,
        };
        let (bounds, above) = place(anchor, work, (226, 200), 8, 5);
        assert!(above);
        assert_eq!((bounds.x, bounds.y), (-241, 610));
    }

    #[test]
    fn tray_at_top_uses_space_below_and_clamps_to_work_area() {
        let work = Bounds {
            x: 0,
            y: 48,
            width: 1920,
            height: 1032,
        };
        let anchor = Anchor {
            bounds: Bounds {
                x: 1880,
                y: 2,
                width: 36,
                height: 40,
            },
            alignment: Alignment::Tray,
        };
        let (bounds, above) = place(anchor, work, (196, 120), 8, 5);
        assert!(!above);
        assert_eq!((bounds.x, bounds.y), (1716, 56));
    }
}
