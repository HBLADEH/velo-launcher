//! Session-only import preview. Filesystem metadata is inspected on a bounded
//! worker; no file is executed, resolved through Shell, or written to the library.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::time::Duration;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::WinitWindowAccessor;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::context_menu::{self, Anchor, Entry, Menu};
use crate::measurement::{self, Observer};
use crate::platform::windows::interaction;
use crate::{AppWindow, PreviewEntry};
use velo_slint::core::library::{ImportKind, inspect_import};

const LIMIT: usize = 256;
type InspectionJob = (i32, Vec<PathBuf>);

#[derive(Default)]
struct Draft {
    generation: i32,
    pending: Vec<PathBuf>,
    entries: Vec<PreviewEntry>,
    in_flight: usize,
}

impl Draft {
    fn clear(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.pending.clear();
        self.entries.clear();
        self.in_flight = 0;
    }

    fn merge(&mut self, generation: i32, entries: impl Iterator<Item = PreviewEntry>) -> bool {
        if generation != self.generation {
            return false;
        }
        self.in_flight = self.in_flight.saturating_sub(1);
        for entry in entries {
            if self.entries.len() == LIMIT {
                break;
            }
            if !self.entries.iter().any(|old| old.key == entry.key) {
                self.entries.push(entry);
            }
        }
        true
    }
}

fn inspect(path: &Path) -> PreviewEntry {
    let display = path.to_string_lossy().into_owned();
    let normalized = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    let key = normalized.to_string_lossy().to_lowercase();
    let kind = inspect_import(path);
    let status = match &kind {
        Ok(ImportKind::Folder) => "文件夹",
        Ok(ImportKind::Shortcut) => "快捷方式 · 文件存在，目标尚未解析",
        Ok(ImportKind::InternetShortcut) => "Internet 快捷方式 · 文件存在",
        Ok(ImportKind::Executable) => "程序 · 文件存在",
        Err(error) => match error.operation {
            "validate import path" => "需要完整路径",
            "validate import type" => "仅支持文件夹、.exe、.lnk 和 .url",
            _ => "项目不存在或无法读取",
        },
    };
    PreviewEntry {
        key: key.into(),
        name: path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned()
            .into(),
        path: display.into(),
        status: status.into(),
        valid: kind.is_ok(),
    }
}

pub struct Controller {
    app: slint::Weak<AppWindow>,
    confirmations: Rc<crate::confirmations::Controller>,
    draft: RefCell<Draft>,
    queued: Cell<bool>,
    native_request: Cell<Option<(i32, bool)>>,
    worker: RefCell<Option<SyncSender<InspectionJob>>>,
    observer: Option<Observer>,
    diagnostics: bool,
}

