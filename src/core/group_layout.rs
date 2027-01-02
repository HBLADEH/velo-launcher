//! Layout decisions use direct members only, before graph expansion.
use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::launch_groups::{Group, MAX_MEMBERS, Member};
use super::{DataError, Result, UnknownFields};

mod mapping;
mod restore;
#[cfg(test)]
mod tests;
pub(crate) use mapping::*;
pub use restore::ProcessHint;
pub(crate) use restore::*;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Monitor {
    pub monitor_key: String,
    pub primary: bool,
    pub monitor_px: RectPx,
    pub work_px: RectPx,
    pub dpi: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowLayout {
    pub enabled: bool,
    pub move_existing: bool,
    pub restore_z_order: bool,
    pub windows: Vec<WindowPlacementRecord>,
    #[serde(flatten)]
    pub unknown: UnknownFields,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowPlacementRecord {
    pub app_id: String,
    pub monitor_key: String,
    pub primary: bool,
    pub work_px: RectPx,
    pub dpi: u32,
    /// Normal visual frame in screen pixels, including for maximized windows.
    pub normal_px: RectPx,
    pub relative_bp: RelativeBp,
    pub show: ShowState,
    pub z_rank: usize,
    #[serde(flatten)]
    pub unknown: UnknownFields,
}

/// Left, top, width, height in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RectPx(pub i32, pub i32, pub i32, pub i32);

/// Same order, in 1/10000 of the work area. A window can span monitors.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelativeBp(pub i32, pub i32, pub i32, pub i32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShowState {
    Normal,
    Maximized,
}

fn valid_axis(start: i32, length: i32) -> bool {
    length > 0 && i32::try_from(i64::from(start) + i64::from(length)).is_ok()
}

impl RectPx {
    pub(crate) fn valid(self) -> bool {
        valid_axis(self.0, self.2) && valid_axis(self.1, self.3)
    }
}

impl RelativeBp {
    pub(crate) fn valid_for(self, work: RectPx) -> bool {
        // Check the scaled offset and far edge before narrowing to screen coordinates.
        fn fits(origin: i32, span: i32, start: i32, length: i32) -> bool {
            if !valid_axis(start, length) {
                return false;
            }
            let scale = |bp: i32| {
                let product = i64::from(span) * i64::from(bp);
                (product + product.signum() * 5000) / 10000
            };
            let left = i64::from(origin) + scale(start);
            let size = scale(length);
            i32::try_from(left).is_ok()
                && i32::try_from(size).is_ok()
                && i32::try_from(left + size).is_ok()
        }
        fits(work.0, work.2, self.0, self.2) && fits(work.1, work.3, self.1, self.3)
    }
}

impl WindowLayout {
    pub(super) fn validate(&self, members: &[Member]) -> Result<()> {
        let invalid = |reason| DataError::new("validate launch groups", reason);
        if !(1..=MAX_MEMBERS).contains(&self.windows.len()) {
            return Err(invalid("窗口布局记录数量无效"));
        }
        let mut ids = BTreeSet::new();
        let mut ranks = BTreeSet::new();
        for w in &self.windows {
            if !ids.insert(&w.app_id)
                || w.app_id.trim().is_empty()
                || !members.iter().any(|m| m.is_app() && m.app_id == w.app_id)
            {
                return Err(invalid("布局记录必须对应不重复的直接应用"));
            }
            if w.z_rank >= self.windows.len() || !ranks.insert(w.z_rank) {
                return Err(invalid("窗口层序必须从零连续编号"));
            }
            if w.dpi == 0
                || w.monitor_key.trim().is_empty()
                || w.monitor_key.contains('\0')
                || !w.work_px.valid()
                || !w.normal_px.valid()
                || !w.relative_bp.valid_for(w.work_px)
            {
                return Err(invalid("布局中的显示器或窗口坐标无效"));
            }
        }
        Ok(())
    }

    pub(super) fn renumber(&mut self) {
        for (rank, window) in self.windows.iter_mut().enumerate() {
            window.z_rank = rank;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutMode {
    Capture,
    RestoreOnly,
    FullLaunch,
    Retry,
    ForceLaunch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EligibilityReason {
    ContainsSubGroup,
    NoApplications,
    NoLayout,
    InvalidLayout,
    Disabled,
    RetryOrForce,
}

pub type LayoutEligibility = std::result::Result<(), EligibilityReason>;

pub fn layout_eligibility(raw_group: &Group, mode: LayoutMode) -> LayoutEligibility {
    use EligibilityReason::*;
    if raw_group.contains_sub_group() {
        return Err(ContainsSubGroup);
    }
    if !raw_group.members.iter().any(Member::is_app) {
        return Err(NoApplications);
    }
    match mode {
        LayoutMode::Capture => return Ok(()),
        LayoutMode::Retry | LayoutMode::ForceLaunch => return Err(RetryOrForce),
        LayoutMode::RestoreOnly | LayoutMode::FullLaunch => {}
    }
    let layout = raw_group.layout.as_ref().ok_or(NoLayout)?;
    layout
        .validate(&raw_group.members)
        .map_err(|_| InvalidLayout)?;
    if mode == LayoutMode::FullLaunch && !layout.enabled {
        return Err(Disabled);
    }
    Ok(())
}

/// Unit coordinates share one aspect ratio, even for an off-screen normal frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UnitRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

pub struct DesktopProjection {
    pub aspect: f32,
    pub screens: Vec<UnitRect>,
    /// Screen index and visual frame in input order. The painter controls Z order.
    pub frames: Vec<(usize, UnitRect)>,
}

pub fn project_desktop(windows: &[WindowPlacementRecord]) -> Option<DesktopProjection> {
    let mut screens = Vec::new();
    let mut frames = Vec::new();
    for w in windows {
        if !w.work_px.valid() || !w.normal_px.valid() {
            return None;
        }
        // A retained record may refer to an earlier topology on the same device.
        let key = (&w.monitor_key, w.work_px);
        let index = screens.iter().position(|s| *s == key).unwrap_or_else(|| {
            screens.push(key);
            screens.len() - 1
        });
        frames.push((
            index,
            if w.show == ShowState::Maximized {
                w.work_px
            } else {
                w.normal_px
            },
        ));
    }
    let mut bounds = screens.iter().map(|(_, r)| *r);
    let RectPx(x, y, w, h) = bounds.next()?;
    let (mut left, mut top, mut right, mut bottom) = (x, y, x + w, y + h);
    for RectPx(x, y, w, h) in bounds.chain(frames.iter().map(|(_, r)| *r)) {
        left = left.min(x);
        top = top.min(y);
        right = right.max(x + w);
        bottom = bottom.max(y + h);
    }
    // The union may be wider than i32 even when every individual edge fits.
    let dx = |x: i32| (i64::from(x) - i64::from(left)) as f32;
    let dy = |y: i32| (i64::from(y) - i64::from(top)) as f32;
    let (width, height) = (dx(right), dy(bottom));
    let project = |RectPx(x, y, w, h)| UnitRect {
        x: dx(x) / width,
        y: dy(y) / height,
        width: w as f32 / width,
        height: h as f32 / height,
    };
    Some(DesktopProjection {
        aspect: width / height,
        screens: screens.into_iter().map(|(_, r)| project(r)).collect(),
        frames: frames.into_iter().map(|(i, r)| (i, project(r))).collect(),
    })
}
