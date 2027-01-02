//! Real Slint controls with synthetic, title-free layout receipts.
use super::*;
use group_editor::Command;
use velo_slint::core::group_layout::{
    RectPx, RelativeBp, ShowState, WindowLayout, WindowPlacementRecord,
};
use velo_slint::core::group_run::{Entry, EntryId, LayoutReason, LayoutState, Report, Skip, State};
use velo_slint::core::launch_groups::CaptureTicket;
use velo_slint::platform::windows::group_layout::Capture;

pub(super) struct Probe<'a> {
    pub app: &'a AppWindow,
    pub editor: &'a Rc<group_editor::Controller>,
    pub commands: &'a RefCell<Vec<Command>>,
    pub apps: &'a [AppItem],
    pub capture: &'a dyn Fn(&str),
    pub press: &'a dyn Fn(slint::SharedString),
    pub icons: &'a dyn Fn(slint::ModelRc<LauncherItem>),
}

impl Probe<'_> {
    fn receipt(&self, indices: &[usize]) -> Capture {
        let windows = indices
            .iter()
            .enumerate()
            .map(|(rank, &i)| {
                let portrait = i == 1;
                let work = if portrait {
                    RectPx(-1080, -600, 1080, 1920)
                } else {
                    RectPx(0, 0, 1920, 1080)
                };
                WindowPlacementRecord {
                    app_id: self.apps[i].id.clone(),
                    monitor_key: if portrait { "left" } else { "main" }.into(),
                    primary: !portrait,
                    work_px: work,
                    dpi: 120,
                    normal_px: match i {
                        0 => RectPx(0, 0, 1350, 1080),
                        1 => RectPx(-1040, -580, 960, 1400),
                        _ => RectPx(1600, 50, 120, 140),
                    },
                    relative_bp: RelativeBp(0, 0, 7000, 9500),
                    show: if portrait {
                        ShowState::Maximized
                    } else {
                        ShowState::Normal
                    },
                    z_rank: rank,
                    unknown: Default::default(),
                }
            })
            .collect();
        let mut capture = Capture {
            windows,
            ..Default::default()
        };
        if !indices.contains(&1) {
            capture
                .skipped
                .insert(self.apps[1].id.clone(), Skip::Minimized);
        }
        capture
    }

    fn setup(&self, saved: bool) {
        let mut group = Group {
            id: "group:wl07".into(),
            name: "开发环境 · 窗口布局与超长组合名称显示测试".into(),
            members: self
                .apps
                .iter()
                .map(|item| Member::from_app(item).unwrap())
                .collect(),
            ..Default::default()
        };
        group.members[0].display_name = "代码编辑器 · 超长名称示例 · 项目与文档并排查看".into();
        let mut child = group.clone();
        child.name = "对照组".into();
        child.id = "group:child".into();
        if saved {
            group.layout = Some(WindowLayout {
                enabled: true,
                move_existing: true,
                restore_z_order: true,
                windows: self.receipt(&[0, 1]).windows,
                unknown: Default::default(),
            });
        }
        let groups = Collection::default()
            .with_group(group)
            .unwrap()
            .with_group(child)
            .unwrap();
        let library = ApplicationLibrary::empty();
        self.editor.snapshot(Arc::new(Snapshot {
            catalog: Arc::new(Catalog::new(self.apps, &library, &[])),
            config: Arc::default(),
            history: Arc::default(),
            cache: Arc::default(),
            library: Arc::new(library),
            groups: Arc::new(groups),
            groups_available: true,
            enabled_workspace: None,
        }));
        self.app.set_group_mode(0);
        self.app.set_group_notice("".into());
        self.app.invoke_show_groups(true);
        for card in self.app.get_group_items().iter() {
            (self.icons)(card.apps);
        }
    }

    fn ticket(&self) -> CaptureTicket {
        let commands = self.commands.borrow();
        let Some(Command::Capture(group, ticket)) = commands.last() else {
            panic!("expected capture")
        };
        assert_eq!(group.id, "group:wl07");
        *ticket
    }

    fn report(&self, manual: bool) {
        let entries = self.apps[..2]
            .iter()
            .enumerate()
            .map(|(i, a)| Entry {
                id: EntryId::App(a.id.clone()),
                name: a.name.clone(),
                state: if manual {
                    State::NotRequested
                } else {
                    State::Submitted
                },
                layout: Some(if i == 0 {
                    LayoutState::Restored
                } else {
                    LayoutState::Skipped(LayoutReason::Probe(Skip::MultipleCandidates))
                }),
                message: "",
            })
            .collect();
        self.editor.report(Report {
            run_id: if manual { 502 } else { 501 },
            group_id: "group:wl07".into(),
            name: "开发环境".into(),
            entries,
            dispatched: !manual,
            whole_group: !manual,
            history_saved: true,
            done: true,
            calls: Default::default(),
        });
        self.app.set_group_notice("".into());
        self.app.set_group_mode(2);
        self.app.invoke_focus_input();
        let row = self.app.get_group_activity().row_data(0).unwrap();
        assert!(row.warning && row.can_restore && row.manual == manual);
        assert!(
            row.results
                .row_data(1)
                .unwrap()
                .layout_detail
                .contains("多个窗口")
        );
        (self.icons)(row.apps);
    }

    pub fn step(&self, stage: i32) {
        let app = self.app;
        let ui = app.global::<LayoutEditor>();
        let act = |a| ui.invoke_act(a, -1);
        let key = |k: Key| (self.press)(k.into());
        let open = || {
            app.invoke_group_edit("group:wl07".into());
            app.invoke_reveal_group_layout();
            (self.icons)(app.get_group_selected());
            assert!(ui.get_expanded() && !app.get_group_name_focused());
        };
        match stage {
            0 => {
                app.set_dark_theme(false);
                app.set_viewport_width(840.);
                app.set_viewport_height(540.);
                self.setup(false);
                open();
                key(Key::Tab);
                key(Key::Return);
                assert!(ui.get_view().capturing, "keyboard record");
                self.editor
                    .captured(self.ticket(), Ok(self.receipt(&[2, 0])));
                assert!(ui.get_view().hint.contains("v3"));
                assert!(
                    ui.get_view()
                        .rows
                        .row_data(1)
                        .unwrap()
                        .reason
                        .contains("窗口已最小化")
                );
            }
            1 => {
                // Keep the original focus when the preview grows on a short screen.
                assert!(
                    app.invoke_icon_visible(8, 0),
                    "preview scrolled out of view"
                );
                (self.capture)("wl07-first-light.png");
                key(Key::Tab);
                key(Key::Tab);
                assert_eq!(ui.get_selected(), 0, "keyboard detail");
                (self.press)(" ".into());
                assert_eq!(ui.get_view().frames.row_count(), 1);
                app.invoke_reveal_group_layout();
                key(Key::Tab);
                key(Key::Return);
                assert!(ui.get_view().automatic && !ui.get_view().preview);
                act(LayoutAction::Automatic);
                act(LayoutAction::Restore);
                assert!(
                    matches!(self.commands.borrow().last(),Some(Command::Restore(g)) if !g.layout.as_ref().unwrap().enabled)
                );
                act(LayoutAction::Clear);
                assert!(app.get_confirmation_open());
                app.invoke_confirmation_answered(false);
                assert!(ui.get_view().recorded);
                act(LayoutAction::Clear);
                app.invoke_confirmation_answered(true);
                assert!(!ui.get_view().recorded);
                act(LayoutAction::Record);
                let stale = self.ticket();
                app.invoke_group_close();
                if app.get_confirmation_open() {
                    app.invoke_confirmation_answered(true);
                }
                self.setup(true);
                app.invoke_group_edit("group:child".into());
                self.editor.captured(stale, Ok(self.receipt(&[0])));
                assert!(!ui.get_view().preview);
                app.invoke_group_close();
                app.set_viewport_height(660.);
                assert_eq!(
                    app.get_group_items().row_data(0).unwrap().layout_summary,
                    "已记录 2/3 个应用 · 2 台显示器"
                );
            }
            2 => {
                (self.capture)("wl07-cards-light.png");
                app.set_dark_theme(true);
                open();
                act(LayoutAction::Record);
                let ticket = self.ticket();
                let targets = app.global::<GroupTargets>();
                targets.set_groups_tab(true);
                app.invoke_group_add("group:child".into());
                assert!(
                    ui.get_view().blocked
                        && !ui.get_view().automatic
                        && ui.get_view().hint.contains("停用")
                );
                assert!(matches!(
                    self.commands.borrow().last(),
                    Some(Command::Cancel)
                ));
                let n = self.commands.borrow().len();
                act(LayoutAction::Record);
                act(LayoutAction::Restore);
                assert_eq!(n, self.commands.borrow().len());
                self.editor.captured(ticket, Ok(self.receipt(&[0])));
                assert!(!ui.get_view().preview);
                app.invoke_reveal_group_layout();
                (self.icons)(app.get_group_selected());
            }
            3 => {
                (self.capture)("wl07-nested-dark.png");
                app.invoke_group_remove("group:child".into());
                assert!(ui.get_view().automatic);
                app.global::<GroupTargets>().set_groups_tab(false);
                (self.icons)(app.get_group_selected());
                app.invoke_reveal_group_layout();
                ui.set_selected(1);
                assert!(app.invoke_icon_visible(8, 1));
            }
            4 => {
                (self.capture)("wl07-layout-dark.png");
                app.set_dark_theme(false);
                (self.capture)("wl07-layout-light.png");
                app.set_dark_theme(true);
                act(LayoutAction::Automatic);
                assert!(
                    !ui.get_view().automatic && ui.get_view().existing && ui.get_view().order,
                    "disabling automatic restore preserves dependent choices"
                );
                (self.capture)("wl07-options-disabled-dark.png");
                act(LayoutAction::Automatic);
                assert!(
                    ui.get_view().automatic && ui.get_view().existing && ui.get_view().order,
                    "reenabling automatic restore retains dependent choices"
                );
                act(LayoutAction::Record);
                self.editor
                    .captured(self.ticket(), Ok(self.receipt(&[0, 2])));
                assert!(ui.get_view().difference.contains("保留 1"));
                ui.invoke_act(LayoutAction::Toggle, 1);
                assert!(ui.get_view().difference.contains("移除 1"));
                ui.invoke_act(LayoutAction::Toggle, 1);
                app.invoke_reveal_group_layout();
                key(Key::Tab);
                key(Key::Tab);
                key(Key::Tab);
                key(Key::Tab);
                assert_eq!(ui.get_selected(), 1);
            }
            5 => {
                (self.capture)("wl07-difference-dark.png");
                ui.invoke_act(LayoutAction::Toggle, 1);
                act(LayoutAction::Apply);
                assert_eq!(ui.get_view().frames.row_count(), 2);
                let n = self.commands.borrow().len();
                app.invoke_group_save_and_run();
                app.invoke_group_save_and_run();
                let (request, publication) = {
                    let commands = self.commands.borrow();
                    let [Command::Save(request, g, base)] = &commands[n..] else {
                        panic!("one save")
                    };
                    assert!(
                        !g.layout
                            .as_ref()
                            .unwrap()
                            .windows
                            .iter()
                            .any(|w| w.app_id == self.apps[1].id)
                    );
                    (*request, Arc::new(base.with_group(g.clone()).unwrap()))
                };
                self.editor.snapshot(Arc::new(Snapshot {
                    catalog: Arc::new(Catalog::new(self.apps, &ApplicationLibrary::empty(), &[])),
                    config: Arc::default(),
                    history: Arc::default(),
                    cache: Arc::default(),
                    library: Arc::new(ApplicationLibrary::empty()),
                    groups: publication.clone(),
                    groups_available: true,
                    enabled_workspace: None,
                }));
                for _ in 0..2 {
                    self.editor.saved(
                        request,
                        Ok(velo_slint::core::service::GroupSave::Published(
                            publication.clone(),
                        )),
                    );
                }
                assert!(matches!(
                    &self.commands.borrow()[n + 1..],
                    [Command::Run { retry: None, .. }]
                ));
                app.set_viewport_width(660.);
                app.set_viewport_height(540.);
                self.report(false);
            }
            6 => {
                (self.capture)("wl07-report-dark.png");
                let n = self.commands.borrow().len();
                ui.invoke_restore_report("500".into());
                // Tab past the two page tabs and Edit. Enter must only restore.
                for _ in 0..4 {
                    key(Key::Tab);
                }
                key(Key::Return);
                assert!(matches!(
                    &self.commands.borrow()[n..],
                    [Command::Restore(_)]
                ));
                app.set_dark_theme(false);
                self.report(true);
            }
            7 => {
                (self.capture)("wl07-restore-light.png");
                open();
            }
            8 => {
                (self.capture)("wl07-compact-light.png");
                println!(
                    "event=wl07 L04=true L17=true L18=true scale={} synthetic=true",
                    app.window().scale_factor()
                );
            }
            _ => unreachable!(),
        }
    }
}
