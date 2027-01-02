use super::super::super::workspace::Foreground;
use super::*;
use crate::core::group_layout::WindowLayout;
use std::time::{Duration, Instant};
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows_sys::Win32::UI::WindowsAndMessaging::{EVENT_SYSTEM_FOREGROUND, WINEVENT_OUTOFCONTEXT};

thread_local! {
    static ACTIVATED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

// Sampling only the endpoints would miss a brief activation followed by a
// focus hand-back. Observe only the owned helpers while the restore STA pumps.
struct ActivationWatch(HWINEVENTHOOK);

impl ActivationWatch {
    fn start(helper: &Helper) -> Self {
        unsafe extern "system" fn activated(
            _: HWINEVENTHOOK,
            _: u32,
            _: windows_sys::Win32::Foundation::HWND,
            _: i32,
            _: i32,
            _: u32,
            _: u32,
        ) {
            ACTIVATED.set(true);
        }
        // SAFETY: callbacks use only TLS on the registering thread. The fixture
        // owns the child through unhooking and the filter is its exact PID.
        let hook = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                std::ptr::null_mut(),
                Some(activated),
                helper.child.id(),
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        assert!(!hook.is_null());
        Self(hook)
    }
}

impl Drop for ActivationWatch {
    fn drop(&mut self) {
        // SAFETY: this guard owns the hook and stays on its registering thread.
        unsafe {
            UnhookWinEvent(self.0);
        }
    }
}

struct Fixture {
    children: Vec<Helper>,
    catalog: BTreeMap<String, AppItem>,
    dir: tempfile::TempDir,
    sta: shell::Apartment,
}

fn foreground_sample() -> (Option<Foreground>, u32) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut input = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: only compare timestamps to diagnose interference, never read input content.
    assert_ne!(unsafe { GetLastInputInfo(&mut input) }, 0);
    (Foreground::current(), input.dwTime)
}

impl Fixture {
    fn maximize(&self, group: &Group, mode: RestoreMode) -> BTreeMap<String, Outcome> {
        ACTIVATED.set(false);
        let _watches: Vec<_> = self.children.iter().map(ActivationWatch::start).collect();
        let result = self.run(group, mode);
        assert!(
            !ACTIVATED.get(),
            "helper received a foreground event during maximize"
        );
        result
    }

    #[track_caller]
    fn check_activation(&self, (before, input): (Option<Foreground>, u32)) {
        let (after, latest) = foreground_sample();
        if before != after {
            let helper = after.and_then(|w| {
                self.children
                    .iter()
                    .position(|h| h.child.id() == w.process())
            });
            assert!(
                helper.is_none() && !after.is_some_and(|w| w.process() == std::process::id()),
                "foreground switched to helper index {helper:?} or worker, concurrent input={}",
                input != latest
            );
            println!("external foreground change during test");
        }
    }
    fn new() -> Self {
        let tasks = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("tasks");
        fs::create_dir_all(&tasks).unwrap();
        Self {
            dir: tempfile::Builder::new()
                .prefix("wl04-")
                .tempdir_in(tasks)
                .unwrap(),
            children: Vec::new(),
            catalog: BTreeMap::new(),
            sta: shell::Apartment::new().unwrap(),
        }
    }

    fn add(&mut self, id: &str, args: Option<&[&str]>) {
        let helper = std::env::current_exe()
            .unwrap()
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("examples/wl01_test_window.exe");
        let exe = self.dir.path().join(format!("{id}.exe"));
        fs::copy(helper, &exe).unwrap();
        let mut item =
            crate::core::library::item(&exe, &mut shell::ShortcutResolver(&self.sta)).unwrap();
        item.id = id.into();
        self.catalog.insert(id.into(), item);
        if let Some(args) = args {
            self.spawn(id, args);
        }
    }

    fn spawn(&mut self, id: &str, args: &[&str]) {
        let exe = self.dir.path().join(format!("{id}.exe"));
        let mut options = vec!["--max-life-ms", "60000"];
        options.extend_from_slice(args);
        self.children.push(start(&exe, &options));
    }

