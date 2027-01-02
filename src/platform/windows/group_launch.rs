//! A group uses at most three temporary STA workers. The coordinator retains
//! the owner HWND until all synchronous Shell calls and workers have returned.

use std::collections::BTreeMap;
use std::fs::File;
use std::os::windows::io::OwnedHandle;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use super::{group_elevation, launch, processes, shell};
use crate::core::group_run::{Entry, EntryId, Report, State};
use crate::core::launch_groups::{Group, Member, Target, generic_host, supports_admin_launch};
use crate::core::library;
use crate::core::model::{AppItem, identity};

pub(super) mod layout;

const STARTUP_GRACE: Duration = Duration::from_secs(15);

// Distinct catalogue entries can deliberately monitor the same executable.
type PendingKey = (processes::FileIdentity, String);
pub(crate) type Pending = Mutex<BTreeMap<PendingKey, Dispatch>>;

pub(crate) struct Dispatch {
    run_id: u64,
    since: Instant,
    process: Option<OwnedHandle>,
}

impl Dispatch {
    fn blocks(&self, run_id: u64) -> bool {
        self.run_id == run_id
            || (self.since.elapsed() < STARTUP_GRACE
                && !self.process.as_ref().is_some_and(processes::has_exited))
    }
}

#[derive(Default)]
pub(crate) struct Calls {
    apps: AtomicUsize,
    folders: AtomicUsize,
    urls: AtomicUsize,
    brokers: AtomicUsize,
}

pub(crate) struct Request {
    pub calls: Calls,
    pub group: Group,
    pub ids: Vec<EntryId>,
    pub items: Vec<Option<AppItem>>,
    pub run_id: u64,
    pub owner: isize,
    pub force: Option<String>,
    pub whole_group: bool,
}

