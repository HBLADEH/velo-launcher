//! The UI owns only the current snapshot, display rows and bounded image LRU.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use crate::platform::windows::window::NativeWindow;
use crate::platform::windows::{interaction, preferences, updater};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::WinitWindowAccessor;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use velo_slint::core::calculator;
use velo_slint::core::config::Config;
use velo_slint::core::direct_open::{self, Classification};
use velo_slint::core::group_layout::{LayoutMode, layout_eligibility};
use velo_slint::core::group_run::Report;
use velo_slint::core::launch::{self, APPS_FOLDER_PREFIX, Action};
use velo_slint::core::launch_groups::{CaptureTicket, Group};
use velo_slint::core::model::AppItem;
use velo_slint::core::search_aliases::{AliasError, SearchAliases};
use velo_slint::core::service::{
    AliasSaveError, DirectTarget, Event, IconTarget, InstallProgress, LaunchIntent, LaunchOutcome,
    Manage, Options, Runtime, Snapshot, StaleAlias, WorkspaceUserRequest,
};
use velo_slint::core::system_tools::{Prompt as SystemPrompt, needs_confirmation};
use velo_slint::core::update::DownloadProgress;
use velo_slint::core::workspace::{
    actions::{Success as WorkspaceSuccess, WorkspaceAction},
    config::WorkspaceConfig,
};
use velo_slint::core::{icons, normalize::normalize, service};
use velo_slint::platform::windows::launch::Failure as LaunchFailure;
use velo_slint::platform::windows::window_switch::{self, Outcome, SwitchTicket};
use velo_slint::platform::windows::{workspace::Foreground, workspace_actions::Application};

use crate::context_menu::application_action as menu_action;
use crate::{
    AppWindow, Confirmation, LauncherItem, SettingsDraft, confirmations, context_menu, navigation,
    ui,
};

struct SearchPosition {
    query: SharedString,
    selected_id: SharedString,
    scroll_y: f32,
}

impl SearchPosition {
    fn capture(app: &AppWindow) -> Self {
        Self {
            query: app.get_input_text(),
            selected_id: app.get_selected_id(),
            scroll_y: app.get_result_scroll_y(),
        }
    }
}

struct PickingSession {
    origin: SearchPosition,
    before_view: Option<SearchPosition>,
}

struct GroupRunSession {
    run_id: u64,
    group_id: String,
    origin: Option<SearchPosition>,
    groups_open: bool,
    presentation: u64,
    view: u64,
    submission_handled: bool,
    workspace_origin: bool,
    capture: Option<CaptureTicket>,
}

struct AliasEditor {
    id: String,
    release: Vec<StaleAlias>,
}

pub struct Controller {
    alias_editor: RefCell<Option<AliasEditor>>,
    groups: RefCell<Option<Rc<crate::group_editor::Controller>>>,
    picking: RefCell<Option<PickingSession>>,
    group_run: RefCell<Option<GroupRunSession>>,
    group_report_return: RefCell<Option<SearchPosition>>,
    group_view: Cell<u64>,
    app: slint::Weak<AppWindow>,
    lifecycle: Rc<crate::lifecycle::Controller>,
    confirmations: Rc<confirmations::Controller>,
    runtime: Rc<RefCell<Runtime>>,
    telemetry_timer: slint::Timer,
    snapshot: RefCell<Option<Arc<Snapshot>>>,
    choices: RefCell<Vec<Arc<AppItem>>>,
    lengths: Cell<[usize; 3]>,
    images: RefCell<icons::Lru<slint::Image>>,
    requested_icons: RefCell<Vec<String>>,
    viewport_queued: Cell<bool>,
    group_icons_active: Cell<bool>,
    dirty: Cell<bool>,
    diagnostics: bool,
    configured: Cell<bool>,
    hotkey_override: bool,
    observer: Option<crate::measurement::Observer>,
    files: Rc<crate::file_search_ui::Controller>,
    direct_generation: velo_slint::core::indexer::Generation,
    direct_busy: Cell<bool>,
}

impl Controller {
    pub(crate) fn enabled_workspace(&self) -> Option<Arc<WorkspaceConfig>> {
        self.snapshot.borrow().as_ref()?.enabled_workspace.clone()
    }

    pub(crate) fn workspace_config(&self) -> Option<Arc<WorkspaceConfig>> {
        let snapshot = self.snapshot.borrow();
        let snapshot = snapshot.as_ref()?;
        snapshot.enabled_workspace.clone().or_else(|| {
            // A disabled layout is needed only when editing it or using the explicit preview.
            WorkspaceConfig::read(&snapshot.config).ok().map(Arc::new)
        })
    }

    pub(crate) fn workspace_action(
        &self,
        action: WorkspaceAction,
        target: Option<(Foreground, Application)>,
        owner: isize,
    ) -> bool {
        self.runtime.borrow().workspace(action, target, owner)
    }

    pub(crate) fn save_workspace(&self, config: WorkspaceConfig) -> bool {
        self.runtime
            .borrow()
            .manage(Manage::SaveWorkspace(Box::new(config)))
    }

    pub(crate) fn workspace_user_action(&self, request: WorkspaceUserRequest) -> bool {
        self.runtime.borrow_mut().workspace_user(request)
    }

    pub(crate) fn workspace_groups(
        &self,
    ) -> Option<Arc<velo_slint::core::launch_groups::Collection>> {
        self.runtime.borrow().group_snapshot()
    }

    pub(crate) fn launch_workspace_group(&self, id: &str) -> bool {
        self.launch_group_internal(id.to_owned(), None, false)
    }

