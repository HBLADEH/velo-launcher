//! Explicit desktop rehearsal. No catalog, application data, hotkeys or service.
//! Build wl01_test_window first. --ordinary / --skip never request elevation.
//! --uac and --uac-cancel each request one real Velo session. --uac-cycle
//! repeats consent once per operation (launch, running, capture, restore only).
use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    time::{Duration, Instant},
};
use velo_slint::{
    core::{
        group_layout::{RectPx, RelativeBp, ShowState, WindowLayout, WindowPlacementRecord},
        group_run::State,
        launch_groups::{Detection, Group, Member},
        library,
    },
    platform::windows::{
        group_elevation,
        group_layout::{
            Cancellation, Outcome,
            batch::{Batch, Pending},
        },
        interaction,
        shell::{Apartment, ShortcutResolver},
    },
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, RECT},
    Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
    UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId},
};

const IDS: [&str; 3] = ["wl05-a", "wl05-medium", "wl05-b"];

struct Fixture(tempfile::TempDir);

impl Drop for Fixture {
    fn drop(&mut self) {
        let root = self.0.path();
        if fs::write(root.join("stop"), []).is_err() {
            eprintln!("fixture stop failed");
        }
        let until = Instant::now() + Duration::from_secs(6);
        for id in IDS {
            let exe = root.join(format!("{id}.exe"));
            // Executable images remain locked until the controlled windows exit.
            while exe.exists() && fs::remove_file(&exe).is_err() {
                if Instant::now() >= until {
                    eprintln!("fixture exit timeout {id}");
                    break;
                }
                std::thread::park_timeout(Duration::from_millis(25));
            }
        }
    }
}

type Window = (u32, isize);

fn ready(root: &Path, id: &str, expected: bool) -> Window {
    let until = Instant::now() + Duration::from_secs(6);
    let path = root.join(format!("{id}.json"));
    while !path.exists() && Instant::now() < until {
        std::thread::park_timeout(Duration::from_millis(20));
    }
    let info: serde_json::Value =
        serde_json::from_slice(&fs::read(path).expect("missing ready file")).unwrap();
    let pid = info["pid"].as_u64().unwrap() as u32;
    let level = velo_slint::platform::windows::processes::image_integrity(
        pid,
        &root.join(format!("{id}.exe")),
    )
    .expect("unverified process integrity");
    println!(
        "{id} TokenIsElevated={} integrity={level:#x}",
        info["elevated"]
    );
    assert_eq!(info["elevated"], expected);
    if expected {
        assert!(level >= 0x3000);
    } else {
        assert_eq!(level, 0x2000);
    }
    (pid, info["windows"][0]["hwnd"].as_i64().unwrap() as isize)
}

type Sample = (Vec<Window>, Vec<(Window, [i32; 4])>);
unsafe extern "system" fn sample_window(hwnd: HWND, data: LPARAM) -> i32 {
    // SAFETY: synchronous enumeration borrows the stack value. Query only
    // windows belonging to the isolated PIDs reported by the helper.
    let (pids, windows) = unsafe { &mut *(data as *mut Sample) };
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    let key = (pid, hwnd as isize);
    if pids.contains(&key) {
        let mut r = RECT::default();
        // SAFETY: borrowed HWND and correctly sized live RECT.
        if unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS as u32,
                (&raw mut r).cast(),
                size_of::<RECT>() as u32,
            )
        } >= 0
        {
            windows.push((key, [r.left, r.top, r.right, r.bottom]));
        }
    }
    1
}

fn sample(pids: &[Window]) -> Vec<(Window, [i32; 4])> {
    let mut snapshot: Sample = (pids.to_vec(), Vec::new());
    // SAFETY: EnumWindows finishes before snapshot leaves this frame.
    assert_ne!(
        unsafe { EnumWindows(Some(sample_window), (&raw mut snapshot) as LPARAM) },
        0
    );
    snapshot.1
}

