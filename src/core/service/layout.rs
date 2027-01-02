//! A group owns one ticket through the final receipt. Only dispatch borrows
//! the action slot. The layout STA owns its cancellation event and session.
use super::*;
#[cfg(test)]
mod tests;
use crate::core::group_layout::EligibilityReason;
use crate::core::group_run::{Entry, EntryId, LayoutReason as Reason, LayoutState as Status};
use std::collections::BTreeMap;
use windows_layout::{Cancellation, Outcome as Placement, RestoreError};

#[derive(Debug, PartialEq, Eq)]
pub enum LayoutRequestError {
    Ineligible(EligibilityReason),
    Busy,
    Unavailable,
}

impl Runtime {
    pub(super) fn begin_group(&self) -> Option<u64> {
        if self.shared.stopping.load(Ordering::Acquire) || self.update_busy.load(Ordering::Acquire)
        {
            return None;
        }
        let id = self.shared.group_run_id.fetch_add(1, Ordering::Relaxed) + 1;
        self.shared
            .group_busy
            .compare_exchange(0, id, Ordering::AcqRel, Ordering::Acquire)
            .ok()?;
        self.shared.group_cancelled.store(false, Ordering::Release);
        Some(id)
    }

    pub fn answer_group_prompt(&self, run_id: u64, accepted: bool) {
        let mut slot = self
            .shared
            .group_answer
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(|(id, _)| *id == run_id)
            && let Some((_, reply)) = slot.take()
        {
            let _ = reply.try_send(accepted);
        }
    }

    pub fn capture_group(
        &self,
        group: Group,
        owner: isize,
    ) -> std::result::Result<u64, LayoutRequestError> {
        self.request_layout(group, owner, LayoutMode::Capture)
    }
    pub fn restore_group(
        &self,
        group: Group,
        owner: isize,
    ) -> std::result::Result<u64, LayoutRequestError> {
        self.request_layout(group, owner, LayoutMode::RestoreOnly)
    }
    fn request_layout(
        &self,
        group: Group,
        owner: isize,
        mode: LayoutMode,
    ) -> std::result::Result<u64, LayoutRequestError> {
        use LayoutRequestError::*;
        layout_eligibility(&group, mode).map_err(Ineligible)?;
        let snapshot = self.shared.snapshot().ok().flatten().ok_or(Unavailable)?;
        let id = self.begin_group().ok_or(Busy)?;
        let Some(job) = Job::new(&self.shared, &group, &snapshot, id) else {
            self.shared.finish_group(id);
            return Err(Unavailable);
        };
        if !self.shared.spawn_layout(move |shared| {
            let sta = shell::Apartment::new();
            let batch = sta.as_ref().ok().map(|sta| job.batch(sta, owner));
            let confirm = |requests: &[batch::Authorization]| job.confirm(shared, requests);
            if mode == LayoutMode::Capture {
                let result = batch
                    .ok_or(windows_layout::CaptureError::DesktopUnavailable)
                    .and_then(|b| b.capture(confirm));
                shared.event(Event::GroupCaptured { run_id: id, result });
            } else {
                let mut report = restore_report(&group, id);
                shared.event(Event::GroupRun(Box::new(report.clone())));
                let result = batch
                    .ok_or(RestoreError::DesktopUnavailable)
                    .and_then(|b| b.restore_only(confirm));
                complete(&mut report, result);
                shared.event(Event::GroupRun(Box::new(report)));
            }
        }) {
            self.shared.finish_group(id);
            return Err(Unavailable);
        }
        Ok(id)
    }
}

impl Shared {
    pub(super) fn finish_group(&self, id: u64) {
        let mut cancel = self.layout_cancel.lock().unwrap_or_else(|e| e.into_inner());
        if self
            .group_busy
            .compare_exchange(id, 0, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            cancel.take();
            self.group_layout_worker
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take();
        }
    }

    pub(super) fn confirm_group(&self, id: u64, name: &str, members: Vec<String>) -> bool {
        let (tx, rx) = sync_channel(1);
        {
            let mut slot = self.group_answer.lock().unwrap_or_else(|e| e.into_inner());
            if self.stopping.load(Ordering::Acquire)
                || self.group_cancelled.load(Ordering::Acquire)
                || self.group_busy.load(Ordering::Acquire) != id
            {
                return false;
            }
            *slot = Some((id, tx));
        }
        self.event(Event::GroupElevationPrompt {
            run_id: id,
            name: name.into(),
            members,
        });
        rx.recv().unwrap_or(false)
    }

    fn spawn_layout(self: &Arc<Self>, task: impl FnOnce(&Shared) + Send + 'static) -> bool {
        let mut slot = self
            .group_layout_worker
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if slot.is_some() || self.stopping.load(Ordering::Acquire) {
            return false;
        }
        let shared = self.clone();
        *slot = std::thread::Builder::new()
            .name("velo-group-layout".into())
            .spawn(move || task(&shared))
            .ok();
        slot.is_some()
    }
}

pub(super) struct Job {
    group: Group,
    items: BTreeMap<String, AppItem>,
    cancel: Arc<Cancellation>,
    id: u64,
}

