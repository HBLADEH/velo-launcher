use super::*;
use ShowState::*;
use Step::*;

fn panel(key: &str, left: i32) -> Monitor {
    let work = RectPx(left, 0, 1920, 1000);
    Monitor {
        monitor_key: key.into(),
        primary: left == 0,
        monitor_px: work,
        work_px: work,
        dpi: 96,
    }
}
fn recorded(screens: &[Monitor]) -> WindowLayout {
    WindowLayout {
        enabled: true,
        move_existing: true,
        restore_z_order: true,
        unknown: Default::default(),
        windows: screens
            .iter()
            .enumerate()
            .map(|(i, m)| WindowPlacementRecord {
                app_id: i.to_string(),
                monitor_key: m.monitor_key.clone(),
                primary: m.primary,
                work_px: m.work_px,
                dpi: m.dpi,
                normal_px: RectPx(m.work_px.0 + 192, 100, 1152, 800),
                relative_bp: RelativeBp(1000, 1000, 6000, 8000),
                show: Normal,
                z_rank: i,
                unknown: Default::default(),
            })
            .collect(),
    }
}

#[test]
fn exact_reservations_precede_spec_fallback_and_never_rewrite_the_layout() {
    let a = panel("a", 0);
    let b = panel("b", -1920);
    let c = panel("c", 1920);
    let group = recorded(&[b.clone(), c.clone(), a.clone(), b.clone()]);
    let original = group.clone();
    let dock = [a.clone(), c.clone(), panel("port", -1920)];
    let mapped = group.destinations(&dock).unwrap();
    assert_eq!(mapped[0].monitor, 2);
    assert!(!mapped[0].fallback);
    assert_eq!(mapped[0], mapped[3]);
    assert_eq!(mapped[1].monitor, 1);
    let unplugged = group.destinations(&dock[..2]).unwrap();
    assert!(unplugged[0].fallback);
    assert_eq!(unplugged[0].monitor, 0);
    assert_eq!(unplugged[0].visual, RectPx(192, 100, 1152, 800));
    assert!(
        group
            .destinations(&[a.clone(), panel("x", -1920), panel("y", 1920)])
            .unwrap()[0]
            .fallback
    );
    assert!(group.destinations(std::slice::from_ref(&b)).is_none());
    assert_eq!(
        group.destinations(&[a, b, c]).unwrap()[0].visual,
        original.windows[0].normal_px
    );
    assert_eq!(group, original);
}

#[test]
fn mixed_dpi_portrait_and_taskbars_use_work_pixels_once() {
    let a = panel("a", 0);
    let mut b = panel("b", -1920);
    let mut group = recorded(&[a.clone(), b.clone()]);
    b.monitor_px = RectPx(-1500, -500, 1500, 2560);
    b.work_px = RectPx(-1440, -440, 1440, 2500);
    b.dpi = 144;
    assert_eq!(
        group.destinations(&[a.clone(), b.clone()]).unwrap()[1].visual,
        RectPx(-1296, -190, 864, 2000)
    );
    group.windows[1].relative_bp = RelativeBp(-4500, 8000, 12000, 5000);
    assert_eq!(
        group.destinations(&[a.clone(), b]).unwrap()[1].visual,
        RectPx(-1440, 810, 1440, 1250)
    );
    let mut moved = panel("b", 1920);
    moved.work_px.1 = -320;
    group.windows[1].normal_px = RectPx(-1711, 55, 806, 723);
    assert_eq!(
        group.destinations(&[a, moved]).unwrap()[1].visual,
        RectPx(2129, -265, 806, 723)
    );
}

#[test]
fn spanning_is_preserved_only_on_the_original_desktop_and_hotplug_retries_once() {
    let a = panel("a", 0);
    let b = panel("b", -1920);
    let mut group = recorded(std::slice::from_ref(&a));
    group.windows[0].normal_px = RectPx(-200, 30, 900, 700);
    let mut desktop = Desktop::new(vec![a.clone(), b.clone()]);
    assert_eq!(
        group.destinations(&desktop.screens).unwrap()[0].visual,
        group.windows[0].normal_px
    );
    assert_eq!(desktop.refresh(vec![a.clone()]), Some(true));
    assert_eq!(desktop.refresh(vec![a.clone()]), Some(false));
    assert_eq!(
        group.destinations(&desktop.screens).unwrap()[0].visual,
        RectPx(0, 30, 900, 700)
    );
    assert_eq!(desktop.refresh(vec![a, b]), None);
}

