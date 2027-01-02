use super::*;
use crate::core::group_layout::{RelativeBp, ShowState, WindowLayout};
use crate::core::group_run::State;
use crate::core::launch_groups::{Detection, Target};
use crate::platform::windows::processes;
use elevation::session::tests::connect_plan;
use std::{fs, path::Path, time::Duration};

#[test]
fn cancellation_interrupts_the_dispatch_sta_before_consent() {
    let cancel = Cancellation::new().unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(25));
            cancel.cancel().unwrap();
        });
        assert_eq!(
            cancel.wait(Instant::now() + Duration::from_secs(2)),
            Err(RestoreError::Cancelled)
        );
    });
}

fn group() -> Group {
    let mut group = Group::default();
    let mut windows = Vec::new();
    for (index, id) in ["high", "ordinary"].into_iter().enumerate() {
        group.members.push(Member {
            app_id: id.into(),
            display_name: id.into(),
            launch_as_admin: index == 0,
            ..Default::default()
        });
        windows.push(WindowPlacementRecord {
            app_id: id.into(),
            monitor_key: "isolated".into(),
            primary: true,
            work_px: RectPx(0, 0, 1600, 900),
            dpi: 96,
            normal_px: RectPx(160, 90, 800, 450),
            relative_bp: RelativeBp(1000 + index as i32 * 1000, 1000, 5000, 5000),
            z_rank: index,
            show: ShowState::Normal,
            unknown: Default::default(),
        });
    }
    group.layout = Some(WindowLayout {
        enabled: true,
        move_existing: true,
        restore_z_order: true,
        windows,
        unknown: Default::default(),
    });
    group
}

fn fixture() -> Frozen {
    let path = std::env::current_exe().unwrap().canonicalize().unwrap();
    let identity = processes::file_identity(&path).unwrap();
    Frozen {
        images: group()
            .members
            .into_iter()
            .map(|m| {
                (
                    m.app_id,
                    Image {
                        path: path.clone(),
                        identity,
                        restricted: m.launch_as_admin,
                    },
                )
            })
            .collect(),
        skipped: BTreeMap::new(),
    }
}

#[test]
fn wl05_read_only_modes_and_granted_ids_are_enforced_in_the_child() {
    let sta = shell::Apartment::new().unwrap();
    let cancel = Cancellation::new().unwrap();
    let group = group();
    let frozen = fixture();
    let requests = frozen.requests(&group, Kind::Capture, &BTreeMap::new());
    assert_eq!(requests.len(), 1);
    assert!(requests[0].read_only && requests[0].launch.is_none());
    for (kind, step) in [
        (Kind::Capture, Step::Position(["high".into()].into())),
        (Kind::Only, Step::Submit),
        (Kind::Only, Step::Position(["ordinary".into()].into())),
        (Kind::Only, Step::Position(["extra".into()].into())),
        (
            Kind::Full,
            Step::Order([("ordinary".into(), [0; 32])].into()),
        ),
    ] {
        let mut broker = Broker::new(frozen.plan(&group, kind, BTreeMap::new()), &sta).unwrap();
        assert!(matches!(
            broker.apply(step, &sta, &cancel),
            Err(Failure::InvalidRequest)
        ));
    }
    for kind in [Kind::Capture, Kind::Only, Kind::Full] {
        let image = &frozen.images["ordinary"];
        let target = elevation::Target {
            path: image.path.clone(),
            identity: image.identity,
            arguments: String::new(),
            directory: image.path.parent().unwrap().into(),
        };
        let plan = frozen.plan(&group, kind, [("ordinary".into(), target)].into());
        assert!(Broker::new(plan, &sta).is_err());
    }
}

#[test]
fn wl05_decline_and_nested_groups_never_start_a_session() {
    let sta = shell::Apartment::new().unwrap();
    let cancel = Cancellation::new().unwrap();
    let mut group = group();
    let items = BTreeMap::new();
    let calls = AtomicUsize::new(0);
    for mode in [
        LayoutMode::Capture,
        LayoutMode::RestoreOnly,
        LayoutMode::FullLaunch,
    ] {
        let b = Batch {
            group: &group,
            items: &items,
            apartment: &sta,
            cancel: &cancel,
            owner: 0,
            run_id: 3,
        };
        let frozen = fixture();
        assert!(matches!(
            b.authorize(
                &frozen,
                Kind::Only,
                BTreeMap::new(),
                &calls,
                |_| false,
                || panic!()
            ),
            Err(Failure::Cancelled)
        ));
        let allowed = frozen.allowed(&denied(Failure::Cancelled));
        assert_eq!(allowed.keys().collect::<Vec<_>>(), ["ordinary"]);
        let mut nested = group.clone();
        nested.members.push(Member {
            target: Target::SubGroup {
                group_id: "child".into(),
            },
            ..Default::default()
        });
        let nested = Batch {
            group: &nested,
            ..b
        };
        assert!(matches!(
            nested.freeze(mode),
            Err(RestoreError::Ineligible(
                EligibilityReason::ContainsSubGroup
            ))
        ));
    }
    group.members[0].launch_as_admin = false;
    let b = Batch {
        group: &group,
        items: &items,
        apartment: &sta,
        cancel: &cancel,
        owner: 0,
        run_id: 4,
    };
    let mut frozen = fixture();
    frozen.images.get_mut("high").unwrap().restricted = false;
    assert!(matches!(
        b.authorize(
            &frozen,
            Kind::Capture,
            BTreeMap::new(),
            &calls,
            |_| panic!(),
            || panic!()
        ),
        Ok((Session::Local, _))
    ));
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}