impl Job {
    fn new(shared: &Shared, group: &Group, snapshot: &Snapshot, id: u64) -> Option<Self> {
        let cancel = Arc::new(Cancellation::new().ok()?);
        {
            let mut slot = shared
                .layout_cancel
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if shared.group_cancelled.load(Ordering::Acquire)
                || shared.stopping.load(Ordering::Acquire)
            {
                return None;
            }
            *slot = Some(cancel.clone());
        }
        let items = group
            .members
            .iter()
            .filter(|m| m.is_app())
            .filter_map(|m| {
                snapshot
                    .catalog
                    .group_candidate(&m.app_id)
                    .map(|item| (m.app_id.clone(), item.as_ref().clone()))
            })
            .collect();
        Some(Self {
            group: group.clone(),
            items,
            cancel,
            id,
        })
    }
    fn batch<'a>(&'a self, sta: &'a shell::Apartment, owner: isize) -> batch::Batch<'a> {
        batch::Batch {
            group: &self.group,
            items: &self.items,
            apartment: sta,
            cancel: &self.cancel,
            owner,
            run_id: self.id,
        }
    }
    fn confirm(&self, shared: &Shared, requests: &[batch::Authorization]) -> bool {
        let members = requests
            .iter()
            .map(|r| {
                let action = match (r.launch.is_some(), r.window.is_some(), r.read_only) {
                    (_, _, true) => "读取窗口位置",
                    (true, true, _) => "启动并整理窗口",
                    (true, false, _) => "启动",
                    _ => "整理窗口",
                };
                format!("{}（{action}）", r.name)
            })
            .collect();
        shared.confirm_group(self.id, &self.group.name, members)
    }
}

pub(super) fn dispatch(
    shared: &Shared,
    group: &Group,
    snapshot: &Snapshot,
    owner: isize,
    id: u64,
) -> std::result::Result<(Report, (Job, batch::Continuation)), RestoreError> {
    let job = Job::new(shared, group, snapshot, id).ok_or(RestoreError::DesktopUnavailable)?;
    let sta = shell::Apartment::new().map_err(|_| RestoreError::DesktopUnavailable)?;
    let (report, next) = job.batch(&sta, owner).dispatch(
        &shared.pending_groups,
        |r| job.confirm(shared, r),
        |report| shared.event(Event::GroupRun(Box::new(report))),
    )?;
    Ok((report, (job, next)))
}

pub(super) fn restore_after_dispatch(
    shared: &Arc<Shared>,
    group: &Group,
    report: &mut Report,
    (job, next): (Job, batch::Continuation),
) {
    mark_waiting(report, group);
    if !report
        .entries
        .iter()
        .any(|e| e.layout == Some(Status::Waiting))
    {
        drop(next);
        shared.event(Event::GroupRun(Box::new(report.clone())));
        return;
    }
    // Keep the launch receipt for retries. Only the worker publishes done.
    let mut progress = report.clone();
    progress.done = false;
    shared.event(Event::GroupRun(Box::new(progress.clone())));
    if !shared.spawn_layout(move |shared| {
        let result = shell::Apartment::new()
            .map_err(|_| RestoreError::DesktopUnavailable)
            .and_then(|sta| job.batch(&sta, 0).resume(next));
        complete(&mut progress, result);
        shared.event(Event::GroupRun(Box::new(progress)));
    }) {
        complete(report, Err(RestoreError::DesktopUnavailable));
        shared.event(Event::GroupRun(Box::new(report.clone())));
    }
}

fn restore_report(group: &Group, id: u64) -> Report {
    let mut report = Report {
        calls: Default::default(),
        run_id: id,
        group_id: group.id.clone(),
        name: group.name.clone(),
        entries: group
            .members
            .iter()
            .filter(|m| m.is_app())
            .map(|m| Entry {
                id: EntryId::App(m.app_id.clone()),
                name: m.display_name.clone(),
                message: "",
                layout: None,
                state: MemberState::NotRequested,
            })
            .collect(),
        dispatched: false,
        done: false,
        history_saved: true,
        whole_group: false,
    };
    mark_waiting(&mut report, group);
    report.entries.retain(|e| e.layout.is_some());
    report
}

pub(super) fn mark_waiting(report: &mut Report, group: &Group) {
    let Some(layout) = &group.layout else { return };
    for entry in &mut report.entries {
        if !layout
            .windows
            .iter()
            .any(|w| Some(w.app_id.as_str()) == entry.id.app_id())
        {
            continue;
        }
        entry.layout = Some(match entry.state {
            MemberState::Submitted | MemberState::NotRequested => Status::Waiting,
            MemberState::AlreadyRunning if layout.move_existing => Status::Waiting,
            MemberState::AlreadyRunning => Status::Skipped(Reason::ExistingDisabled),
            MemberState::Cancelled if entry.layout.is_some() => continue,
            MemberState::Cancelled => Status::Cancelled,
            _ => Status::Skipped(Reason::LaunchUnavailable),
        });
    }
}

pub(super) fn complete(
    report: &mut Report,
    result: std::result::Result<BTreeMap<String, Placement>, RestoreError>,
) {
    for entry in &mut report.entries {
        if entry.layout != Some(Status::Waiting) {
            continue;
        }
        entry.layout = Some(match &result {
            Err(RestoreError::Cancelled) => Status::Cancelled,
            Err(_) => Status::Failed(Reason::EnvironmentUnavailable),
            Ok(rows) => match entry.id.app_id().and_then(|id| rows.get(id)) {
                Some(Placement::Restored) => Status::Restored,
                Some(Placement::MonitorFallback) => Status::Partial(Reason::MonitorFallback),
                Some(Placement::PartialRestore) => Status::Partial(Reason::PartialRestore),
                Some(Placement::Skipped(reason)) => Status::Skipped(Reason::Probe(*reason)),
                Some(Placement::ExistingDisabled) => Status::Skipped(Reason::ExistingDisabled),
                Some(Placement::UserMoved) => Status::Skipped(Reason::UserMoved),
                Some(Placement::Timeout) => Status::Failed(Reason::Timeout),
                Some(Placement::WriteFailed) => Status::Failed(Reason::WriteFailed),
                None => Status::Failed(Reason::MissingReceipt),
            },
        });
    }
    report.done = true;
}