    fn read(&self) -> Capture {
        let group = Group {
            members: self.catalog.keys().map(|id| member(id)).collect(),
            ..Default::default()
        };
        capture(
            &group,
            |id| self.catalog.get(id),
            &self.sta,
            &AtomicBool::new(false),
        )
        .unwrap()
    }

    fn unmaximize(&self, id: &str) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{SW_SHOWNOACTIVATE, ShowWindowAsync};
        let scope = ProcessScope::current().unwrap();
        let target = targets::resolve(&member(id), &self.catalog[id], &self.sta).unwrap();
        let cancel = Cancellation::new().unwrap();
        let pump = events::Pump::install(&cancel).unwrap();
        let images = probe::sample(std::iter::once(&target), &scope, &cancel.flag).unwrap();
        let c = images[&target.image].unique().unwrap();
        assert!(
            self.children
                .iter()
                .any(|h| h.child.id() == c.window.process())
        );
        c.verify(&scope).unwrap();
        // SAFETY: only show our verified helper. Let Windows use its saved normal
        // rectangle, without applying another layout or supplying any coordinates.
        assert_ne!(
            unsafe { ShowWindowAsync(c.window.hwnd(), SW_SHOWNOACTIVATE) },
            0
        );
        pump.wait(Instant::now() + Duration::from_millis(350))
            .unwrap();
    }
    fn run(&self, g: &Group, mode: RestoreMode) -> BTreeMap<String, Outcome> {
        restore(
            g,
            |id| self.catalog.get(id),
            &self.sta,
            mode,
            &Cancellation::new().unwrap(),
        )
        .unwrap()
    }
}

fn record(id: &str, monitor: &Monitor, normal: RectPx, show: ShowState) -> WindowPlacementRecord {
    WindowPlacementRecord {
        app_id: id.into(),
        monitor_key: monitor.monitor_key.clone(),
        primary: monitor.primary,
        work_px: monitor.work_px,
        dpi: monitor.dpi,
        normal_px: normal,
        relative_bp: snapshot::relative(monitor.work_px, normal).unwrap(),
        show,
        z_rank: 0,
        unknown: Default::default(),
    }
}

fn plan(mut windows: Vec<WindowPlacementRecord>, sort: bool) -> Group {
    for (rank, w) in windows.iter_mut().enumerate() {
        w.z_rank = rank;
    }
    Group {
        members: windows.iter().map(|w| member(&w.app_id)).collect(),
        layout: Some(WindowLayout {
            enabled: true,
            move_existing: false,
            restore_z_order: sort,
            windows,
            unknown: Default::default(),
        }),
        ..Default::default()
    }
}

fn find<'a>(capture: &'a Capture, id: &str) -> &'a WindowPlacementRecord {
    capture.windows.iter().find(|w| w.app_id == id).unwrap()
}