fn main() {
    if let Some(code) = group_elevation::layout_child_exit_code(std::env::args_os()) {
        std::process::exit(code);
    }
    let mode = std::env::args().nth(1).unwrap_or_default();
    assert!(matches!(
        mode.as_str(),
        "--ordinary" | "--skip" | "--uac" | "--uac-cancel" | "--uac-cycle"
    ));
    let elevated = interaction::elevated();
    let ordinary = mode == "--ordinary";
    let skip = mode == "--skip";
    let cycle = mode == "--uac-cycle";
    let tasks = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/tasks");
    fs::create_dir_all(&tasks).unwrap();
    let fixture = Fixture(
        tempfile::Builder::new()
            .prefix("wl05-")
            .tempdir_in(tasks)
            .unwrap(),
    );
    let root = fixture.0.path();
    let helper = std::env::current_exe()
        .unwrap()
        .with_file_name("wl01_test_window.exe");
    let sta = Apartment::new().unwrap();
    let mut group = Group {
        id: "wl05".into(),
        ..Default::default()
    };
    let mut items = BTreeMap::new();
    for (index, id) in IDS.iter().enumerate() {
        let exe = root.join(format!("{id}.exe"));
        fs::copy(&helper, &exe).expect("build wl01_test_window first");
        let mut item = library::item(&exe, &mut ShortcutResolver(&sta)).unwrap();
        item.id = id.to_string();
        item.arguments = format!(
            r#"--instance-id={id}-{} "--data-dir={}" --max-life-ms 180000 --tag {id} --stop-file "{}" --ready-file "{}" --splash-ms 700"#,
            std::process::id(),
            root.display(),
            root.join("stop").display(),
            root.join(format!("{id}.json")).display()
        );
        let mut member = Member {
            app_id: item.id.clone(),
            display_name: item.id.clone(),
            launch_as_admin: !ordinary && index != 1,
            ..Default::default()
        };
        member.running_rule.kind = Detection::Executable;
        member.running_rule.path = item.path.clone();
        group.members.push(member);
        items.insert(item.id.clone(), item);
    }
    let cancel = Cancellation::new().unwrap();
    let batch = |group, run_id| Batch {
        group,
        items: &items,
        apartment: &sta,
        cancel: &cancel,
        owner: 0,
        run_id,
    };
    // Resolve the primary work area without triggering any privileged operation.
    let mut plain = group.clone();
    for m in &mut plain.members {
        m.launch_as_admin = false;
    }
    let empty = batch(&plain, 1)
        .capture(|_| panic!("unexpected consent"))
        .unwrap();
    assert!(empty.windows.is_empty());
    let m = empty.monitors.iter().find(|m| m.primary).unwrap();
    let RectPx(x, y, w, h) = m.work_px;
    let windows = IDS
        .iter()
        .enumerate()
        .map(|(i, id)| {
            let bp = RelativeBp(500 + i as i32 * 1750, 1000 + i as i32 * 850, 4500, 5000);
            WindowPlacementRecord {
                app_id: id.to_string(),
                monitor_key: m.monitor_key.clone(),
                primary: true,
                work_px: m.work_px,
                dpi: m.dpi,
                normal_px: RectPx(
                    x + w * bp.0 / 10000,
                    y + h * bp.1 / 10000,
                    w * bp.2 / 10000,
                    h * bp.3 / 10000,
                ),
                relative_bp: bp,
                show: ShowState::Normal,
                z_rank: i,
                unknown: Default::default(),
            }
        })
        .collect();
    group.layout = Some(WindowLayout {
        enabled: true,
        move_existing: true,
        restore_z_order: true,
        windows,
        unknown: Default::default(),
    });
    let pending = Pending::default();
    let approve = |rows: &[velo_slint::platform::windows::group_layout::batch::Authorization]| {
        assert!(!ordinary);
        assert_eq!(rows.len(), 2);
        for r in rows {
            println!(
                "{} launch={} window={} read_only={}",
                r.name,
                r.launch.is_some(),
                r.window.is_some(),
                r.read_only
            );
        }
        !skip
    };
    let run = batch(&group, 2)
        .launch(
            &pending,
            approve,
            |_| {},
            |report| {
                println!(
                    "dispatch {:?}, runas={}",
                    report.entries.iter().map(|e| e.state).collect::<Vec<_>>(),
                    report.calls.brokers
                );
                if mode == "--uac-cancel" {
                    cancel.cancel().unwrap();
                }
            },
        )
        .unwrap();
    assert_eq!(
        run.dispatch.calls.brokers,
        usize::from(!ordinary && !skip && !elevated)
    );
    let denied = run.dispatch.entries[0].state == State::Cancelled;
    assert_eq!(run.dispatch.entries[1].state, State::Submitted);
    let mut pids = Vec::new();
    for (i, id) in IDS.iter().enumerate() {
        if denied && i != 1 {
            assert_eq!(run.dispatch.entries[i].state, State::Cancelled);
            assert!(!root.join(format!("{id}.json")).exists());
        } else {
            assert_eq!(run.dispatch.entries[i].state, State::Submitted);
            pids.push(ready(root, id, elevated || (!ordinary && i != 1)));
        }
    }
    if mode == "--uac-cancel" {
        assert_eq!(
            run.windows,
            Err(velo_slint::platform::windows::group_layout::RestoreError::Cancelled)
        );
        println!("cancelled after dispatch");
        return;
    }
    let result = run.windows.unwrap();
    println!("position {result:?}");
    assert_eq!(result.len(), pids.len());
    assert!(result.values().all(|o| *o == Outcome::Restored));
    let order = || {
        sample(&pids)
            .into_iter()
            .map(|(pid, _)| pid)
            .collect::<Vec<_>>()
    };
    assert_eq!(order(), pids);
    if denied {
        println!("declined, ordinary member only");
        return;
    }
    if !cycle && !ordinary {
        return;
    }
    let mut again = group.clone();
    let records = &mut again.layout.as_mut().unwrap().windows;
    for r in records {
        r.z_rank = 2 - r.z_rank;
    }
    let second = batch(&again, 3)
        .launch(&pending, approve, |_| {}, |_| {})
        .unwrap();
    assert!(
        second
            .dispatch
            .entries
            .iter()
            .all(|e| e.state == State::AlreadyRunning)
    );
    assert_eq!(second.dispatch.calls.apps, 0);
    assert_eq!(
        second.dispatch.calls.brokers,
        usize::from(!ordinary && !elevated)
    );
    assert!(
        second
            .windows
            .unwrap()
            .values()
            .all(|o| *o == Outcome::Restored)
    );
    assert_eq!(order(), pids.iter().copied().rev().collect::<Vec<_>>());
    // No declarations here. High integrity must be discovered by the read-only probe.
    let mut detected = group.clone();
    if !elevated {
        for m in &mut detected.members {
            m.launch_as_admin = false;
        }
    }
    let before = sample(&pids);
    let capture = batch(&detected, 4).capture(approve).unwrap();
    assert_eq!(capture.windows.len(), 3);
    assert_eq!(before, sample(&pids));
    let result = batch(&detected, 5).restore_only(approve).unwrap();
    assert_eq!(result.len(), 3);
    assert!(result.values().all(|o| *o == Outcome::Restored));
    assert_eq!(order(), pids);
    println!("already running, read-only capture, restore only and alternating order verified");
}
