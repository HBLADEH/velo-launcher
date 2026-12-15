use super::*;

const OWNER: Foreground = Foreground::synthetic(10, 20, 30);
const THIRD: Foreground = Foreground::synthetic(11, 21, 31);
const TARGET: Candidate = Candidate {
    window: Foreground::synthetic(12, 22, 32),
    born: 100,
    image: FileIdentity {
        volume: 1,
        index: [3; 16],
    },
};

#[test]
fn w2_w3_count_windows_across_all_matching_processes() {
    let mut p = Processes::default();
    let probe = |p: &Processes, w: &[_]| classify(TARGET.image, p, w);
    assert_eq!(probe(&p, &[(THIRD, Some(true))]), Probe::Absent);
    for pid in [22, 23, 24] {
        p.record(pid, Some(true), Some(100));
    }
    let one = (TARGET.window, Some(true));
    assert_eq!(probe(&p, &[]), Probe::RunningWithoutWindow);
    assert_eq!(
        probe(&p, &[(TARGET.window, Some(false))]),
        Probe::RunningWithoutWindow
    );
    assert_eq!(probe(&p, &[one, (THIRD, None)]), Probe::Single(TARGET));
    for pid in [22, 23] {
        let second = Foreground::synthetic(17, pid, 44);
        assert_eq!(probe(&p, &[one, (second, Some(true))]), Probe::Multiple);
        assert_eq!(
            probe(&p, &[one, (second, Some(false))]),
            Probe::Single(TARGET)
        );
        assert_eq!(probe(&p, &[one, (second, None)]), Probe::Unknown);
    }
}

#[test]
fn w4_outside_scope_is_excluded_but_incomplete_identity_blocks_switch() {
    let mut p = Processes::default();
    p.record(21, Some(false), Some(50));
    let windows = [(THIRD, Some(true)), (TARGET.window, Some(true))];
    assert_eq!(classify(TARGET.image, &p, &windows), Probe::Unknown);
    p.record(22, Some(true), Some(100));
    assert_eq!(classify(TARGET.image, &p, &windows), Probe::Single(TARGET));
    p.record(23, None, Some(50));
    assert_eq!(classify(TARGET.image, &p, &windows), Probe::Unknown);
}

#[derive(Clone, Copy)]
enum Event {
    Normal,
    Foreground,
    Transferring,
    Third,
    Exit,
    Cancel,
    None,
}

struct Fake {
    samples: [Probe; 2],
    calls: usize,
    now: Duration,
    focused: Foreground,
    iconic: Option<bool>,
    stopped: bool,
    slow_cancel: bool,
    restore_ok: bool,
    activate_ok: bool,
    after_restore: Event,
    after_activation: Event,
    after_wait: Event,
    restores: usize,
    activations: usize,
}

impl Default for Fake {
    fn default() -> Self {
        Self {
            samples: [Probe::Single(TARGET); 2],
            calls: 0,
            now: Duration::ZERO,
            focused: OWNER,
            iconic: Some(false),
            stopped: false,
            slow_cancel: false,
            restore_ok: true,
            activate_ok: true,
            after_restore: Event::Normal,
            after_activation: Event::Foreground,
            after_wait: Event::None,
            restores: 0,
            activations: 0,
        }
    }
}

impl Fake {
    fn event(&mut self, event: Event) {
        match event {
            Event::Normal => self.iconic = Some(false),
            Event::Foreground => {
                self.iconic = Some(false);
                self.focused = TARGET.window;
            }
            Event::Transferring => self.focused = Foreground::synthetic(0, 0, 0),
            Event::Third => self.focused = THIRD,
            Event::Exit => self.iconic = None,
            Event::Cancel => self.stopped = true,
            Event::None => {}
        }
    }

    fn check(&mut self, outcome: Outcome, restores: usize, activations: usize) {
        let report = run(self, OWNER);
        assert_eq!(report.outcome, outcome);
        assert_eq!((self.restores, self.activations), (restores, activations));
        if restores + activations != 0 {
            assert_ne!(report.outcome, Outcome::Absent);
        }
    }
}