// Build wl01_test_window, then run wl04_isolated with --ignored --test-threads=1.
#[test]
#[ignore = "requires an interactive desktop and the WL01 helper"]
fn wl04_isolated_edges_order_and_show_state() {
    use ShowState::*;
    let mut f = Fixture::new();
    for id in ["left", "observer1", "right", "observer2"] {
        f.add(id, Some(&[]));
    }
    f.add("pinned", Some(&["--topmost"]));
    let initial = f.read();
    let m = initial.monitors.iter().find(|m| m.primary).unwrap();
    for screen in &initial.monitors {
        println!(
            "primary={} work={:?} dpi={}",
            screen.primary, screen.work_px, screen.dpi
        );
    }
    let RectPx(x, y, w, h) = m.work_px;
    let left = RectPx(x, y, w / 2, h);
    let right = RectPx(x + w / 2, y, w - w / 2, h);
    let pinned = find(&initial, "pinned").clone();
    let observers = |s: &Capture| find(s, "observer1").z_rank < find(s, "observer2").z_rank;
    let group = plan(
        vec![
            pinned.clone(),
            record("left", m, left, Normal),
            record("right", m, right, Normal),
        ],
        true,
    );
    let mut max_error = 0;
    let mut max_gap = 0;
    for n in 0..10 {
        let scramble = plan(
            vec![
                record("right", m, RectPx(x + 90 + n, y + 70, 520, 370), Normal),
                record("left", m, RectPx(x + 130, y + 120 + n, 610, 400), Normal),
            ],
            true,
        );
        let foreground = foreground_sample();
        let scrambled = f.run(&scramble, RestoreMode::Only);
        f.check_activation(foreground);
        assert!(
            scrambled.values().all(|o| *o == Outcome::Restored),
            "{scrambled:?}"
        );
        let foreground = foreground_sample();
        let outcome = f.run(&group, RestoreMode::Only);
        let result = f.read();
        let a = find(&result, "left");
        let b = find(&result, "right");
        println!(
            "round={} left={:?} right={:?} result={outcome:?}",
            n + 1,
            a.normal_px,
            b.normal_px
        );
        assert!(outcome.values().all(|o| *o == Outcome::Restored));
        assert!(find(&result, "pinned").z_rank < a.z_rank && a.z_rank < b.z_rank);
        assert_eq!(observers(&initial), observers(&result));
        for id in ["observer1", "observer2", "pinned"] {
            assert_eq!(find(&result, id).normal_px, find(&initial, id).normal_px);
        }
        f.check_activation(foreground);
        max_error = max_error
            .max(left.error(a.normal_px))
            .max(right.error(b.normal_px));
        max_gap = max_gap.max((a.normal_px.0 + a.normal_px.2).abs_diff(b.normal_px.0));
    }
    println!("max_error={max_error} max_gap={max_gap}");
    assert_eq!((max_error, max_gap), (0, 0));
    let reversed = plan(
        vec![
            record("right", m, right, Normal),
            record("left", m, left, Normal),
        ],
        false,
    );
    let _ = f.run(&reversed, RestoreMode::Only);
    let unchanged = f.read();
    assert!(find(&unchanged, "left").z_rank < find(&unchanged, "right").z_rank);
    let impossible = plan(vec![record("left", m, left, Normal), pinned], true);
    assert_eq!(
        f.run(&impossible, RestoreMode::Only)["pinned"],
        Outcome::PartialRestore
    );

    for screen in &initial.monitors {
        let target = RectPx(screen.work_px.0 + 100, screen.work_px.1 + 70, 660, 440);
        let fg = foreground_sample();
        let maximize = plan(vec![record("left", screen, target, Maximized)], false);
        let status = f.maximize(&maximize, RestoreMode::Only);
        let result = f.read();
        let actual = find(&result, "left");
        println!(
            "maximize primary={} independent_capture={:?} outcome={status:?}",
            screen.primary, actual.normal_px
        );
        assert_eq!(status["left"], Outcome::Restored);
        assert_eq!(actual.show, Maximized);
        assert_eq!(actual.monitor_key, screen.monitor_key);
        assert!(actual.normal_px.error(target) <= 2);
        f.check_activation(fg);
    }
    f.unmaximize("left");
    let result = f.read();
    let restored = find(&result, "left");
    let screen = initial.monitors.last().unwrap();
    let target = RectPx(screen.work_px.0 + 100, screen.work_px.1 + 70, 660, 440);
    println!(
        "unmaximized={:?} error={}",
        restored.normal_px,
        restored.normal_px.error(target)
    );
    assert_eq!(restored.show, Normal);
    assert!(restored.normal_px.error(target) <= 2);
    let normal = plan(vec![record("left", m, left, Normal)], false);
    assert_eq!(f.run(&normal, RestoreMode::Only)["left"], Outcome::Restored);
    assert_eq!(find(&f.read(), "left").normal_px, left);
    drop(f);

    if let Some(other) = initial.monitors.iter().find(|s| s.dpi != m.dpi) {
        mixed_dpi_roundtrips(m, other);
    } else {
        println!("mixed DPI not exercised: no second display with different DPI");
    }
}