#[test]
fn basis_difference_hint_conflicts_and_handle_reuse() {
    use Selection::*;
    let old = WindowKey {
        handle: 1,
        thread: 5,
        process: ProcessHint { pid: 2, born: 3 },
    };
    let new = WindowKey { handle: 2, ..old };
    let hinted = WindowKey {
        handle: 3,
        process: ProcessHint { pid: 6, born: 10 },
        ..old
    };
    let hint = Some(hinted.process);
    assert_eq!(
        contested_handles([old, new, old, hinted, new].into_iter()),
        [1, 2].into()
    );
    let before = Some(std::slice::from_ref(&old));
    assert_eq!(
        choose(&[old, new, hinted], before, hint, true, None, LIMIT),
        Claim(hinted)
    );
    assert_eq!(
        choose(&[old, new, hinted], before, None, true, None, LIMIT),
        Ambiguous
    );
    assert_eq!(
        choose(&[old, new], before, hint, false, None, LIMIT),
        Claim(new)
    );
    assert_eq!(choose(&[old], before, hint, false, None, LIMIT), Existing);
    assert_eq!(choose(&[old], before, hint, true, None, TICK * 11), Pending);
    assert_eq!(
        choose(&[old], before, hint, true, None, TICK * 10),
        Claim(old)
    );
    assert_eq!(choose(&[old], None, None, true, None, LIMIT), Claim(old));
    assert_eq!(
        choose(&[old], None, Some(old.process), false, None, LIMIT),
        Existing
    );
    assert_eq!(
        choose(&[new, hinted], before, hint, true, Some(new), LIMIT),
        Invalidated
    );
    for reused in [
        WindowKey { thread: 7, ..new },
        WindowKey {
            process: ProcessHint { pid: 2, born: 4 },
            ..new
        },
        WindowKey {
            process: hinted.process,
            ..new
        },
    ] {
        assert_eq!(
            choose(&[reused], before, None, true, Some(new), LIMIT),
            Invalidated
        );
    }
}

const WORK: RectPx = RectPx(40, 50, 1920, 1030);
const TARGET: Destination = Destination {
    monitor: 1,
    dpi: 144,
    visual: RectPx(100, 200, 800, 500),
    fallback: false,
};
const INITIAL: Frame = Frame {
    monitor: 0,
    visual: RectPx(-800, 20, 600, 400),
    show: Some(Normal),
    dpi: 96,
};
const LANDED: Frame = Frame {
    monitor: 1,
    visual: TARGET.visual,
    show: Some(Normal),
    dpi: 144,
};

fn tick(m: &mut Motion, frame: Frame, show: ShowState, n: u32) -> Step {
    m.observe(
        Observation {
            remaining: LIMIT.saturating_sub(TICK * n),
            frame: Some(frame),
            dragged: false,
            cancelled: false,
        },
        TARGET,
        show,
        WORK,
    )
}

#[test]
fn a_dpi_transition_closes_small_seams_once_before_accepting_the_landing() {
    // Two facing edges each within tolerance can leave a four-pixel gap.
    let inset = Frame {
        visual: RectPx(102, 200, 796, 498),
        ..LANDED
    };
    let mut motion = Motion::default();
    for n in 0..3 {
        tick(&mut motion, INITIAL, Normal, n);
    }
    assert_eq!(
        tick(&mut motion, inset, Normal, 3),
        Write(TARGET.visual, Normal)
    );
    assert_eq!(tick(&mut motion, inset, Normal, 4), Wait);
    assert_eq!(tick(&mut motion, inset, Normal, 5), Wait);
    assert_eq!(tick(&mut motion, inset, Normal, 6), Restored);

    let mut landed = Motion::default();
    for n in 0..3 {
        tick(&mut landed, INITIAL, Normal, n);
    }
    assert_eq!(tick(&mut landed, LANDED, Normal, 3), Wait);
    assert_eq!(tick(&mut landed, inset, Normal, 4), Wait);
}