impl Desktop for Fake {
    fn elapsed(&self) -> Duration {
        self.now
    }
    fn cancelled(&self) -> bool {
        self.stopped
    }
    fn foreground(&self) -> Option<Foreground> {
        (!self.focused.hwnd().is_null()).then_some(self.focused)
    }
    fn sample(&mut self) -> Probe {
        let probe = self.samples[self.calls];
        self.calls += 1;
        if self.slow_cancel {
            self.now += Duration::from_secs(2);
            self.stopped = true;
        }
        probe
    }
    fn minimized_if_valid(&self, target: Candidate) -> Option<bool> {
        assert_eq!(target, TARGET);
        self.iconic
    }
    fn restore(&mut self, target: Foreground) -> Option<bool> {
        assert_eq!(self.focused, OWNER);
        assert_eq!(target, TARGET.window);
        assert_eq!(self.iconic, Some(true));
        self.restores += 1;
        self.event(self.after_restore);
        Some(self.restore_ok)
    }
    fn activate(&mut self, target: Foreground) -> Option<bool> {
        assert_eq!(self.focused, OWNER);
        assert_eq!(target, TARGET.window);
        assert_eq!(self.iconic, Some(false));
        self.activations += 1;
        self.event(self.after_activation);
        Some(self.activate_ok)
    }
    fn wait(&mut self, duration: Duration) {
        self.now += duration;
        self.event(self.after_wait);
    }
}

#[test]
fn w2_only_reconfirmed_absence_permits_one_simulated_launch() {
    for second in [
        Probe::Absent,
        Probe::Single(TARGET),
        Probe::Unknown,
        Probe::Changed,
    ] {
        let mut d = Fake {
            samples: [Probe::Absent, second],
            ..Fake::default()
        };
        let report = run(&mut d, OWNER);
        // Simulate the consumer only. This layer has no Shell dispatch.
        let shell = usize::from(report.outcome == Outcome::Absent);
        assert_eq!(shell, usize::from(second == Probe::Absent));
        assert_eq!((d.calls, d.restores, d.activations), (2, 0, 0));
    }
}

#[test]
fn w2_non_iconic_including_maximized_never_restores_and_restore_can_activate() {
    Fake::default().check(Outcome::Switched, 0, 1);
    for (after_restore, activate) in [(Event::Normal, 1), (Event::Foreground, 0)] {
        Fake {
            iconic: Some(true),
            after_restore,
            ..Fake::default()
        }
        .check(Outcome::Switched, 1, activate);
    }
}

#[test]
fn w3_ambiguous_hidden_and_unknown_never_dispatch() {
    for (probe, outcome) in [
        (Probe::Multiple, Outcome::Multiple),
        (Probe::RunningWithoutWindow, Outcome::RunningWithoutWindow),
        (Probe::Unknown, Outcome::Unknown),
        (Probe::Changed, Outcome::Changed),
    ] {
        Fake {
            samples: [probe; 2],
            ..Fake::default()
        }
        .check(outcome, 0, 0);
    }
}

#[test]
fn w4_changed_window_pid_thread_birth_image_or_shortcut_never_dispatches() {
    let single = Probe::Single(TARGET);
    for second in [
        Probe::Absent,
        Probe::Changed,
        Probe::Multiple,
        Probe::Single(Candidate {
            born: 101,
            ..TARGET
        }),
        Probe::Single(Candidate {
            image: FileIdentity {
                volume: 2,
                ..TARGET.image
            },
            ..TARGET
        }),
        Probe::Single(Candidate {
            window: Foreground::synthetic(99, 22, 32),
            ..TARGET
        }),
        Probe::Single(Candidate {
            window: Foreground::synthetic(12, 23, 32),
            ..TARGET
        }),
        Probe::Single(Candidate {
            window: Foreground::synthetic(12, 22, 33),
            ..TARGET
        }),
    ] {
        Fake {
            samples: [single, second],
            ..Fake::default()
        }
        .check(Outcome::Changed, 0, 0);
    }
    Fake {
        iconic: None,
        ..Fake::default()
    }
    .check(Outcome::Changed, 0, 0);
}

#[test]
fn w4_requests_are_not_success_and_never_repeat_after_denial_exit_or_timeout() {
    Fake {
        iconic: Some(true),
        restore_ok: false,
        ..Fake::default()
    }
    .check(Outcome::Denied, 1, 0);
    Fake {
        activate_ok: false,
        after_activation: Event::None,
        ..Fake::default()
    }
    .check(Outcome::Denied, 0, 1);
    Fake {
        after_activation: Event::Exit,
        ..Fake::default()
    }
    .check(Outcome::Changed, 0, 1);
    let mut d = Fake {
        after_activation: Event::None,
        ..Fake::default()
    };
    d.check(Outcome::TimedOut, 0, 1);
    assert_eq!(d.now, BUDGET);
    Fake {
        iconic: Some(true),
        after_restore: Event::None,
        ..Fake::default()
    }
    .check(Outcome::TimedOut, 1, 0);
}