// Keep the same pair of HWNDs across both directions. Recreating them at each
// destination would never exercise the change in the invisible resize border.
fn mixed_dpi_roundtrips(primary: &Monitor, other: &Monitor) {
    let mut f = Fixture::new();
    let RectPx(x, y, ..) = primary.work_px;
    let start = format!("{},{},640,420", x + 100, y + 100);
    for id in ["a", "b"] {
        f.add(id, Some(&["--rect", &start]));
    }
    for round in 1..=10 {
        for screen in [other, primary] {
            let RectPx(x, y, w, h) = screen.work_px;
            let left = RectPx(x, y, w / 2, h);
            let right = RectPx(x + w / 2, y, w - w / 2, h);
            let group = plan(
                vec![
                    record("a", screen, left, ShowState::Normal),
                    record("b", screen, right, ShowState::Normal),
                ],
                false,
            );
            let foreground = foreground_sample();
            let start = Instant::now();
            let result = f.run(&group, RestoreMode::Only);
            let ms = start.elapsed().as_millis();
            f.check_activation(foreground);
            let read = f.read();
            let a = find(&read, "a");
            let b = find(&read, "b");
            let error = a.normal_px.error(left).max(b.normal_px.error(right));
            let gap = b.normal_px.0 - (a.normal_px.0 + a.normal_px.2);
            println!(
                "cross round={round} dpi={} a={:?} b={:?} err={error} gap={gap} ms={ms} result={result:?}",
                screen.dpi, a.normal_px, b.normal_px
            );
            for window in [a, b] {
                assert_eq!(result[&window.app_id], Outcome::Restored);
                assert_eq!(window.monitor_key, screen.monitor_key);
                assert_eq!(window.dpi, screen.dpi);
                assert_eq!(window.show, ShowState::Normal);
            }
            assert!(error <= 2);
            assert_eq!(gap, 0);
        }
    }
    for screen in [other, primary] {
        let target = RectPx(screen.work_px.0 + 100, screen.work_px.1 + 70, 660, 440);
        let group = plan(
            vec![record("a", screen, target, ShowState::Maximized)],
            false,
        );
        let result = f.maximize(&group, RestoreMode::Only);
        assert_eq!(result["a"], Outcome::Restored);
        let zoom = f.read();
        let saved = find(&zoom, "a");
        assert_eq!(saved.show, ShowState::Maximized);
        f.unmaximize("a");
        let restored = f.read();
        let after = find(&restored, "a");
        println!(
            "cross maximize dpi={} target={target:?} saved={:?} after={:?}",
            screen.dpi, saved.normal_px, after.normal_px
        );
        assert_eq!(after.show, ShowState::Normal);
        for window in [saved, after] {
            assert_eq!(window.monitor_key, screen.monitor_key);
            assert!(window.normal_px.error(target) <= 2);
        }
    }
}

#[test]
#[ignore = "requires an interactive desktop and the WL01 helper"]
fn wl04_isolated_iconic_to_maximized_keeps_the_normal_frame() {
    let mut f = Fixture::new();
    f.add("iconic", Some(&["--minimized"]));
    let initial = f.read();
    assert_eq!(initial.skipped["iconic"], Skip::Minimized);
    let m = initial.monitors.iter().find(|m| m.primary).unwrap();
    let target = RectPx(m.work_px.0 + 120, m.work_px.1 + 90, 720, 520);
    let g = plan(
        vec![record("iconic", m, target, ShowState::Maximized)],
        false,
    );
    let fg = foreground_sample();
    let report = f.maximize(&g, RestoreMode::Only);
    let zoomed = f.read();
    assert_eq!(find(&zoomed, "iconic").show, ShowState::Maximized);
    f.check_activation(fg);
    f.unmaximize("iconic");
    let actual = f.read();
    let restored = find(&actual, "iconic");
    println!(
        "iconic to maximized={report:?} unmaximized={:?}",
        restored.normal_px
    );
    assert_eq!(restored.show, ShowState::Normal);
    assert!(restored.normal_px.error(target) <= 2);
    assert_eq!(report["iconic"], Outcome::Restored);
}

