use super::*;
use crate::core::launch_groups::{Detection, Member, Target, layout_tests::layout};
use std::fs;

fn fixture() -> Group {
    Group {
        id: "group:wl06".into(),
        name: "WL06".into(),
        members: ["a", "b", "c"]
            .map(|id| Member {
                app_id: id.into(),
                display_name: id.into(),
                ..Member::default()
            })
            .into(),
        layout: Some(layout(&["a", "b"])),
        ..Group::default()
    }
}

#[test]
fn wl06_restore_has_no_launch_history_and_only_complete_success_hides() {
    let mut group = fixture();
    let mut report = restore_report(&group, 1);
    assert_eq!(report.entries.len(), 2);
    assert!(
        report
            .entries
            .iter()
            .all(|e| e.state == MemberState::NotRequested)
    );
    let restored = || {
        Ok([
            ("a".into(), Placement::Restored),
            ("b".into(), Placement::Restored),
        ]
        .into())
    };
    complete(&mut report, restored());
    assert!(!report.hide_after_restore());
    assert_eq!(report.history_ids().count(), 0);
    assert!(report.retry_ids().is_empty());
    report.whole_group = true;
    report.dispatched = true;
    report.entries.push(Entry {
        id: EntryId::App("c".into()),
        name: "c".into(),
        state: MemberState::AlreadyRunning,
        message: "",
        layout: None,
    });
    for e in &mut report.entries {
        e.state = MemberState::AlreadyRunning;
    }
    mark_waiting(&mut report, &group);
    assert_eq!(report.layout_counts(), (0, 2));
    assert!(!report.hide_after_restore());
    complete(&mut report, restored());
    assert!(report.hide_after_restore());
    assert_eq!(report.layout_counts(), (2, 2));
    for outcome in [
        Placement::MonitorFallback,
        Placement::Skipped(windows_layout::Skip::MultipleCandidates),
        Placement::WriteFailed,
    ] {
        mark_waiting(&mut report, &group);
        complete(
            &mut report,
            Ok([("a".into(), outcome), ("b".into(), Placement::Restored)].into()),
        );
        assert!(!report.hide_after_restore());
        assert!(report.retry_ids().is_empty());
    }
    group.layout.as_mut().unwrap().move_existing = false;
    mark_waiting(&mut report, &group);
    complete(&mut report, restored());
    assert!(!report.hide_after_restore());
    assert_eq!(report.layout_counts(), (0, 2));
}

fn wait(runtime: &Runtime, accept: impl Fn(&Event) -> bool) -> Event {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        for event in runtime.drain() {
            if accept(&event) {
                return event;
            }
            assert!(
                !matches!(event,Event::GroupRun(ref r) if r.done),
                "unexpected final report"
            );
            assert!(!matches!(event, Event::GroupElevationPrompt { .. }));
        }
        assert!(Instant::now() < until, "service event timeout");
        std::thread::park_timeout(Duration::from_millis(10));
    }
}

#[test]
fn wl06_nested_and_disabled_skip_native_work_and_stale_receipts_cannot_unlock() {
    let dir = tempfile::tempdir().unwrap();
    let child = fixture();
    let mut disabled = child.clone();
    disabled.id = "group:disabled".into();
    disabled.name = "disabled".into();
    disabled.layout.as_mut().unwrap().enabled = false;
    let mut parent = fixture();
    parent.id = "group:parent".into();
    parent.name = "parent".into();
    parent.layout = None;
    parent.members = vec![
        Member {
            target: Target::SubGroup {
                group_id: child.id.clone(),
            },
            ..Member::default()
        },
        child.members[0].clone(),
    ];
    let groups = launch_groups::open(dir.path()).unwrap();
    groups
        .update(|g| {
            g.with_group(child.clone())?
                .with_group(disabled.clone())?
                .with_group(parent.clone())
        })
        .unwrap();
    let runtime = Runtime::start(dir.path(), || {}).unwrap();
    wait(&runtime, |e| matches!(e, Event::Snapshot(_)));
    let blocked = Err(LayoutRequestError::Ineligible(
        EligibilityReason::ContainsSubGroup,
    ));
    assert_eq!(runtime.capture_group(parent.clone(), 0), blocked);
    assert_eq!(runtime.restore_group(parent.clone(), 0), blocked);
    for group in [&parent, &disabled] {
        let id = runtime.launch_group(group.id.clone(), None, 0).unwrap();
        assert!(runtime.launch_group(group.id.clone(), None, 0).is_none());
        assert_eq!(
            runtime.capture_group(child.clone(), 0),
            Err(LayoutRequestError::Busy)
        );
        let Event::GroupRun(r) = wait(&runtime, |e| matches!(e,Event::GroupRun(r) if r.done))
        else {
            unreachable!()
        };
        assert_eq!(r.run_id, id);
        assert_eq!(r.calls, Default::default());
        assert_eq!(r.layout_counts(), (0, 0));
        assert!(runtime.shared.layout_cancel.lock().unwrap().is_none());
        let active = runtime.begin_group().unwrap();
        runtime.shared.event(Event::GroupRun(r));
        runtime.shared.finish_group(id);
        assert!(
            runtime
                .drain()
                .iter()
                .all(|e| !matches!(e, Event::GroupRun(_)))
        );
        assert_eq!(runtime.shared.group_busy.load(Ordering::Acquire), active);
        runtime.shared.finish_group(active);
    }
}

