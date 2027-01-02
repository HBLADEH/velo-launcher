use super::{Monitor, RectPx, RelativeBp, WindowLayout, WindowPlacementRecord};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Destination {
    pub monitor: usize,
    pub dpi: u32,
    pub visual: RectPx,
    pub fallback: bool,
}

fn same_size(w: &WindowPlacementRecord, m: &Monitor) -> bool {
    w.dpi == m.dpi && w.work_px.2 == m.work_px.2 && w.work_px.3 == m.work_px.3
}

impl WindowLayout {
    /// Reserve exact matches across the entire group before considering dock changes.
    /// Two missing source displays competing for one identical panel are ambiguous.
    pub(crate) fn destinations(&self, screens: &[Monitor]) -> Option<Vec<Destination>> {
        let primary = screens.iter().position(|m| m.primary)?;
        let mut matched = BTreeMap::new();
        for w in &self.windows {
            if let Some(i) = screens.iter().position(|m| m.monitor_key == w.monitor_key) {
                matched.insert(&w.monitor_key, i);
            }
        }
        let unchanged = self.windows.iter().all(|w| {
            matched.get(&w.monitor_key).is_some_and(|&i| {
                let m = &screens[i];
                m.primary == w.primary && m.work_px == w.work_px && m.dpi == w.dpi
            })
        });
        let mut proposals = BTreeMap::new();
        for w in &self.windows {
            if matched.contains_key(&w.monitor_key) {
                continue;
            }
            let mut possible = screens.iter().enumerate().filter(|(i, m)| {
                !matched.values().any(|j| i == j) && w.primary == m.primary && same_size(w, m)
            });
            if let Some((i, _)) = possible.next()
                && possible.next().is_none()
            {
                proposals
                    .entry(i)
                    .or_insert_with(std::collections::BTreeSet::new)
                    .insert(&w.monitor_key);
            }
        }
        for (i, keys) in proposals {
            if keys.len() == 1 {
                matched.insert(keys.first()?, i);
            }
        }
        self.windows
            .iter()
            .map(|w| {
                let index = matched.get(&w.monitor_key).copied();
                let monitor = index.unwrap_or(primary);
                let m = &screens[monitor];
                let visual = if unchanged && on_desktop(w.normal_px, screens) {
                    w.normal_px
                } else {
                    mapped(w, m)?
                };
                Some(Destination {
                    monitor,
                    dpi: m.dpi,
                    visual,
                    fallback: index.is_none(),
                })
            })
            .collect()
    }
}

// A record may span a second display that has no records of its own.
fn on_desktop(r: RectPx, screens: &[Monitor]) -> bool {
    [r.0, r.0 + r.2 - 1].into_iter().all(|x| {
        [r.1, r.1 + r.3 - 1].into_iter().all(|y| {
            screens.iter().any(|m| {
                let RectPx(l, t, w, h) = m.monitor_px;
                (l..l + w).contains(&x) && (t..t + h).contains(&y)
            })
        })
    })
}

fn mapped(w: &WindowPlacementRecord, screen: &Monitor) -> Option<RectPx> {
    let RectPx(l, t, width, height) = screen.work_px;
    let RectPx(x, y, cx, cy) = w.normal_px;
    let RelativeBp(bx, by, bw, bh) = w.relative_bp;
    let axis = |origin: i32, span: i32, old: i32, pos: i32, size: i32, bp: i32, length: i32| {
        let scale = |n: i32| {
            let product = i64::from(n) * i64::from(span);
            (product + product.signum() * 5000) / 10000
        };
        let (offset, extent) = if same_size(w, screen) {
            (i64::from(pos) - i64::from(old), i64::from(size))
        } else {
            (scale(bp), scale(length))
        };
        let extent = extent.clamp(1, i64::from(span));
        let start = i64::from(origin) + offset.clamp(0, i64::from(span) - extent);
        Some((i32::try_from(start).ok()?, i32::try_from(extent).ok()?))
    };
    let (x, cx) = axis(l, width, w.work_px.0, x, cx, bx, bw)?;
    let (y, cy) = axis(t, height, w.work_px.1, y, cy, by, bh)?;
    Some(RectPx(x, y, cx, cy))
}

impl RectPx {
    pub(crate) fn error(self, other: Self) -> u32 {
        self.0
            .abs_diff(other.0)
            .max(self.1.abs_diff(other.1))
            .max((self.0 + self.2).abs_diff(other.0 + other.2))
            .max((self.1 + self.3).abs_diff(other.1 + other.3))
    }

    /// If Windows enforces a larger minimum, anchor the title bar inside the work area.
    pub(crate) fn constrained(self, actual: Self, work: Self) -> Self {
        let mut r = self;
        if actual.2 > self.2 {
            r.0 = r.0.clamp(work.0, work.0 + (work.2 - actual.2).max(0));
        }
        if actual.3 > self.3 {
            r.1 = r.1.clamp(work.1, work.1 + (work.3 - actual.3).max(0));
        }
        r
    }
}