impl Controller {
    pub fn connect(
        app: &AppWindow,
        confirmations: Rc<crate::confirmations::Controller>,
        diagnostics: bool,
        observer: Option<Observer>,
    ) -> Rc<Self> {
        let controller = Rc::new(Self {
            app: app.as_weak(),
            confirmations,
            draft: RefCell::default(),
            queued: Cell::new(false),
            native_request: Cell::default(),
            worker: RefCell::new(None),
            observer,
            diagnostics,
        });
        app.set_import_elevated(interaction::elevated());
        controller.log(
            "import_permission",
            &format!("elevated={}", app.get_import_elevated()),
        );
        let weak = Rc::downgrade(&controller);
        app.on_import_path_requested(move |text| {
            if let Some(controller) = weak.upgrade() {
                let trimmed = text.trim();
                let trimmed = trimmed
                    .strip_prefix('"')
                    .and_then(|text| text.strip_suffix('"'))
                    .unwrap_or(trimmed);
                if !trimmed.is_empty() {
                    controller.add_paths(vec![PathBuf::from(trimmed)], "path");
                }
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_import_preview_ready(move |generation, entries| {
            if let Some(controller) = weak.upgrade() {
                let accepted = controller
                    .draft
                    .borrow_mut()
                    .merge(generation, entries.iter());
                controller.log(
                    "import_preview_ready",
                    &format!(
                        "generation={generation} accepted={accepted} entries={}",
                        entries.row_count()
                    ),
                );
                if accepted {
                    controller.publish();
                    if let Some(app) = controller.app.upgrade() {
                        app.set_import_notice("检查完成；相同路径只保留一项。".into());
                    }
                }
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_import_native_requested(move |request| {
            if let Some(controller) = weak.upgrade() {
                controller.native(request);
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_import_menu_requested(move |x, y, height, aligned| {
            if let Some(controller) = weak.upgrade() {
                controller.open_menu(x, y, height, aligned);
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_import_native_completed(move |action, paths, error| {
            if let Some(controller) = weak.upgrade() {
                controller.native_completed(action, paths, error);
            }
        });
        controller
    }

    fn log(&self, name: &str, fields: &str) {
        measurement::event(&self.observer, name, fields);
        if self.diagnostics {
            velo_slint::diagnostic!("event={name} {fields}");
        }
    }

    pub fn add_paths(self: &Rc<Self>, paths: Vec<PathBuf>, source: &str) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        // A delayed drop/worker must never reopen a hidden window or a modal.
        if !app.get_presented() || app.get_native_dialog_active() {
            return;
        }
        if app.get_groups_open() || app.get_alias_open() {
            app.set_drop_hovering(false);
            return;
        }
        app.invoke_show_import(true);
        app.set_drop_hovering(false);
        let count = paths.len();
        let mut draft = self.draft.borrow_mut();
        let available = LIMIT.saturating_sub(draft.pending.len() + draft.entries.len());
        let limited = count > available;
        draft.pending.extend(paths.into_iter().take(available));
        drop(draft);
        app.set_import_notice(
            if limited {
                "预览最多保留 256 项；超出部分未接收。"
            } else {
                "正在检查项目…"
            }
            .into(),
        );
        self.log(
            "import_paths_received",
            &format!("source={source} count={count} limited={limited}"),
        );
        if self.queued.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        // winit reports one DroppedFile per item; coalesce one Explorer gesture.
        slint::Timer::single_shot(Duration::from_millis(40), move || {
            if let Some(controller) = weak.upgrade() {
                controller.queued.set(false);
                controller.submit();
            }
        });
    }

    fn submit(&self) {
        let mut draft = self.draft.borrow_mut();
        if draft.pending.is_empty() {
            return;
        }
        if self.worker.borrow().is_none() {
            let (sender, receiver) = sync_channel::<InspectionJob>(2);
            let weak = self.app.clone();
            let worker = std::thread::Builder::new()
                .name("velo-import-preview".into())
                .spawn(move || {
                    while let Ok((generation, paths)) = receiver.recv() {
                        // Slint models/images are created only after returning to UI.
                        let entries: Vec<_> = paths
                            .iter()
                            .map(|path| {
                                let entry = inspect(path);
                                (
                                    entry.key.to_string(),
                                    entry.name.to_string(),
                                    entry.path.to_string(),
                                    entry.status.to_string(),
                                    entry.valid,
                                )
                            })
                            .collect();
                        let _ = weak.upgrade_in_event_loop(move |app| {
                            let entries: Vec<_> = entries
                                .into_iter()
                                .map(|(key, name, path, status, valid)| PreviewEntry {
                                    key: key.into(),
                                    name: name.into(),
                                    path: path.into(),
                                    status: status.into(),
                                    valid,
                                })
                                .collect();
                            app.invoke_import_preview_ready(
                                generation,
                                Rc::new(VecModel::from(entries)).into(),
                            );
                        });
                    }
                });
            if worker.is_err() {
                if let Some(app) = self.app.upgrade() {
                    app.set_import_notice("无法创建项目检查线程，请重试。".into());
                }
                draft.pending.clear();
                return;
            }
            // Closing the bounded sender ends the idle worker. Do not join a
            // potentially slow filesystem call on the UI thread during shutdown.
            *self.worker.borrow_mut() = Some(sender);
        }
        let request = (draft.generation, std::mem::take(&mut draft.pending));
        if self
            .worker
            .borrow()
            .as_ref()
            .unwrap()
            .try_send(request)
            .is_ok()
        {
            draft.in_flight += 1;
        } else if let Some(app) = self.app.upgrade() {
            app.set_import_notice("项目检查队列已满，请稍后重新添加。".into());
            self.log("import_queue_rejected", "capacity=2");
        }
        drop(draft);
        self.publish();
    }

    fn publish(&self) {
        if let Some(app) = self.app.upgrade() {
            let draft = self.draft.borrow();
            app.set_preview_entries(Rc::new(VecModel::from(draft.entries.clone())).into());
            app.set_import_busy(draft.in_flight > 0 || !draft.pending.is_empty());
            let valid = draft.entries.iter().filter(|entry| entry.valid).count();
            self.log(
                "import_preview_published",
                &format!(
                    "generation={} total={} supported={valid} invalid={} busy={}",
                    draft.generation,
                    draft.entries.len(),
                    draft.entries.len() - valid,
                    app.get_import_busy()
                ),
            );
            app.set_import_summary(
                format!(
                    "{} 项预览 · {valid} 项可导入 · {} 项无效",
                    draft.entries.len(),
                    draft.entries.len() - valid
                )
                .into(),
            );
        }
    }

    fn open_menu(self: &Rc<Self>, x: f32, y: f32, height: f32, aligned: bool) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        if !app.get_presented()
            || !app.get_import_open()
            || app.get_native_dialog_active()
            || app.get_confirmation_open()
            || app.get_management_busy()
        {
            return;
        }
        let anchor = if aligned {
            Anchor::control(x, y, height, true)
        } else {
            Anchor::cursor(&app)
        };
        let menu = Menu::utility(
            "导入操作",
            vec![
                Entry::new(interaction::BROWSE, "选择文件…", "document")
                    .disabled_if(app.get_import_busy()),
                Entry::new(interaction::BROWSE_FOLDER, "选择文件夹…", "folder")
                    .disabled_if(app.get_import_busy()),
                Entry::new(interaction::CLEAR, "清空预览…", "delete")
                    .disabled_if(self.draft.borrow().entries.is_empty())
                    .group_start()
                    .destructive(),
                Entry::new(interaction::BACK, "返回搜索", "back"),
            ],
        );
        let weak = Rc::downgrade(self);
        if !context_menu::open(&app, anchor, menu, move |action| {
            if let Some(controller) = weak.upgrade()
                && let Some(app) = controller.app.upgrade()
                && app.get_presented()
                && app.get_import_open()
            {
                match action {
                    -1 => app.set_import_notice("无法打开导入菜单，请重试。".into()),
                    interaction::BROWSE | interaction::BROWSE_FOLDER | interaction::CLEAR => {
                        controller.native(action);
                    }
                    interaction::BACK => app.invoke_show_import(false),
                    0 if aligned => app.invoke_focus_import_menu(),
                    _ => {}
                }
            }
        }) {
            app.set_import_notice("无法打开导入菜单，请重试。".into());
        }
    }

    fn native(self: &Rc<Self>, request: i32) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        if !app.get_presented()
            || !(app.get_import_open()
                || (app.get_groups_open()
                    && matches!(
                        request,
                        interaction::BROWSE_EXECUTABLE | interaction::BROWSE_FOLDER
                    )))
            || app.get_native_dialog_active()
        {
            return;
        }
        if request == interaction::CLEAR {
            if self.draft.borrow().entries.is_empty() {
                return;
            }
            let weak = Rc::downgrade(self);
            let confirmation = crate::confirmations::question(
                "清空导入预览？",
                "此操作会清除当前预览中的所有条目。原文件会保留。",
                "清空预览",
                "delete",
            );
            self.confirmations
                .show(confirmation, false, move |accepted| {
                    if accepted && let Some(controller) = weak.upgrade() {
                        controller.draft.borrow_mut().clear();
                        controller.publish();
                        if let Some(app) = controller.app.upgrade() {
                            app.set_import_notice("预览已清空。".into());
                        }
                    }
                });
            return;
        }
        let owner = app
            .window()
            .with_winit_window(|window| match window.window_handle().ok()?.as_raw() {
                RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
                _ => None,
            })
            .flatten();
        let Some(owner) = owner else {
            return;
        };
        app.set_native_dialog_active(true);
        self.native_request
            .set(Some((request, app.get_groups_open())));
        app.invoke_suspend_input();
        self.log("native_interaction_started", &format!("request={request}"));
        let weak = self.app.clone();
        let started = std::thread::Builder::new()
            .name("velo-native-interaction".into())
            .spawn(move || {
                let result = interaction::run(owner, request);
                let _ = weak.upgrade_in_event_loop(move |app| {
                    let paths: Vec<SharedString> = result
                        .paths
                        .into_iter()
                        .map(|path| path.to_string_lossy().into_owned().into())
                        .collect();
                    app.invoke_import_native_completed(
                        result.action,
                        Rc::new(VecModel::from(paths)).into(),
                        result.error.into(),
                    );
                });
            });
        if started.is_err() {
            app.invoke_import_native_completed(0, ModelRc::default(), "无法打开原生交互。".into());
        }
    }

    fn native_completed(
        self: &Rc<Self>,
        action: i32,
        paths: ModelRc<SharedString>,
        error: SharedString,
    ) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let Some((request, for_group)) = self.native_request.take() else {
            return;
        };
        app.set_native_dialog_active(false);
        self.log(
            "native_interaction_completed",
            &format!(
                "action={action} paths={} error={}",
                paths.row_count(),
                !error.is_empty()
            ),
        );
        if !error.is_empty() {
            if app.get_groups_open() {
                app.set_group_notice(error.clone());
            }
            app.set_import_notice(error);
        }
        // The picker belongs to the page that opened it, even after hiding.
        // A stale group receipt must never fall through to global import.
        if for_group {
            if app.get_groups_open()
                && app.get_presented()
                && paths.row_count() == 1
                && let Some(path) = paths.row_data(0)
            {
                match (request, action) {
                    (interaction::BROWSE_EXECUTABLE, interaction::BROWSE) => {
                        app.invoke_group_detection_selected(path)
                    }
                    (interaction::BROWSE_FOLDER, interaction::BROWSE_FOLDER) => {
                        app.global::<crate::GroupTargets>().invoke_selected(path)
                    }
                    _ => app.invoke_group_picker_cancelled(),
                }
            } else {
                app.invoke_group_picker_cancelled();
            }
            app.invoke_native_interaction_finished();
            return;
        }
        match action {
            interaction::BROWSE | interaction::BROWSE_FOLDER if paths.row_count() > 0 => self
                .add_paths(
                    paths
                        .iter()
                        .map(|text| PathBuf::from(text.as_str()))
                        .collect(),
                    "picker",
                ),
            _ => {}
        }
        app.invoke_native_interaction_finished();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_accepts_applications_and_folders_and_rejects_other_entries() {
        let folder = std::env::temp_dir().join(format!("velo-rs07-preview-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let executable = folder.join("中文 程序.EXE");
        let shortcut = folder.join("应用 空格.lnk");
        std::fs::write(&executable, b"preview fixture, never executable").unwrap();
        std::fs::write(&shortcut, b"target resolution belongs to core migration").unwrap();
        assert!(inspect(&executable).valid);
        assert!(inspect(&shortcut).status.contains("尚未解析"));
        assert!(!inspect(&folder.join("notes.txt")).valid);
        assert!(!inspect(&folder.join("missing.exe")).valid);
        assert!(!inspect(Path::new("relative.exe")).valid);
        let directory = folder.join("directory.exe");
        std::fs::create_dir_all(&directory).unwrap();
        assert!(inspect(&folder).valid);
        assert!(inspect(&directory).valid);
        assert_eq!(inspect(&directory).status, "文件夹");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn clear_rejects_late_results_and_windows_case_duplicates_are_not_published_twice() {
        let mut draft = Draft::default();
        let first = inspect(Path::new("D:\\中文 目录\\App.exe"));
        let duplicate = inspect(Path::new("d:\\中文 目录\\APP.EXE"));
        assert!(draft.merge(0, vec![first.clone(), duplicate].into_iter()));
        assert_eq!(draft.entries.len(), 1);
        draft.clear();
        assert!(!draft.merge(0, vec![first.clone()].into_iter()));
        assert!(draft.entries.is_empty());
        assert!(draft.merge(draft.generation, vec![first].into_iter()));
        assert_eq!(draft.entries.len(), 1);
    }
}