#[test]
fn transient_null_foreground_after_restore_only_allows_confirmation() {
    for (next, outcome) in [
        (Event::Foreground, Outcome::Switched),
        (Event::Third, Outcome::Cancelled),
        (Event::None, Outcome::TimedOut),
    ] {
        Fake {
            iconic: Some(true),
            after_restore: Event::Transferring,
            after_wait: next,
            ..Fake::default()
        }
        .check(outcome, 1, 0);
    }
}

#[test]
fn w5_focus_loss_or_cancellation_stops_even_if_the_owner_is_visible_again() {
    for after_wait in [Event::Third, Event::Cancel] {
        Fake {
            iconic: Some(true),
            after_wait,
            ..Fake::default()
        }
        .check(Outcome::Cancelled, 1, 0);
        Fake {
            after_activation: Event::None,
            after_wait,
            ..Fake::default()
        }
        .check(Outcome::Cancelled, 0, 1);
    }
    let mut d = Fake {
        slow_cancel: true,
        ..Fake::default()
    };
    d.check(Outcome::Cancelled, 0, 0);
    d.check(Outcome::Cancelled, 0, 0);
    assert_eq!(d.calls, 1);
    let mut hidden = Fake {
        focused: THIRD,
        ..Fake::default()
    };
    hidden.check(Outcome::Cancelled, 0, 0);
    assert_eq!(hidden.calls, 0);
}

#[test]
fn w4_r3_entry_check_is_pure_and_rejects_special_rules_parameters_and_hosts() {
    let mut item = AppItem {
        name: "Test".into(),
        id: "test".into(),
        path: r"C:\Missing\app.lnk".into(),
        exec_path: r"C:\Missing\app.exe".into(),
        ..AppItem::default()
    };
    let mut member = Member::from_app(&item).unwrap();
    assert!(supported(&item, Some(&member)));
    member.launch_as_admin = true;
    assert!(!supported(&item, Some(&member)));
    member.launch_as_admin = false;
    member.running_rule.kind = Detection::Executable;
    assert!(!supported(&item, Some(&member)));
    item.arguments = "-profile".into();
    assert!(!supported(&item, None));
    item.arguments.clear();
    for path in [
        r"C:\Windows\cmd.exe",
        r"\\server\test\app.exe",
        r"C:\test.txt",
    ] {
        item.exec_path = path.into();
        assert!(!supported(&item, None));
    }
}

#[test]
fn w3_any_cloak_bit_excludes_and_failed_query_is_inconclusive() {
    assert_eq!(visible_on_desktop(0, 0), Some(true));
    for reason in [1, 2, 4, 7] {
        assert_eq!(visible_on_desktop(0, reason), Some(false));
    }
    assert_eq!(visible_on_desktop(-1, 0), None);
}

#[test]
fn w4_rereading_real_shortcut_rejects_changed_arguments_or_target() {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{Interface, PCWSTR};

    let directory = tempfile::tempdir().unwrap();
    let link_path = directory.path().join("Test.lnk");
    let a = directory.path().join("A.exe");
    let b = directory.path().join("B.exe");
    for path in [&a, &b] {
        std::fs::write(path, b"fixture").unwrap();
    }
    let apartment = shell::Apartment::new().unwrap();
    let save = |target: &Path, args: &str| {
        let target = shell::wide(target.to_str().unwrap()).unwrap();
        let args = shell::wide(args).unwrap();
        let path = shell::wide(link_path.to_str().unwrap()).unwrap();
        // SAFETY: all strings are terminated and the test STA outlives its interfaces.
        unsafe {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            link.SetPath(PCWSTR(target.as_ptr())).unwrap();
            link.SetArguments(PCWSTR(args.as_ptr())).unwrap();
            let file: IPersistFile = link.cast().unwrap();
            file.Save(PCWSTR(path.as_ptr()), true).unwrap();
        }
    };
    save(&a, "");
    let item =
        crate::core::library::item(&link_path, &mut shell::ShortcutResolver(&apartment)).unwrap();
    assert_eq!(
        checked_image(&item, &apartment).unwrap().1,
        processes::file_identity(&a).unwrap()
    );
    save(&a, "--other-profile");
    assert_eq!(checked_image(&item, &apartment), Err(Probe::Changed));
    save(&b, "");
    assert_eq!(checked_image(&item, &apartment), Err(Probe::Changed));
}