#[test]
fn wl06_final_receipt_cannot_release_an_unrelated_action_or_replace_a_newer_result() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::start(dir.path(), || {}).unwrap();
    let id = runtime.begin_group().unwrap();
    let mut report = restore_report(&fixture(), id);
    let stale = report.clone();
    complete(&mut report, Err(RestoreError::Cancelled));
    runtime.shared.action_busy.store(true, Ordering::Release);
    runtime.shared.event(Event::GroupRun(Box::new(report)));
    runtime.shared.event(Event::GroupRun(Box::new(stale)));
    let reports: Vec<_> = runtime
        .drain()
        .into_iter()
        .filter_map(|event| match event {
            Event::GroupRun(report) => Some(report),
            _ => None,
        })
        .collect();
    assert_eq!(reports.len(), 1);
    assert!(
        reports[0].done
            && reports[0]
                .entries
                .iter()
                .all(|e| e.layout == Some(Status::Cancelled))
    );
    assert_eq!(runtime.shared.group_busy.load(Ordering::Acquire), 0);
    assert!(!runtime.open_file(String::new(), 1, false, 0));
}

struct Helpers(tempfile::TempDir);
impl Drop for Helpers {
    fn drop(&mut self) {
        let root = self.0.path();
        fs::write(root.join("stop"), []).unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        for name in ["slow", "other", "timeout"] {
            let path = root.join(format!("wl06-{name}.exe"));
            while path.exists() && fs::remove_file(&path).is_err() && Instant::now() < until {
                std::thread::park_timeout(Duration::from_millis(25));
            }
        }
    }
}