type Outcome = (State, &'static str);

pub(crate) fn run(
    request: Request,
    pending: &Pending,
    stopping: &AtomicBool,
    cancelled: &AtomicBool,
    progress: impl Fn(Report) + Sync,
    confirm: impl FnOnce(&str, Vec<String>) -> bool,
) -> Report {
    if let Ok(mut locks) = pending.lock() {
        locks.retain(|_, dispatch| dispatch.blocks(request.run_id));
    }
    coordinate(
        request,
        stopping,
        cancelled,
        progress,
        |request, update| {
            run_elevated(
                request,
                pending,
                stopping,
                cancelled,
                confirm,
                update,
                |sta, owner, targets| {
                    group_elevation::run(sta, owner, targets, &request.calls.brokers)
                },
            )
        },
        |request, index| ordinary(request, index, pending, stopping, cancelled),
    )
}

fn ordinary(
    request: &Request,
    index: usize,
    pending: &Pending,
    stopping: &AtomicBool,
    cancelled: &AtomicBool,
) -> Outcome {
    let Ok(apartment) = shell::Apartment::new() else {
        return (State::Failed, "Windows Shell 初始化失败");
    };
    let member = &request.group.members[index];
    if !member.is_app() {
        return open_target(member, request, || {
            stopping.load(Ordering::Acquire) || cancelled.load(Ordering::Acquire)
        });
    }
    if let Some(item) = &request.items[index] {
        execute(
            member, item, &apartment, request, pending, stopping, cancelled,
        )
    } else {
        (State::Failed, "应用入口不可用，请重新选择应用")
    }
}

fn open_target(member: &Member, request: &Request, cancelled: impl Fn() -> bool) -> Outcome {
    use crate::core::direct_open::{folder_path, web_address};
    match &member.target {
        Target::Folder { path, .. } => {
            let Some(path) = folder_path(path).filter(|p| launch::ordinary_directory(p)) else {
                return (State::Failed, "目录不存在或不是本地普通目录，请检查后重试");
            };
            if cancelled() {
                return (State::Cancelled, "尚未打开的目录已取消");
            }
            match launch::shell_open_path(&path, request.owner, Some(&request.calls.folders)) {
                Ok(()) => (State::Submitted, "已请求打开目录"),
                Err(_) => (State::Failed, "无法打开目录，请检查权限后重试"),
            }
        }
        Target::Url { url, .. } => {
            let Some(url) = web_address(url) else {
                return (State::Failed, "网址无效");
            };
            if cancelled() {
                return (State::Cancelled, "尚未打开的网页已取消");
            }
            match launch::shell_open_url(&url, Some(&request.calls.urls)) {
                Ok(()) => (State::Submitted, "已请求打开网页"),
                Err(_) => (State::Failed, "无法打开网页，请检查默认浏览器"),
            }
        }
        _ => (State::Failed, "启动目标无效"),
    }
}

fn coordinate(
    request: Request,
    stopping: &AtomicBool,
    cancelled: &AtomicBool,
    progress: impl Fn(Report) + Sync,
    execute_elevated: impl FnOnce(&Request, &dyn Fn(usize, Outcome)),
    execute: impl Fn(&Request, usize) -> Outcome + Sync,
) -> Report {
    let report = Mutex::new(Report {
        calls: Default::default(),
        run_id: request.run_id,
        group_id: request.group.id.clone(),
        name: request.group.name.clone(),
        entries: request
            .group
            .members
            .iter()
            .zip(&request.ids)
            .map(|(member, id)| Entry {
                id: id.clone(),
                name: member.display_name.clone(),
                layout: None,
                state: State::Queued,
                message: "",
            })
            .collect(),
        dispatched: false,
        done: false,
        history_saved: true,
        whole_group: request.whole_group,
    });
    // Collect consent while Velo is in front, before normal apps can take focus.
    execute_elevated(&request, &|index, (state, message)| {
        update(&report, index, state, message, &progress);
    });
    let next = AtomicUsize::new(0);
    // All progress carries every member; replacing an older progress message
    // never loses a completed item. Only the coordinator sends the final event.
    std::thread::scope(|scope| {
        let mut workers = Vec::with_capacity(3);
        for _ in 0..request.group.members.len().min(3) {
            let request = &request;
            let report = &report;
            let next = &next;
            let progress = &progress;
            let execute = &execute;
            match std::thread::Builder::new()
                .name("velo-group-shell".into())
                .spawn_scoped(scope, move || {
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(member) = request.group.members.get(index) else {
                            break;
                        };
                        if member.launch_as_admin {
                            continue;
                        }
                        let outcome = if stopping.load(Ordering::Acquire)
                            || cancelled.load(Ordering::Acquire)
                        {
                            (State::Cancelled, "尚未启动的成员已取消")
                        } else {
                            update(report, index, State::Checking, "", progress);
                            execute(request, index)
                        };
                        update(report, index, outcome.0, outcome.1, progress);
                    }
                }) {
                Ok(worker) => workers.push(worker),
                Err(_) => break,
            }
        }
        // Join explicitly so failure to start a worker or a worker panic does
        // not strand the service's busy flag with an incomplete result.
        for worker in workers {
            if worker.join().is_err() {
                crate::diagnostic!("event=group_worker_failed");
            }
        }
    });
    let mut final_report = report
        .into_inner()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    for entry in &mut final_report.entries {
        if matches!(entry.state, State::Queued | State::Checking) {
            entry.state = State::Failed;
            entry.message = "启动任务未完成，请重新检查后重试";
        }
    }
    final_report.calls = crate::core::group_run::DispatchCounts {
        apps: request.calls.apps.into_inner(),
        folders: request.calls.folders.into_inner(),
        urls: request.calls.urls.into_inner(),
        brokers: request.calls.brokers.into_inner(),
    };
    final_report.dispatched = true;
    final_report.done = true;
    final_report
}

