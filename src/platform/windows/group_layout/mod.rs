//! One-shot capture and restoration on a background Shell STA.
pub mod batch;
mod displays;
mod events;
mod placement;
mod probe;
mod restore;
mod snapshot;
mod targets;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};

use super::{
    processes::{FileIdentity, ProcessScope},
    shell,
    workspace::current_input_desktop,
};
pub use crate::core::group_layout::Monitor;
use crate::core::group_layout::{
    EligibilityReason, LayoutMode, RectPx, WindowPlacementRecord, layout_eligibility,
};
use crate::core::launch_groups::{Group, MAX_MEMBERS, Member};
use crate::core::model::AppItem;
pub use events::Cancellation;
use probe::Candidate;
pub use restore::{Baseline, Launch, Outcome, RestoreError, RestoreMode, baseline, restore};

pub use crate::core::group_run::Skip;

#[derive(Debug, PartialEq, Eq)]
pub enum CaptureError {
    InvalidGroup,
    Ineligible(EligibilityReason),
    TooManyMembers,
    Cancelled,
    DesktopUnavailable,
    DisplaysUnavailable,
}

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Capture {
    pub monitors: Vec<Monitor>,
    pub windows: Vec<WindowPlacementRecord>,
    pub skipped: BTreeMap<String, Skip>,
}

struct PhysicalPixels(DPI_AWARENESS_CONTEXT);
impl PhysicalPixels {
    fn enter() -> Option<Self> {
        // SAFETY: the guard confines physical-pixel queries to this thread and call.
        let previous =
            unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        (!previous.is_null()).then(|| Self(previous))
    }
}
impl Drop for PhysicalPixels {
    fn drop(&mut self) {
        // SAFETY: restore the previous thread context on the same STA.
        unsafe { SetThreadDpiAwarenessContext(self.0) };
    }
}

/// Always pass the original, unexpanded group and its catalog snapshot.
pub fn capture<'a>(
    group: &Group,
    lookup: impl Fn(&str) -> Option<&'a AppItem>,
    apartment: &shell::Apartment,
    cancelled: &AtomicBool,
) -> Result<Capture, CaptureError> {
    use CaptureError::*;
    layout_eligibility(group, LayoutMode::Capture).map_err(Ineligible)?;
    if group.members.len() > MAX_MEMBERS {
        return Err(TooManyMembers);
    }
    let check = || {
        if cancelled.load(Ordering::Acquire) {
            Err(Cancelled)
        } else {
            Ok(())
        }
    };
    check()?;
    let mut result = Capture::default();
    let mut seen = BTreeSet::new();
    let mut targets = Vec::new();
    for member in group
        .members
        .iter()
        .filter(|m| m.is_app() && seen.insert(&m.app_id))
    {
        check()?;
        let resolved = lookup(&member.app_id)
            .ok_or(Skip::EntryUnavailable)
            .and_then(|item| {
                targets::resolve(member, item, apartment).map(|target| (item, target))
            });
        match resolved {
            Ok((item, target)) => targets.push((member, item, target)),
            Err(reason) => {
                result.skipped.insert(member.app_id.clone(), reason);
            }
        }
    }
    check()?;
    if targets.is_empty() {
        return Ok(result);
    }
    if !current_input_desktop() {
        return Err(DesktopUnavailable);
    }
    let scope = ProcessScope::current().ok_or(DesktopUnavailable)?;
    let _pixels = PhysicalPixels::enter().ok_or(DesktopUnavailable)?;
    result.monitors = displays::monitors().ok_or(DisplaysUnavailable)?;
    let images = probe::sample(
        targets.iter().map(|(_, _, target)| target),
        &scope,
        cancelled,
    );
    check()?;
    let images = images.ok_or(DesktopUnavailable)?;
    collect(
        &mut result,
        targets,
        &images,
        check,
        |member, item, candidate, monitors| {
            if targets::resolve(member, item, apartment)?.image != candidate.image() {
                return Err(Skip::Unverified);
            }
            candidate.verify(&scope)?;
            let record = snapshot::read(&member.app_id, candidate.window, monitors);
            candidate.verify(&scope)?;
            record
        },
    )?;
    check()?;
    if !current_input_desktop() {
        return Err(DesktopUnavailable);
    }
    Ok(result)
}

fn collect(
    result: &mut Capture,
    targets: Vec<(&Member, &AppItem, targets::Target)>,
    images: &BTreeMap<FileIdentity, probe::Evidence>,
    check: impl Fn() -> Result<(), CaptureError>,
    read: impl Fn(&Member, &AppItem, Candidate, &[Monitor]) -> Result<WindowPlacementRecord, Skip>,
) -> Result<(), CaptureError> {
    let mut claims = Vec::new();
    for (member, item, target) in targets {
        let candidate = images[&target.image].unique();
        match candidate {
            Ok(candidate) => claims.push((member, item, candidate)),
            Err(reason) => {
                result.skipped.insert(member.app_id.clone(), reason);
            }
        }
    }
    // Freeze all claims before any geometry read. Failed or stale competitors
    // must never let a previously contested window pass to another member.
    let conflicts = conflicts(claims.iter().map(|(_, _, c)| c));
    claims.sort_by_key(|(_, _, c)| c.order);
    for (member, item, candidate) in claims {
        check()?;
        let id = &member.app_id;
        let record = if conflicts.contains(&candidate.key().handle) {
            Err(Skip::ConflictingClaims)
        } else {
            read(member, item, candidate, &result.monitors)
        };
        match record {
            Ok(mut window) => {
                window.z_rank = result.windows.len();
                result.windows.push(window);
            }
            Err(reason) => {
                result.skipped.insert(id.clone(), reason);
            }
        }
    }
    Ok(())
}

fn conflicts<'a>(claims: impl Iterator<Item = &'a Candidate>) -> BTreeSet<usize> {
    crate::core::group_layout::contested_handles(claims.map(|c| c.key()))
}