#[test]
fn dpi_compensation_is_not_the_single_stable_correction() {
    let mut m = Motion::default();
    let scaled = Frame {
        visual: RectPx(100, 200, 1200, 750),
        ..LANDED
    };
    let fixed = Frame {
        visual: RectPx(100, 200, 404, 292),
        ..LANDED
    };
    let write = Write(TARGET.visual, Normal);
    let steps: Vec<_> = [
        INITIAL, INITIAL, INITIAL, scaled, fixed, fixed, fixed, fixed, fixed, fixed,
    ]
    .into_iter()
    .enumerate()
    .map(|(n, f)| tick(&mut m, f, Normal, n as u32))
    .collect();
    assert_eq!(
        steps,
        [
            Wait,
            Wait,
            write,
            write,
            Wait,
            Wait,
            write,
            Wait,
            Wait,
            PartialRestore
        ]
    );
    assert_eq!(
        TARGET.visual.constrained(RectPx(0, 0, 2100, 1600), WORK),
        RectPx(40, 50, 800, 500)
    );
}

#[test]
fn cross_screen_maximize_stages_and_checks_normal_frame_and_state() {
    let mut m = Motion::default();
    let max = Frame {
        show: Some(Maximized),
        ..INITIAL
    };
    let final_frame = Frame {
        show: Some(Maximized),
        visual: RectPx(98, 202, 804, 496),
        ..LANDED
    };
    let steps: Vec<_> = [
        max,
        max,
        max,
        LANDED,
        LANDED,
        LANDED,
        final_frame,
        final_frame,
        final_frame,
    ]
    .into_iter()
    .enumerate()
    .map(|(n, f)| tick(&mut m, f, Maximized, n as u32))
    .collect();
    assert_eq!(
        steps,
        [
            Wait,
            Wait,
            Write(TARGET.visual, Normal),
            Wait,
            Wait,
            Write(TARGET.visual, Maximized),
            Wait,
            Wait,
            Restored
        ]
    );
    assert!(
        !Frame {
            visual: RectPx(98, 202, 805, 496),
            ..final_frame
        }
        .matches(TARGET, Maximized)
    );
}

#[test]
fn unstable_samples_cancel_drag_and_late_app_movement_stop_writes() {
    let mut m = Motion::default();
    for n in 0..67 {
        assert_eq!(
            tick(&mut m, if n % 2 == 0 { INITIAL } else { LANDED }, Normal, n),
            Wait
        );
    }
    assert_eq!(tick(&mut m, INITIAL, Normal, 67), Timeout);
    for (cancelled, dragged, expected) in [
        (true, false, Cancelled),
        (false, true, UserMoved),
        (false, false, PartialRestore),
    ] {
        let mut m = Motion::default();
        for n in 0..3 {
            tick(&mut m, INITIAL, Normal, n);
        }
        assert_eq!(tick(&mut m, LANDED, Normal, 3), Wait);
        let sample = Observation {
            remaining: LIMIT - TICK * 4,
            frame: Some(INITIAL),
            dragged,
            cancelled,
        };
        assert_eq!(m.observe(sample, TARGET, Normal, WORK), expected);
    }
}

#[test]
fn maximize_measures_a_normal_border_only_when_needed() {
    for (start, expected) in [
        (
            Frame {
                show: None,
                ..INITIAL
            },
            Normal,
        ),
        (INITIAL, Normal),
        (
            Frame {
                monitor: 1,
                dpi: 144,
                ..INITIAL
            },
            Maximized,
        ),
    ] {
        let mut motion = Motion::default();
        for n in 0..2 {
            assert_eq!(tick(&mut motion, start, Maximized, n), Wait);
        }
        assert_eq!(
            tick(&mut motion, start, Maximized, 2),
            Write(TARGET.visual, expected)
        );
    }
}

#[test]
fn a_dpi_change_after_landing_must_not_authorize_a_second_move() {
    let mut motion = Motion::default();
    for n in 0..3 {
        tick(&mut motion, INITIAL, Normal, n);
    }
    assert_eq!(tick(&mut motion, LANDED, Normal, 3), Wait);
    let changed = Frame {
        visual: RectPx(170, 210, 510, 350),
        ..LANDED
    };
    assert_eq!(tick(&mut motion, changed, Normal, 4), PartialRestore);
}

#[test]
fn a_changed_same_screen_restore_rect_needs_the_normal_border() {
    let mut m = Motion::default();
    let maximized = Frame {
        monitor: 1,
        show: Some(Maximized),
        ..INITIAL
    };
    for n in 0..2 {
        assert_eq!(tick(&mut m, maximized, Maximized, n), Wait);
    }
    assert_eq!(
        tick(&mut m, maximized, Maximized, 2),
        Write(TARGET.visual, Normal)
    );
}