#[test]
#[ignore = "interactive desktop with wl01_test_window, isolated copies only"]
fn wl06_dispatch_history_actions_and_cancellation() {
    let sta = shell::Apartment::new().unwrap();
    let helper = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("examples/wl01_test_window.exe");
    let tasks = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/tasks");
    fs::create_dir_all(&tasks).unwrap();
    let dir = Helpers(
        tempfile::Builder::new()
            .prefix("wl06-")
            .tempdir_in(tasks)
            .unwrap(),
    );
    let root = dir.0.path();
    let [slow, other, timeout] = ["slow","other","timeout"].map(|name| {
        let path = root.join(format!("wl06-{name}.exe"));
        fs::copy(&helper, &path).unwrap();
        let mut item = library::item(&path, &mut shell::ShortcutResolver(&sta)).unwrap();
        let delay = if name == "timeout" { 28000 } else { 4000 };
        item.arguments = format!(
            r#"--instance-id=wl06-{}-{name} "--data-dir={}" --max-life-ms 35000 --stop-file "{}" --splash-ms {delay}"#,
            std::process::id(), root.display(), root.join("stop").display()
        );
        item.id = crate::core::model::identity(&item.path, &item.arguments);
        item
    });
    let tracked = |app: &AppItem| {
        let mut member = Member::from_app(app).unwrap();
        member.running_rule.kind = Detection::Executable;
        member.running_rule.path = app.path.clone();
        member
    };
    let mut group = fixture();
    group.members = vec![tracked(&slow), group.members.pop().unwrap()];
    group.layout = Some(layout(&[&slow.id]));
    let mut timed = Group {
        id: "group:timed".into(),
        name: "timed".into(),
        members: vec![tracked(&timeout), tracked(&slow)],
        layout: Some(layout(&[&timeout.id])),
        ..Group::default()
    };
    DataStore::open(root)
        .unwrap()
        .library
        .update(|old| {
            let mut next = old.clone();
            next.applications = Some(vec![slow.clone(), other.clone(), timeout.clone()]);
            Ok(next)
        })
        .unwrap();
    launch_groups::open(root)
        .unwrap()
        .update(|g| g.with_group(group.clone())?.with_group(timed.clone()))
        .unwrap();
    let keys = hotkey::Service::start(|_| {}).unwrap();
    let options = Options {
        hotkey: keys.client(),
        double_tap: crate::platform::windows::double_tap::Client::new(|_| {}),
        startup: None,
        identity: Identity::resolve(
            Some(format!("wl06-{}", std::process::id())),
            Some(root.into()),
        )
        .unwrap(),
    };
    let runtime = Runtime::start_with_options(root, Some(options), || {}).unwrap();
    wait(&runtime, |e| matches!(e, Event::Snapshot(_)));
    let id = runtime.launch_group(group.id.clone(), None, 0).unwrap();
    let Event::GroupRun(progress) =
        wait(&runtime, |e| matches!(e,Event::GroupRun(r) if r.dispatched))
    else {
        unreachable!()
    };
    assert!(
        progress.has_submissions() && progress.history_saved && !progress.done,
        "{:?}",
        progress
            .entries
            .iter()
            .map(|e| (e.state, e.layout))
            .collect::<Vec<_>>()
    );
    let check_history = || {
        let history = DataStore::open(root).unwrap().history.snapshot().unwrap();
        assert_eq!(history.0[&slow.id].launch_count, 1);
        assert_eq!(history.0[&group.id].launch_count, 1);
    };
    check_history();
    assert_eq!(
        runtime.restore_group(group.clone(), 0),
        Err(LayoutRequestError::Busy)
    );
    assert_eq!(
        runtime.capture_group(group.clone(), 0),
        Err(LayoutRequestError::Busy)
    );
    assert!(runtime.launch_group(group.id.clone(), None, 0).is_none());
    let start = Instant::now();
    assert!(runtime.launch(other.id.clone(), String::new(), Action::Launch, 0));
    wait(&runtime, |e| {
        matches!(
            e,
            Event::Launched {
                result: LaunchOutcome::Submitted,
                ..
            }
        )
    });
    let app = start.elapsed();
    assert!(runtime.open_file(
        root.join("absent").to_string_lossy().into_owned(),
        1,
        false,
        0
    ));
    wait(&runtime, |e| {
        matches!(e, Event::FileOpened { result: Err(_), .. })
    });
    let file = start.elapsed();
    let generation = Generation::default();
    let ticket = generation.ticket();
    generation.advance();
    assert!(runtime.open_direct(
        DirectTarget::Url("https://example.invalid/".into()),
        ticket,
        0
    ));
    wait(&runtime, |e| {
        matches!(e, Event::DirectOpened { result: Err(_), .. })
    });
    assert!(runtime.open_direct(
        DirectTarget::Folder(root.join("absent").to_string_lossy().into_owned()),
        generation.ticket(),
        0
    ));
    wait(&runtime, |e| {
        matches!(e, Event::DirectOpened { result: Err(_), .. })
    });
    let mut config = runtime
        .shared
        .snapshot()
        .unwrap()
        .unwrap()
        .config
        .as_ref()
        .clone();
    config.auto_check_updates = false;
    config.hotkey = "Ctrl+Alt+Shift+F21".into();
    assert!(runtime.manage(Manage::Save(Box::new(config))));
    wait(&runtime, |e| {
        matches!(e, Event::Managed { result: Ok(_), .. })
    });
    println!(
        "WL06 cumulative launch {app:?}, missing file {file:?}, expired URL + missing directory + save {:?}",
        start.elapsed()
    );
    assert!(start.elapsed() < Duration::from_secs(4));
    runtime.cancel_group();
    let Event::GroupRun(done) = wait(&runtime, |e| matches!(e,Event::GroupRun(r) if r.done)) else {
        unreachable!()
    };
    assert_eq!(done.run_id, id);
    assert_eq!(done.entries[0].layout, Some(Status::Cancelled));
    assert_eq!(done.retry_ids(), [EntryId::App("c".into())]);
    check_history();
    let capture = runtime.capture_group(group.clone(), 0).unwrap();
    wait(
        &runtime,
        |e| matches!(e,Event::GroupCaptured{run_id,result:Ok(_)} if *run_id==capture),
    );
    let retry = Retry {
        run_id: id,
        only: done.retry_ids(),
        force: None,
    };
    runtime
        .launch_group(group.id.clone(), Some(retry), 0)
        .unwrap();
    let Event::GroupRun(retried) = wait(&runtime, |e| matches!(e,Event::GroupRun(r) if r.done))
    else {
        unreachable!()
    };
    assert_eq!(retried.retry_ids(), done.retry_ids());
    assert_eq!(retried.layout_counts(), (0, 0));
    check_history();

    let restore = runtime.restore_group(group.clone(), 0).unwrap();
    let Event::GroupRun(only) = wait(&runtime, |e| matches!(e,Event::GroupRun(r) if r.done)) else {
        unreachable!()
    };
    assert_eq!(only.run_id, restore);
    assert_eq!(only.calls, Default::default());
    assert!(only.retry_ids().is_empty());
    check_history();

    // A fresh submission waits the full deadline, unlike an already running process.
    let round = runtime.launch_group(timed.id.clone(), None, 0).unwrap();
    wait(
        &runtime,
        |e| matches!(e,Event::GroupRun(r) if r.run_id==round && r.dispatched && !r.done),
    );
    let start = Instant::now();
    let mut actions = 0;
    loop {
        assert!(start.elapsed() < Duration::from_secs(14));
        assert!(runtime.open_file(String::new(), actions, false, 0));
        actions += 1;
        let mut received = false;
        let mut finished = false;
        while !received {
            for event in runtime.drain() {
                match event {
                    Event::FileOpened { .. } => received = true,
                    Event::GroupRun(r) if r.done => {
                        assert_eq!(r.run_id, round);
                        assert!(!finished);
                        finished = true;
                    }
                    _ => {}
                }
            }
            assert!(start.elapsed() < Duration::from_secs(14));
            std::thread::park_timeout(Duration::from_millis(10));
        }
        if finished {
            break;
        }
        std::thread::park_timeout(Duration::from_millis(200));
    }
    println!("WL06 {actions} file requests over {:?}", start.elapsed());
    assert!(start.elapsed() >= Duration::from_secs(9) && actions > 30);
    let history = DataStore::open(root).unwrap().history.snapshot().unwrap();
    assert_eq!(history.0[&slow.id].launch_count, 1);
    assert_eq!(history.0[&timed.id].launch_count, 1);
    assert_eq!(history.0[&timeout.id].launch_count, 1);
    check_history();

    // Both windows now exist. Capture their actual positions on this desktop.
    timed.members = vec![tracked(&slow), tracked(&other)];
    timed.layout = None;
    let capture = runtime.capture_group(timed.clone(), 0).unwrap();
    let Event::GroupCaptured {
        result: Ok(captured),
        ..
    } = wait(
        &runtime,
        |e| matches!(e,Event::GroupCaptured{run_id,..} if *run_id==capture),
    )
    else {
        unreachable!()
    };
    assert_eq!(captured.windows.len(), 2);
    let mut saved = layout(&[&slow.id, &other.id]);
    saved.windows = captured.windows;
    saved.restore_z_order = false;
    timed.layout = Some(saved);
    let base = runtime.group_snapshot().unwrap();
    let key = timed.id.clone();
    assert!(runtime.save_group(1, timed, base));
    wait(&runtime, |e| {
        matches!(e, Event::GroupSaved { result: Ok(_), .. })
    });
    let all = runtime.launch_group(key, None, 0).unwrap();
    let Event::GroupRun(r) = wait(&runtime, |e| matches!(e,Event::GroupRun(r) if r.done)) else {
        unreachable!()
    };
    assert_eq!(r.run_id, all);
    assert_eq!(r.calls, Default::default());
    assert!(
        r.hide_after_restore(),
        "{:?}",
        r.entries
            .iter()
            .map(|e| (e.state, e.layout))
            .collect::<Vec<_>>()
    );
    check_history();
}