struct Helpers(tempfile::TempDir);
impl Drop for Helpers {
    fn drop(&mut self) {
        let root = self.0.path();
        fs::write(root.join("stop"), []).unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        for id in ["high", "ordinary"] {
            let path = root.join(format!("wl05-{id}.exe"));
            while path.exists() && fs::remove_file(&path).is_err() && Instant::now() < until {
                std::thread::park_timeout(Duration::from_millis(25));
            }
        }
    }
}

#[test]
#[ignore = "requires interactive desktop and wl01_test_window, no UAC"]
fn wl05_controlled_staged_dispatch_order_capture_and_replay() {
    let sta = shell::Apartment::new().unwrap();
    let cancel = Cancellation::new().unwrap();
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
            .prefix("wl05-")
            .tempdir_in(tasks)
            .unwrap(),
    );
    let mut group = group();
    let mut items = BTreeMap::new();
    for m in &mut group.members {
        let root = dir.0.path();
        let path = root.join(format!("wl05-{}.exe", m.app_id));
        fs::copy(&helper, &path).unwrap();
        let mut item =
            crate::core::library::item(&path, &mut shell::ShortcutResolver(&sta)).unwrap();
        item.id = m.app_id.clone();
        item.arguments = format!(
            r#"--instance-id=wl05-{}-{} "--data-dir={}" --max-life-ms 30000 --stop-file "{}" --splash-ms 1200"#,
            std::process::id(),
            m.app_id,
            root.display(),
            root.join("stop").display()
        );
        m.running_rule.kind = Detection::Executable;
        m.running_rule.path = item.path.clone();
        items.insert(m.app_id.clone(), item);
    }
    let batch = Batch {
        group: &group,
        items: &items,
        apartment: &sta,
        cancel: &cancel,
        owner: 0,
        run_id: 42,
    };
    let frozen = batch.freeze(LayoutMode::FullLaunch).unwrap();
    let before = baseline(&group, |id| items.get(id), &sta, &cancel).unwrap();
    let mut session = Session::Local;
    let start = Instant::now();
    let (report, launches) = group_launch::layout::dispatch(
        &batch,
        &Default::default(),
        |_| {},
        |targets, _| {
            assert_eq!(targets.keys().collect::<Vec<_>>(), ["high"]);
            let mut client = connect_plan(frozen.plan(&group, Kind::Full, targets), &cancel);
            client.send(Step::Submit, &cancel)?;
            let Reply::Submitted(rows) = client.receive(&cancel)? else {
                panic!()
            };
            session = Session::Remote(client);
            Ok(rows)
        },
    );
    let finished = Instant::now();
    assert!(report.entries.iter().all(|e| e.state == State::Submitted));
    assert_eq!(report.calls.apps, 1);
    assert!(
        matches!(launches.get("ordinary"),Some(Launch::Submitted{hint:Some(hint),..}) if hint.pid!=0 && hint.born!=0)
    );
    println!("WL05 dispatch {:?}, splash 1200 ms", start.elapsed());
    let result = batch
        .position(
            frozen,
            session,
            RestoreMode::Full {
                before: &before,
                launches: &launches,
                finished,
            },
        )
        .unwrap();
    println!("WL05 staged result {result:?}");
    assert_eq!(result.len(), 2);
    assert!(
        result
            .values()
            .all(|o| matches!(o, Outcome::Restored | Outcome::MonitorFallback))
    );
    let frozen = batch.freeze(LayoutMode::Capture).unwrap();
    let open = |kind| connect_plan(frozen.plan(&group, kind, Default::default()), &cancel);
    let mut client = open(Kind::Capture);
    client.send(Step::Capture, &cancel).unwrap();
    let Reply::Captured(captured) = client.receive(&cancel).unwrap() else {
        panic!()
    };
    assert_eq!(
        captured
            .windows
            .iter()
            .map(|w| w.app_id.as_str())
            .collect::<Vec<_>>(),
        ["high", "ordinary"]
    );
    drop(client);
    let mut client = open(Kind::Only);
    client
        .send(Step::Position(["high".into()].into()), &cancel)
        .unwrap();
    assert!(matches!(client.receive(&cancel), Ok(Reply::Positioned(_))));
    client
        .send(Step::Order([("ordinary".into(), [0; 32])].into()), &cancel)
        .unwrap();
    let Reply::Ordered(rows) = client.receive(&cancel).unwrap() else {
        panic!()
    };
    assert_eq!(rows["ordinary"], Outcome::Skipped(Skip::Unverified));
    drop(client);
    let mut client = open(Kind::Full);
    client.send(Step::Submit, &cancel).unwrap();
    assert!(matches!(client.receive(&cancel),Ok(Reply::Submitted(rows)) if rows.is_empty()));
    client.send(Step::Submit, &cancel).unwrap();
    assert!(client.receive(&cancel).is_err());
}
