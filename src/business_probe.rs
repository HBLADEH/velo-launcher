//! Explicit diagnostics for the real business adapter. Component events are
//! synthetic; screenshots and state assertions do not establish native input.

use std::cell::{Cell, RefCell};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use crate::{AppWindow, platform::windows::desktop};
use image::ImageEncoder;
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::winit_030::winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};
use slint::{ComponentHandle, LogicalPosition, Model, Rgba8Pixel, SharedPixelBuffer, SharedString};
use velo_slint::core::{
    data::{ApplicationLibrary, History},
    launch_groups::Collection,
    search_aliases::SearchAliases,
    storage,
};

pub const QUERY: &str = "RS10 启动验证";
const SECOND_QUERY: &str = "RS10 组合乙";
const GROUP: &str = "RS10 仅保存组";
const HIDDEN_GROUP: &str = "RS10 隐藏保存组";
const RUN_GROUP: &str = "RS10 保存并启动组";
const RUN_ALIAS: &str = "合成别名结果";
const APP_ALIAS: &str = "代号玉兰";
const OVERLAPPING_ALIAS: &str = "组合乙";
type Screenshot = (&'static str, u32, u32, Vec<u8>);
type DataFile = (PathBuf, SystemTime, Vec<u8>);

pub struct Controller {
    app: slint::Weak<AppWindow>,
    directory: PathBuf,
    timer: slint::Timer,
    stage: Cell<u8>,
    revision: Cell<i32>,
    started: Instant,
    passed: Cell<bool>,
    cached_icon: RefCell<Option<SharedPixelBuffer<Rgba8Pixel>>>,
    picking: RefCell<Option<PickingCheck>>,
    blocked_group_file: RefCell<Option<std::fs::File>>,
    saved_group_file: RefCell<Vec<u8>>,
    run_id: RefCell<SharedString>,
    alias_check: RefCell<Option<AliasCheck>>,
    screenshots: RefCell<Option<SyncSender<Screenshot>>>,
    writer: RefCell<Option<JoinHandle<std::io::Result<()>>>>,
}

struct PickingCheck {
    first_id: SharedString,
    second_id: SharedString,
    files: Vec<DataFile>,
}

struct AliasCheck {
    app_id: SharedString,
    index_and_history: Vec<DataFile>,
}

fn data_files(directory: &Path) -> std::io::Result<Vec<DataFile>> {
    fn read_files(directory: &Path, files: &mut Vec<DataFile>, cache: bool) -> std::io::Result<()> {
        for entry in std::fs::read_dir(directory)? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                read_files(&path, files, cache || entry.file_name() == "cache")?;
            } else if cache
                || path
                    .extension()
                    .is_some_and(|extension| extension == "json")
            {
                files.push((
                    entry.path(),
                    entry.metadata()?.modified()?,
                    std::fs::read(path)?,
                ));
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    read_files(directory, &mut files, false)?;
    files.sort();
    Ok(files)
}

impl Controller {
    pub fn start(app: &AppWindow, directory: &Path) -> std::io::Result<Rc<Self>> {
        let (sender, receiver) = sync_channel::<Screenshot>(2);
        let screenshot_dir = directory.to_owned();
        let writer = std::thread::Builder::new()
            .name("velo-business-probe-output".into())
            .spawn(move || {
                for (name, width, height, pixels) in receiver {
                    let file = std::fs::File::create(screenshot_dir.join(name))?;
                    image::codecs::png::PngEncoder::new(std::io::BufWriter::new(file))
                        .write_image(&pixels, width, height, image::ExtendedColorType::Rgba8)
                        .map_err(std::io::Error::other)?;
                }
                Ok(())
            })?;
        let controller = Rc::new(Self {
            app: app.as_weak(),
            directory: directory.to_owned(),
            timer: slint::Timer::default(),
            stage: Cell::new(0),
            revision: Cell::new(0),
            started: Instant::now(),
            passed: Cell::new(false),
            cached_icon: RefCell::default(),
            picking: RefCell::default(),
            blocked_group_file: RefCell::default(),
            saved_group_file: RefCell::default(),
            run_id: RefCell::default(),
            alias_check: RefCell::default(),
            screenshots: RefCell::new(Some(sender)),
            writer: RefCell::new(Some(writer)),
        });
        let weak = Rc::downgrade(&controller);
        controller.timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(100),
            move || {
                if let Some(controller) = weak.upgrade() {
                    controller.tick();
                }
            },
        );
        Ok(controller)
    }

    fn assert(&self, value: bool, name: &str) -> Result<(), &'static str> {
        velo_slint::diagnostic!("event=business_smoke_assert name={name} passed={value}");
        if value {
            Ok(())
        } else {
            Err("business assertion failed")
        }
    }
    fn picture(&self, app: &AppWindow, name: &'static str) -> Result<(), &'static str> {
        let pixels = app
            .window()
            .take_snapshot()
            .map_err(|_| "snapshot failed")?;
        self.screenshots
            .borrow()
            .as_ref()
            .ok_or("snapshot writer closed")?
            .try_send((
                name,
                pixels.width(),
                pixels.height(),
                pixels.as_bytes().to_vec(),
            ))
            .map_err(|_| "snapshot queue failed")
    }
    fn query(app: &AppWindow, text: &str) {
        app.set_input_text(text.into());
        app.invoke_input_edited(text.into());
    }

    fn press(app: &AppWindow, key: Key) {
        Self::type_text(app, SharedString::from(key));
    }

    fn type_text(app: &AppWindow, text: SharedString) {
        app.window()
            .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        app.window()
            .dispatch_event(WindowEvent::KeyReleased { text });
    }

    fn check_unrecorded_menu(
        &self,
        app: &AppWindow,
        check: &'static str,
    ) -> Result<(), &'static str> {
        use crate::context_menu::{self, application_action as action};
        let opened = if app.get_groups_open() {
            app.window().dispatch_event(WindowEvent::KeyPressed {
                text: Key::Shift.into(),
            });
            Self::press(app, Key::F10);
            app.window().dispatch_event(WindowEvent::KeyReleased {
                text: Key::Shift.into(),
            });
            context_menu::active_ticket().is_some()
        } else {
            app.invoke_key_requested(Key::F10.into(), false, false, true, false, false)
        };
        let guarded = opened
            && context_menu::active_ticket().is_some()
            && !context_menu::choose_in_business_probe(action::RESTORE_LAYOUT)
            && !context_menu::choose_in_business_probe(action::EDIT_LAYOUT)
            && context_menu::choose_in_business_probe(action::EDIT_GROUP);
        // The asynchronous completion must not enter the editor after dismissal.
        context_menu::dismiss();
        app.invoke_focus_input();
        self.assert(guarded, check)
    }

    fn alias_shortcut(app: &AppWindow) -> bool {
        app.invoke_key_requested(Key::F10.into(), false, false, true, false, false)
            && crate::context_menu::choose_in_business_probe(
                crate::context_menu::application_action::EDIT_ALIAS,
            )
    }

    fn index_and_history(&self) -> Result<Vec<DataFile>, &'static str> {
        ["index.json", "history.json"]
            .into_iter()
            .map(|name| {
                let path = self.directory.join(name);
                let contents = std::fs::read(&path).map_err(|_| "read index or history")?;
                let modified = std::fs::metadata(&path)
                    .and_then(|metadata| metadata.modified())
                    .map_err(|_| "read index or history modification time")?;
                Ok((path, modified, contents))
            })
            .collect()
    }

    fn saved_aliases(&self) -> Result<SearchAliases, &'static str> {
        let path = self.directory.join("application-library.json");
        if !path.exists() {
            return Ok(SearchAliases::default());
        }
        let library = storage::read::<ApplicationLibrary>(&path)
            .map_err(|_| "read aliases from the committed application library")?;
        SearchAliases::read(&library).map_err(|_| "decode committed aliases")
    }

    fn member_paths(&self) -> Result<[PathBuf; 2], &'static str> {
        let apps = self
            .directory
            .parent()
            .ok_or("missing fixture root")?
            .join("apps");
        Ok([QUERY, SECOND_QUERY].map(|name| apps.join(format!("{name}.exe"))))
    }

    fn fixture_id(&self, index: usize) -> Result<String, &'static str> {
        // The instance guard canonicalizes the data directory (\\?\ prefix),
        // while the fixture's scan root uses an ordinary drive path.
        let paths = self.member_paths()?;
        let path = paths[index].to_string_lossy();
        Ok(velo_slint::core::model::identity(
            path.strip_prefix(r"\\?\").unwrap_or(&path),
            "",
        ))
    }

    fn member_starts(&self) -> Result<[usize; 2], &'static str> {
        Ok(self.member_paths()?.map(|path| {
            std::fs::read_to_string(path.with_extension("started"))
                .map_or(0, |text| text.lines().count())
        }))
    }

    fn begin_group(&self, app: &AppWindow, name: &str, alias: &str) -> Result<(), &'static str> {
        Self::query(app, QUERY);
        app.invoke_build_group();
        Self::query(app, SECOND_QUERY);
        app.invoke_item_chosen(app.get_selected_id());
        app.invoke_picking_next();
        self.assert(
            app.get_groups_open()
                && app.get_group_mode() == 1
                && app.get_group_members().row_count() == 2,
            "group_save_flow_opens_two_member_draft",
        )?;
        self.assert(app.get_group_name_focused(), "group_editor_focuses_name")?;
        app.set_group_name(name.into());
        app.set_group_aliases(alias.into());
        Ok(())
    }

    fn group_count(&self, id: &str) -> i64 {
        storage::read::<History>(&self.directory.join("history.json"))
            .ok()
            .and_then(|history| history.0.get(id).map(|entry| entry.launch_count))
            .unwrap_or(0)
    }

    fn group_id(&self, name: &str) -> Option<String> {
        storage::read::<Collection>(&self.directory.join("launch-groups.json"))
            .ok()?
            .groups
            .into_iter()
            .find(|group| group.name == name)
            .map(|group| group.id)
    }

    fn all_running(&self, app: &AppWindow, id: &str) -> bool {
        app.get_presented()
            && app.get_groups_open()
            && app.get_group_mode() == 2
            && !app.get_group_run_busy()
            && app.get_group_report_id() == id
            && app.get_group_summary().contains(RUN_GROUP)
            && app.get_group_results().row_count() == 2
            && app.get_group_results().iter().all(|row| {
                row.status.starts_with("已运行，已跳过")
                    && !row.switch_run.is_empty()
                    && row.switch_group == id
            })
            && !app.get_group_retryable()
    }
    fn has_icon(app: &AppWindow) -> bool {
        app.get_result_items()
            .row_data(0)
            .is_some_and(|row| row.icon.size().width > 0)
    }

    fn icon_pixels(app: &AppWindow) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
        app.get_result_items().row_data(0)?.icon.to_rgba8()
    }

    fn reuses_icon(&self, app: &AppWindow) -> bool {
        // The business adapter publishes RGBA8 images. Slint shares their backing pixels.
        // Keep the original buffer alive so decoding a replacement cannot reuse its address.
        self.cached_icon.borrow().as_ref().is_some_and(|original| {
            Self::icon_pixels(app)
                .is_some_and(|current| std::ptr::eq(original.as_slice(), current.as_slice()))
        })
    }

    fn tick(&self) {
        let Some(app) = self.app.upgrade() else {
            self.timer.stop();
            return;
        };
        let result = if self.started.elapsed() > Duration::from_secs(45) {
            Err("business UI timeout")
        } else {
            self.step(&app)
        };
        if let Err(error) = result {
            velo_slint::diagnostic!("event=business_smoke_result passed=false reason={error}");
            self.timer.stop();
            app.invoke_quit_requested();
        }
    }
    fn step(&self, app: &AppWindow) -> Result<(), &'static str> {
        match self.stage.get() {
            0 if !app.get_scanning() && Self::has_icon(app) => {
                self.assert(
                    app.get_presented()
                        && app.get_input_text() == QUERY
                        && app.get_result_items().row_count() == 1,
                    "real_catalog_query_and_visible_icon",
                )?;
                self.picture(app, "business-light.png")?;
                let selected = app.get_selected_id();
                let key = slint::SharedString::from(slint::platform::Key::DownArrow);
                app.window()
                    .dispatch_event(slint::platform::WindowEvent::KeyPressed { text: key.clone() });
                app.window()
                    .dispatch_event(slint::platform::WindowEvent::KeyReleased { text: key });
                self.assert(
                    app.get_selected_id() == selected,
                    "real_result_component_navigation",
                )?;
                app.set_dark_theme(true);
                self.revision.set(app.get_business_revision());
                app.invoke_refresh_requested();
                Self::query(app, "zz-rs10-no-results-无匹配");
                self.stage.set(1);
            }
            1 if app.get_business_revision() > self.revision.get() && !app.get_scanning() => {
                self.assert(
                    app.get_input_text() == "zz-rs10-no-results-无匹配"
                        && app.get_result_items().row_count() == 0,
                    "refresh_preserves_newer_query",
                )?;
                Self::query(app, QUERY);
                self.stage.set(2);
            }
            2 if Self::has_icon(app) => {
                self.picture(app, "business-dark.png")?;
                self.cached_icon.replace(Self::icon_pixels(app));
                self.revision.set(app.get_business_revision());
                app.invoke_hide_requested();
                self.assert(
                    !app.get_presented() && !app.window().is_visible(),
                    "normal_lifecycle_hide",
                )?;
                app.invoke_refresh_requested();
                self.stage.set(3);
            }
            3 if app.get_business_revision() > self.revision.get() && !app.get_scanning() => {
                self.assert(
                    !app.get_presented() && !app.window().is_visible(),
                    "late_refresh_does_not_show_hidden_window",
                )?;
                self.assert(
                    app.get_input_text() == QUERY,
                    "hide_and_refresh_keep_session_query",
                )?;
                self.assert(
                    !Self::has_icon(app),
                    "hidden_models_release_image_references",
                )?;
                app.invoke_desktop_event(desktop::Event::Open as i32);
                self.stage.set(4);
            }
            4 if app.get_presented() && Self::has_icon(app) => {
                self.assert(self.reuses_icon(app), "reopen_reuses_cached_icon")?;
                app.invoke_show_appearance(true);
                self.stage.set(5);
            }
            5 if app.get_appearance_open() && !Self::has_icon(app) => {
                app.invoke_show_appearance(false);
                self.stage.set(6);
            }
            6 if app.get_presented() && Self::has_icon(app) => {
                self.assert(self.reuses_icon(app), "settings_return_reuses_cached_icon")?;
                let first_id = app.get_selected_id();
                let first_files =
                    data_files(&self.directory).map_err(|_| "read initial picking data")?;
                self.assert(app.get_can_build_group(), "picking_build_entry_visible")?;
                // Footer actions end at the right edge. The build button sits
                // just left of the custom-app and refresh actions.
                crate::interaction_probe::click(
                    app,
                    app.get_viewport_width() - 165.0,
                    app.get_viewport_height() - 22.0,
                );
                app.invoke_picking_next();
                self.assert(
                    app.get_picking_members()
                        && app.get_picking_count() == 1
                        && !app.get_groups_open()
                        && app
                            .get_result_items()
                            .row_data(0)
                            .is_some_and(|row| row.id == first_id && row.checked),
                    "picking_preselect_and_next_disabled",
                )?;
                self.picking.replace(Some(PickingCheck {
                    first_id,
                    second_id: "".into(),
                    files: first_files,
                }));
                self.stage.set(7);
            }
            7 => {
                self.picture(app, "business-picking-one.png")?;
                Self::press(app, Key::Backspace);
                self.assert(
                    app.get_input_text().is_empty(),
                    "picking_selects_query_text_for_replacement",
                )?;
                Self::query(app, SECOND_QUERY);
                let second_id = app.get_selected_id();
                self.assert(
                    !second_id.is_empty() && app.get_result_items().row_count() == 1,
                    "picking_searches_second_candidate",
                )?;
                crate::interaction_probe::click(app, 90.0, 115.0);
                self.assert(app.get_picking_count() == 2, "picking_click_only_checks")?;
                app.invoke_picking_toggle_view();
                let mut picking = self.picking.borrow_mut();
                let check = picking.as_mut().ok_or("missing picking fixture")?;
                check.second_id = second_id;
                self.assert(
                    app.get_picking_viewing()
                        && app
                            .get_result_items()
                            .iter()
                            .map(|row| (row.id, row.checked))
                            .eq([
                                (check.first_id.clone(), true),
                                (check.second_id.clone(), true),
                            ]),
                    "picking_view_keeps_both_ids_across_queries",
                )?;
                // Capture separate hover and keyboard highlights on two real result rows.
                let y = if app.get_selected_id() == check.first_id {
                    166.0
                } else {
                    115.0
                };
                crate::interaction_probe::move_pointer(app, 90.0, y);
                self.stage.set(8);
            }
            8 => {
                self.picture(app, "business-picking-two.png")?;
                crate::interaction_probe::move_pointer(app, 300.0, 40.0);
                Self::press(app, Key::Escape);
                self.assert(
                    app.get_picking_members()
                        && !app.get_picking_viewing()
                        && app.get_input_text() == SECOND_QUERY
                        && !app.get_confirmation_open(),
                    "picking_escape_restores_query_first",
                )?;
                Self::press(app, Key::Escape);
                self.assert(
                    app.get_picking_members()
                        && app.get_input_text().is_empty()
                        && app.get_result_items().row_count() == 2
                        && !app.get_confirmation_open(),
                    "picking_escape_clears_query_second",
                )?;
                Self::press(app, Key::Escape);
                self.assert(
                    app.get_confirmation_open(),
                    "picking_escape_requests_discard_third",
                )?;
                app.invoke_confirmation_answered(false);
                self.assert(
                    app.get_picking_members() && app.get_picking_count() == 2,
                    "picking_declined_discard_keeps_draft",
                )?;
                app.invoke_picking_cancel();
                self.assert(app.get_confirmation_open(), "picking_cancel_prompts")?;
                app.invoke_confirmation_answered(true);
                self.stage.set(9);
            }
            9 => {
                let check = self.picking.take().ok_or("missing picking fixture")?;
                self.assert(
                    app.get_presented()
                        && !app.get_picking_members()
                        && !app.get_confirmation_open()
                        && app.get_input_text() == QUERY
                        && app.get_selected_id() == check.first_id,
                    "picking_cancel_restores_origin",
                )?;
                self.assert(
                    data_files(&self.directory).map_err(|_| "read final picking data")?
                        == check.files
                        && self.member_starts()? == [0, 0],
                    "picking_zero_launch_data_writes_and_history",
                )?;
                app.set_grid_results(true);
                self.assert(
                    app.invoke_key_requested(Key::F10.into(), false, false, true, false, false)
                        && crate::context_menu::choose_in_business_probe(
                            crate::context_menu::application_action::BUILD_GROUP,
                        ),
                    "picking_shift_f10_offers_build_action",
                )?;
                self.stage.set(10);
            }
            // The menu completes on a later event-loop turn. A busy desktop
            // can deliver the next probe tick before its deferred close.
            10 if !app.get_native_dialog_active() => {
                self.assert(
                    app.get_picking_members()
                        && app.get_picking_count() == 1
                        && app.get_input_text() == QUERY,
                    "picking_menu_completion_starts_same_flow",
                )?;
                Self::query(app, SECOND_QUERY);
                Self::press(app, Key::Return);
                self.assert(
                    app.get_picking_count() == 2 && app.get_presented(),
                    "picking_grid_enter_only_checks",
                )?;
                app.invoke_picking_next();
                self.assert(
                    app.get_groups_open()
                        && app.get_group_mode() == 1
                        && app.get_group_members().row_count() == 2,
                    "picking_next_opens_existing_editor",
                )?;
                app.invoke_show_appearance(true);
                self.assert(
                    app.get_groups_open() && !app.get_appearance_open(),
                    "picking_editor_blocks_replacement_panel",
                )?;
                app.set_group_name("RS10 验证组合".into());
                app.set_group_aliases("测试别名".into());
                app.invoke_group_return_to_picking();
                self.assert(
                    !app.get_groups_open()
                        && app.get_picking_members()
                        && app.get_picking_count() == 2,
                    "picking_editor_returns_to_same_members",
                )?;
                app.invoke_picking_next();
                self.assert(
                    app.get_group_name() == "RS10 验证组合"
                        && app.get_group_aliases() == "测试别名",
                    "picking_preserves_editor_fields",
                )?;
                app.invoke_group_return_to_picking();
                self.revision.set(app.get_business_revision());
                app.invoke_hide_requested();
                app.invoke_refresh_requested();
                self.stage.set(11);
            }
            11 if app.get_business_revision() > self.revision.get() && !app.get_scanning() => {
                self.assert(!app.get_presented(), "picking_refresh_keeps_window_hidden")?;
                app.invoke_desktop_event(desktop::Event::Open as i32);
                self.stage.set(12);
            }
            12 if app.get_presented() => {
                self.assert(
                    app.get_picking_members()
                        && app.get_picking_count() == 2
                        && app.get_input_text() == SECOND_QUERY,
                    "picking_hide_and_refresh_keep_draft",
                )?;
                Self::query(app, "zz-rs10-no-results-无匹配");
                self.assert(
                    app.get_picking_members() && app.get_result_items().row_count() == 0,
                    "picking_zero_results_keeps_session",
                )?;
                app.invoke_picking_cancel();
                self.assert(
                    app.get_confirmation_open(),
                    "picking_can_cancel_from_zero_results",
                )?;
                app.invoke_confirmation_answered(true);
                self.stage.set(13);
            }
            13 if app.get_presented() && app.get_native_focused() => {
                self.begin_group(app, GROUP, "")?;
                Self::press(app, Key::Return);
                self.assert(app.get_group_busy(), "group_enter_submitted_save")?;
                self.stage.set(14);
            }
            14 if !app.get_group_busy() => {
                let id = self
                    .group_id(GROUP)
                    .ok_or("SaveOnly did not persist the group")?;
                self.assert(
                    app.get_group_mode() != 2
                        && self.member_starts()? == [0, 0]
                        && self.group_count(&id) == 0,
                    "group_save_only_never_dispatches",
                )?;
                let path = self.directory.join("launch-groups.json");
                self.saved_group_file
                    .replace(std::fs::read(&path).map_err(|_| "read saved group collection")?);
                // Sharing reads without FILE_SHARE_DELETE denies Windows atomic replacement.
                self.blocked_group_file.replace(Some(
                    std::fs::OpenOptions::new()
                        .read(true)
                        .share_mode(1)
                        .open(path)
                        .map_err(|_| "lock isolated group collection")?,
                ));
                self.begin_group(app, HIDDEN_GROUP, "")?;
                app.invoke_group_save_and_run();
                self.stage.set(15);
            }
            15 if !app.get_group_busy() => {
                self.assert(
                    app.get_groups_open()
                        && app.get_group_mode() == 1
                        && app.get_group_name() == HIDDEN_GROUP
                        && app.get_group_members().row_count() == 2
                        && app.get_group_notice().contains("保存")
                        && std::fs::read(self.directory.join("launch-groups.json"))
                            .is_ok_and(|bytes| bytes == *self.saved_group_file.borrow())
                        && self.member_starts()? == [0, 0],
                    "group_failed_write_keeps_draft_disk_and_launches",
                )?;
                self.blocked_group_file.take();
                app.invoke_group_save_and_run();
                app.invoke_hide_requested();
                self.stage.set(16);
            }
            16 if !app.get_group_busy() && !app.get_group_run_busy() => {
                let id = self
                    .group_id(HIDDEN_GROUP)
                    .ok_or("hidden save did not persist the group")?;
                self.assert(
                    !app.get_presented()
                        && !app.window().is_visible()
                        && self.member_starts()? == [0, 0]
                        && self.group_count(&id) == 0,
                    "group_save_hidden_does_not_dispatch_or_show",
                )?;
                std::fs::write(self.directory.join("start-group-fixture"), b"")
                    .map_err(|_| "request isolated helper start")?;
                app.invoke_desktop_event(desktop::Event::Open as i32);
                self.stage.set(17);
            }
            17 if app.get_presented()
                && app.get_native_focused()
                && self.member_starts()? == [1, 1] =>
            {
                self.begin_group(app, RUN_GROUP, RUN_ALIAS)?;
                app.invoke_group_save_and_run();
                app.invoke_group_save_and_run();
                self.stage.set(18);
            }
            18 if !app.get_group_busy() && !app.get_group_run_busy() => {
                let id = self
                    .group_id(RUN_GROUP)
                    .ok_or("SaveAndRun did not persist the group")?;
                self.assert(
                    self.all_running(app, &id)
                        && self.group_count(&id) == 1
                        && self.member_starts()? == [1, 1],
                    "group_save_and_run_duplicate_dispatches_once_with_all_running_report",
                )?;
                self.run_id.replace(id.into());
                self.picture(app, "business-group-save-run.png")?;
                let row = app
                    .get_group_results()
                    .row_data(0)
                    .ok_or("missing running member")?;
                app.invoke_group_activate("0".into(), row.switch_group.clone(), row.id.clone());
                self.assert(
                    !app.get_native_dialog_active(),
                    "switch_stale_report_ignored",
                )?;
                app.invoke_group_activate(
                    row.switch_run.clone(),
                    row.switch_group.clone(),
                    row.id.clone(),
                );
                app.invoke_group_activate(row.switch_run, row.switch_group, row.id);
                self.assert(
                    app.get_native_dialog_active(),
                    "switch_manual_pending_with_preference_off",
                )?;
                self.stage.set(40);
            }
            40 if !app.get_native_dialog_active() => {
                let id = self.run_id.borrow().clone();
                self.assert(
                    self.all_running(app, &id)
                        && self.group_count(&id) == 1
                        && self.member_starts()? == [1, 1]
                        && app.get_group_notice().contains("没有可切回的窗口"),
                    "switch_manual_no_window_keeps_report",
                )?;
                Self::press(app, Key::Escape);
                self.assert(
                    !app.get_groups_open()
                        && app.get_input_text() == QUERY
                        && !app.get_selected_id().is_empty(),
                    "group_save_and_run_report_returns_to_original_search",
                )?;
                Self::query(app, RUN_ALIAS);
                self.assert(
                    app.get_selected_id() == *self.run_id.borrow(),
                    "group_alias_selects_saved_group",
                )?;
                Self::press(app, Key::Return);
                self.stage.set(19);
            }
            19 if !app.get_group_run_busy() => {
                let id = self.run_id.borrow().clone();
                self.assert(
                    self.all_running(app, &id) && self.group_count(&id) == 2,
                    "group_search_all_running_opens_current_report",
                )?;
                self.assert(
                    app.get_group_notice().is_empty(),
                    "switch_notice_does_not_leak_to_next_report",
                )?;
                self.picture(app, "business-group-search-report.png")?;
                Self::press(app, Key::Escape);
                self.assert(
                    !app.get_groups_open()
                        && app.get_input_text() == RUN_ALIAS
                        && app.get_selected_id() == id,
                    "group_search_result_return_preserves_query_and_selection",
                )?;
                self.check_unrecorded_menu(app, "wl07_search_menu_skips_disabled")?;
                app.invoke_item_pin_toggled(id);
                self.stage.set(20);
            }
            20 if !app.get_management_busy() => {
                let id = self.run_id.borrow().clone();
                Self::query(app, "");
                self.assert(
                    app.get_is_home() && app.get_pinned_items().iter().any(|row| row.id == id),
                    "group_pin_publishes_home_entry",
                )?;
                app.set_selected_id(id.clone());
                self.check_unrecorded_menu(app, "wl07_home_menu_skips_disabled")?;
                app.invoke_item_chosen(id);
                self.stage.set(21);
            }
            21 if !app.get_group_run_busy() => {
                let id = self.run_id.borrow().clone();
                self.assert(
                    self.all_running(app, &id) && self.group_count(&id) == 3,
                    "group_home_all_running_opens_current_report",
                )?;
                self.picture(app, "business-group-home-report.png")?;
                Self::press(app, Key::Escape);
                self.assert(
                    !app.get_groups_open() && app.get_is_home() && app.get_input_text().is_empty(),
                    "group_home_result_return_preserves_home",
                )?;
                app.invoke_item_chosen(id);
                app.invoke_hide_requested();
                self.stage.set(22);
            }
            22 if !app.get_group_run_busy() => {
                let id = self.run_id.borrow().clone();
                self.assert(
                    !app.get_presented()
                        && !app.get_groups_open()
                        && app.get_group_report_id() == id
                        && self.group_count(&id) == 4,
                    "group_report_after_hide_updates_recent_without_opening",
                )?;
                app.invoke_desktop_event(desktop::Event::Open as i32);
                self.stage.set(23);
            }
            23 if app.get_presented() && app.get_native_focused() && app.get_input_has_focus() => {
                Self::query(app, QUERY);
                let app_id = app.get_selected_id();
                self.assert(!app_id.is_empty(), "alias_fixture_has_target")?;
                self.alias_check.replace(Some(AliasCheck {
                    app_id,
                    index_and_history: self.index_and_history()?,
                }));
                self.assert(
                    Self::alias_shortcut(app),
                    "alias_shift_f10_offers_reserved_action",
                )?;
                self.stage.set(24);
            }
            24 if app.get_alias_open()
                && app.get_alias_layout_ready()
                && !app.get_native_dialog_active() =>
            {
                self.assert(
                    app.get_alias_name() == QUERY
                        && app.get_alias_text().is_empty()
                        && !app.get_alias_read_only()
                        && !app.get_input_has_focus()
                        && !app.get_ctrl_numbers_eligible(),
                    "alias_editor_owns_focus_and_suspends_numbering",
                )?;
                Self::type_text(app, APP_ALIAS.into());
                self.assert(
                    app.get_alias_text() == APP_ALIAS && app.get_input_text() == QUERY,
                    "alias_editor_directs_text_to_its_field",
                )?;
                Self::press(app, Key::Escape);
                self.stage.set(25);
            }
            25 if !app.get_alias_open() && app.get_input_has_focus() => {
                let check = self.alias_check.borrow();
                let check = check.as_ref().ok_or("alias fixture not prepared")?;
                self.assert(
                    app.get_input_text() == QUERY
                        && app.get_selected_id() == check.app_id
                        && !self
                            .saved_aliases()?
                            .by_id
                            .contains_key(check.app_id.as_str()),
                    "alias_escape_restores_query_selection_and_discards_draft",
                )?;
                let bounds = app.invoke_menu_item_bounds(3, 0);
                let position = LogicalPosition::new(bounds.x, bounds.y + bounds.height / 2.0);
                let button = PointerEventButton::Right;
                for event in [
                    WindowEvent::PointerPressed { position, button },
                    WindowEvent::PointerReleased { position, button },
                ] {
                    app.window().dispatch_event(event);
                }
                self.assert(
                    crate::context_menu::choose_in_business_probe(
                        crate::context_menu::application_action::EDIT_ALIAS,
                    ),
                    "alias_result_right_click_offers_reserved_action",
                )?;
                self.stage.set(26);
            }
            26 if app.get_alias_open()
                && app.get_alias_layout_ready()
                && !app.get_native_dialog_active() =>
            {
                self.picture(app, "business-alias-editor.png")?;
                Self::type_text(app, RUN_ALIAS.into());
                self.revision.set(app.get_business_revision());
                Self::press(app, Key::Return);
                self.stage.set(27);
            }
            27 if app.get_alias_open()
                && !app.get_alias_busy()
                && !app.get_alias_notice().is_empty() =>
            {
                let check = self.alias_check.borrow();
                let check = check.as_ref().ok_or("alias fixture not prepared")?;
                self.assert(
                    app.get_alias_text() == RUN_ALIAS
                        && app.get_alias_notice().contains(RUN_GROUP)
                        && app.get_business_revision() == self.revision.get()
                        && app.get_input_text() == QUERY
                        && app.get_selected_id() == check.app_id
                        && !self
                            .saved_aliases()?
                            .by_id
                            .contains_key(check.app_id.as_str()),
                    "alias_conflict_preserves_draft_and_results",
                )?;
                app.set_alias_text("".into());
                let aliases = format!("{APP_ALIAS}，{OVERLAPPING_ALIAS}");
                Self::type_text(app, aliases.as_str().into());
                app.set_native_composing(true);
                Self::press(app, Key::Return);
                Self::press(app, Key::Escape);
                self.assert(
                    app.get_alias_open()
                        && !app.get_alias_busy()
                        && app.get_alias_text() == aliases.as_str(),
                    "alias_composition_blocks_enter_and_escape",
                )?;
                app.set_native_composing(false);
                self.revision.set(app.get_business_revision());
                Self::press(app, Key::Return);
                self.stage.set(28);
            }
            28 if !app.get_alias_open() && !app.get_alias_busy() && app.get_input_has_focus() => {
                let check = self.alias_check.borrow();
                let check = check.as_ref().ok_or("alias fixture not prepared")?;
                self.assert(
                    app.get_business_revision() != self.revision.get()
                        && app.get_selected_id() == check.app_id
                        && app.get_input_text() == QUERY
                        && self
                            .saved_aliases()?
                            .by_id
                            .get(check.app_id.as_str())
                            .is_some_and(|aliases| {
                                aliases.as_slice() == [APP_ALIAS, OVERLAPPING_ALIAS]
                            }),
                    "alias_enter_saves_and_preserves_visible_selection",
                )?;
                Self::query(app, APP_ALIAS);
                self.assert(
                    app.get_selected_id() == check.app_id,
                    "alias_saved_chinese_text_finds_same_id",
                )?;
                Self::query(app, OVERLAPPING_ALIAS);
                self.assert(
                    app.get_selected_id() == check.app_id
                        && app.get_result_items().row_count() >= 2,
                    "alias_exact_match_precedes_other_visible_candidates",
                )?;
                self.assert(
                    Self::alias_shortcut(app),
                    "alias_can_reopen_from_alias_match",
                )?;
                self.stage.set(29);
            }
            29 if app.get_alias_open() && !app.get_native_dialog_active() => {
                app.set_alias_text("".into());
                self.revision.set(app.get_business_revision());
                app.invoke_alias_save();
                self.stage.set(30);
            }
            30 if !app.get_alias_open() && !app.get_alias_busy() && app.get_input_has_focus() => {
                let check = self.alias_check.borrow();
                let check = check.as_ref().ok_or("alias fixture not prepared")?;
                self.assert(
                    app.get_business_revision() != self.revision.get()
                        && app.get_input_text() == OVERLAPPING_ALIAS
                        && app.get_selected_id().is_empty()
                        && app.get_result_items().row_count() > 0
                        && app
                            .get_result_items()
                            .iter()
                            .all(|row| row.id != check.app_id)
                        && !self
                            .saved_aliases()?
                            .by_id
                            .contains_key(check.app_id.as_str()),
                    "alias_clear_leaves_other_matches_deselected",
                )?;
                Self::press(app, Key::Return);
                self.assert(
                    app.get_presented()
                        && !app.get_confirmation_open()
                        && self.member_starts()? == [1, 1]
                        && self.index_and_history()? == check.index_and_history,
                    "alias_edits_leave_scan_cache_history_and_launches_unchanged",
                )?;
                self.revision.set(app.get_business_revision());
                app.invoke_refresh_requested();
                self.stage.set(31);
            }
            31 if app.get_business_revision() != self.revision.get() && !app.get_scanning() => {
                self.assert(
                    app.get_input_text() == OVERLAPPING_ALIAS
                        && app.get_result_items().row_count() > 0
                        && app.get_selected_id().is_empty(),
                    "alias_background_refresh_preserves_empty_selection",
                )?;
                std::fs::write(self.directory.join("release-first-member"), b"")
                    .map_err(|_| "request fixture exit")?;
                self.stage.set(32);
            }
            32 if self.directory.join("first-member-exited").is_file() => {
                app.invoke_show_groups(true);
                self.assert(
                    app.get_group_mode() == 0 && app.get_group_activity().row_count() >= 4,
                    "group_reentry_starts_at_list_and_keeps_recent_runs",
                )?;
                self.check_unrecorded_menu(app, "wl07_list_menu_skips_disabled")?;
                app.set_group_mode(2);
                let row = app
                    .get_group_results()
                    .iter()
                    .find(|row| row.name == QUERY)
                    .ok_or("missing latest result")?;
                app.invoke_group_activate(row.switch_run, row.switch_group, row.id);
                self.assert(
                    app.get_native_dialog_active(),
                    "switch_recent_report_queued",
                )?;
                self.stage.set(33);
            }
            33 if !app.get_native_dialog_active() => {
                let id = self.run_id.borrow().clone();
                self.assert(
                    self.all_running(app, &id)
                        && self.group_count(&id) == 4
                        && self.member_starts()? == [1, 1]
                        && app.get_group_notice() == "应用已退出"
                        && self.index_and_history()?[1]
                            == self
                                .alias_check
                                .borrow()
                                .as_ref()
                                .ok_or("missing history")?
                                .index_and_history[1],
                    "switch_exited_member_never_relaunched_or_learned",
                )?;
                app.invoke_show_groups(false);
                app.invoke_show_appearance(true);
                let mut draft = app.get_settings_draft();
                self.assert(!draft.prefer_existing_window, "switch_default_off")?;
                draft.prefer_existing_window = true;
                app.set_settings_draft(draft);
                app.invoke_settings_save();
                self.stage.set(34);
            }
            34 if !app.get_management_busy()
                && !app.get_scanning()
                && !app.get_appearance_open()
                && app.get_input_has_focus() =>
            {
                Self::query(app, SECOND_QUERY);
                let id = self.fixture_id(1)?;
                self.assert(app.get_selected_id() == id, "switch_only_synthetic_target")?;
                let shortcuts = crate::ui::NumberShortcuts::default();
                shortcuts.modifiers(app, ModifiersState::CONTROL);
                let key = PhysicalKey::Code(KeyCode::Digit1);
                self.assert(
                    shortcuts.press(app, key, false)
                        && !shortcuts.press(app, key, true)
                        && !app.get_ctrl_numbers_visible()
                        && app.get_native_dialog_active()
                        && app.get_presented()
                        && app.get_input_text() == SECOND_QUERY,
                    "switch_ctrl_number_waits_without_hiding",
                )?;
                self.stage.set(35);
            }
            35 if !app.get_native_dialog_active() && app.get_input_has_focus() => {
                let id = self.fixture_id(1)?;
                self.assert(
                    app.get_selected_id() == id
                        && app.get_launch_original_id() == id
                        && app.get_input_text() == SECOND_QUERY
                        && self.member_starts()? == [1, 1]
                        && self.group_count(&id) == 0,
                    "switch_ambiguity_retains_query_and_bypass",
                )?;
                self.picture(app, "business-switch-choice.png")?;
                Self::press(app, Key::Return);
                self.assert(
                    app.get_native_dialog_active(),
                    "switch_repeat_after_failure",
                )?;
                app.invoke_hide_requested();
                self.assert(
                    !app.get_presented() && !app.get_native_dialog_active(),
                    "switch_hide_cancels",
                )?;
                app.invoke_desktop_event(desktop::Event::Open as i32);
                Self::query(app, QUERY);
                self.stage.set(36);
            }
            36 if app.get_input_has_focus() && app.get_native_focused() => {
                let id = self.fixture_id(0)?;
                self.assert(
                    app.get_input_text() == QUERY
                        && app.get_selected_id() == id
                        && app.get_launch_original_id().is_empty()
                        && self.member_starts()? == [1, 1],
                    "switch_reopen_preserves_new_query",
                )?;
                Self::press(app, Key::Return);
                if app.get_native_dialog_active() {
                    self.stage.set(37);
                }
            }
            37 if !app.get_native_dialog_active() && self.member_starts()? == [2, 1] => {
                self.assert(
                    !app.get_presented()
                        && app.get_input_text().is_empty()
                        && self.group_count(&self.fixture_id(0)?) == 1,
                    "switch_absent_submits_once_and_learns_once",
                )?;
                app.invoke_desktop_event(desktop::Event::Open as i32);
                self.stage.set(38);
            }
            38 if app.get_input_has_focus() && app.get_native_focused() => {
                Self::query(app, SECOND_QUERY);
                self.assert(
                    app.get_selected_id() == self.fixture_id(1)?
                        && app.invoke_key_requested(
                            Key::F10.into(),
                            false,
                            false,
                            true,
                            false,
                            false,
                        )
                        && crate::context_menu::choose_in_business_probe(
                            crate::context_menu::application_action::LAUNCH_ORIGINAL,
                        ),
                    "switch_shift_f10_explicit_bypass",
                )?;
                self.stage.set(39);
            }
            39 if !app.get_native_dialog_active() && self.member_starts()? == [2, 2] => {
                self.assert(
                    !app.get_presented()
                        && self.group_count(&self.fixture_id(1)?) == 1
                        && self.group_count(&self.run_id.borrow()) == 4,
                    "switch_original_submits_once_and_learns_once",
                )?;
                app.invoke_desktop_event(desktop::Event::Open as i32);
                self.stage.set(41);
            }
            41 if app.get_input_has_focus() && app.get_native_focused() => {
                Self::query(app, "G2a Code");
                app.invoke_build_group();
                app.invoke_picking_continue();
                self.assert(
                    app.get_group_members().row_count() == 1 && !app.get_group_name_focused(),
                    "single_app_continues_in_full_picker",
                )?;
                let ui = app.global::<crate::GroupTargets>();
                ui.invoke_open(false, -1);
                ui.set_value(r"D:\取消".into());
                ui.invoke_cancel();
                app.invoke_group_close();
                app.invoke_confirmation_answered(true);
                self.assert(
                    !app.get_groups_open()
                        && app.get_input_text() == "G2a Code"
                        && !app.get_picking_members(),
                    "discard_restores_single_app_search",
                )?;
                app.invoke_show_groups(true);
                app.invoke_group_new();
                self.stage.set(42);
            }
            42 => {
                let ui = app.global::<crate::GroupTargets>();
                app.set_dark_theme(false);
                let base = self.group_id(GROUP).ok_or("missing saved office")?;
                ui.set_groups_tab(true);
                app.invoke_group_filter_changed();
                app.invoke_group_add(base.into());
                ui.set_groups_tab(false);
                app.set_group_filter("G2a Code".into());
                app.invoke_group_filter_changed();
                let code = app
                    .get_group_sources()
                    .row_data(0)
                    .ok_or("missing third fixture")?;
                app.invoke_group_add(code.id);
                ui.invoke_open(false, -1);
                ui.set_value(r"D:\项目 目录".into());
                ui.invoke_accept();
                ui.invoke_open(true, -1);
                ui.set_value("https://example.org/docs".into());
                ui.invoke_accept();
                self.assert(
                    ui.get_count() == 5
                        && app.get_group_members().row_count() == 4
                        && ui.get_notes().contains("回退"),
                    "mixed_four_direct_five_merged_upgrade_notice",
                )?;
                self.stage.set(43);
            }
            43 => {
                self.picture(app, "business-mixed-picker.png")?;
                crate::interaction_probe::click(
                    app,
                    app.get_viewport_width() - 82.0,
                    app.get_viewport_height() - 35.0,
                );
                app.set_group_name("写代码".into());
                app.set_dark_theme(true);
                self.stage.set(44);
            }
            44 => {
                self.assert(app.get_group_name_focused(), "mixed_naming_after_next")?;
                self.picture(app, "business-mixed-name.png")?;
                Self::press(app, Key::Return);
                self.assert(app.get_group_busy(), "mixed_save_only_submitted")?;
                self.stage.set(45);
            }
            45 if !app.get_group_busy() => {
                let id = self.group_id("写代码").ok_or("missing mixed group")?;
                let groups =
                    storage::read::<Collection>(&self.directory.join("launch-groups.json"))
                        .map_err(|_| "mixed disk read")?;
                self.assert(
                    groups.version == 2
                        && groups.plan(&id).is_ok_and(|v| v.len() == 5)
                        && self.group_count(&id) == 0
                        && self.member_starts()? == [2, 2],
                    "mixed_editor_committed_no_run",
                )?;
                app.invoke_show_groups(false);
                Self::query(app, "写代码");
                self.assert(app.get_selected_id() == id, "mixed_search_after_save")?;
                app.invoke_show_groups(true);
                app.invoke_group_edit(id.as_str().into());
                let ui = app.global::<crate::GroupTargets>();
                ui.invoke_open(true, 3);
                self.assert(
                    ui.get_value() == "https://example.org/docs",
                    "mixed_existing_full_url",
                )?;
                ui.set_value("https://example.org/next".into());
                ui.invoke_accept();
                app.invoke_group_save();
                self.stage.set(46);
            }
            46 if !app.get_group_busy() => {
                let base = self.group_id(GROUP).ok_or("missing base")?;
                app.invoke_group_edit(base.as_str().into());
                let ui = app.global::<crate::GroupTargets>();
                self.assert(ui.get_notes().contains("写代码"), "mixed_parent_impact")?;
                let first = self.fixture_id(0)?;
                app.invoke_group_admin_launch_changed(first.as_str().into(), true);
                self.assert(
                    ui.get_notes().contains("新增管理员请求") && ui.get_notes().contains(QUERY),
                    "mixed_new_admin_impact",
                )?;
                app.invoke_group_admin_launch_changed(first.into(), false);
                Self::press(app, Key::Escape);
                ui.set_groups_tab(true);
                app.invoke_group_filter_changed();
                self.assert(
                    app.get_group_sources().iter().any(|r| {
                        r.name == "写代码" && r.unavailable && r.subtitle.contains("循环")
                    }),
                    "mixed_cycle_blocked",
                )?;
                self.stage.set(47);
            }
            47 => {
                self.picture(app, "business-mixed-cycle.png")?;
                app.invoke_group_close();
                let base = self.group_id(GROUP).ok_or("missing base")?;
                app.invoke_group_delete(base.as_str().into());
                self.assert(
                    app.get_confirmation_open() && app.get_confirmation().detail.contains("写代码"),
                    "mixed_delete_displays_parent",
                )?;
                app.invoke_confirmation_answered(false);
                self.assert(self.group_id(GROUP).is_some(), "mixed_delete_cancel")?;
                app.invoke_group_delete(base.into());
                app.invoke_confirmation_answered(true);
                self.stage.set(48);
            }
            48 if !app.get_group_busy() => {
                let groups =
                    storage::read::<Collection>(&self.directory.join("launch-groups.json"))
                        .map_err(|_| "mixed disk read after delete")?;
                let remaining = groups
                    .groups
                    .iter()
                    .find(|g| g.name == "写代码")
                    .ok_or("mixed parent missing after delete")?;
                self.assert(
                    self.group_id(GROUP).is_none() && remaining.members.len() == 3
                    && matches!(&remaining.members[2].target, velo_slint::core::launch_groups::Target::Url {url, ..} if url == "https://example.org/next"),
                    "mixed_delete_keeps_three_including_edited_link",
                )?;
                self.timer.stop();
                self.passed.set(true);
                velo_slint::diagnostic!("event=business_smoke_result passed=true");
                app.invoke_quit_requested();
            }
            _ => {}
        }
        Ok(())
    }

    pub fn finish(&self) -> std::io::Result<bool> {
        self.timer.stop();
        self.screenshots.borrow_mut().take();
        if let Some(writer) = self.writer.borrow_mut().take() {
            writer
                .join()
                .map_err(|_| std::io::Error::other("snapshot writer panicked"))??;
        }
        Ok(self.passed.get())
    }
}
