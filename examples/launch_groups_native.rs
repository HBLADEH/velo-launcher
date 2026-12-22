//! Actual Shell group dispatch uses only copies of our private helper. Every
//! write stays in a fresh output directory, independently of installed Velo.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use velo_slint::core::{
    config::Config,
    data::ApplicationLibrary,
    group_run::{EntryId, Report, Retry, State},
    launch_groups::{Group, Member, Target},
    library,
    service::{Event, GroupSave, Runtime},
    storage,
};
use velo_slint::platform::windows::{processes, shell};

fn wait<T>(
    runtime: &Runtime,
    mut find: impl FnMut(Event) -> Option<T>,
) -> Result<T, Box<dyn std::error::Error>> {
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        for event in runtime.drain() {
            if let Some(result) = find(event) {
                return Ok(result);
            }
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    Err("native group operation timed out".into())
}

fn completion(runtime: &Runtime, run_id: u64) -> Result<Report, Box<dyn std::error::Error>> {
    wait(runtime, |event| match event {
        Event::GroupRun(report) if report.done && report.run_id == run_id => Some(*report),
        _ => None,
    })
}

fn marker(path: &Path) -> usize {
    std::fs::read_to_string(path.with_extension("started")).map_or(0, |text| text.lines().count())
}

fn save(
    runtime: &Runtime,
    request_id: u64,
    group: &Group,
) -> Result<(), Box<dyn std::error::Error>> {
    assert!(runtime.save_group(request_id, group.clone(), runtime.group_snapshot().unwrap()));
    let mut published = None;
    let mut committed = None;
    wait(runtime, |event| {
        match event {
            Event::Snapshot(snapshot) if snapshot.groups.groups.contains(group) => {
                published = Some(snapshot.groups.clone());
            }
            Event::GroupSaved {
                request_id: completed,
                result,
            } if completed == request_id => match result {
                Ok(GroupSave::Published(groups)) => committed = Some(groups),
                Ok(GroupSave::RefreshFailed) => {
                    return Some(Err(
                        "group write succeeded but refreshing the catalog failed".into(),
                    ));
                }
                Err(error) => return Some(Err(error.into())),
            },
            _ => {}
        }
        let published = published.as_ref()?;
        let committed = committed.as_ref()?;
        std::sync::Arc::ptr_eq(published, committed)
            .then_some(Ok::<(), Box<dyn std::error::Error>>(()))
    })??;
    Ok(())
}

fn wait_for_helpers_to_exit(
    paths: &[PathBuf],
    launches: usize,
    deadline: Instant,
) -> Result<(), Box<dyn std::error::Error>> {
    while Instant::now() < deadline {
        if paths.iter().all(|path| marker(path) >= launches) {
            let snapshot = processes::Snapshot::capture()?;
            if paths
                .iter()
                .all(|path| snapshot.presence(path) == processes::Presence::NotRunning)
            {
                return Ok(());
            }
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    Err("private helpers did not launch and exit before the deadline".into())
}

fn wait_for_running_helpers<const N: usize>(
    paths: &[PathBuf; N],
    launches: [usize; N],
    deadline: Instant,
) -> Result<(), Box<dyn std::error::Error>> {
    while Instant::now() < deadline {
        if paths.each_ref().map(|path| marker(path)) == launches {
            let snapshot = processes::Snapshot::capture()?;
            if paths
                .iter()
                .all(|path| snapshot.presence(path) == processes::Presence::Running)
            {
                return Ok(());
            }
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    Err("private helpers did not show the expected running processes".into())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let helper = PathBuf::from(args.next().ok_or("provide the private helper executable")?);
    if helper.file_name().and_then(|name| name.to_str()) != Some("launch_groups_helper.exe") {
        return Err("only the private helper is permitted".into());
    }
    let directory = PathBuf::from(args.next().ok_or("provide a fresh output directory")?);
    if args.next().is_some() {
        return Err("unexpected argument".into());
    }
    std::fs::create_dir(&directory)?;
    let directory = std::fs::canonicalize(directory)?;
    let data = directory.join("data");
    std::fs::create_dir(&data)?;
    let config = Config {
        scan_program_files: false,
        auto_check_updates: false,
        ..Config::default()
    };
    storage::write(&data.join("config.json"), &config)?;
    let helper_path = |name| {
        directory.join(format!(
            "velo-group-native-{}-{name}.exe",
            std::process::id()
        ))
    };
    let paths = ["game", "voice", "accelerator"].map(helper_path);
    let relaunch_paths = ["short-game", "short-voice"].map(helper_path);
    for path in paths.iter().chain(&relaunch_paths) {
        std::fs::copy(&helper, path)?;
    }
    for path in &relaunch_paths {
        std::fs::write(path.with_extension("wait-for-release"), b"")?;
    }
    let mut voice = std::process::Command::new(&paths[1]).spawn()?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while marker(&paths[1]) != 1 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(15));
    }
    assert_eq!(marker(&paths[1]), 1);
    let apartment = shell::Apartment::new()?;
    let applications: Vec<_> = paths
        .iter()
        .chain(&relaunch_paths)
        .map(|path| library::item(path, &mut shell::ShortcutResolver(&apartment)))
        .collect::<Result<_, _>>()?;
    let mut members = applications
        .iter()
        .map(Member::from_app)
        .collect::<Result<Vec<_>, _>>()?;
    let relaunch_group = Group {
        id: "group:native-relaunch".into(),
        name: "合成再次启动".into(),
        members: members.split_off(paths.len()),
        ..Group::default()
    };
    storage::write(
        &data.join("application-library.json"),
        &ApplicationLibrary {
            applications: Some(applications),
            ..ApplicationLibrary::empty()
        },
    )?;
    let group = Group {
        id: "group:native-test".into(),
        name: "合成开黑".into(),
        members,
        ..Group::default()
    };
    let mut runtime = Runtime::start(&data, || {})?;
    wait(&runtime, |event| match event {
        Event::Snapshot(snapshot) => Some(snapshot),
        _ => None,
    })?;
    save(&runtime, 1, &group)?;
    let first = runtime.launch_group(group.id.clone(), None, 0).unwrap();
    assert!(
        runtime.launch_group(group.id.clone(), None, 0).is_none(),
        "a repeated trigger must not queue another batch"
    );
    let first = completion(&runtime, first)?;
    assert_eq!(
        first
            .entries
            .iter()
            .filter(|entry| entry.state == State::Submitted)
            .count(),
        2
    );
    assert_eq!(first.entries[1].state, State::AlreadyRunning);
    assert!(first.history_saved);
    let history_path = data.join("history.json");
    let after_first = storage::read::<velo_slint::core::data::History>(&history_path)?;
    assert_eq!(after_first.0[&group.id].launch_count, 1);
    let second = runtime.launch_group(group.id.clone(), None, 0).unwrap();
    let second = completion(&runtime, second)?;
    assert!(
        second
            .entries
            .iter()
            .all(|entry| matches!(entry.state, State::AlreadyRunning | State::Pending))
    );
    let retry = runtime
        .launch_group(
            group.id.clone(),
            Some(Retry {
                run_id: second.run_id,
                only: vec![EntryId::App(group.members[1].app_id.clone())],
                force: None,
            }),
            0,
        )
        .unwrap();
    let retry = completion(&runtime, retry)?;
    assert!(
        retry.entries.is_empty(),
        "successful members cannot be retried"
    );
    assert!(!retry.all_already_running());
    let deadline = Instant::now() + Duration::from_secs(10);
    while paths.iter().any(|path| marker(path) == 0) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(15));
    }
    assert_eq!(
        paths.iter().map(|path| marker(path)).collect::<Vec<_>>(),
        vec![1, 1, 1]
    );
    let history = storage::read::<velo_slint::core::data::History>(&history_path)?;
    assert_eq!(history.0.len(), 3);
    assert_eq!(history.0[&group.id].launch_count, 2);
    for member in [&group.members[0], &group.members[2]] {
        assert_eq!(history.0[&member.app_id].launch_count, 1);
    }
    assert!(!history.0.contains_key(&group.members[1].app_id));
    assert!(history.0.values().all(|entry| {
        entry
            .query_history
            .as_ref()
            .is_none_or(|queries| queries.is_empty())
    }));
    // These helpers exit themselves. Verify only their isolated executable copies.
    voice.wait()?;
    wait_for_helpers_to_exit(&paths, 1, Instant::now() + Duration::from_secs(15))?;

    save(&runtime, 2, &relaunch_group)?;
    let started = Instant::now();
    let start_group = || {
        runtime
            .launch_group(relaunch_group.id.clone(), None, 0)
            .unwrap()
    };
    assert!(
        completion(&runtime, start_group())?
            .entries
            .iter()
            .all(|entry| entry.state == State::Submitted)
    );
    wait_for_running_helpers(&relaunch_paths, [1, 1], started + Duration::from_secs(10))?;
    let release_second = relaunch_paths[1].with_extension("release");
    std::fs::write(&release_second, b"")?;
    wait_for_helpers_to_exit(&relaunch_paths[1..], 1, started + Duration::from_secs(10))?;
    std::fs::remove_file(&release_second)?;

    let relaunched = completion(&runtime, start_group())?;
    assert!(started.elapsed() < Duration::from_secs(15));
    assert!(relaunched.history_saved);
    assert_eq!(relaunched.entries[0].state, State::AlreadyRunning);
    assert_eq!(relaunched.entries[1].state, State::Submitted);
    wait_for_running_helpers(&relaunch_paths, [1, 2], started + Duration::from_secs(10))?;

    let all_running = completion(&runtime, start_group())?;
    assert!(all_running.history_saved);
    assert!(all_running.all_already_running());
    assert!(!all_running.has_submissions());
    for path in &relaunch_paths {
        std::fs::write(path.with_extension("release"), b"")?;
    }
    wait_for_helpers_to_exit(&relaunch_paths, 1, Instant::now() + Duration::from_secs(15))?;
    assert_eq!(relaunch_paths.each_ref().map(|path| marker(path)), [1, 2]);
    let history = storage::read::<velo_slint::core::data::History>(&history_path)?;
    assert_eq!(history.0[&relaunch_group.id].launch_count, 3);
    assert_eq!(history.0[&relaunch_group.members[0].app_id].launch_count, 1);
    assert_eq!(history.0[&relaunch_group.members[1].app_id].launch_count, 2);

    // A missing application must fail after its successful sibling is sent.
    let [game_path, voice_path] = &relaunch_paths;
    let offline = voice_path.with_extension("offline");
    std::fs::rename(voice_path, &offline)?;
    let failed = completion(&runtime, start_group())?;
    std::fs::rename(&offline, voice_path)?;
    assert_eq!(failed.entries[0].state, State::Submitted);
    assert_eq!(failed.entries[1].state, State::Failed);
    assert!(!failed.all_already_running());
    let retry_ids = failed.retry_ids();
    assert_eq!(
        retry_ids,
        [EntryId::App(relaunch_group.members[1].app_id.clone())]
    );
    let retried = runtime
        .launch_group(
            relaunch_group.id.clone(),
            Some(Retry {
                run_id: failed.run_id,
                only: retry_ids,
                force: None,
            }),
            0,
        )
        .ok_or("native retry was rejected")?;
    let retried = completion(&runtime, retried)?;
    assert_eq!(retried.entries.len(), 1);
    assert_eq!(retried.entries[0].state, State::Submitted);
    assert!(!retried.all_already_running());
    let deadline = Instant::now() + Duration::from_secs(15);
    wait_for_helpers_to_exit(std::slice::from_ref(game_path), 2, deadline)?;
    wait_for_helpers_to_exit(std::slice::from_ref(voice_path), 3, deadline)?;
    assert_eq!(relaunch_paths.each_ref().map(|path| marker(path)), [2, 3]);
    let history = storage::read::<velo_slint::core::data::History>(&history_path)?;
    assert_eq!(history.0[&relaunch_group.id].launch_count, 4);
    assert_eq!(history.0[&relaunch_group.members[0].app_id].launch_count, 2);
    assert_eq!(history.0[&relaunch_group.members[1].app_id].launch_count, 3);
    // Exercise the product service and real Shell without opening a browser
    // or leaving Explorer windows behind. The fourth row must fail before Shell.
    for path in &paths {
        std::fs::write(path.with_extension("wait-for-release"), b"")?;
    }
    let base = Group {
        id: "group:office".into(),
        name: "基础办公".into(),
        members: group.members[..2].to_vec(),
        ..Group::default()
    };
    save(&runtime, 3, &base)?;
    let absent = directory
        .join("absent")
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .to_string();
    let root = Group {
        id: "group:dev".into(),
        name: "嵌套验收".into(),
        members: vec![
            Member {
                target: Target::SubGroup {
                    group_id: base.id.clone(),
                },
                ..Member::default()
            },
            group.members[0].clone(),
            group.members[2].clone(),
            Member {
                target: Target::Folder {
                    member_id: "dir".into(),
                    path: absent,
                },
                display_name: "失效目录".into(),
                ..Member::default()
            },
        ],
        ..Group::default()
    };
    save(&runtime, 4, &root)?;
    let mut calls = Vec::new();
    for (round, expected) in [3, 1, 0].into_iter().enumerate() {
        let deadline = Instant::now() + Duration::from_secs(12);
        if round == 1 {
            let release = paths[2].with_extension("release");
            std::fs::write(&release, b"")?;
            wait_for_helpers_to_exit(&paths[2..], 2, deadline)?;
            std::fs::remove_file(release)?;
        }
        let report = completion(
            &runtime,
            runtime
                .launch_group(root.id.clone(), None, 0)
                .ok_or("nested run rejected")?,
        )?;
        assert_eq!(report.entries.len(), 4);
        assert_eq!(report.entries[3].state, State::Failed);
        assert_eq!(report.calls.folders, 0);
        assert_eq!(report.calls.apps, expected);
        calls.push(report.calls.apps);
        wait_for_running_helpers(&paths, [2, 2, if round == 0 { 2 } else { 3 }], deadline)?;
    }
    for path in &paths {
        std::fs::write(path.with_extension("release"), b"")?;
    }
    wait_for_helpers_to_exit(&paths, 2, Instant::now() + Duration::from_secs(12))?;
    let markers = paths.each_ref().map(|p| marker(p) - 1);
    assert_eq!(markers, [1, 1, 2]);
    let history = storage::read::<velo_slint::core::data::History>(&history_path)?;
    assert!(!history.0.contains_key(&base.id));
    assert_eq!(history.0[&root.id].launch_count, 3);
    runtime.stop();
    let evidence = serde_json::json!({
        "synthetic": true,
        "nested_app_shell_calls": calls,
        "nested_app_starts": markers,
        "nested_missing_folder_shell_calls":0,
        "nested_root_history":history.0[&root.id].launch_count,
        "nested_child_history":0,
        "first_submitted": 2,
        "first_skipped": 1,
        "second_submitted": 0,
        "marker_counts": [1, 1, 1],
        "history_counts": [1, 1],
        "group_history_count": 2,
        "member_retry_counted_as_group": false,
        "query_learning_empty": true,
        "two_member_submissions_by_run": [2, 1, 0],
        "two_member_marker_counts": [1, 2],
        "two_member_group_history_count": 3,
        "two_member_last_all_running": true,
        "partial_failure_submissions": 1,
        "targeted_retry_submissions": 1,
        "after_retry_marker_counts": [2, 3],
        "after_retry_group_history_count": 4,
        "helpers_exited": true
    });
    std::fs::write(
        directory.join("result.json"),
        serde_json::to_vec_pretty(&evidence)?,
    )?;
    println!(
        "event=launch_group_native passed=true synthetic=true submitted=2 skipped=1 duplicate_dispatch=0 two_member_submissions=2,1,0 partial_failure_submissions=1 targeted_retry_submissions=1 helpers_exited=true"
    );
    Ok(())
}