fn update(
    report: &Mutex<Report>,
    index: usize,
    state: State,
    message: &'static str,
    progress: &impl Fn(Report),
) {
    if let Ok(mut report) = report.lock() {
        report.entries[index].state = state;
        report.entries[index].message = message;
        // Serialize publication with mutation: an older worker cannot enqueue
        // an older complete snapshot after a newer worker has published one.
        progress(report.clone());
    }
}

fn run_elevated(
    request: &Request,
    pending: &Pending,
    stopping: &AtomicBool,
    cancelled: &AtomicBool,
    confirm: impl FnOnce(&str, Vec<String>) -> bool,
    update: &dyn Fn(usize, Outcome),
    dispatch: impl FnOnce(
        &shell::Apartment,
        isize,
        &[group_elevation::Target],
    ) -> Result<u32, group_elevation::Failure>,
) {
    if !request
        .group
        .members
        .iter()
        .any(|member| member.launch_as_admin)
    {
        return;
    }
    let mut entries = Vec::new();
    let mut targets = Vec::new();
    let apartment = shell::Apartment::new();
    for (index, member) in request.group.members.iter().enumerate() {
        if !member.launch_as_admin {
            continue;
        }
        if stopping.load(Ordering::Acquire) || cancelled.load(Ordering::Acquire) {
            update(index, (State::Cancelled, "尚未启动的成员已取消"));
            continue;
        }
        update(index, (State::Checking, ""));
        let (Ok(apartment), Some(item)) = (&apartment, &request.items[index]) else {
            update(index, (State::Failed, "应用入口不可用，请重新选择应用"));
            continue;
        };
        match prepare(
            member, item, apartment, request, pending, stopping, cancelled,
        ) {
            Ok(Prepared {
                key,
                target: Some((target, image)),
            }) => {
                entries.push((index, key, image));
                targets.push(target);
            }
            Err(outcome) => update(index, outcome),
            Ok(Prepared { key, target: None }) => {
                complete(pending, key, request.run_id, false, None);
                update(index, (State::Failed, "管理员启动目标不可用"));
            }
        }
    }
    let Ok(apartment) = apartment else { return };
    if targets.is_empty() {
        return;
    }
    let names = entries
        .iter()
        .zip(&targets)
        .map(|((index, _, _), target)| {
            format!(
                "{} · {}",
                request.group.members[*index].display_name,
                target.path.display()
            )
        })
        .collect();
    let cancelled_now = || stopping.load(Ordering::Acquire) || cancelled.load(Ordering::Acquire);
    let result = if !cancelled_now() && confirm(&request.group.name, names) && !cancelled_now() {
        dispatch(&apartment, request.owner, &targets)
    } else {
        Err(group_elevation::Failure::Cancelled)
    };
    use group_elevation::Failure;
    for (slot, (index, key, _image)) in entries.into_iter().enumerate() {
        let outcome = match result {
            Ok(mask) if mask & (1 << slot) != 0 => (State::Submitted, "已使用管理员权限启动"),
            Ok(_) => (
                State::Failed,
                "无法以管理员身份启动此应用，请检查目标路径和权限",
            ),
            Err(Failure::Cancelled) => (State::Cancelled, "已跳过管理员授权"),
            Err(Failure::InvalidRequest) => (State::Failed, "管理员启动请求超出限制或入口无效"),
            Err(Failure::Shell) => (State::Failed, "Windows 无法启动管理员权限助手"),
            Err(Failure::Broker) => (State::NeedsReview, "管理员启动结果未确认，请重新检查"),
        };
        // An interrupted broker may already have dispatched some of its jobs.
        // Keep those candidates within the normal duplicate protection window.
        let keep = matches!(outcome.0, State::Submitted | State::NeedsReview);
        complete(pending, key, request.run_id, keep, None);
        update(index, outcome);
    }
}