#[test]
#[ignore = "requires an interactive desktop and the WL01 helper"]
fn wl04_isolated_full_launch_maximize_with_order_keeps_foreground() {
    let mut f = Fixture::new();
    f.add("ordinary", Some(&[]));
    f.add("iconic", Some(&["--minimized"]));
    let initial = f.read();
    let m = initial.monitors.iter().find(|m| m.primary).unwrap();
    let rect = RectPx(m.work_px.0 + 100, m.work_px.1 + 90, 720, 520);
    let mut g = plan(
        ["iconic", "ordinary"]
            .map(|id| record(id, m, rect, ShowState::Maximized))
            .into(),
        true,
    );
    g.layout.as_mut().unwrap().move_existing = true;
    let cancel = Cancellation::new().unwrap();
    let before = baseline(&g, |id| f.catalog.get(id), &f.sta, &cancel).unwrap();
    let launches = f
        .catalog
        .keys()
        .map(|id| (id.clone(), Launch::AlreadyRunning))
        .collect();
    let fg = foreground_sample();
    let result = f.maximize(
        &g,
        RestoreMode::Full {
            before: &before,
            launches: &launches,
            finished: Instant::now(),
        },
    );
    f.check_activation(fg);
    let after = f.read();
    for id in ["ordinary", "iconic"] {
        assert_eq!(result[id], Outcome::Restored);
        assert_eq!(find(&after, id).show, ShowState::Maximized);
    }
    assert!(find(&after, "iconic").z_rank < find(&after, "ordinary").z_rank);
}

#[test]
#[ignore = "requires an interactive desktop and the WL01 helper"]
fn wl04_isolated_launch_drag_and_constraints() {
    let mut f = Fixture::new();
    f.add("old", Some(&[]));
    f.add("slow", None);
    f.add("fixed", Some(&["--fixed-size", "420,300"]));
    f.add("min", Some(&["--minimized"]));
    f.add("drag", None);
    let initial = f.read();
    let m = initial.monitors.iter().find(|m| m.primary).unwrap();
    let target = RectPx(m.work_px.0 + 120, m.work_px.1 + 90, 720, 520);
    let normal = |id| record(id, m, target, ShowState::Normal);
    let g = plan(vec![normal("old"), normal("slow")], false);
    let before = baseline(
        &g,
        |id| f.catalog.get(id),
        &f.sta,
        &Cancellation::new().unwrap(),
    )
    .unwrap();
    let at = Instant::now();
    f.spawn("slow", &["--splash-ms", "450"]);
    let launches = [
        ("slow".into(), Launch::Submitted { at, hint: None }),
        ("old".into(), Launch::AlreadyRunning),
    ]
    .into();
    let report = f.run(
        &g,
        RestoreMode::Full {
            before: &before,
            launches: &launches,
            finished: Instant::now(),
        },
    );
    println!("launch={report:?} elapsed={:?}", at.elapsed());
    assert_eq!(report["old"], Outcome::ExistingDisabled);
    assert_eq!(report["slow"], Outcome::Restored);
    let after = f.read();
    assert_eq!(
        find(&after, "old").normal_px,
        find(&initial, "old").normal_px
    );
    assert_eq!(find(&after, "slow").normal_px, target);
    // One alias is already running, another is still waiting for a new
    // window. Neither may move the shared old HWND before the conflict resolves.
    let mut alias = f.catalog["old"].clone();
    alias.id = "alias".into();
    f.catalog.insert(alias.id.clone(), alias);
    let mut shared = plan(vec![normal("old"), normal("alias")], true);
    shared.layout.as_mut().unwrap().move_existing = true;
    let launches = [
        ("old".into(), Launch::AlreadyRunning),
        (
            "alias".into(),
            Launch::Submitted {
                at: Instant::now() - Duration::from_secs(7),
                hint: None,
            },
        ),
    ]
    .into();
    let shared_report = f.run(
        &shared,
        RestoreMode::Full {
            before: &before,
            launches: &launches,
            finished: Instant::now(),
        },
    );
    for id in ["old", "alias"] {
        assert_eq!(shared_report[id], Outcome::Skipped(Skip::ConflictingClaims));
    }
    f.catalog.remove("alias");
    assert_eq!(
        find(&f.read(), "old").normal_px,
        find(&initial, "old").normal_px
    );
    let restricted = plan(vec![normal("fixed"), normal("min")], false);
    let fg = foreground_sample();
    let report = f.run(&restricted, RestoreMode::Only);
    let result = f.read();
    println!(
        "limited={report:?} fixed={:?} min={:?}",
        find(&result, "fixed").normal_px,
        find(&result, "min").normal_px
    );
    assert_eq!(report["fixed"], Outcome::PartialRestore);
    assert_eq!(report["min"], Outcome::Restored);
    f.check_activation(fg);
    f.spawn("drag", &["--simulate-drag-ms", "200"]);
    let report = f.run(&plan(vec![normal("drag")], true), RestoreMode::Only);
    println!("drag={report:?}");
    assert_eq!(report["drag"], Outcome::UserMoved);
    assert_ne!(find(&f.read(), "drag").normal_px, target);
}

