//! Actual Shell group dispatch uses only copies of our private helper. Every
//! write stays in a fresh output directory, independently of installed Velo.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use velo_slint::core::{
    config::Config,
    data::ApplicationLibrary,
    group_run::{Report, State},
    launch_groups::{Group, Member},
    library,
    service::{Event, Manage, Runtime},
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

fn completion(runtime: &Runtime) -> Result<Report, Box<dyn std::error::Error>> {
    wait(runtime, |event| match event {
        Event::GroupRun(report) if report.done => Some(*report),
        _ => None,
    })
}

fn marker(path: &Path) -> usize {
    std::fs::read_to_string(path.with_extension("started")).map_or(0, |text| text.lines().count())
}

fn save(runtime: &Runtime, group: &Group) -> Result<(), Box<dyn std::error::Error>> {
    assert!(runtime.manage(Manage::SaveGroup(group.clone())));
    wait(runtime, |event| match event {
        Event::Managed {
            kind: "group_save",
            result,
        } => Some(result),
        _ => None,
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
    save(&runtime, &group)?;
    assert!(runtime.launch_group(group.id.clone(), Vec::new(), None, 0));
    assert!(
        !runtime.launch_group(group.id.clone(), Vec::new(), None, 0),
        "a repeated trigger must not queue another batch"
    );
    let first = completion(&runtime)?;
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
    assert!(runtime.launch_group(group.id.clone(), Vec::new(), None, 0));
    let second = completion(&runtime)?;
    assert!(
        second
            .entries
            .iter()
            .all(|entry| matches!(entry.state, State::AlreadyRunning | State::Pending))
    );
    assert!(runtime.launch_group(
        group.id.clone(),
        vec![group.members[1].app_id.clone()],
        None,
        0,
    ));
    assert_eq!(
        completion(&runtime)?.entries[0].state,
        State::AlreadyRunning
    );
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

    save(&runtime, &relaunch_group)?;
    let started = Instant::now();
    assert!(runtime.launch_group(relaunch_group.id.clone(), Vec::new(), None, 0));
    assert!(
        completion(&runtime)?
            .entries
            .iter()
            .all(|entry| entry.state == State::Submitted)
    );
    // Release after Shell returns and confirm exit without another runtime check.
    for path in &relaunch_paths {
        std::fs::write(path.with_extension("release"), b"")?;
    }
    wait_for_helpers_to_exit(&relaunch_paths, 1, started + Duration::from_secs(15))?;
    assert!(runtime.launch_group(relaunch_group.id.clone(), Vec::new(), None, 0));
    let relaunched = completion(&runtime)?;
    assert!(started.elapsed() < Duration::from_secs(15));
    assert!(relaunched.history_saved);
    assert!(
        relaunched
            .entries
            .iter()
            .all(|entry| entry.state == State::Submitted)
    );
    wait_for_helpers_to_exit(&relaunch_paths, 2, Instant::now() + Duration::from_secs(15))?;
    assert_eq!(relaunch_paths.each_ref().map(|path| marker(path)), [2, 2]);
    let history = storage::read::<velo_slint::core::data::History>(&history_path)?;
    assert_eq!(history.0[&relaunch_group.id].launch_count, 2);
    for member in &relaunch_group.members {
        assert_eq!(history.0[&member.app_id].launch_count, 2);
    }
    runtime.stop();
    let evidence = serde_json::json!({
        "synthetic": true,
        "first_submitted": 2,
        "first_skipped": 1,
        "second_submitted": 0,
        "marker_counts": [1, 1, 1],
        "history_counts": [1, 1],
        "group_history_count": 2,
        "member_retry_counted_as_group": false,
        "query_learning_empty": true,
        "closed_member_relaunch": [2, 2],
        "helpers_exited": true
    });
    std::fs::write(
        directory.join("result.json"),
        serde_json::to_vec_pretty(&evidence)?,
    )?;
    println!(
        "event=launch_group_native passed=true synthetic=true submitted=2 skipped=1 duplicate_dispatch=0 closed_member_relaunch=2 helpers_exited=true"
    );
    Ok(())
}