fn execute(
    member: &Member,
    item: &AppItem,
    apartment: &shell::Apartment,
    request: &Request,
    pending: &Pending,
    stopping: &AtomicBool,
    cancelled: &AtomicBool,
) -> Outcome {
    let prepared = match prepare(
        member, item, apartment, request, pending, stopping, cancelled,
    ) {
        Ok(prepared) => prepared,
        Err(outcome) => return outcome,
    };
    let key = prepared.key;
    if stopping.load(Ordering::Acquire) || cancelled.load(Ordering::Acquire) {
        complete(pending, key, request.run_id, false, None);
        return (State::Cancelled, "尚未启动的成员已取消");
    }
    match launch::execute_group(apartment, request.owner, item, &request.calls.apps) {
        Ok(process) => {
            // An indirect launch may return a handle to a bootstrapper. Only
            // the monitored executable's exit can end its grace period early.
            let process = process.filter(|process| processes::has_image(process, key.0));
            complete(pending, key, request.run_id, true, process);
            (State::Submitted, "")
        }
        Err(error) => {
            complete(pending, key, request.run_id, false, None);
            (State::Failed, error.message())
        }
    }
}

struct Prepared {
    key: PendingKey,
    target: Option<(group_elevation::Target, File)>,
}

fn elevation_target(
    item: &AppItem,
    resolved: &AppItem,
    arguments: &str,
) -> Result<(group_elevation::Target, File), Outcome> {
    if !supports_admin_launch(item) || !supports_admin_launch(resolved) {
        return Err((State::NeedsConfiguration, "管理员启动需要本地可执行程序"));
    }
    let path = Path::new(&resolved.exec_path).canonicalize().map_err(|_| {
        (
            State::NeedsConfiguration,
            "管理员启动目标不可读取，请重新选择",
        )
    })?;
    if generic_host(&path.to_string_lossy()) {
        return Err((State::NeedsConfiguration, "此程序入口不支持组合管理员启动"));
    }
    // Keep the checked image open through consent and dispatch, denying writes
    // and deletion. The broker independently verifies the image at its path.
    let (identity, image) = processes::protect_launch_image(&path).map_err(|_| {
        (
            State::NeedsConfiguration,
            "管理员启动目标不可读取，请重新选择",
        )
    })?;
    let configured_directory = if crate::core::indexer::extension(&item.path, "lnk") {
        &resolved.working_directory
    } else {
        &item.working_directory
    };
    let directory = if configured_directory.is_empty() {
        path.parent()
            .filter(|directory| directory.is_dir())
            .map(Path::to_path_buf)
    } else if Path::new(configured_directory).is_absolute() {
        Path::new(configured_directory)
            .canonicalize()
            .ok()
            .filter(|directory| directory.is_dir())
    } else {
        None
    }
    .ok_or((State::NeedsConfiguration, "管理员启动的工作目录不可用"))?;
    let target = group_elevation::Target {
        path,
        arguments: arguments.into(),
        directory,
        identity,
    };
    if !group_elevation::valid_target(&target) {
        return Err((State::NeedsConfiguration, "管理员启动的路径或参数无效"));
    }
    Ok((target, image))
}

fn complete(
    pending: &Pending,
    key: PendingKey,
    run_id: u64,
    keep: bool,
    process: Option<OwnedHandle>,
) {
    if let Ok(mut locks) = pending.lock() {
        if keep {
            locks.insert(
                key,
                Dispatch {
                    run_id,
                    since: Instant::now(),
                    process,
                },
            );
        } else {
            locks.remove(&key);
        }
    }
}