#[test]
fn wl04_cancel_wakes_waiting_worker() {
    let cancel = Cancellation::new().unwrap();
    let (ready, rx) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        let worker = scope.spawn(|| {
            let pump = events::Pump::install(&cancel).unwrap();
            ready.send(()).unwrap();
            let result = pump.wait(Instant::now() + Duration::from_secs(2));
            (result, Instant::now())
        });
        rx.recv_timeout(Duration::from_secs(1)).unwrap();
        std::thread::park_timeout(Duration::from_millis(20));
        let start = Instant::now();
        cancel.cancel().unwrap();
        let (result, woke) = worker.join().unwrap();
        assert_eq!(result, Err(RestoreError::Cancelled));
        println!("cancel wake={:?}", woke - start);
        assert!(woke - start < Duration::from_millis(100));
    });
}

#[test]
fn wl04_restore_and_baseline_reject_nested_groups_before_lookup() {
    let sta = shell::Apartment::new().unwrap();
    let cancel = Cancellation::new().unwrap();
    let nested = Group {
        members: vec![
            member("a"),
            Member {
                target: Target::SubGroup {
                    group_id: "b".into(),
                },
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let denied = RestoreError::Ineligible(EligibilityReason::ContainsSubGroup);
    assert_eq!(
        baseline(&nested, |_| panic!("unexpected lookup"), &sta, &cancel).err(),
        Some(denied)
    );
    assert_eq!(
        restore(
            &nested,
            |_| panic!("unexpected lookup"),
            &sta,
            RestoreMode::Only,
            &cancel
        ),
        Err(RestoreError::Ineligible(
            EligibilityReason::ContainsSubGroup
        ))
    );
}

#[test]
#[ignore = "WL08 isolated cold capture of a maximized helper"]
fn wl08_cold_maximized_roundtrip() {
    for screen in displays::monitors().unwrap() {
        let RectPx(x, y, ..) = screen.work_px;
        let start = format!("{},{},640,420", x + 200, y + 160);
        let mut f = Fixture::new();
        f.add("cold", Some(&["--rect", &start, "--maximized"]));
        let mut saved = find(&f.read(), "cold").clone();
        assert_eq!(saved.show, ShowState::Maximized);
        assert_eq!(saved.monitor_key, screen.monitor_key);
        // Let Windows reveal the original normal position without a Velo write.
        f.unmaximize("cold");
        let original = find(&f.read(), "cold").clone();
        assert_eq!(original.show, ShowState::Normal);
        drop(f);

        for round in 1..=3 {
            let bytes = serde_json::to_vec(&saved).unwrap();
            let group = plan(vec![serde_json::from_slice(&bytes).unwrap()], false);
            let mut f = Fixture::new();
            f.add("cold", Some(&["--rect", "320,310,720,520"]));
            let outcome = f.maximize(&group, RestoreMode::Only);
            assert_eq!(outcome["cold"], Outcome::Restored);
            let updated = find(&f.read(), "cold").clone();
            assert_eq!(updated.show, ShowState::Maximized);
            assert_eq!(updated.monitor_key, screen.monitor_key);
            f.unmaximize("cold");
            let after = find(&f.read(), "cold").clone();
            println!(
                "cold primary={} round={round} original={:?} saved={:?} updated={:?} after={:?}",
                screen.primary,
                original.normal_px,
                saved.normal_px,
                updated.normal_px,
                after.normal_px
            );
            assert_eq!(after.show, ShowState::Normal);
            assert_eq!(after.monitor_key, screen.monitor_key);
            for rect in [saved.normal_px, updated.normal_px, after.normal_px] {
                assert!(
                    rect.error(original.normal_px) <= 2,
                    "cold roundtrip exceeds tolerance"
                );
            }
            // The next round consumes the recapture, so repeated edits expose drift.
            saved = updated;
        }
    }
}
