use super::*;
use crate::core::group_layout::ShowState;
use crate::core::launch_groups::{Detection, Draft, Member, Target};
use std::fs;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use windows_sys::Win32::System::Threading::WaitForInputIdle;

mod wl04;

fn member(id: &str) -> Member {
    Member {
        app_id: id.into(),
        display_name: id.into(),
        ..Default::default()
    }
}

#[test]
fn nested_or_cancelled_capture_never_resolves_a_member() {
    let apartment = shell::Apartment::new().unwrap();
    let mut group = Group {
        members: vec![
            member("editor"),
            Member {
                target: Target::SubGroup {
                    group_id: "child".into(),
                },
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let run = |group: &Group, cancelled| {
        capture(
            group,
            |_| panic!("unexpected lookup"),
            &apartment,
            &AtomicBool::new(cancelled),
        )
        .unwrap_err()
    };
    assert_eq!(
        run(&group, false),
        CaptureError::Ineligible(EligibilityReason::ContainsSubGroup)
    );
    group.members.pop();
    assert_eq!(run(&group, true), CaptureError::Cancelled);
}

struct Helper {
    child: Child,
    stop: PathBuf,
}

impl Drop for Helper {
    fn drop(&mut self) {
        // The helper also has a finite lifetime if the test aborts unexpectedly.
        let _ = fs::write(&self.stop, []);
        let _ = self.child.wait();
    }
}

fn start(exe: &Path, args: &[&str]) -> Helper {
    let stop = exe.with_extension("stop");
    let dir = exe.parent().unwrap();
    let child = Command::new(exe)
        .current_dir(dir)
        .arg(format!(
            "--instance-id={}-{}",
            dir.file_name().unwrap().to_string_lossy(),
            exe.file_stem().unwrap().to_string_lossy()
        ))
        .arg(format!("--data-dir={}", dir.display()))
        .args(["--max-life-ms", "20000", "--stop-file"])
        .arg(&stop)
        .args(args)
        .spawn()
        .unwrap();
    let helper = Helper { child, stop };
    // SAFETY: the owned child remains alive during the bounded readiness wait.
    assert_eq!(
        unsafe { WaitForInputIdle(helper.child.as_raw_handle(), 5000) },
        0
    );
    helper
}

fn shortcut(path: &Path, exe: &Path) {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{Interface, PCWSTR};
    let target = shell::wide(exe.to_str().unwrap()).unwrap();
    let args = shell::wide("--fixture").unwrap();
    let path = shell::wide(path.to_str().unwrap()).unwrap();
    // SAFETY: test STA and terminated strings outlive the local shortcut interfaces.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
        link.SetPath(PCWSTR(target.as_ptr())).unwrap();
        link.SetArguments(PCWSTR(args.as_ptr())).unwrap();
        let file: IPersistFile = link.cast().unwrap();
        file.Save(PCWSTR(path.as_ptr()), true).unwrap();
    }
}

// cargo build --locked --example wl01_test_window
// cargo test --locked --lib wl03_isolated -- --ignored --nocapture
#[test]
#[ignore = "requires an interactive desktop and the WL01 helper"]
fn wl03_isolated_capture() {
    let apartment = shell::Apartment::new().unwrap();
    let helper = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("examples/wl01_test_window.exe");
    assert!(helper.is_file(), "build wl01_test_window first");
    let tasks = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("tasks");
    fs::create_dir_all(&tasks).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("wl03-")
        .tempdir_in(tasks)
        .unwrap();
    let mut catalog = BTreeMap::new();
    let mut group = Group::default();
    let mut children = Vec::new();
    let cases: [(&str, &[&str]); 6] = [
        ("normal", &["--rect", "200,160,640,420", "--topmost"]),
        ("max", &["--maximized"]),
        ("min", &["--minimized"]),
        ("double", &["--multi", "2"]),
        ("background", &["--splash-ms", "30000"]),
        ("absent", &[]),
    ];
    for (id, args) in cases {
        let exe = dir.path().join(format!("{id}.exe"));
        fs::copy(&helper, &exe).unwrap();
        if id != "absent" {
            children.push(start(&exe, args));
        }
        let mut entry = member(id);
        let path = if id == "normal" {
            let link = dir.path().join("fixture.lnk");
            shortcut(&link, &exe);
            entry.running_rule.kind = Detection::Executable;
            entry.running_rule.path = exe.to_str().unwrap().into();
            link
        } else {
            exe
        };
        let mut item =
            crate::core::library::item(&path, &mut shell::ShortcutResolver(&apartment)).unwrap();
        item.id = id.into();
        if id == "normal" {
            assert_eq!(item.arguments, "--fixture");
        }
        catalog.insert(id.to_owned(), item);
        group.members.push(entry);
    }
    group.members.reverse();
    let run = |group: &Group, catalog: &BTreeMap<String, AppItem>| {
        capture(
            group,
            |id| catalog.get(id),
            &apartment,
            &AtomicBool::new(false),
        )
        .unwrap()
    };
    let first = run(&group, &catalog);
    for m in &first.monitors {
        println!(
            "primary={} monitor={:?} work={:?} dpi={}",
            m.primary, m.monitor_px, m.work_px, m.dpi
        );
        assert_eq!(m.monitor_key.split('#').next().unwrap().len(), 16);
    }
    println!("skipped={:?}", first.skipped);
    assert_eq!(first.skipped["double"], Skip::MultipleCandidates);
    assert_eq!(first.skipped["min"], Skip::Minimized);
    assert_eq!(first.skipped["background"], Skip::RunningWithoutWindow);
    assert_eq!(first.skipped["absent"], Skip::NotRunning);
    assert_eq!(first.windows.len(), 2);
    let normal = &first.windows[0];
    let max = &first.windows[1];
    println!(
        "normal={:?} max restore={:?}",
        normal.normal_px, max.normal_px
    );
    assert_eq!(
        (normal.app_id.as_str(), normal.z_rank, normal.show),
        ("normal", 0, ShowState::Normal)
    );
    assert_eq!(
        (max.app_id.as_str(), max.z_rank, max.show),
        ("max", 1, ShowState::Maximized)
    );
    for w in &first.windows {
        let RectPx(x, y, width, height) = w.normal_px;
        assert!((190..240).contains(&x) && (150..200).contains(&y));
        assert!((560..=640).contains(&width) && (340..=420).contains(&height));
        assert!(w.relative_bp.valid_for(w.work_px));
        assert!(w.unknown.is_empty());
    }
    assert_eq!(run(&group, &catalog).windows, first.windows);
    let mut draft = Draft::default();
    draft.open(group.clone());
    let ticket = draft.begin_capture().unwrap();
    assert!(draft.apply_capture(ticket, first.windows).unwrap());

    if let Some(other) = first
        .monitors
        .iter()
        .find(|m| !m.primary && m.work_px.2 >= 800 && m.work_px.3 >= 600)
    {
        let RectPx(x, y, width, height) = other.work_px;
        let position = format!("{},{},640,420", x + 80, y + 80);
        let _second = start(&dir.path().join("absent.exe"), &["--rect", &position]);
        let additional = run(&group, &catalog);
        let w = additional
            .windows
            .iter()
            .find(|w| w.app_id == "absent")
            .unwrap();
        assert!(!w.primary);
        assert_eq!(w.monitor_key, other.monitor_key);
        assert_eq!((w.work_px, w.dpi), (other.work_px, other.dpi));
        let ratios = w.relative_bp;
        let offset =
            |span: i32, bp: i32| (f64::from(span) * f64::from(bp) / 10000.0).round() as i32;
        assert_eq!(x + offset(width, ratios.0), w.normal_px.0);
        assert_eq!(y + offset(height, ratios.1), w.normal_px.1);
        println!("secondary={:?} bp={:?}", w.normal_px, ratios);
    }

    // A second entry names the same file through a hard link.
    let alias = dir.path().join("alias.exe");
    fs::hard_link(dir.path().join("normal.exe"), &alias).unwrap();
    catalog.insert(
        "alias".into(),
        AppItem {
            id: "alias".into(),
            path: alias.to_str().unwrap().into(),
            ..Default::default()
        },
    );
    group.members.push(member("alias"));
    let contested = run(&group, &catalog);
    assert_eq!(contested.skipped["normal"], Skip::ConflictingClaims);
    assert_eq!(contested.skipped["alias"], Skip::ConflictingClaims);
    assert_eq!(contested.windows.len(), 1);
    assert_eq!(contested.windows[0].app_id, "max");
    assert_eq!(contested.windows[0].z_rank, 0);
    drop(children);
    let closed = run(&group, &catalog);
    assert!(closed.windows.is_empty());
    assert_eq!(closed.skipped.len(), group.members.len());
    assert!(closed.skipped.values().all(|r| *r == Skip::NotRunning));
    dir.close().unwrap();
}