    pub fn connect(
        app: &AppWindow,
        confirmations: Rc<confirmations::Controller>,
        identity: &crate::platform::windows::instance::Identity,
        diagnostics: bool,
        lifecycle: Rc<crate::lifecycle::Controller>,
        hotkey_override: bool,
        observer: Option<crate::measurement::Observer>,
    ) -> velo_slint::core::Result<Rc<Self>> {
        let directory = &identity.data_dir;
        let options = lifecycle
            .hotkey_client()
            .map(|hotkey| {
                let startup = (!identity.is_portable())
                    .then(|| preferences::Startup::for_instance(identity))
                    .transpose()?;
                Ok::<_, velo_slint::core::DataError>(Options {
                    hotkey,
                    double_tap: lifecycle.double_tap_client(),
                    startup,
                    identity: identity.clone(),
                })
            })
            .transpose()?;
        let weak_app = app.as_weak();
        let runtime = Runtime::start_with_options(directory, options, move || {
            let _ = weak_app.upgrade_in_event_loop(|app| app.invoke_backend_changed());
        })?;
        let runtime = Rc::new(RefCell::new(runtime));
        let telemetry_timer = slint::Timer::default();
        if runtime.borrow().telemetry_scheduled() {
            let weak = Rc::downgrade(&runtime);
            // A wall-clock check also handles a suspended computer missing midnight.
            telemetry_timer.start(
                slint::TimerMode::Repeated,
                Duration::from_secs(61),
                move || {
                    if let Some(runtime) = weak.upgrade()
                        && let Ok(mut runtime) = runtime.try_borrow_mut()
                    {
                        runtime.check_telemetry();
                    }
                },
            );
        }
        let files = crate::file_search_ui::Controller::connect(app, runtime.clone());
        let controller = Rc::new(Self {
            alias_editor: RefCell::default(),
            groups: RefCell::new(None),
            picking: RefCell::new(None),
            group_run: RefCell::default(),
            group_report_return: RefCell::default(),
            group_view: Cell::default(),
            app: app.as_weak(),
            lifecycle,
            confirmations,
            runtime,
            telemetry_timer,
            files,
            direct_generation: Default::default(),
            direct_busy: Cell::new(false),
            snapshot: RefCell::new(None),
            choices: RefCell::default(),
            lengths: Cell::new([0; 3]),
            images: RefCell::new(icons::Lru::new(icons::BUDGET - icons::TRANSFER_BUDGET)),
            requested_icons: RefCell::default(),
            viewport_queued: Cell::new(false),
            group_icons_active: Cell::new(false),
            dirty: Cell::new(false),
            diagnostics,
            configured: Cell::new(false),
            hotkey_override,
            observer,
        });
        app.set_business_enabled(true);
        app.set_business_status("正在读取应用索引…".into());
        app.set_data_directory(directory.to_string_lossy().into_owned().into());
        app.set_third_party_licenses(
            Rc::new(VecModel::from(vec![
                crate::LicenseEntry {
                    title: "界面图标采用 Microsoft Fluent UI System Icons（MIT License）。".into(),
                    text: include_str!("../ui/assets/fluent/LICENSE.txt").into(),
                },
                crate::LicenseEntry {
                    title: "拼音检索数据来源：go-pinyin（MIT License）。".into(),
                    text: include_str!("../licenses/go-pinyin-MIT.txt").into(),
                },
                crate::LicenseEntry {
                    title: "Unicode 数据源自 Go（BSD License）。".into(),
                    text: include_str!("../licenses/Go-BSD.txt").into(),
                },
                crate::LicenseEntry {
                    title: "Everything 本机 IPC 协议参考官方 SDK（MIT License）。".into(),
                    text: include_str!("../licenses/Everything-SDK-MIT.txt").into(),
                },
            ]))
            .into(),
        );
        let weak = Rc::downgrade(&controller);
        app.on_backend_changed(move || {
            if let Some(controller) = weak.upgrade() {
                controller.receive();
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_input_edited(move |_| {
            if let Some(controller) = weak.upgrade() {
                controller.cancel_direct();
                if controller.group_run.borrow().is_some() {
                    controller.advance_group_view();
                }
                if let Some(app) = controller.app.upgrade() {
                    if app.get_file_mode() {
                        controller.files.input(&app.get_input_text());
                    } else {
                        if let Some(picking) = controller.picking.borrow_mut().as_mut()
                            && picking.before_view.take().is_some()
                        {
                            app.set_picking_viewing(false);
                        }
                        controller.render(false);
                    }
                }
                if let (Some(observer), Some(app)) =
                    (&controller.observer, controller.app.upgrade())
                {
                    observer.input(&app, app.get_input_text().len());
                }
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_launch_original(move |id| {
            if let Some(controller) = weak.upgrade()
                && let Some(app) = controller.app.upgrade()
                && !id.is_empty()
                && app.get_launch_original_id() == id
                && app.get_selected_id() == id
                && app.get_file_active()
                && !app.get_file_mode()
            {
                controller.choose_application(&id, Action::Launch, true);
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_item_chosen(move |id| {
            if let Some(controller) = weak.upgrade() {
                controller.item_chosen(&id);
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_alias_save(move || {
            if let Some(controller) = weak.upgrade() {
                controller.save_aliases(false);
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_alias_release(move || {
            if let Some(controller) = weak.upgrade() {
                controller.save_aliases(true);
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_alias_cancel(move || {
            if let Some(controller) = weak.upgrade()
                && let Some(app) = controller.app.upgrade()
                && !app.get_alias_busy()
            {
                controller.close_alias_editor(&app);
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_alias_text_changed(move |_| {
            if let Some(controller) = weak.upgrade()
                && let Some(app) = controller.app.upgrade()
                && let Some(editor) = controller.alias_editor.borrow_mut().as_mut()
                && !app.get_alias_busy()
                && !editor.release.is_empty()
            {
                editor.release.clear();
                app.set_alias_needs_release(false);
                app.set_alias_notice("".into());
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_item_pin_toggled(move |id| {
            if let Some(controller) = weak.upgrade() {
                controller.toggle_pin(&id);
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_pinned_item_moved(move |id, target| {
            let Some(controller) = weak.upgrade() else {
                return false;
            };
            let Some(app) = controller.app.upgrade() else {
                return false;
            };
            if controller.picking.borrow().is_some() {
                return false;
            }
            request_management(
                &app,
                &controller.runtime.borrow(),
                Manage::MovePin {
                    id: id.to_string(),
                    target: target.to_string(),
                },
            )
        });
        let weak = Rc::downgrade(&controller);
        app.on_settings_requested(move || {
            if let Some(controller) = weak.upgrade() {
                controller.settings();
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_layout_preview_changed(move || {
            if let Some(controller) = weak.upgrade()
                && let Some(app) = controller.app.upgrade()
                && !app.get_is_home()
                && let Some(snapshot) = controller.snapshot.borrow().as_ref()
            {
                update_preview(&app, snapshot);
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_telemetry_requested(move || {
            if let Some(controller) = weak.upgrade()
                && let Some(app) = controller.app.upgrade()
                && !controller.runtime.borrow().request_telemetry_preview()
            {
                ui::telemetry_preview(&app, None);
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_system_expansion_changed(move || {
            if let Some(controller) = weak.upgrade() {
                controller.render(true);
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_settings_save(move || {
            if let Some(controller) = weak.upgrade() {
                controller.save();
            }
        });
        let weak_app = app.as_weak();
        app.on_copy_text(move |text| {
            weak_app
                .upgrade()
                .as_ref()
                .and_then(owner)
                .is_some_and(|hwnd| interaction::copy_text(hwnd, &text))
        });
        let weak = Rc::downgrade(&controller);
        app.on_application_menu(move |id, from_frequent, keyboard| {
            if let Some(controller) = weak.upgrade() {
                controller.application_menu(&id, from_frequent, keyboard);
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_group_menu(move |id, x, y, keyboard| {
            if let Some(controller) = weak.upgrade()
                && let Some(app) = controller.app.upgrade()
                && app.get_groups_open()
                && app.get_group_mode() == 0
            {
                let anchor = if keyboard {
                    context_menu::Anchor::control(x, y, 32., true)
                } else {
                    context_menu::Anchor::cursor(&app)
                };
                controller.group_menu(&app, &id, anchor, false);
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_application_delete(move |id| {
            if let Some(controller) = weak.upgrade() {
                controller.confirm_removal(&id, false);
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_import_commit(move || {
            if let Some(controller) = weak.upgrade()
                && let Some(app) = controller.app.upgrade()
            {
                let paths = app
                    .get_preview_entries()
                    .iter()
                    .filter(|e| e.valid)
                    .map(|e| e.path.as_str().into())
                    .collect();
                controller.manage(Manage::Import(paths));
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_backup_requested(move |open| {
            if let Some(controller) = weak.upgrade()
                && let Some(app) = controller.app.upgrade()
            {
                if open {
                    if let Some(owner) = owner(&app) {
                        controller.manage(Manage::OpenBackups(owner));
                    }
                } else {
                    controller.manage(Manage::Backup);
                }
            }
        });
        let weak = Rc::downgrade(&controller);
        let portable_distribution = app.get_portable_distribution();
        app.on_update_requested(move |install| {
            if let Some(controller) = weak.upgrade() {
                if install && !portable_distribution {
                    controller.confirm_update();
                } else {
                    controller.update(install);
                }
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_environment_changed(move || {
            if let Some(controller) = weak.upgrade()
                && let Some(snapshot) = controller.snapshot.borrow().as_ref()
            {
                controller.preferences(&snapshot.config);
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_refresh_requested(move || {
            if let Some(controller) = weak.upgrade() {
                controller.runtime.borrow().refresh();
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_icon_viewport_changed(move || {
            if let Some(controller) = weak.upgrade() {
                controller.queue_viewport();
            }
        });
        let weak = Rc::downgrade(&controller);
        ui::connect_commands(app, move |app, home, direction| {
            let Some(controller) = weak.upgrade() else {
                return;
            };
            if app.get_file_mode() {
                controller.files.navigate(app, direction);
                return;
            }
            let choices = controller.choices.borrow();
            let lengths = if app.get_is_home() {
                controller.lengths.get()
            } else {
                [choices.len(), 0, 0]
            };
            let columns = if home {
                app.get_grid_columns() as usize
            } else {
                1
            };
            let rows = navigation::choice_rows(&lengths, columns);
            let current = choices
                .iter()
                .position(|item| item.id == app.get_selected_id().as_str());
            if let Some(index) = navigation::navigate(&rows, current, direction) {
                app.set_selected_id(choices[index].id.as_str().into());
                app.invoke_ensure_selection_visible(index as i32);
            }
        });
        let weak = Rc::downgrade(&controller);
        *controller.groups.borrow_mut() = Some(crate::group_editor::Controller::connect(
            app,
            controller.confirmations.clone(),
            group_foreground,
            move |command| {
                let Some(controller) = weak.upgrade() else {
                    return false;
                };
                match command {
                    crate::group_editor::Command::Save(request_id, group, base) => controller
                        .runtime
                        .borrow()
                        .save_group(request_id, group, base),
                    crate::group_editor::Command::Delete(id, base) => controller
                        .runtime
                        .borrow()
                        .manage(Manage::DeleteGroup(id, base)),
                    crate::group_editor::Command::Detection(ticket, path) => {
                        controller.runtime.borrow().group_detection(ticket, path)
                    }
                    crate::group_editor::Command::Capture(group, ticket) => {
                        controller.request_layout(group, Some(ticket))
                    }
                    crate::group_editor::Command::Restore(group) => {
                        controller.request_layout(group, None)
                    }
                    crate::group_editor::Command::Run { id, retry } => {
                        controller.launch_group(id, retry)
                    }
                    crate::group_editor::Command::Activate {
                        run_id,
                        group_id,
                        item,
                    } => {
                        let Some(app) = controller.app.upgrade() else {
                            return false;
                        };
                        let ticket = SwitchTicket::new(item);
                        controller.queue_switch(
                            &app,
                            LaunchIntent::ActivateOnly {
                                run_id,
                                group_id,
                                ticket,
                            },
                        )
                    }
                    crate::group_editor::Command::Cancel => {
                        controller.runtime.borrow().cancel_group();
                        true
                    }
                    crate::group_editor::Command::FinishResultDraft => {
                        controller.finish_picking();
                        true
                    }
                    crate::group_editor::Command::ReturnFromReport => {
                        controller.return_from_group_report()
                    }
                }
            },
        ));
        let weak = Rc::downgrade(&controller);
        app.on_group_interaction_left(move || {
            if let Some(controller) = weak.upgrade() {
                controller.cancel_direct();
                controller.advance_group_view();
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_group_focus_lost(move || {
            if let Some(controller) = weak.upgrade() {
                controller.group_focus_lost();
            }
        });
        controller.connect_picking(app);
        Ok(controller)
    }

    fn receive(self: &Rc<Self>) {
        let events = self.runtime.borrow().drain();
        let Some(app) = self.app.upgrade() else {
            return;
        };
        for event in events {
            match event {
                Event::TelemetryPreview(preview) => ui::telemetry_preview(&app, preview),
                Event::TelemetrySent => {
                    if app.get_telemetry_expanded() {
                        app.invoke_telemetry_requested();
                    }
                }
                Event::MenuAvailability {
                    ticket,
                    directory,
                    admin,
                } => context_menu::update_application_capabilities(ticket, directory, admin),
                Event::GroupDetection { ticket, result } => {
                    if let Some(editor) = self.groups.borrow().as_ref() {
                        editor.detection_ready(ticket, result);
                    }
                }
                Event::GroupElevationPrompt {
                    run_id,
                    name,
                    members,
                } => {
                    let current = self.group_run.borrow().as_ref().is_some_and(|run| {
                        run.run_id == run_id
                            && run.view == self.group_view.get()
                            && run.presentation == self.group_presentation()
                    });
                    let workspace_origin = self
                        .group_run
                        .borrow()
                        .as_ref()
                        .is_some_and(|run| run.run_id == run_id && run.workspace_origin);
                    if current && workspace_origin && !app.get_presented() {
                        app.invoke_desktop_event(
                            velo_slint::platform::windows::desktop::Event::Open as i32,
                        );
                    }
                    if current && group_foreground(&app) && !app.get_native_dialog_active() {
                        self.confirm_group_elevation(run_id, name, members);
                    } else {
                        self.runtime.borrow().answer_group_prompt(run_id, false);
                    }
                }
                Event::GroupCaptured { run_id, result } => {
                    let ticket = self
                        .group_run
                        .borrow()
                        .as_ref()
                        .filter(|run| run.run_id == run_id)
                        .and_then(|run| run.capture);
                    if let Some(ticket) = ticket {
                        self.group_run.take();
                        if let Some(editor) = self.groups.borrow().as_ref() {
                            editor.captured(ticket, result);
                        }
                    }
                }
                Event::GroupRun(report) => self.group_run_report(&app, *report),
                Event::GroupSaved { request_id, result } => {
                    let editor = self.groups.borrow().clone();
                    if let Some(editor) = editor {
                        editor.saved(request_id, result);
                    }
                }
                Event::Snapshot(snapshot) => {
                    app.set_workspace_enabled(snapshot.enabled_workspace.is_some());
                    let editor = self.groups.borrow().clone();
                    if let Some(editor) = &editor {
                        editor.snapshot(snapshot.clone());
                    }
                    if let Some(observer) = &self.observer {
                        observer.event(
                            "catalog_published",
                            &format!("count={}", snapshot.catalog.len()),
                        );
                    }
                    app.set_business_revision(app.get_business_revision().wrapping_add(1));
                    if self.diagnostics {
                        velo_slint::diagnostic!(
                            "event=catalog_published count={}",
                            snapshot.catalog.len()
                        );
                    }
                    let first = !self.configured.replace(true);
                    let config_changed = self
                        .snapshot
                        .borrow()
                        .as_ref()
                        .is_none_or(|old| old.config != snapshot.config);
                    if first {
                        let hotkey = if self.hotkey_override {
                            app.get_hotkey_draft()
                        } else {
                            snapshot.config.hotkey.as_str().into()
                        };
                        app.invoke_hotkey_apply(hotkey);
                    } else if self
                        .snapshot
                        .borrow()
                        .as_ref()
                        .is_some_and(|old| old.config.hotkey != snapshot.config.hotkey)
                    {
                        app.invoke_hotkey_committed(snapshot.config.hotkey.as_str().into());
                    }
                    if config_changed {
                        self.preferences(&snapshot.config);
                    }
                    if first {
                        let listener = self.lifecycle.double_tap_client();
                        if let Err(error) = crate::platform::windows::double_tap::Mode::parse(
                            &snapshot.config.double_tap,
                        )
                        .and_then(|mode| listener.prepare(mode))
                        .and_then(|()| listener.finish(true))
                        {
                            app.set_platform_error(
                                format!("双击呼出不可用，请重新保存设置。{error}").into(),
                            );
                        }
                    }
                    app.set_grid_results(snapshot.config.result_layout == "grid");
                    app.set_show_pinned_projects(snapshot.config.show_pinned_projects);
                    app.set_show_frequent_projects(snapshot.config.show_frequent_projects);
                    app.set_show_system_shortcuts(snapshot.config.show_system_shortcuts);
                    self.files.configure(&snapshot.config.everything);
                    app.set_space_launch(snapshot.config.space_launch);
                    app.set_disable_hotkey_fullscreen(snapshot.config.disable_hotkey_fullscreen);
                    app.set_keep_open_on_blur(snapshot.config.keep_open_on_blur);
                    app.set_show_on_cursor_monitor(snapshot.config.show_on_cursor_monitor);
                    app.set_custom_items(
                        Rc::new(VecModel::from(
                            snapshot
                                .library
                                .applications
                                .iter()
                                .flatten()
                                .map(|item| LauncherItem {
                                    id: item.id.as_str().into(),
                                    name: item.name.as_str().into(),
                                    subtitle: item.path.as_str().into(),
                                    icon_key: if item.is_folder() { "folder" } else { "" }.into(),
                                    fallback: item
                                        .name
                                        .chars()
                                        .next()
                                        .unwrap_or('?')
                                        .to_uppercase()
                                        .to_string()
                                        .into(),
                                    ..LauncherItem::default()
                                })
                                .collect::<Vec<_>>(),
                        ))
                        .into(),
                    );
                    *self.snapshot.borrow_mut() = Some(snapshot);
                    if app.get_telemetry_expanded() {
                        app.invoke_telemetry_requested();
                    }
                    if first || app.get_presented() {
                        self.render_with_selection(true, app.get_alias_busy());
                    } else {
                        self.dirty.set(true);
                    }
                    if first {
                        app.invoke_startup_configuration_ready(true);
                    }
                    if let Some(editor) = editor {
                        editor.check_saved_snapshot();
                    }
                }
                Event::Status { scanning, notice } => {
                    if let Some(observer) = &self.observer {
                        observer.event(
                            "index_status",
                            &format!("scanning={scanning} warning={}", !notice.is_empty()),
                        );
                    }
                    if !self.configured.get() && !scanning && !notice.is_empty() {
                        app.invoke_startup_configuration_ready(false);
                    }
                    app.set_scanning(scanning);
                    app.set_business_status(notice.into());
                    if self.diagnostics {
                        velo_slint::diagnostic!(
                            "event=index_status scanning={scanning} warning={}",
                            !notice.is_empty()
                        );
                    }
                }
                Event::Icons { ticket, items } if ticket.current() && app.get_presented() => {
                    for item in items {
                        let cost = item.pixels.cost();
                        let pixels =
                            slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                                &item.pixels.rgba,
                                item.pixels.width,
                                item.pixels.height,
                            );
                        self.images.borrow_mut().insert(
                            item.key,
                            slint::Image::from_rgba8(pixels),
                            cost,
                        );
                    }
                    self.apply_icons(&app, false);
                    if let Some(observer) = &self.observer {
                        let cache = self.images.borrow();
                        observer.event(
                            "icon_cache",
                            &format!(
                                "entries={} cpu_and_texture_estimate_bytes={}",
                                cache.len(),
                                cache.bytes()
                            ),
                        );
                    }
                    if self.diagnostics {
                        let cache = self.images.borrow();
                        velo_slint::diagnostic!(
                            "event=icon_cache entries={} cpu_and_texture_estimate_bytes={}",
                            cache.len(),
                            cache.bytes()
                        );
                    }
                }
                Event::Icons { .. } => {}
                Event::SystemPrompt(prompt) => {
                    self.confirm_system_action(prompt);
                }
                Event::Launched {
                    id,
                    intent,
                    result,
                    history_saved,
                } => {
                    if let Some(ticket) = intent.ticket() {
                        let manual = matches!(intent, LaunchIntent::ActivateOnly { .. });
                        if self.diagnostics {
                            velo_slint::diagnostic!(
                                "event=switch_completed manual={manual} result={result:?} history_saved={history_saved}"
                            );
                        }
                        if self
                            .lifecycle
                            .finish_switch(&app, ticket, result.succeeded(), manual)
                        {
                            if let Some(message) = switch_notice(result) {
                                if manual {
                                    app.set_group_notice(message.into());
                                } else {
                                    app.set_selection_notice(message.into());
                                    app.set_launch_original_id(id.into());
                                }
                            } else if !history_saved {
                                app.set_selection_notice(
                                    "操作成功，但历史记录保存失败，请检查数据目录权限".into(),
                                );
                            }
                        }
                        continue;
                    }
                    app.invoke_launch_finished(result.succeeded());
                    if let Some(error) = match result {
                        LaunchOutcome::Failed(error) => Some(error),
                        LaunchOutcome::Cancelled => Some(LaunchFailure::Cancelled),
                        _ => None,
                    } {
                        let folder = self.snapshot.borrow().as_ref().is_some_and(|snapshot| {
                            snapshot
                                .catalog
                                .item(&id)
                                .is_some_and(|item| item.is_folder())
                        });
                        let notice = if folder {
                            match error {
                                LaunchFailure::MissingTarget => "找不到文件夹，可能已移动或删除",
                                LaunchFailure::Cancelled => "已取消打开文件夹",
                                _ => "无法打开文件夹，请检查路径或访问权限后重试",
                            }
                        } else {
                            error.message()
                        };
                        app.set_selection_notice(notice.into());
                        if error == LaunchFailure::MissingTarget {
                            self.confirm_removal(&id, true);
                        }
                    } else if !history_saved {
                        app.set_selection_notice(
                            "应用已启动，但历史记录保存失败，请检查数据目录权限".into(),
                        );
                    }
                    if self.diagnostics {
                        velo_slint::diagnostic!(
                            "event=launch_completed success={} history_saved={history_saved}",
                            result.succeeded()
                        );
                    }
                }
                Event::WorkspaceFinished { action, result } => {
                    let message = match result {
                        Ok(WorkspaceSuccess::Opened) => format!("已打开{}", action.label()),
                        Ok(WorkspaceSuccess::ShortcutSubmitted) => {
                            format!("已提交「{}」快捷键", action.label())
                        }
                        Ok(_) => "工作台动作已完成".into(),
                        Err(error) => error.message().to_string(),
                    };
                    app.set_workspace_notice(message.into());
                    if self.diagnostics {
                        velo_slint::diagnostic!(
                            "event=workspace_action_finished action={action:?} result={result:?}"
                        );
                    }
                    if let Some(observer) = &self.observer {
                        observer.event(
                            "workspace_action_finished",
                            &format!("action={action:?} result={result:?}"),
                        );
                    }
                }
                Event::WorkspaceUserActionFinished {
                    kind,
                    ticket,
                    result,
                } => {
                    let message = match result {
                        Ok(WorkspaceSuccess::Opened) => "已打开动作目标",
                        Ok(WorkspaceSuccess::ShortcutSubmitted) => "已提交快捷键步骤",
                        Ok(WorkspaceSuccess::TextSubmitted) => "已提交文本输入",
                        Ok(WorkspaceSuccess::ScriptCompleted) => "脚本已完成",
                        Err(error) => error.message(),
                    };
                    if app.get_workspace_action_ticket() == ticket {
                        app.set_workspace_notice(message.into());
                    }
                    if self.diagnostics {
                        velo_slint::diagnostic!(
                            "event=workspace_user_action_finished kind={kind} result={result:?}"
                        );
                    }
                    if let Some(observer) = &self.observer {
                        observer.event(
                            "workspace_user_action_finished",
                            &format!("kind={kind} result={result:?}"),
                        );
                    }
                }
                Event::Managed { kind, result } => {
                    if kind == "search_aliases" {
                        self.aliases_saved(&app, result);
                        continue;
                    }
                    if kind == "workspace" {
                        let (saved, message) = match result {
                            Ok(message) => (true, message),
                            Err(error) => {
                                velo_slint::diagnostic!(
                                    "event=workspace_save_failed operation={}",
                                    error.operation
                                );
                                (
                                    false,
                                    match error.operation {
                                        "verify Workspace script" => {
                                            "无法验证脚本文件，请检查路径或文件占用情况"
                                        }
                                        "read backup source" | "create backup" | "write backup"
                                        | "flush backup" | "commit backup" => {
                                            "旧工作台配置备份失败，设置尚未保存"
                                        }
                                        _ => "工作台设置未保存，请检查数据目录权限后重试",
                                    }
                                    .into(),
                                )
                            }
                        };
                        app.invoke_workspace_saved(saved, message.into());
                        continue;
                    }
                    if kind == "group_delete" {
                        let editor = self.groups.borrow().clone();
                        if let Some(editor) = editor {
                            editor.deleted(result.is_ok());
                        }
                        continue;
                    }
                    if kind == "reorder_pin" {
                        app.invoke_finish_pin_reorder();
                    }
                    app.set_management_busy(false);
                    match result {
                        Ok(message) => {
                            if kind == "backup" {
                                let folder = Path::new(&message)
                                    .file_name()
                                    .and_then(|name| name.to_str())
                                    .unwrap_or(&message);
                                app.set_backup_path(folder.into());
                            } else {
                                app.set_selection_notice(message.as_str().into());
                                app.set_import_notice(message.as_str().into());
                            }
                            if kind == "group_pin" {
                                app.set_group_notice(message.as_str().into());
                            }
                            app.set_settings_notice(
                                if kind == "backup" {
                                    "配置备份已保存"
                                } else {
                                    &message
                                }
                                .into(),
                            );
                            if kind == "settings" {
                                if let Some(snapshot) = self.snapshot.borrow().as_ref() {
                                    app.invoke_hotkey_committed(
                                        snapshot.config.hotkey.as_str().into(),
                                    );
                                }
                                app.invoke_show_appearance(false);
                            }
                        }
                        Err(error) => {
                            let notice = match error.operation {
                                "backup settings" => {
                                    "配置备份失败，请检查文件占用、目录权限和磁盘空间"
                                }
                                "reserve global hotkey" => {
                                    "快捷键被占用或不可用，原快捷键和设置已保留"
                                }
                                "validate global hotkey" => "快捷键格式无效，请重新录制",
                                "validate login startup command" => {
                                    "登录启动命令过长，请将程序或数据目录移到较短路径后重试"
                                }
                                "update login startup" => {
                                    "登录启动项修改或恢复失败，请检查权限与 Windows 启动设置"
                                }
                                "import entries" => "每次最多导入 100 个项目，请减少预览后重试",
                                "add home pin" => "首页最多固定 200 项，请取消一项固定后重试",
                                "reorder home pins" => "固定项目已变化，请重新拖动排序",
                                "dismiss frequent item" => "该项目已不可用，请刷新后重试",
                                "pin launch group" => "启动组合已不可用，请返回列表后重试",
                                "pin folder path" | "read pinned folder" => {
                                    "无法固定文件夹，请检查路径或访问权限后重试"
                                }
                                _ => "操作未完成，原文件已保留；请检查文件或目录权限后重试",
                            };
                            app.set_settings_notice(notice.into());
                            app.set_import_notice(notice.into());
                            app.set_selection_notice(notice.into());
                            if kind == "group_pin" {
                                app.set_group_notice(notice.into());
                            }
                            velo_slint::diagnostic!(
                                "event=management_failed operation={}",
                                error.operation
                            );
                        }
                    }
                }
                Event::DirectProbed {
                    ticket,
                    target,
                    result,
                } => {
                    if !ticket.current() || !self.direct_busy.get() {
                        continue;
                    }
                    if !direct_active(&app) {
                        self.cancel_direct();
                        continue;
                    }
                    match result {
                        Ok(()) => {
                            let Some(app_owner) = owner(&app) else {
                                self.direct_busy.set(false);
                                continue;
                            };
                            if !self.runtime.borrow().open_direct(target, ticket, app_owner) {
                                self.direct_busy.set(false);
                                app.set_selection_notice("正在打开其他操作，请稍后重试".into());
                            }
                        }
                        Err(_) => {
                            self.direct_busy.set(false);
                            app.set_selection_notice(
                                "目录不存在或不是本地普通目录，请检查后重试".into(),
                            );
                        }
                    }
                }
                Event::DirectOpened { ticket, result } => {
                    if !ticket.current() {
                        continue;
                    }
                    self.direct_busy.set(false);
                    if !direct_active(&app) {
                        continue;
                    }
                    match result {
                        Ok(()) => {
                            app.invoke_clear_input();
                            app.invoke_hide_requested();
                        }
                        Err(_) => app.set_selection_notice(
                            "无法打开目标，请检查权限或默认浏览器后重试".into(),
                        ),
                    }
                }
                event @ (Event::FileSearch { .. }
                | Event::FileOpened { .. }
                | Event::FileUtility { .. }) => self.files.receive(event),
                Event::Update(state) => {
                    if state.scheduled {
                        // The worker already observed the progress window's first frame.
                        // Leave Settings intact until then, including its progress strip.
                        app.set_update_handoff(true);
                        app.invoke_quit_requested();
                        continue;
                    }
                    app.set_update_busy(state.busy);
                    app.set_update_handoff(matches!(
                        state.progress,
                        Some(InstallProgress::PreparingInstaller)
                    ));
                    let (percent, detail) = match state.progress {
                        Some(InstallProgress::Download(DownloadProgress::Transfer {
                            received,
                            total: Some(total),
                        })) => {
                            let percent = (received * 100 / total.get()).min(99) as i32;
                            let detail = format!(
                                "{percent}% · {} / {}",
                                download_size(received),
                                download_size(total.get())
                            );
                            (percent, detail)
                        }
                        Some(InstallProgress::Download(DownloadProgress::Transfer {
                            received,
                            total: None,
                        })) if received > 0 => (-1, format!("已下载 {}", download_size(received))),
                        _ => (-1, String::new()),
                    };
                    app.set_update_progress(percent);
                    app.set_update_progress_visible(state.progress.is_some());
                    app.set_update_progress_detail(detail.into());
                    app.set_update_message(state.message.into());
                    app.set_update_available(
                        state.info.portable.is_some()
                            || state.info.installer.is_some()
                            || state.info.manual_update.is_some(),
                    );
                    let release = state.info.release.as_ref();
                    app.set_update_version(release.map_or("", |r| r.tag_name.as_str()).into());
                    let notes = release.map_or("", |r| r.body.as_str());
                    if app.get_update_notes().as_str() != notes {
                        app.set_update_notes(notes.into());
                    }
                    app.set_update_release_label(
                        release
                            .map_or_else(String::new, |release| {
                                match release
                                    .published_at
                                    .split('T')
                                    .next()
                                    .filter(|date| !date.is_empty())
                                {
                                    Some(date) => format!("{} · {}", release.tag_name, date),
                                    None => release.tag_name.clone(),
                                }
                            })
                            .into(),
                    );
                }
            }
        }
    }

    fn connect_picking(self: &Rc<Self>, app: &AppWindow) {
        let weak = Rc::downgrade(self);
        app.on_selected_id_changed(move |_| {
            if let Some(controller) = weak.upgrade()
                && let Some(app) = controller.app.upgrade()
            {
                controller.update_build_group(&app);
            }
        });
        let callback = |action: fn(&Rc<Self>, &AppWindow)| {
            let weak = Rc::downgrade(self);
            move || {
                if let Some(controller) = weak.upgrade()
                    && let Some(app) = controller.app.upgrade()
                {
                    action(&controller, &app);
                }
            }
        };
        app.on_build_group(callback(|controller, app| {
            controller.begin_picking(app, &app.get_selected_id());
        }));
        app.on_picking_toggle_view(callback(Self::toggle_picking_view));
        app.on_picking_escape(callback(Self::escape_picking));
        app.on_picking_cancel(callback(Self::cancel_picking));
        app.on_picking_next(callback(Self::edit_picked_members));
        app.on_picking_continue(callback(|controller, app| {
            if controller.picking_active(app) && app.get_picking_count() == 1 {
                controller.open_picked_members(app, false);
            }
        }));
        app.on_group_return_to_picking(callback(Self::return_to_picking));
    }

    fn is_current_result(app: &AppWindow, id: &str) -> bool {
        !app.get_is_home()
            && !app.get_file_mode()
            && !normalize(&app.get_input_text()).is_empty()
            && app.get_result_items().iter().any(|row| row.id == id)
    }

    fn can_build_group(&self, app: &AppWindow, id: &str) -> bool {
        self.picking.borrow().is_none()
            && Self::is_current_result(app, id)
            && self
                .groups
                .borrow()
                .as_ref()
                .is_some_and(|editor| editor.can_begin_from_result(id).is_ok())
    }

    fn update_build_group(&self, app: &AppWindow) {
        app.set_can_build_group(self.can_build_group(app, &app.get_selected_id()));
    }

    fn begin_picking(self: &Rc<Self>, app: &AppWindow, id: &str) {
        if self.picking.borrow().is_some()
            || !app.get_file_active()
            || app.get_native_dialog_active()
            || app.get_native_composing()
            || app.get_has_preedit()
        {
            return;
        }
        if !Self::is_current_result(app, id) {
            app.set_selection_notice("此搜索结果已变化，请重新选择应用。".into());
            return;
        }
        let Some(editor) = self.groups.borrow().clone() else {
            return;
        };
        if let Err(notice) = editor.begin_from_result(id) {
            app.set_selection_notice(notice.into());
            return;
        }
        self.picking.replace(Some(PickingSession {
            origin: SearchPosition::capture(app),
            before_view: None,
        }));
        app.set_picking_members(true);
        self.render(true);
        app.invoke_focus_and_select_query();
    }

    fn picking_active(&self, app: &AppWindow) -> bool {
        self.picking.borrow().is_some()
            && app.get_picking_members()
            && app.get_file_active()
            && !app.get_native_dialog_active()
            && !app.get_native_composing()
            && !app.get_has_preedit()
    }

    fn toggle_picking_view(self: &Rc<Self>, app: &AppWindow) {
        if !self.picking_active(app) {
            return;
        }
        let before_view = {
            let mut session = self.picking.borrow_mut();
            let Some(picking) = session.as_mut() else {
                return;
            };
            let before_view = picking.before_view.take();
            if before_view.is_none() {
                picking.before_view = Some(SearchPosition::capture(app));
            }
            before_view
        };
        if let Some(position) = before_view {
            app.set_picking_viewing(false);
            self.restore_search(app, position);
        } else {
            app.set_picking_viewing(true);
            app.set_input_text("".into());
            self.render(false);
            app.invoke_restore_result_scroll(0.0);
        }
        app.invoke_focus_input();
    }

    fn cancel_picking(self: &Rc<Self>, app: &AppWindow) {
        if !self.picking_active(app) {
            return;
        }
        let Some(editor) = self.groups.borrow().clone() else {
            return;
        };
        let weak = Rc::downgrade(self);
        editor.request_discard_picking(move || {
            if let Some(controller) = weak.upgrade() {
                controller.finish_picking();
            }
        });
        if !app.get_confirmation_open() {
            app.invoke_focus_input();
        }
    }

    fn escape_picking(self: &Rc<Self>, app: &AppWindow) {
        if !self.picking_active(app) {
            return;
        }
        if app.get_picking_viewing() {
            self.toggle_picking_view(app);
        } else if !app.get_input_text().is_empty() {
            app.invoke_clear_input();
        } else {
            self.cancel_picking(app);
        }
    }

    fn edit_picked_members(self: &Rc<Self>, app: &AppWindow) {
        if self.picking_active(app) && app.get_picking_count() >= 2 {
            self.open_picked_members(app, true);
        }
    }

    fn open_picked_members(self: &Rc<Self>, app: &AppWindow, naming: bool) {
        let Some(editor) = self.groups.borrow().clone() else {
            return;
        };
        app.set_picking_members(false);
        if let Err(notice) = editor.edit_current_draft(naming) {
            app.set_picking_members(true);
            app.set_selection_notice(notice.into());
        }
    }

    fn return_to_picking(self: &Rc<Self>, app: &AppWindow) {
        if self.picking.borrow().is_none() {
            return;
        }
        let Some(editor) = self.groups.borrow().clone() else {
            return;
        };
        match editor.return_to_picking() {
            Ok(()) => {
                app.set_picking_members(true);
                self.render(true);
            }
            Err(notice) => app.set_group_notice(notice.into()),
        }
    }

    fn finish_picking(self: &Rc<Self>) {
        if let Some(picking) = self.picking.take()
            && let Some(app) = self.app.upgrade()
        {
            app.set_picking_members(false);
            app.set_picking_viewing(false);
            app.set_picking_count(0);
            self.restore_search(&app, picking.origin);
            app.invoke_focus_input();
        }
    }

    fn restore_search(self: &Rc<Self>, app: &AppWindow, position: SearchPosition) {
        app.set_input_text(position.query);
        self.render(false);
        let selected = if app.get_is_home() {
            visible_home_models(app)
                .iter()
                .any(|model| model.iter().any(|row| row.id == position.selected_id))
        } else {
            app.get_result_items()
                .iter()
                .any(|row| row.id == position.selected_id)
        };
        app.set_selected_id(if selected {
            position.selected_id
        } else {
            "".into()
        });
        app.invoke_restore_result_scroll(position.scroll_y);
        self.update_build_group(app);
    }

    fn cancel_direct(&self) {
        self.direct_generation.advance();
        self.direct_busy.set(false);
    }

    fn item_chosen(self: &Rc<Self>, id: &str) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        if app.get_alias_open() {
            return;
        }
        if id.starts_with("direct:") && (!direct_active(&app) || !Self::is_current_result(&app, id))
        {
            return;
        }
        if id == "direct:calculator" {
            if self.direct_busy.replace(true) {
                return;
            }
            let query = app.get_input_text().to_string();
            match calculator::evaluate(&query) {
                Ok(value) => {
                    let copied =
                        owner(&app).is_some_and(|hwnd| interaction::copy_text(hwnd, &value));
                    app.set_selection_notice(
                        if copied {
                            format!("已复制 {value}")
                        } else {
                            "复制失败，请重试".into()
                        }
                        .into(),
                    );
                    if copied
                        && self
                            .snapshot
                            .borrow()
                            .as_ref()
                            .is_some_and(|snapshot| snapshot.config.copy_calculation_collapses)
                    {
                        app.invoke_hide_requested();
                    }
                }
                Err(error) => app.set_selection_notice(error.message().into()),
            }
            self.direct_busy.set(false);
            return;
        }
        if id == "direct:url" || id == "direct:folder" {
            if self.direct_busy.replace(true) {
                return;
            }
            let query = app.get_input_text().to_string();
            let target = if id == "direct:url" {
                direct_open::web_address(&query).map(DirectTarget::Url)
            } else {
                direct_open::folder_path(&query).map(DirectTarget::Folder)
            };
            let Some(target) = target else {
                self.direct_busy.set(false);
                app.set_selection_notice("输入已变化，请重新确认".into());
                return;
            };
            if !self
                .runtime
                .borrow()
                .probe_direct(target, self.direct_generation.ticket())
            {
                self.direct_busy.set(false);
                app.set_selection_notice("正在打开其他操作，请稍后重试".into());
            }
            return;
        }
        if self.picking.borrow().is_none() {
            self.choose(id, Action::Launch);
            return;
        }
        if !self.picking_active(&app) || !app.get_result_items().iter().any(|row| row.id == id) {
            return;
        }
        let Some(editor) = self.groups.borrow().clone() else {
            return;
        };
        match editor.toggle_picked(id) {
            Ok(()) => {
                self.render(true);
                app.set_selection_notice("".into());
            }
            Err(notice) => app.set_selection_notice(notice.into()),
        }
        app.invoke_focus_input();
    }

    fn render(self: &Rc<Self>, preserve_selection: bool) {
        self.render_with_selection(preserve_selection, false);
    }

    fn render_with_selection(self: &Rc<Self>, preserve_selection: bool, keep_missing_empty: bool) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let snapshot = self.snapshot.borrow().clone();
        let Some(snapshot) = snapshot else {
            return;
        };
        if app.get_file_mode() {
            if app.get_layout_editing() {
                update_preview(&app, &snapshot);
                self.dirty.set(false);
                self.queue_viewport();
            }
            return;
        }
        let query = app.get_input_text();
        let picking = app.get_picking_members();
        let classification = if picking {
            Classification::Bypass
        } else {
            direct_open::classify_apps(&query)
        };
        let direct_item = direct_item(query.as_str(), classification);
        let unsupported = classification == Classification::Unsupported;
        app.set_direct_mode(direct_item.is_some() || unsupported);
        let show_members = picking && (app.get_picking_viewing() || normalize(&query).is_empty());
        let home = !picking && normalize(&query).is_empty();
        let editor = self.groups.borrow().clone();
        let items = if show_members {
            editor.as_ref().map_or_else(Vec::new, |editor| {
                editor.with_members(|members| {
                    members
                        .iter()
                        .map(|member| {
                            snapshot
                                .catalog
                                .group_candidate(&member.app_id)
                                .cloned()
                                .unwrap_or_else(|| {
                                    Arc::new(AppItem {
                                        id: member.app_id.clone(),
                                        name: member.display_name.clone(),
                                        ..AppItem::default()
                                    })
                                })
                        })
                        .collect()
                })
            })
        } else if picking {
            let Ok(results) = snapshot.catalog.search_group_candidates(
                &query,
                &snapshot.config,
                &snapshot.history,
                service::now(),
            ) else {
                app.set_selection_notice("搜索失败，请刷新后重试".into());
                return;
            };
            results.into_iter().map(|result| result.item).collect()
        } else if home {
            let Ok(mut groups) = refresh_home(&app, &snapshot) else {
                app.set_selection_notice("读取首页失败，请刷新后重试".into());
                return;
            };
            for (group, visible) in groups.iter_mut().zip(home_visibility(&app)) {
                if !visible {
                    group.clear();
                }
            }
            self.lengths.set(groups.each_ref().map(|group| group.len()));
            groups.into_iter().flatten().collect::<Vec<_>>()
        } else if let Some(item) = direct_item {
            vec![Arc::new(item)]
        } else if unsupported {
            Vec::new()
        } else {
            let Ok(results) = snapshot.catalog.search(
                &query,
                &snapshot.config,
                &snapshot.history,
                service::now(),
            ) else {
                app.set_selection_notice("搜索失败，请刷新后重试".into());
                return;
            };
            update_preview(&app, &snapshot);
            results.into_iter().map(|result| result.item).collect()
        };
        let selected = app.get_selected_id();
        // Keep a blank-click deselection while refreshing an existing result list.
        // A search receiving its first results still selects the first item.
        let deselected = selected.is_empty() && app.get_result_items().row_count() > 0;
        let selection_present = items.iter().any(|item| item.id == selected.as_str());
        if keep_missing_empty && !selection_present {
            app.set_selected_id("".into());
        } else if !keep_missing_empty
            && (!preserve_selection || (!deselected && !selection_present))
        {
            let initial_selection = if home {
                ""
            } else {
                items.first().map_or("", |item| item.id.as_str())
            };
            app.set_selected_id(initial_selection.into());
        }
        app.set_is_home(home);
        app.set_item_count(snapshot.catalog.len() as i32);
        app.set_space_launch(snapshot.config.space_launch);
        app.set_result_items(if home {
            ModelRc::default()
        } else if picking && let Some(editor) = editor {
            editor.with_members(|members| {
                app.set_picking_count(members.len() as i32);
                launcher_model_with(&items, |item, row| {
                    row.checked = members.iter().any(|member| member.app_id == item.id);
                    row.unavailable =
                        show_members && snapshot.catalog.group_candidate(&item.id).is_none();
                    if row.unavailable {
                        row.subtitle = "已不可用".into();
                    }
                })
            })
        } else {
            launcher_model(&items)
        });
        *self.choices.borrow_mut() = items;
        self.update_build_group(&app);
        if !preserve_selection {
            app.set_selection_notice("".into());
        }
        if unsupported {
            app.set_selection_notice("不支持此网址或路径格式，请修改后重试".into());
        }
        app.invoke_layout_changed();
        self.dirty.set(false);
        self.requested_icons.borrow_mut().clear();
        self.runtime.borrow().cancel_icons();
        self.queue_viewport();
    }

    fn choose(self: &Rc<Self>, id: &str, action: Action) {
        if self.picking.borrow().is_some() {
            return;
        }
        if action == Action::Launch
            && self
                .snapshot
                .borrow()
                .as_ref()
                .is_some_and(|snapshot| snapshot.groups.groups.iter().any(|group| group.id == id))
        {
            self.launch_group(id.into(), None);
            return;
        }
        self.choose_application(id, action, false);
    }

    fn choose_application(&self, id: &str, action: Action, original: bool) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        if !app.get_presented() || app.get_native_dialog_active() {
            return;
        }
        let keep_visible = {
            let snapshot = self.snapshot.borrow();
            let Some(snapshot) = snapshot.as_ref() else {
                return;
            };
            let Some(item) = snapshot.catalog.item(id) else {
                return;
            };
            app.set_launch_original_id("".into());
            if action == Action::Launch
                && !original
                && snapshot.config.prefer_existing_window
                && !app.get_file_mode()
                && window_switch::supported(item, None)
            {
                if !self.queue_switch(
                    &app,
                    LaunchIntent::PreferExisting(SwitchTicket::new(item.clone())),
                ) {
                    app.set_selection_notice("正在处理启动或保存，请稍候".into());
                }
                return;
            }
            (action == Action::Launch && needs_confirmation(item))
                || snapshot.library.has_custom_app(id)
                || (item.pinned
                    && (Path::new(&item.path).is_absolute()
                        || item.path.starts_with(APPS_FOLDER_PREFIX)))
        };
        let Some(owner) = owner(&app) else {
            return;
        };
        if self.runtime.borrow().launch_interactive(
            id.into(),
            app.get_input_text().to_string(),
            action,
            owner,
            LaunchIntent::LaunchNormally,
        ) {
            if action != Action::OpenDirectory {
                if !keep_visible {
                    app.invoke_clear_input();
                }
                app.invoke_launch_started(!keep_visible);
            }
        } else {
            app.set_selection_notice("正在打开应用，请稍候".into());
        }
    }

    fn queue_switch(&self, app: &AppWindow, intent: LaunchIntent) -> bool {
        let Some(ticket) = intent.ticket().cloned() else {
            return false;
        };
        let Some(owner) = owner(app) else {
            return false;
        };
        if !group_foreground(app) || app.get_native_dialog_active() || app.get_confirmation_open() {
            return false;
        }
        let query = if matches!(intent, LaunchIntent::ActivateOnly { .. }) {
            String::new()
        } else {
            app.get_input_text().to_string()
        };
        if !self.runtime.borrow().launch_interactive(
            ticket.item.id.clone(),
            query,
            Action::Launch,
            owner,
            intent,
        ) {
            return false;
        }
        self.lifecycle.begin_switch(app, ticket);
        true
    }

    fn launch_group(&self, id: String, retry: Option<velo_slint::core::group_run::Retry>) -> bool {
        self.launch_group_internal(id, retry, true)
    }

    fn launch_group_internal(
        &self,
        id: String,
        retry: Option<velo_slint::core::group_run::Retry>,
        require_launcher_foreground: bool,
    ) -> bool {
        if self.picking.borrow().is_some() {
            return false;
        }
        let Some(app) = self.app.upgrade() else {
            return false;
        };
        if (require_launcher_foreground && !group_foreground(&app))
            || app.get_native_dialog_active()
        {
            return false;
        }
        if !self
            .runtime
            .borrow()
            .group_snapshot()
            .is_some_and(|groups| groups.groups.iter().any(|group| group.id == id))
        {
            app.set_workspace_notice("绑定的启动组合已删除，请重新选择".into());
            return false;
        }
        let Some(owner) = owner(&app) else {
            return false;
        };
        let run_id = self.runtime.borrow().launch_group(id.clone(), retry, owner);
        if let Some(run_id) = run_id {
            app.set_group_notice("".into());
            app.set_group_feedback("".into());
            let groups_open = app.get_groups_open();
            let origin = (!groups_open).then(|| SearchPosition::capture(&app));
            self.group_run.replace(Some(GroupRunSession {
                run_id,
                group_id: id,
                origin,
                groups_open,
                presentation: self.group_presentation(),
                view: self.group_view.get(),
                submission_handled: false,
                workspace_origin: !require_launcher_foreground,
                capture: None,
            }));
            app.set_group_run_busy(true);
            // The list owns its navigation. A background report must not replace it.
            if groups_open {
                app.invoke_focus_input();
            } else {
                app.invoke_suspend_input();
            }
            true
        } else {
            app.set_selection_notice("正在处理启动或保存，请稍候".into());
            false
        }
    }

    fn request_layout(&self, group: Group, capture: Option<CaptureTicket>) -> bool {
        let Some(app) = self.app.upgrade() else {
            return false;
        };
        if !group_foreground(&app)
            || app.get_native_dialog_active()
            || app.get_confirmation_open()
            || self.group_run.borrow().is_some()
        {
            return false;
        }
        let Some(owner) = owner(&app) else {
            return false;
        };
        let group_id = group.id.clone();
        let request = if capture.is_some() {
            self.runtime.borrow().capture_group(group, owner)
        } else {
            self.runtime.borrow().restore_group(group, owner)
        };
        let Ok(run_id) = request else { return false };
        self.group_run.replace(Some(GroupRunSession {
            run_id,
            group_id,
            capture,
            groups_open: app.get_groups_open(),
            origin: (!app.get_groups_open()).then(|| SearchPosition::capture(&app)),
            presentation: self.group_presentation(),
            view: self.group_view.get(),
            workspace_origin: false,
            submission_handled: false,
        }));
        app.set_group_notice("".into());
        app.set_group_feedback("".into());
        // Capture is read-only. Keep member changes and cancellation accessible.
        if capture.is_none() {
            app.set_group_run_busy(true);
        }
        true
    }

    fn group_run_report(&self, app: &AppWindow, report: Report) {
        let accepted = self
            .group_run
            .borrow()
            .as_ref()
            .is_some_and(|run| run.run_id == report.run_id && run.group_id == report.group_id);
        if !accepted {
            return;
        }
        let done = report.done;
        if done && let Some(observer) = &self.observer {
            use velo_slint::core::group_run::{EntryId, State};
            let mut accepted = [0; 3];
            for entry in &report.entries {
                if entry.state == State::Submitted {
                    accepted[match entry.id {
                        EntryId::App(_) => 0,
                        EntryId::Folder(_) => 1,
                        EntryId::Url(_) => 2,
                    }] += 1;
                }
            }
            let calls = &report.calls;
            observer.event(
                "group_dispatch",
                &format!(
                    "run={} whole={} rows={} app_calls={} folder_calls={} url_calls={} broker_calls={} app_ok={} folder_ok={} url_ok={}",
                    report.run_id,report.whole_group,report.entries.len(),calls.apps,calls.folders,calls.urls,calls.brokers,accepted[0],accepted[1],accepted[2]
                ),
            );
        }
        let submitted = report.dispatched && report.has_submissions();
        let manual = report.restore_only();
        let restored = report.hide_after_restore();
        let all_running = report.all_already_running();
        let summary = report.summary();
        let feedback = format!("{} · {}", report.name, report.activity_summary());
        if let Some(editor) = self.groups.borrow().as_ref() {
            editor.report(report);
        }
        // Consume the dispatch decision once, even if the user has already
        // left this view. A later completion must never hide a reopened launcher.
        if submitted {
            let hide = self.group_run.borrow_mut().as_mut().is_some_and(|run| {
                !std::mem::replace(&mut run.submission_handled, true)
                    && run.view == self.group_view.get()
                    && app.get_presented()
                    && !app.get_native_dialog_active()
                    && app.get_groups_open() == run.groups_open
            });
            if done {
                self.group_run.take();
            }
            if hide {
                app.invoke_group_launch_submitted();
            }
            return;
        }
        if !done {
            return;
        }
        let Some(run) = self.group_run.take() else {
            return;
        };
        if run.view != self.group_view.get()
            || !app.get_presented()
            || app.get_native_dialog_active()
            || app.get_groups_open() != run.groups_open
        {
            return;
        }
        if run.groups_open && app.get_group_mode() == 0 {
            app.set_group_feedback(feedback.as_str().into());
        }
        if run.presentation != self.group_presentation() || !group_foreground(app) {
            return;
        }
        if restored {
            app.invoke_group_launch_submitted();
            return;
        }
        app.set_selection_notice(
            if !all_running && !run.groups_open {
                format!("{summary} · 可在启动组合中查看最近活动")
            } else {
                summary
            }
            .into(),
        );
        if run.groups_open {
            if manual && app.get_group_mode() == 1 {
                app.set_group_notice(feedback.into());
                return;
            }
            if (manual || all_running) && app.get_group_mode() == 0 {
                app.set_group_mode(2);
            }
            app.invoke_focus_input();
        } else if all_running || manual {
            if let Some(origin) = run.origin {
                self.group_report_return.replace(Some(origin));
            }
            app.invoke_show_groups(true);
            app.set_group_mode(2);
        } else {
            // Failure or review states remain available from the latest report.
            app.invoke_focus_input();
        }
    }

    fn advance_group_view(&self) {
        self.group_view.set(self.group_view.get().wrapping_add(1));
        self.group_focus_lost();
    }

    fn group_focus_lost(&self) {
        let editor = self.groups.borrow().clone();
        if let Some(editor) = editor {
            editor.interaction_left();
        }
    }

    fn group_presentation(&self) -> u64 {
        self.groups
            .borrow()
            .as_ref()
            .map_or(0, |editor| editor.presentation())
    }

    fn return_from_group_report(self: &Rc<Self>) -> bool {
        let Some(position) = self.group_report_return.take() else {
            return false;
        };
        let Some(app) = self.app.upgrade() else {
            return false;
        };
        app.set_group_mode(0);
        app.invoke_show_groups(false);
        self.restore_search(&app, position);
        true
    }

    fn preferences(&self, config: &Config) {
        if let Some(app) = self.app.upgrade() {
            app.set_dark_theme(match config.theme.as_str() {
                "dark" => true,
                "light" => false,
                _ => preferences::dark_theme(),
            });
            app.set_reduce_motion(preferences::reduced_motion());
        }
    }
    fn settings(&self) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let snapshot = self.snapshot.borrow();
        let Some(snapshot) = snapshot.as_ref() else {
            return;
        };
        let c = &snapshot.config;
        ui::telemetry_settings(&app, self.runtime.borrow().telemetry_isolated());
        app.set_telemetry_json("正在读取…".into());
        app.set_telemetry_sent_today(false);
        app.set_settings_draft(SettingsDraft {
            startup: !app.get_portable_distribution() && c.launch_at_startup,
            keep_open_on_blur: c.keep_open_on_blur,
            show_on_cursor_monitor: c.show_on_cursor_monitor,
            space: c.space_launch,
            copy_calculation_collapses: c.copy_calculation_collapses,
            prefer_existing_window: c.prefer_existing_window,
            maximum: c.max_results.to_string().into(),
            fullscreen: c.disable_hotkey_fullscreen,
            double_tap: match c.double_tap.as_str() {
                "ctrl" => 1,
                "alt" => 2,
                _ => 0,
            },
            everything: c.everything.enabled,
            everything_executable: c.everything.executable.as_str().into(),
            theme: match c.theme.as_str() {
                "light" => 1,
                "dark" => 2,
                _ => 0,
            },
            layout: i32::from(c.result_layout == "grid"),
            show_pinned_projects: c.show_pinned_projects,
            show_frequent_projects: c.show_frequent_projects,
            show_system_shortcuts: c.show_system_shortcuts,
            fuzzy: c.search.fuzzy,
            weight: c.search.history_weight.to_string().into(),
            program_files: c.scan_program_files,
            noise: c.filter_noise,
            directories: c
                .custom_directories
                .iter()
                .flatten()
                .cloned()
                .collect::<Vec<_>>()
                .join("\n")
                .into(),
            refresh: c.refresh_minutes.to_string().into(),
            updates: c.auto_check_updates,
            telemetry_enabled: c.telemetry_enabled,
        });
        app.set_hotkey_draft(if app.get_hotkey_current().is_empty() {
            c.hotkey.as_str().into()
        } else {
            app.get_hotkey_current()
        });
        app.set_settings_notice("".into());
    }
    fn save(&self) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        if app.get_hotkey_recording() || app.get_update_busy() || app.get_management_busy() {
            return;
        }
        let snapshot = self.snapshot.borrow();
        let Some(snapshot) = snapshot.as_ref() else {
            return;
        };
        let draft = app.get_settings_draft();
        let mut config = snapshot.config.as_ref().clone();
        let (Ok(maximum), Ok(weight), Ok(refresh)) = (
            draft.maximum.trim().parse(),
            draft.weight.trim().parse(),
            draft.refresh.trim().parse(),
        ) else {
            app.set_settings_notice("请输入有效的结果数、历史权重和刷新间隔".into());
            return;
        };
        config.max_results = maximum;
        config.search.history_weight = weight;
        config.refresh_minutes = refresh;
        config.hotkey = app.get_hotkey_draft().to_string();
        config.launch_at_startup = draft.startup;
        config.keep_open_on_blur = draft.keep_open_on_blur;
        config.show_on_cursor_monitor = draft.show_on_cursor_monitor;
        config.space_launch = draft.space;
        config.copy_calculation_collapses = draft.copy_calculation_collapses;
        config.prefer_existing_window = draft.prefer_existing_window;
        config.disable_hotkey_fullscreen = draft.fullscreen;
        config.double_tap = match draft.double_tap {
            1 => "ctrl",
            2 => "alt",
            _ => "off",
        }
        .into();
        config.theme = match draft.theme {
            1 => "light",
            2 => "dark",
            _ => "system",
        }
        .into();
        config.result_layout = if draft.layout == 1 { "grid" } else { "list" }.into();
        config.show_pinned_projects = draft.show_pinned_projects;
        config.show_frequent_projects = draft.show_frequent_projects;
        config.show_system_shortcuts = draft.show_system_shortcuts;
        config.search.fuzzy = draft.fuzzy;
        config.everything.enabled = draft.everything;
        config.everything.executable = draft.everything_executable.trim().to_owned();
        config.scan_program_files = draft.program_files;
        config.filter_noise = draft.noise;
        config.custom_directories = Some(
            draft
                .directories
                .lines()
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .map(str::to_owned)
                .collect(),
        );
        config.auto_check_updates = draft.updates;
        config.telemetry_enabled = draft.telemetry_enabled;
        use velo_slint::core::JsonDocument;
        if config.validate().is_err() {
            app.set_settings_notice(
                "设置超出允许范围，或索引目录不是绝对路径；请检查后重试".into(),
            );
            return;
        }
        self.manage(Manage::Save(Box::new(config)));
    }
    fn manage(&self, request: Manage) {
        if let Some(app) = self.app.upgrade() {
            request_management(&app, &self.runtime.borrow(), request);
        }
    }
    fn update(&self, install: bool) {
        if let Some(app) = self.app.upgrade() {
            let view = install.then(|| updater::ProgressView {
                owner: owner(&app).unwrap_or_default(),
                dark: app.get_dark_theme(),
                reduce_motion: app.get_reduce_motion(),
            });
            if self.runtime.borrow().update(view) {
                app.set_update_busy(true);
            } else {
                app.set_update_message("其他操作正在进行，请稍后重试".into());
            }
        }
    }
    fn confirm_removal(self: &Rc<Self>, id: &str, missing: bool) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        if app.get_management_busy() {
            return;
        }
        let (item, is_custom) = {
            let snapshot = self.snapshot.borrow();
            let Some(snapshot) = snapshot.as_ref() else {
                return;
            };
            let Some(item) = snapshot.catalog.item(id) else {
                return;
            };
            (item.clone(), snapshot.library.has_custom_app(id))
        };
        if !(is_custom || (missing && item.pinned)) {
            return;
        }
        let mut confirmation = if is_custom {
            let reason = if missing && item.is_folder() {
                "找不到此文件夹。\n"
            } else if missing {
                "找不到此应用。\n"
            } else {
                ""
            };
            let detail = format!("{reason}移除范围仅限 Velo 中的自定义记录及首页固定项。");
            let mut confirmation =
                confirmations::question("移除自定义项目？", detail, "移除记录", "delete");
            confirmation.destructive = true;
            confirmation
        } else {
            let (title, detail, icon) = if item.is_folder() {
                (
                    "取消固定文件夹？",
                    "找不到此文件夹，可能已被移动或删除。\n取消固定后，首页将移除此快捷入口。",
                    "folder",
                )
            } else {
                (
                    "取消固定应用？",
                    "找不到此应用，可能已卸载或移动。\n取消固定后，首页将移除此快捷入口。",
                    "pinned",
                )
            };
            let mut confirmation = confirmations::question(title, detail, "取消固定", icon);
            confirmation.cancel_label = "保留固定".into();
            confirmation
        };
        confirmation.subject = item.name.as_str().into();
        let request = if is_custom {
            Manage::Delete(id.into())
        } else {
            Manage::Pin(id.into(), false)
        };
        let weak = Rc::downgrade(self);
        self.confirmations
            .show(confirmation, false, move |accepted| {
                if accepted && let Some(controller) = weak.upgrade() {
                    controller.manage(request);
                }
            });
    }

    fn confirm_update(self: &Rc<Self>) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        if app.get_management_busy() || app.get_update_busy() {
            return;
        }
        let mut confirmation = confirmations::question(
            "下载并安装更新？",
            "Velo 会在安装前备份已保存的配置，随后退出并在更新后重新启动。",
            "下载并安装",
            "download",
        );
        confirmation.subject = app.get_update_release_label();
        let weak = Rc::downgrade(self);
        self.confirmations
            .show(confirmation, false, move |accepted| {
                if accepted && let Some(controller) = weak.upgrade() {
                    controller.update(true);
                }
            });
    }

    fn confirm_group_elevation(self: &Rc<Self>, run_id: u64, name: String, members: Vec<String>) {
        let detail = format!(
            "Windows 会在需要时为以下操作请求一次授权。\n\n• {}",
            members.join("\n• ")
        );
        let mut confirmation =
            confirmations::question("允许本次管理员操作？", detail, "继续授权", "lock");
        confirmation.subject = name.into();
        confirmation.cancel_label = "跳过提权".into();
        let controller = Rc::downgrade(self);
        if !self
            .confirmations
            .show(confirmation, false, move |accepted| {
                if let Some(this) = controller.upgrade()
                    && let Some(run) = this
                        .group_run
                        .borrow()
                        .as_ref()
                        .filter(|run| run.run_id == run_id)
                {
                    let current = run.view == this.group_view.get()
                        && run.presentation == this.group_presentation()
                        && this.app.upgrade().is_some_and(|app| group_foreground(&app));
                    this.runtime
                        .borrow()
                        .answer_group_prompt(run_id, accepted && current);
                }
            })
        {
            self.runtime.borrow().answer_group_prompt(run_id, false);
        }
    }

    fn confirm_system_action(&self, prompt: SystemPrompt) {
        let mut confirmation = match prompt {
            SystemPrompt::Shutdown => {
                confirmations::question("关闭电脑？", "请先保存正在编辑的文件。", "关机", "power")
            }
            SystemPrompt::Restart => confirmations::question(
                "重启电脑？",
                "请先保存正在编辑的文件。",
                "重新启动",
                "refresh",
            ),
            SystemPrompt::EmptyRecycleBin(count) => {
                let detail = match count.filter(|count| *count > 0) {
                    Some(count) => format!("将永久删除回收站中的 {count} 个项目。此操作无法撤销。"),
                    None => "将永久删除回收站中的所有项目。此操作无法撤销。".into(),
                };
                let mut confirmation =
                    confirmations::question("清空回收站？", detail, "清空回收站", "delete");
                confirmation.default_accept = true;
                confirmation
            }
            SystemPrompt::RecycleBinAlreadyEmpty => Confirmation {
                title: "回收站已为空".into(),
                detail: "当前没有需要清理的项目。".into(),
                confirm_label: "确定".into(),
                icon_key: "check".into(),
                ..Confirmation::default()
            },
        };
        confirmation.destructive = !confirmation.cancel_label.is_empty();
        self.confirm_launch(confirmation);
    }

    fn confirm_launch(&self, confirmation: Confirmation) {
        let runtime = Rc::downgrade(&self.runtime);
        if !self
            .confirmations
            .show(confirmation, true, move |accepted| {
                if let Some(runtime) = runtime.upgrade() {
                    runtime.borrow().answer_system_prompt(accepted);
                }
            })
        {
            self.runtime.borrow().answer_system_prompt(false);
        }
    }

    fn group_menu(
        self: &Rc<Self>,
        app: &AppWindow,
        id: &str,
        anchor: context_menu::Anchor,
        frequent: bool,
    ) {
        if !app.get_presented()
            || app.get_group_busy()
            || app.get_group_run_busy()
            || app.get_management_busy()
            || app.get_group_mode() == 1
            || self.picking.borrow().is_some()
        {
            return;
        }
        let Some(groups) = self.runtime.borrow().group_snapshot() else {
            return;
        };
        let Some(group) = groups.find(id) else { return };
        let menu = context_menu::Menu::group(group, groups.is_pinned(id), frequent);
        let weak = Rc::downgrade(self);
        let id = id.to_owned();
        if !context_menu::open(app, anchor, menu, move |action| {
            let Some(this) = weak.upgrade() else { return };
            let Some(app) = this.app.upgrade() else {
                return;
            };
            // Recheck the saved snapshot at dispatch, including keyboard selection.
            if !this
                .runtime
                .borrow()
                .group_snapshot()
                .is_some_and(|s| Arc::ptr_eq(&s, &groups))
                || app.get_group_busy()
                || app.get_group_run_busy()
                || app.get_group_mode() == 1
                || this.picking.borrow().is_some()
            {
                return;
            }
            let Some(group) = groups.find(&id) else {
                return;
            };
            if matches!(
                action,
                menu_action::EDIT_LAYOUT | menu_action::RESTORE_LAYOUT
            ) && layout_eligibility(group, LayoutMode::RestoreOnly).is_err()
            {
                return;
            }
            match action {
                menu_action::EDIT_GROUP | menu_action::EDIT_LAYOUT => {
                    if !app.get_groups_open() {
                        app.invoke_show_groups(true);
                    }
                    app.invoke_group_edit(id.into());
                    if action == menu_action::EDIT_LAYOUT && app.get_group_mode() == 1 {
                        app.invoke_reveal_group_layout();
                    }
                }
                menu_action::RESTORE_LAYOUT => {
                    if !this.request_layout(group.clone(), None) {
                        let msg = "暂时无法恢复布局，请稍后重试";
                        app.set_group_notice(msg.into());
                        app.set_selection_notice(msg.into());
                    }
                }
                menu_action::DELETE_GROUP => app.invoke_group_delete(id.into()),
                menu_action::OPEN => app.invoke_group_run(id.into()),
                _ => this.application_menu_completed(&id, action),
            }
        }) {
            app.set_group_notice("无法打开菜单，请重试".into());
            app.set_selection_notice("无法打开菜单，请重试".into());
        }
    }

    fn application_menu(self: &Rc<Self>, id: &str, from_frequent: bool, keyboard: bool) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        if self.picking.borrow().is_some()
            || app.get_alias_open()
            || !app.get_presented()
            || app.get_native_dialog_active()
            || app.get_management_busy()
            || app.get_confirmation_open()
            || app.get_native_composing()
            || app.get_has_preedit()
        {
            return;
        }
        let Some(item) = self
            .snapshot
            .borrow()
            .as_ref()
            .and_then(|s| s.catalog.item(id).cloned())
        else {
            return;
        };
        let can_dismiss_frequent = from_frequent
            && app.get_file_active()
            && app.get_is_home()
            && !app.get_file_mode()
            && app.get_show_frequent_projects()
            && app.get_frequent_items().iter().any(|item| item.id == id);
        let anchor = if keyboard {
            context_menu::Anchor::item(&app)
        } else {
            context_menu::Anchor::cursor(&app)
        };
        if item.is_launch_group() {
            self.group_menu(&app, id, anchor, can_dismiss_frequent);
            return;
        }
        let (directory, admin) = launch::capabilities(&item);
        let mut entries =
            vec![context_menu::Entry::new(menu_action::OPEN, "打开", "open").primary()];
        if !app.get_file_mode() && window_switch::supported(&item, None) {
            entries.push(context_menu::Entry::new(
                menu_action::LAUNCH_ORIGINAL,
                "按原方式启动",
                "open",
            ));
        }
        if !item.is_folder() && !item.is_launch_group() {
            let label = if velo_slint::core::indexer::extension(&item.path, "url") {
                "打开快捷方式所在目录"
            } else {
                "打开安装目录"
            };
            entries.push(
                context_menu::Entry::new(menu_action::OPEN_DIRECTORY, label, "locate")
                    .disabled_if(true),
            );
            entries.push(
                context_menu::Entry::new(menu_action::RUN_AS_ADMIN, "以管理员身份打开", "shield")
                    .disabled_if(true),
            );
        }
        if app.get_file_active() && self.can_build_group(&app, id) {
            entries.push(context_menu::Entry::new(
                menu_action::BUILD_GROUP,
                "用此应用建组合",
                "apps",
            ));
        }
        if !app.get_file_mode()
            && self
                .snapshot
                .borrow()
                .as_ref()
                .is_some_and(|snapshot| snapshot.catalog.alias_eligible(id))
        {
            entries.push(context_menu::Entry::new(
                menu_action::EDIT_ALIAS,
                "设置搜索别名…",
                "edit",
            ));
        }
        entries.push(if item.pinned {
            context_menu::Entry::new(menu_action::TOGGLE_PIN, "取消固定", "unpin").group_start()
        } else {
            context_menu::Entry::new(menu_action::TOGGLE_PIN, "固定到首页", "pin").group_start()
        });
        if can_dismiss_frequent {
            entries.push(context_menu::Entry::new(
                menu_action::DISMISS_FREQUENT,
                "移出常用",
                "dismiss",
            ));
        }
        let row = if app.get_import_open() {
            app.get_custom_items().iter().find(|row| row.id == id)
        } else if app.get_is_home() {
            visible_home_models(&app)
                .into_iter()
                .find_map(|model| model.iter().find(|row| row.id == id))
        } else {
            app.get_result_items().iter().find(|row| row.id == id)
        };
        let (image, fallback) = row.map_or_else(
            || (slint::Image::default(), "apps".into()),
            |row| (row.icon, row.icon_key),
        );
        let menu = context_menu::Menu::subject(&item.name, image, &fallback, entries);
        let weak = Rc::downgrade(self);
        let id = id.to_owned();
        if !context_menu::open(&app, anchor, menu, move |action| {
            if let Some(controller) = weak.upgrade() {
                controller.application_menu_completed(&id, action);
            }
        }) {
            app.set_selection_notice("无法打开菜单，请重试。".into());
        } else if (directory || admin)
            && let Some(ticket) = context_menu::active_ticket()
        {
            self.runtime.borrow().check_menu_availability(ticket, item);
        }
    }
    fn application_menu_completed(self: &Rc<Self>, id: &str, action: i32) {
        if self.picking.borrow().is_some() {
            return;
        }
        let Some(app) = self.app.upgrade() else {
            return;
        };
        match action {
            menu_action::OPEN => self.choose(id, Action::Launch),
            menu_action::OPEN_DIRECTORY => self.choose(id, Action::OpenDirectory),
            menu_action::RUN_AS_ADMIN => self.choose(id, Action::RunAsAdmin),
            menu_action::TOGGLE_PIN => self.toggle_pin(id),
            menu_action::DISMISS_FREQUENT => self.manage(Manage::DismissFrequent(id.into())),
            menu_action::BUILD_GROUP => self.begin_picking(&app, id),
            menu_action::EDIT_ALIAS => self.open_alias_editor(&app, id),
            menu_action::LAUNCH_ORIGINAL => self.choose_application(id, Action::Launch, true),
            -1 => app.set_selection_notice("无法打开菜单，请重试".into()),
            _ => {}
        }
    }

    fn open_alias_editor(&self, app: &AppWindow, id: &str) {
        if app.get_file_mode() || app.get_alias_open() || !app.get_presented() {
            return;
        }
        let snapshot = self.snapshot.borrow();
        let Some(snapshot) = snapshot.as_ref() else {
            return;
        };
        let Some(item) = snapshot
            .catalog
            .item(id)
            .filter(|_| snapshot.catalog.alias_eligible(id))
        else {
            app.set_selection_notice("项目已失效，请重新选择应用。".into());
            return;
        };
        let (text, disabled, notice) = match SearchAliases::read(&snapshot.library) {
            Ok(aliases) => {
                let text = aliases
                    .by_id
                    .get(id)
                    .map_or_else(String::new, |names| names.join("，"));
                let notice = if snapshot.catalog.alias_suspended(id) {
                    "有别名与当前项目冲突，已暂停该别名。请修改后保存。"
                } else {
                    ""
                };
                (text, false, notice.to_owned())
            }
            Err(error) => (String::new(), true, error.to_string()),
        };
        *self.alias_editor.borrow_mut() = Some(AliasEditor {
            id: id.into(),
            release: vec![],
        });
        app.set_alias_name(item.name.as_str().into());
        app.set_alias_text(text.into());
        app.set_alias_notice(notice.into());
        app.set_alias_read_only(disabled);
        app.set_alias_needs_release(false);
        app.invoke_show_alias_editor(true);
        if app.get_alias_open() {
            app.set_drop_hovering(false);
        }
    }

    fn close_alias_editor(&self, app: &AppWindow) {
        self.alias_editor.borrow_mut().take();
        app.invoke_show_alias_editor(false);
    }

    fn save_aliases(&self, confirm_release: bool) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        if !app.get_presented()
            || !app.get_alias_open()
            || app.get_alias_busy()
            || app.get_alias_read_only()
            || app.get_native_composing()
            || app.get_has_preedit()
        {
            return;
        }
        let request = {
            let editor = self.alias_editor.borrow();
            let Some(editor) = editor.as_ref() else {
                return;
            };
            if confirm_release && editor.release.is_empty() {
                return;
            }
            Manage::SetAliases {
                id: editor.id.clone(),
                text: app.get_alias_text().to_string(),
                release: if confirm_release {
                    editor.release.clone()
                } else {
                    vec![]
                },
            }
        };
        if request_management(&app, &self.runtime.borrow(), request) {
            app.set_alias_busy(true);
        } else {
            app.set_alias_notice("其他操作正在进行，请稍后重试。".into());
        }
    }

    fn aliases_saved(self: &Rc<Self>, app: &AppWindow, result: velo_slint::core::Result<String>) {
        app.set_management_busy(false);
        app.set_alias_busy(false);
        match result {
            Ok(message) => {
                self.render_with_selection(true, true);
                self.close_alias_editor(app);
                app.set_selection_notice(message.into());
            }
            Err(error) => {
                use std::error::Error as _;
                let reason = error.source();
                let message = match reason
                    .and_then(|reason| reason.downcast_ref::<AliasSaveError>())
                {
                    Some(AliasSaveError::RefreshFailed) => {
                        self.close_alias_editor(app);
                        app.set_selection_notice("别名已保存，列表刷新失败。请稍后重试。".into());
                        return;
                    }
                    Some(AliasSaveError::Stale(bindings)) => {
                        if let Some(editor) = self.alias_editor.borrow_mut().as_mut() {
                            editor.release.clone_from(bindings);
                        }
                        app.set_alias_needs_release(true);
                        let aliases = bindings
                            .iter()
                            .map(|binding| binding.alias.as_str())
                            .collect::<BTreeSet<_>>()
                            .into_iter()
                            .collect::<Vec<_>>()
                            .join("、");
                        format!("「{aliases}」仍绑定到当前找不到的项目。")
                    }
                    Some(reason) => reason.to_string(),
                    None => reason
                        .and_then(|reason| reason.downcast_ref::<AliasError>())
                        .map_or_else(
                            || "别名未保存，请检查数据目录权限后重试。".into(),
                            ToString::to_string,
                        ),
                };
                app.set_alias_notice(message.into());
            }
        }
    }

    fn toggle_pin(&self, id: &str) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        if self.picking.borrow().is_some()
            || !app.get_presented()
            || app.get_native_dialog_active()
            || app.get_management_busy()
        {
            return;
        }
        let runtime = self.runtime.borrow();
        request_management(
            &app,
            &runtime,
            Manage::Pin(id.into(), !runtime.is_pinned(id)),
        );
    }

    fn queue_viewport(self: &Rc<Self>) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        if !app.get_presented()
            || (app.get_file_mode()
                && !app.get_appearance_open()
                && !app.get_import_open()
                && !app.get_groups_open())
        {
            self.runtime.borrow().cancel_icons();
            self.requested_icons.borrow_mut().clear();
            self.apply_icons(&app, true);
            return;
        }
        if self.viewport_queued.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        slint::Timer::single_shot(Duration::from_millis(20), move || {
            if let Some(controller) = weak.upgrade() {
                controller.viewport_queued.set(false);
                if controller.dirty.get() {
                    controller.render(true);
                } else if let Some(app) = controller.app.upgrade() {
                    controller.apply_icons(&app, false);
                }
            }
        });
    }

    fn apply_icons(&self, app: &AppWindow, hidden: bool) {
        let mut requested = Vec::new();
        let mut protected = BTreeSet::new();
        let scale = app.window().scale_factor();
        let allow_icon_load = self.picking.borrow().is_none();
        let mut apply = |group: i32, parent: usize, model: ModelRc<LauncherItem>| {
            let size = (app.invoke_icon_display_size(group) * scale).round() as u32;
            for index in 0..model.row_count() {
                let Some(mut row) = model.row_data(index) else {
                    continue;
                };
                let visible = !hidden
                    && if matches!(group, 6 | 7) {
                        app.get_groups_open()
                            && app.invoke_group_icon_visible(
                                group == 7,
                                parent as i32,
                                index as i32,
                            )
                    } else {
                        app.invoke_icon_visible(group, index as i32)
                    };
                let image = if visible {
                    let item = self
                        .choices
                        .borrow()
                        .iter()
                        .find(|item| item.id == row.id.as_str())
                        .cloned()
                        .or_else(|| {
                            self.snapshot.borrow().as_ref().and_then(|snapshot| {
                                snapshot.catalog.item(row.id.as_str()).cloned()
                            })
                        });
                    item.filter(|item| !item.icon_url.is_empty())
                        .and_then(|item| {
                            let target = IconTarget::new(item, size);
                            let first = protected.insert(target.key().to_owned());
                            if let Some(image) = self.images.borrow_mut().get(target.key()) {
                                return Some(image);
                            }
                            // Browsing a draft may reuse loaded icons. Skip cache
                            // misses here because the loader persists extracted icons.
                            if first && allow_icon_load {
                                requested.push(target);
                            }
                            None
                        })
                } else {
                    None
                };
                let image = image.unwrap_or_default();
                if row.icon != image {
                    row.icon = image;
                    model.set_row_data(index, row);
                }
            }
        };
        for (group, model) in [
            app.get_pinned_items(),
            app.get_frequent_items(),
            app.get_system_items(),
            app.get_result_items(),
            app.get_custom_items(),
            app.get_group_sources(),
        ]
        .into_iter()
        .enumerate()
        {
            apply(group as i32, 0, model);
        }
        apply(8, 0, app.get_group_selected());
        // Release any outstanding row images once when leaving the overview.
        // Normal search input never needs to walk the group's member models.
        let overview = !hidden && app.get_groups_open() && app.get_group_mode() != 1;
        if self.group_icons_active.replace(overview) || overview {
            for (index, card) in app.get_group_items().iter().enumerate() {
                apply(6, index, card.apps);
            }
            for (index, row) in app.get_group_activity().iter().enumerate() {
                apply(7, index, row.apps);
            }
        }
        self.images.borrow_mut().protect(protected);
        let keys: Vec<_> = requested
            .iter()
            .map(|target| target.key().to_owned())
            .collect();
        if *self.requested_icons.borrow() != keys {
            *self.requested_icons.borrow_mut() = keys;
            self.runtime.borrow().icons(requested);
        }
    }

    pub fn stop(&self) {
        self.telemetry_timer.stop();
        self.runtime.borrow_mut().stop();
    }
}

fn home_visibility(app: &AppWindow) -> [bool; 3] {
    [
        app.get_show_pinned_projects(),
        app.get_show_frequent_projects(),
        app.get_show_system_shortcuts(),
    ]
}

pub(crate) fn visible_home_models(app: &AppWindow) -> [ModelRc<LauncherItem>; 3] {
    let [show_pinned, show_frequent, show_system] = home_visibility(app);
    [
        if show_pinned {
            app.get_pinned_items()
        } else {
            ModelRc::default()
        },
        if show_frequent {
            app.get_frequent_items()
        } else {
            ModelRc::default()
        },
        if show_system {
            app.get_system_items()
        } else {
            ModelRc::default()
        },
    ]
}

// Results and file mode only need a home model while the preview is open.
// Leave the active search, selection and navigation lengths untouched.
fn update_preview(app: &AppWindow, snapshot: &Snapshot) {
    if app.get_layout_editing() {
        if refresh_home(app, snapshot).is_ok() {
            return;
        }
        app.set_settings_notice("无法更新启动台预览".into());
    }
    app.set_pinned_items(ModelRc::default());
    app.set_frequent_items(ModelRc::default());
    app.set_system_items(ModelRc::default());
}

fn refresh_home(
    app: &AppWindow,
    snapshot: &Snapshot,
) -> velo_slint::core::Result<[Vec<Arc<AppItem>>; 3]> {
    let mut home =
        snapshot
            .catalog
            .home_with_frequent_limit(&snapshot.history, service::now(), 16)?;
    app.set_system_total_count(home.tools.len() as i32);
    if !app.get_all_system_tools() {
        home.tools.truncate(12);
    }
    // Settings can reveal hidden sections in the preview before applying a draft.
    app.set_pinned_items(launcher_model(&home.pinned));
    app.set_frequent_items(launcher_model(&home.frequent));
    app.set_system_items(launcher_model(&home.tools));
    Ok([home.pinned, home.frequent, home.tools])
}

fn launcher_model(items: &[Arc<AppItem>]) -> ModelRc<LauncherItem> {
    launcher_model_with(items, |_, _| {})
}

fn direct_active(app: &AppWindow) -> bool {
    app.get_direct_mode()
        && app.get_file_active()
        && !app.get_file_mode()
        && !app.get_picking_members()
        && !app.get_native_dialog_active()
        && !app.get_native_composing()
        && !app.get_has_preedit()
}

fn direct_item(query: &str, classification: Classification) -> Option<AppItem> {
    if classification == Classification::Bypass {
        return None;
    }
    if query.starts_with('=') {
        let subtitle = match calculator::evaluate(query) {
            Ok(value) => format!("{value} · 回车复制"),
            Err(error) => error.message().to_owned(),
        };
        return Some(AppItem {
            id: "direct:calculator".into(),
            name: "计算结果".into(),
            path: query.into(),
            description: subtitle,
            source: "Direct".into(),
            ..Default::default()
        });
    }
    match classification {
        Classification::Url => Some(AppItem {
            id: "direct:url".into(),
            name: "用浏览器打开网址".into(),
            path: query.into(),
            description: direct_open::web_address(query).unwrap_or_default(),
            source: "Direct".into(),
            ..Default::default()
        }),
        Classification::FolderCandidate => Some(AppItem {
            id: "direct:folder".into(),
            name: "打开本地文件夹".into(),
            path: query.into(),
            description: "确认后检查本地目录".into(),
            source: "Direct".into(),
            ..Default::default()
        }),
        _ => None,
    }
}

fn launcher_model_with(
    items: &[Arc<AppItem>],
    decorate: impl Fn(&AppItem, &mut LauncherItem),
) -> ModelRc<LauncherItem> {
    Rc::new(VecModel::from(
        items
            .iter()
            .map(|item| {
                let mut row = LauncherItem {
                    id: item.id.as_str().into(),
                    name: item.name.as_str().into(),
                    subtitle: if item.source == "Direct" || item.is_launch_group() {
                        item.description.as_str()
                    } else {
                        item.path.as_str()
                    }
                    .into(),
                    fallback: item
                        .name
                        .chars()
                        .next()
                        .unwrap_or('?')
                        .to_uppercase()
                        .to_string()
                        .into(),
                    pinned: item.pinned,
                    system: item.source == "System",
                    icon_key: if item.is_folder() {
                        "folder"
                    } else if item.is_launch_group() {
                        "apps"
                    } else if item.source == "System" {
                        match item.id.as_str() {
                            "system:empty-recycle-bin" => "delete",
                            "system:shutdown" => "power",
                            "system:restart" => "refresh",
                            "system:lock" => "lock",
                            "system:calculator" => "calculator",
                            "system:explorer" => "folder",
                            "system:terminal" => "terminal",
                            "system:devices" | "system:taskmanager" => "monitor",
                            "system:apps" => "apps",
                            _ => "settings",
                        }
                    } else {
                        ""
                    }
                    .into(),
                    ..LauncherItem::default()
                };
                decorate(item, &mut row);
                row
            })
            .collect::<Vec<_>>(),
    ))
    .into()
}

fn download_size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1048576 => format!("{:.1} KiB", bytes as f64 / 1024.0),
        _ => format!("{:.1} MiB", bytes as f64 / 1048576.0),
    }
}

pub(crate) fn request_management(app: &AppWindow, runtime: &Runtime, request: Manage) -> bool {
    if runtime.manage(request) {
        app.set_management_busy(true);
        app.set_settings_notice("正在保存…".into());
        true
    } else {
        let notice = "其他操作正在进行，请稍后重试";
        app.set_settings_notice(notice.into());
        app.set_import_notice(notice.into());
        app.set_selection_notice(notice.into());
        if app.get_groups_open() {
            app.set_group_notice(notice.into());
        }
        false
    }
}

pub(crate) fn owner(app: &AppWindow) -> Option<isize> {
    app.window()
        .with_winit_window(|w| match w.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
            _ => None,
        })
        .flatten()
}

fn switch_notice(result: LaunchOutcome) -> Option<&'static str> {
    match result {
        LaunchOutcome::Failed(error) => Some(error.message()),
        LaunchOutcome::NeedsChoice(reason) => Some(match reason {
            Outcome::Absent => "应用已退出",
            Outcome::Multiple => "有多个窗口，请手动选择",
            Outcome::RunningWithoutWindow => "应用正在运行，没有可切回的窗口",
            Outcome::Unknown => "无法确认应用的运行状态，请手动选择",
            Outcome::Changed | Outcome::Unsupported => "应用或快捷方式已变化，请刷新后重试",
            Outcome::Denied => "Windows 拒绝切回，请手动切换窗口",
            Outcome::TimedOut => "切回超时，请检查应用窗口",
            Outcome::Cancelled | Outcome::Switched => return None,
        }),
        _ => None,
    }
}

fn group_foreground(app: &AppWindow) -> bool {
    app.get_presented()
        && owner(app).is_some_and(|hwnd| {
            let window = NativeWindow::new(hwnd);
            window.visible() && window.active()
        })
}
