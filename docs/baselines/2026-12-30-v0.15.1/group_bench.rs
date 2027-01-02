//! Same service-only probe for 1cfa6e5 and WL08. Only use the repository helper.
use std::error::Error;
use std::io::{self, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use std::{fs, thread};
use velo_slint::core::{
    config::Config,
    data::ApplicationLibrary,
    group_run::DispatchCounts,
    launch_groups::{self, Group, Member},
    library,
    service::{Event, Runtime},
    storage,
};
use velo_slint::platform::windows::shell;

fn wait(runtime: &Runtime, accept: impl Fn(Event) -> bool) -> Result<(), Box<dyn Error>> {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if runtime.drain().into_iter().any(&accept) {
            return Ok(());
        }
        thread::park_timeout(Duration::from_millis(100));
    }
    Err("missing service receipt".into())
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let helper = PathBuf::from(args.next().ok_or("missing launch_groups_helper")?);
    assert_eq!(helper.file_name().unwrap(), "launch_groups_helper.exe");
    let dir = PathBuf::from(args.next().ok_or("missing fresh directory")?);
    fs::create_dir(&dir)?;
    let dir = dir.canonicalize()?;
    let data = dir.join("data");
    fs::create_dir(&data)?;
    storage::write(
        &data.join("config.json"),
        &Config {
            scan_program_files: false,
            auto_check_updates: false,
            ..Config::default()
        },
    )?;
    let sta = shell::Apartment::new()?;
    let mut apps = Vec::new();
    let mut children = Vec::new();
    for index in 0..2 {
        let path = dir.join(format!("wl08-{}-{index}.exe", std::process::id()));
        fs::copy(&helper, &path)?;
        fs::write(path.with_extension("wait-for-release"), b"")?;
        apps.push(library::item(&path, &mut shell::ShortcutResolver(&sta))?);
        children.push((std::process::Command::new(&path).spawn()?, path));
    }
    let group = Group {
        id: "group:bench".into(),
        name: "WL08".into(),
        members: apps
            .iter()
            .map(Member::from_app)
            .collect::<Result<_, _>>()?,
        ..Group::default()
    };
    storage::write(
        &data.join("application-library.json"),
        &ApplicationLibrary {
            applications: Some(apps),
            ..ApplicationLibrary::empty()
        },
    )?;
    launch_groups::open(&data)?.update(|c| c.with_group(group.clone()))?;
    let caller = thread::current();
    let mut runtime = Runtime::start(&data, move || caller.unpark())?;
    wait(&runtime, |event| matches!(event, Event::Snapshot(_)))?;
    thread::sleep(Duration::from_secs(1));
    for round in 0..35 {
        let start = Instant::now();
        let id = runtime
            .launch_group(group.id.clone(), None, 0)
            .ok_or("busy")?;
        wait(&runtime, |event| match event {
            Event::GroupRun(r) if r.done && r.run_id == id => {
                assert!(r.history_saved && r.all_already_running());
                assert_eq!(r.entries.len(), 2);
                assert_eq!(r.calls, DispatchCounts::default());
                true
            }
            _ => false,
        })?;
        println!("{round},{}", start.elapsed().as_micros());
    }
    // Let the parent sample only this process, outside the measured interval.
    thread::sleep(Duration::from_secs(1));
    println!("sample");
    io::stdout().flush()?;
    io::stdin().read_line(&mut String::new())?;
    runtime.stop();
    for (mut child, path) in children {
        fs::write(path.with_extension("release"), b"")?;
        assert!(child.wait()?.success());
        assert_eq!(
            fs::read_to_string(path.with_extension("started"))?
                .lines()
                .count(),
            1
        );
    }
    Ok(())
}
