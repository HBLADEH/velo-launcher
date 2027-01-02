//! Dispatch half of a layout batch. Keep the regular three scoped STA workers
//! and Pending keys, but let the caller retain the session past dispatch.
use super::super::group_layout::{Launch, batch::Batch};
use super::*;
use group_elevation::{Failure, Target as AdminTarget};

type Receipts = Result<Vec<(String, bool)>, Failure>;

fn submission(id: &str, receipts: &Receipts) -> Outcome {
    match receipts {
        Ok(rows) => {
            let mut matches = rows.iter().filter(|(key, _)| key == id);
            match (matches.next(), matches.next()) {
                (Some((_, true)), None) => (State::Submitted, "已使用管理员权限启动"),
                (Some((_, false)), None) => (
                    State::Failed,
                    "无法以管理员身份启动此应用，请检查目标路径和权限",
                ),
                _ => (State::NeedsReview, "管理员启动结果未确认，请重新检查"),
            }
        }
        Err(Failure::Cancelled) => (State::Cancelled, "已跳过管理员授权"),
        Err(Failure::InvalidRequest) => (State::Failed, "管理员启动目标无效"),
        Err(Failure::Shell) => (State::Failed, "Windows 无法启动管理员权限助手"),
        Err(Failure::Broker) => (State::NeedsReview, "管理员启动结果未确认，请重新检查"),
    }
}

pub(in crate::platform::windows) fn dispatch(
    batch: &Batch<'_>,
    pending: &Pending,
    progress: impl Fn(Report) + Sync,
    submit: impl FnOnce(BTreeMap<String, AdminTarget>, &AtomicUsize) -> Receipts,
) -> (Report, BTreeMap<String, Launch>) {
    let group = batch.group;
    let cancelled = &batch.cancel.flag;
    let request = Request {
        calls: Calls::default(),
        group: group.clone(),
        ids: group
            .members
            .iter()
            .map(|m| match &m.target {
                Target::Folder { member_id, .. } => {
                    EntryId::Folder(format!("{}:{member_id}", group.id))
                }
                Target::Url { member_id, .. } => EntryId::Url(format!("{}:{member_id}", group.id)),
                _ => EntryId::App(m.app_id.clone()),
            })
            .collect(),
        items: group
            .members
            .iter()
            .map(|m| batch.items.get(&m.app_id).cloned())
            .collect(),
        run_id: batch.run_id,
        owner: batch.owner,
        force: None,
        whole_group: true,
    };
    if let Ok(mut locks) = pending.lock() {
        locks.retain(|_, dispatch| dispatch.blocks(batch.run_id));
    }
    let launches = Mutex::new(BTreeMap::new());
    let record = |id: &str, state: State| {
        let entry = match state {
            State::AlreadyRunning if group.layout.as_ref().is_some_and(|l| l.move_existing) => {
                Launch::AlreadyRunning
            }
            State::Submitted => Launch::Submitted {
                at: Instant::now(),
                hint: None,
            },
            _ => return,
        };
        launches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id.to_owned(), entry);
    };
    let mut report = coordinate(
        request,
        cancelled,
        cancelled,
        progress,
        |request, update| {
            let mut targets = BTreeMap::new();
            let mut entries = Vec::new();
            for (index, member) in group
                .members
                .iter()
                .enumerate()
                .filter(|(_, m)| m.launch_as_admin)
            {
                let id = &member.app_id;
                if cancelled.load(Ordering::Acquire) {
                    update(index, (State::Cancelled, "尚未启动的成员已取消"));
                    continue;
                }
                update(index, (State::Checking, ""));
                let Some(item) = batch.items.get(id) else {
                    update(index, (State::Failed, "应用入口不可用，请重新选择应用"));
                    continue;
                };
                match prepare(
                    member,
                    item,
                    batch.apartment,
                    request,
                    pending,
                    cancelled,
                    cancelled,
                ) {
                    Ok(Prepared {
                        key,
                        target: Some((target, file)),
                    }) => {
                        entries.push((index, key, file));
                        targets.insert(id.clone(), target);
                    }
                    Ok(Prepared { key, target: None }) => {
                        complete(pending, key, batch.run_id, false, None);
                        update(index, (State::Failed, "管理员启动目标不可用"));
                    }
                    Err(outcome) => {
                        record(id, outcome.0);
                        update(index, outcome);
                    }
                }
            }
            let receipts = submit(targets, &request.calls.brokers);
            for (index, key, _file) in entries {
                let id = &group.members[index].app_id;
                let outcome = submission(id, &receipts);
                complete(
                    pending,
                    key,
                    batch.run_id,
                    matches!(outcome.0, State::Submitted | State::NeedsReview),
                    None,
                );
                record(id, outcome.0);
                update(index, outcome);
            }
        },
        |request, index| {
            let outcome = ordinary(request, index, pending, cancelled, cancelled);
            let member = &request.group.members[index];
            if member.is_app() {
                record(&member.app_id, outcome.0);
            }
            outcome
        },
    );
    // A cancelled authorization and a cancelled run have distinct layout results.
    for (member, entry) in group.members.iter().zip(&mut report.entries) {
        if member.launch_as_admin
            && entry.state == State::Cancelled
            && !cancelled.load(Ordering::Acquire)
            && group
                .layout
                .as_ref()
                .is_some_and(|l| l.windows.iter().any(|w| w.app_id == member.app_id))
        {
            use crate::core::group_run::{LayoutReason, LayoutState, Skip};
            entry.layout = Some(LayoutState::Skipped(LayoutReason::Probe(
                Skip::ElevationSkipped,
            )));
        }
    }
    let mut launches = launches.into_inner().unwrap_or_else(|e| e.into_inner());
    // Pending owns the verified handle. Only copy identity from this dispatch.
    if let Ok(locks) = pending.lock() {
        for ((_, id), dispatch) in locks.iter() {
            if dispatch.run_id == batch.run_id
                && let Some(Launch::Submitted { hint, .. }) = launches.get_mut(id)
            {
                *hint = dispatch.process.as_ref().and_then(processes::process_hint);
            }
        }
    }
    (report, launches)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wl05_partial_duplicate_and_disconnected_receipts_remain_unconfirmed() {
        let rows = Ok(vec![
            ("a".into(), true),
            ("b".into(), true),
            ("b".into(), false),
        ]);
        assert_eq!(submission("a", &rows).0, State::Submitted);
        for id in ["b", "c"] {
            assert_eq!(submission(id, &rows).0, State::NeedsReview);
        }
        assert_eq!(submission("a", &Err(Failure::Broker)).0, State::NeedsReview);
        assert_eq!(
            submission("a", &Err(Failure::Cancelled)),
            (State::Cancelled, "已跳过管理员授权")
        );
    }
}