pub(super) fn checked_entry(
    item: &AppItem,
    apartment: &shell::Apartment,
) -> Result<AppItem, Outcome> {
    let Ok(mut resolved) = library::item(
        std::path::Path::new(&item.path),
        &mut shell::ShortcutResolver(apartment),
    ) else {
        return Err((State::Failed, "应用已移动或无法读取，请重新选择"));
    };
    // A shortcut can change after indexing. Do not check one program and then
    // execute a newly retargeted shortcut without an explicit user repair.
    let target = if item.exec_path.is_empty() {
        &item.path
    } else {
        &item.exec_path
    };
    if !crate::core::indexer::extension(&item.path, "lnk") {
        resolved.arguments.clone_from(&item.arguments);
    }
    if identity(&resolved.exec_path, &resolved.arguments) != identity(target, &item.arguments) {
        return Err((
            State::NeedsConfiguration,
            "快捷方式目标已变化，请重新选择应用",
        ));
    }
    Ok(resolved)
}

fn prepare(
    member: &Member,
    item: &AppItem,
    apartment: &shell::Apartment,
    request: &Request,
    pending: &Pending,
    stopping: &AtomicBool,
    cancelled: &AtomicBool,
) -> Result<Prepared, Outcome> {
    let resolved = checked_entry(item, apartment)?;
    let Some(program) = member.running_program(item) else {
        return Err((State::NeedsConfiguration, "请选择实际运行的主程序"));
    };
    let Ok(key) = processes::file_identity(&program) else {
        return Err((State::NeedsConfiguration, "运行程序不可读取，请重新选择"));
    };
    let key = (key, member.app_id.clone());
    let presence = processes::Snapshot::capture()
        .map_or(processes::Presence::Unknown, |snapshot| {
            snapshot.presence(&program)
        });
    let target = if member.launch_as_admin && presence != processes::Presence::Running {
        Some(elevation_target(item, &resolved, &resolved.arguments)?)
    } else {
        None
    };
    let Ok(mut locks) = pending.lock() else {
        return Err((State::NeedsReview, "启动状态不可用，请重启 Velo 后重试"));
    };
    if presence == processes::Presence::Running {
        if locks
            .get(&key)
            .is_some_and(|dispatch| dispatch.run_id != request.run_id)
        {
            locks.remove(&key);
        }
        return Err((State::AlreadyRunning, ""));
    }
    if locks
        .get(&key)
        .is_some_and(|dispatch| dispatch.blocks(request.run_id))
    {
        return Err((State::Pending, "请稍候，避免重复启动"));
    }
    if presence == processes::Presence::Unknown && request.force.as_deref() != Some(&member.app_id)
    {
        return Err((State::NeedsReview, "无法确认运行状态，可重新检查或仍然打开"));
    }
    if stopping.load(Ordering::Acquire) || cancelled.load(Ordering::Acquire) {
        return Err((State::Cancelled, "尚未启动的成员已取消"));
    }
    if !locks.contains_key(&key) && locks.len() >= 1024 {
        return Err((State::NeedsReview, "待确认启动记录过多，请重启 Velo 后重试"));
    }
    locks.insert(
        key.clone(),
        Dispatch {
            run_id: request.run_id,
            since: Instant::now(),
            process: None,
        },
    );
    Ok(Prepared { key, target })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::launch_groups::{Detection, RunningRule};

    fn request(count: usize) -> Request {
        Request {
            calls: Default::default(),
            group: Group {
                id: "group:test".into(),
                name: "合成组合".into(),
                members: (0..count)
                    .map(|i| Member {
                        app_id: format!("app-{i}"),
                        display_name: format!("应用 {i}"),
                        ..Member::default()
                    })
                    .collect(),
                ..Group::default()
            },
            ids: (0..count)
                .map(|i| EntryId::App(format!("app-{i}")))
                .collect(),
            items: vec![None; count],
            run_id: 7,
            owner: 0,
            force: None,
            whole_group: true,
        }
    }

    #[test]
    fn bounded_parallel_jobs_keep_every_partial_failure_and_a_complete_final_snapshot() {
        let active = AtomicUsize::new(0);
        let peak = AtomicUsize::new(0);
        let seen = Mutex::new(Vec::new());
        let events = Mutex::new(Vec::new());
        let report = coordinate(
            request(20),
            &AtomicBool::new(false),
            &AtomicBool::new(false),
            |report| events.lock().unwrap().push(report),
            |_, _| {},
            |_, index| {
                let current = active.fetch_add(1, Ordering::AcqRel) + 1;
                peak.fetch_max(current, Ordering::Relaxed);
                std::thread::sleep(Duration::from_millis(2));
                seen.lock().unwrap().push(index);
                active.fetch_sub(1, Ordering::AcqRel);
                if index == 1 {
                    (State::Failed, "synthetic failure")
                } else {
                    (State::Submitted, "")
                }
            },
        );
        assert_eq!(report.entries.len(), 20);
        assert!(report.done);
        assert_eq!(report.entries[1].state, State::Failed);
        assert_eq!(
            report
                .entries
                .iter()
                .filter(|entry| entry.state == State::Submitted)
                .count(),
            19
        );
        assert!(peak.load(Ordering::Relaxed) <= 3);
        let mut indices = seen.into_inner().unwrap();
        indices.sort();
        assert_eq!(indices, (0..20).collect::<Vec<_>>());
        let events = events.into_inner().unwrap();
        assert!(
            events
                .iter()
                .all(|report| report.entries.len() == 20 && !report.done)
        );
        assert!(
            events
                .last()
                .unwrap()
                .entries
                .iter()
                .all(|entry| !matches!(entry.state, State::Queued | State::Checking))
        );
        assert_eq!(report.retry_ids(), vec![EntryId::App("app-1".into())]);
    }

    #[test]
    fn cancellation_skips_queued_jobs_and_does_not_undo_already_dispatched_members() {
        let cancelled = AtomicBool::new(false);
        let report = coordinate(
            request(20),
            &AtomicBool::new(false),
            &cancelled,
            |_| {},
            |_, _| {},
            |_, _| {
                cancelled.store(true, Ordering::Release);
                (State::Submitted, "")
            },
        );
        let submitted = report
            .entries
            .iter()
            .filter(|entry| entry.state == State::Submitted)
            .count();
        assert!((1..=3).contains(&submitted));
        assert_eq!(
            report
                .entries
                .iter()
                .filter(|entry| entry.state == State::Cancelled)
                .count(),
            20 - submitted
        );
        let report = coordinate(
            request(3),
            &AtomicBool::new(true),
            &AtomicBool::new(false),
            |_| {},
            |_, _| {},
            |_, _| panic!("stopping must never dispatch"),
        );
        assert!(
            report
                .entries
                .iter()
                .all(|entry| entry.state == State::Cancelled)
        );
    }

    fn elevation_request(directory: &Path) -> Request {
        let apartment = shell::Apartment::new().unwrap();
        let mut request = request(3);
        let mut resolver = shell::ShortcutResolver(&apartment);
        for (index, name) in ["first-admin.exe", "second-admin.exe"]
            .into_iter()
            .enumerate()
        {
            let path = directory.join(name);
            std::fs::write(&path, b"synthetic; must never be executed").unwrap();
            let item = library::item(&path, &mut resolver).unwrap();
            request.group.members[index] = Member::from_app(&item).unwrap();
            request.group.members[index].launch_as_admin = true;
            request.items[index] = Some(item);
        }
        let running = library::item(&std::env::current_exe().unwrap(), &mut resolver).unwrap();
        request.group.members[2] = Member::from_app(&running).unwrap();
        request.items[2] = Some(running);
        request
    }

    #[test]
    fn wl05_incomplete_batch_preserves_known_success_and_blocks_resubmission() {
        use super::super::group_layout::{Cancellation, batch::Batch};
        let dir = tempfile::tempdir().unwrap();
        let request = elevation_request(dir.path());
        let items = request
            .items
            .into_iter()
            .flatten()
            .map(|item| (item.id.clone(), item))
            .collect();
        let sta = shell::Apartment::new().unwrap();
        let cancel = Cancellation::new().unwrap();
        let batch = Batch {
            group: &request.group,
            items: &items,
            apartment: &sta,
            cancel: &cancel,
            owner: 0,
            run_id: 90,
        };
        let pending = Pending::default();
        let id = request.group.members[0].app_id.clone();
        let (report, launches) = layout::dispatch(
            &batch,
            &pending,
            |_| {},
            |targets, _| {
                assert_eq!(targets.len(), 2);
                Ok(vec![(id.clone(), true)])
            },
        );
        assert_eq!(report.entries[0].state, State::Submitted);
        assert_eq!(report.entries[1].state, State::NeedsReview);
        assert_eq!(report.entries[2].state, State::AlreadyRunning);
        assert!(launches.contains_key(&id));
        assert!(!launches.contains_key(&request.group.members[1].app_id));
        let next = Batch {
            run_id: 91,
            ..batch
        };
        let (report, _) = layout::dispatch(
            &next,
            &pending,
            |_| {},
            |targets, _| {
                assert!(targets.is_empty());
                Ok(Vec::new())
            },
        );
        assert!(
            report.entries[..2]
                .iter()
                .all(|e| e.state == State::Pending)
        );
        assert_eq!(report.calls.apps, 0);
    }

    #[test]
    fn declining_the_single_elevation_prompt_skips_only_its_members() {
        let directory = tempfile::tempdir().unwrap();
        let request = elevation_request(directory.path());
        let pending = Mutex::new(BTreeMap::new());
        let stopped = AtomicBool::new(false);
        let mut prompted = false;
        let report = run(
            request,
            &pending,
            &stopped,
            &stopped,
            |_| {},
            |name, members| {
                assert_eq!(name, "合成组合");
                assert_eq!(members.len(), 2);
                assert!(members[0].ends_with("first-admin.exe"));
                assert!(members[1].ends_with("second-admin.exe"));
                prompted = true;
                false
            },
        );
        assert!(prompted);
        assert_eq!(report.entries[0].state, State::Cancelled);
        assert_eq!(report.entries[1].state, State::Cancelled);
        assert_eq!(report.entries[2].state, State::AlreadyRunning);
        assert!(pending.lock().unwrap().is_empty());
    }

    #[test]
    fn one_approved_dispatch_maps_results_to_their_group_members() {
        let directory = tempfile::tempdir().unwrap();
        let request = elevation_request(directory.path());
        let pending = Mutex::new(BTreeMap::new());
        let stopped = AtomicBool::new(false);
        let outcomes = Mutex::new([State::Queued; 3]);
        run_elevated(
            &request,
            &pending,
            &stopped,
            &stopped,
            |_, members| members.len() == 2,
            &|index, (state, _)| outcomes.lock().unwrap()[index] = state,
            |_, _, targets| {
                assert!(targets[0].path.ends_with("first-admin.exe"));
                assert!(targets[1].path.ends_with("second-admin.exe"));
                assert!(
                    std::fs::OpenOptions::new()
                        .write(true)
                        .open(&targets[0].path)
                        .is_err()
                );
                Ok(0b10)
            },
        );
        assert_eq!(
            outcomes.into_inner().unwrap(),
            [State::Failed, State::Submitted, State::Queued]
        );
        assert_eq!(pending.lock().unwrap().len(), 1);
    }

    #[test]
    fn cancelled_broker_is_one_batch_and_does_not_downgrade_or_block_ordinary_rows() {
        let directory = tempfile::tempdir().unwrap();
        let request = elevation_request(directory.path());
        let pending = Mutex::new(BTreeMap::new());
        let stopped = AtomicBool::new(false);
        let mut batches = 0;
        let report = coordinate(
            request,
            &stopped,
            &stopped,
            |_| {},
            |req, update| {
                run_elevated(
                    req,
                    &pending,
                    &stopped,
                    &stopped,
                    |_, names| names.len() == 2,
                    update,
                    |_, _, targets| {
                        assert_eq!(targets.len(), 2);
                        batches += 1;
                        Err(group_elevation::Failure::Cancelled)
                    },
                );
            },
            |_, index| {
                assert_eq!(index, 2);
                (State::Submitted, "")
            },
        );
        assert_eq!(batches, 1);
        assert_eq!(
            report.entries.iter().map(|e| e.state).collect::<Vec<_>>(),
            [State::Cancelled, State::Cancelled, State::Submitted]
        );
        assert!(pending.lock().unwrap().is_empty());
    }

    #[test]
    fn folder_recovery_checks_real_directory_before_dispatch_and_honors_late_cancel() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("missing");
        let member = Member {
            target: Target::Folder {
                member_id: "f".into(),
                path: path.to_string_lossy().into_owned(),
            },
            ..Member::default()
        };
        let req = request(1);
        assert_eq!(open_target(&member, &req, || false).0, State::Failed);
        std::fs::write(&path, b"not a directory").unwrap();
        assert_eq!(open_target(&member, &req, || false).0, State::Failed);
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert_eq!(open_target(&member, &req, || true).0, State::Cancelled);
        assert_eq!(req.calls.folders.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn only_the_current_batch_or_recent_dispatch_blocks_a_confirmed_absence() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("synthetic-not-executable.exe");
        std::fs::write(&path, b"never execute this synthetic file").unwrap();
        let apartment = shell::Apartment::new().unwrap();
        let item = library::item(&path, &mut shell::ShortcutResolver(&apartment)).unwrap();
        let member = Member::from_app(&item).unwrap();
        let key = (processes::file_identity(&path).unwrap(), item.id.clone());
        let request = request(0);
        let pending = Mutex::new(BTreeMap::from([(
            key.clone(),
            Dispatch {
                run_id: request.run_id - 1,
                since: Instant::now(),
                process: None,
            },
        )]));
        let stopped = AtomicBool::new(false);
        let cancelled = AtomicBool::new(true);
        assert_eq!(
            execute(
                &member, &item, &apartment, &request, &pending, &stopped, &cancelled
            )
            .0,
            State::Pending
        );
        pending.lock().unwrap().get_mut(&key).unwrap().since = Instant::now() - STARTUP_GRACE;
        assert_eq!(
            execute(
                &member, &item, &apartment, &request, &pending, &stopped, &cancelled
            )
            .0,
            State::Cancelled
        );
        pending.lock().unwrap().get_mut(&key).unwrap().run_id = request.run_id;
        assert_eq!(
            execute(
                &member, &item, &apartment, &request, &pending, &stopped, &cancelled
            )
            .0,
            State::Pending
        );
    }

    #[test]
    fn a_running_host_does_not_prove_a_parameterized_entry_without_a_rule() {
        let executable = std::env::current_exe().unwrap();
        let apartment = shell::Apartment::new().unwrap();
        let mut item =
            library::item(&executable, &mut shell::ShortcutResolver(&apartment)).unwrap();
        item.arguments = "--synthetic-profile".into();
        item.id = identity(&item.exec_path, &item.arguments);
        let mut member = Member::from_app(&item).unwrap();
        let request = request(0);
        let pending = Mutex::new(BTreeMap::new());
        let stopped = AtomicBool::new(false);
        assert_eq!(
            execute(
                &member, &item, &apartment, &request, &pending, &stopped, &stopped
            )
            .0,
            State::NeedsConfiguration
        );
        member.running_rule = RunningRule {
            kind: Detection::Executable,
            path: item.exec_path.clone(),
            ..RunningRule::default()
        };
        assert_eq!(
            execute(
                &member, &item, &apartment, &request, &pending, &stopped, &stopped
            )
            .0,
            State::AlreadyRunning
        );
        assert!(pending.lock().unwrap().is_empty());
    }
}
