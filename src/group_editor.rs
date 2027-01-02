//! UI-thread draft adapter. Native file inspection and persistence are submitted
//! to the existing bounded service; the editor never performs disk I/O.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Model, VecModel};
use velo_slint::core::group_run::{Report, Retry, State};
use velo_slint::core::launch_groups::{
    CaptureTicket, Collection, Detection, Draft, DraftTicket, Group, Leaf, MAX_GROUPS, Member,
    RunningRule, Target, supports_admin_launch,
};
use velo_slint::core::model::AppItem;
use velo_slint::core::normalize::normalize;
use velo_slint::core::service::{AliasSaveError, GroupSave, Snapshot};

use crate::{
    AppWindow, Confirmation, GroupActivity, GroupCard, GroupMemberRow, GroupTargets, LauncherItem,
    confirmations,
};

#[path = "group_editor/layout.rs"]
mod layout;
#[path = "group_editor/targets.rs"]
mod targets;

const ACTIVITY_LIMIT: usize = 20;

fn validation_message(error: &velo_slint::core::DataError) -> String {
    if error.operation == "validate launch groups"
        && let Some(source) = std::error::Error::source(error)
    {
        return source.to_string();
    }
    "请检查组合名称、引用或成员数量".into()
}

fn aliases(text: &str) -> impl Iterator<Item = &str> {
    text.split([',', '，'])
        .map(str::trim)
        .filter(|word| !word.is_empty())
}

fn validate_names(name: &str, extra: &str, existing: &Collection, current: &str) -> &'static str {
    if name.trim().is_empty() {
        return "请输入组合名称";
    }
    if name.chars().count() > 32 {
        return "组合名称最多 32 个字符";
    }
    let mut names = vec![normalize(name.trim())];
    for alias in aliases(extra) {
        if names.len() > 8 {
            return "最多添加 8 个搜索别名";
        }
        if alias.chars().count() > 32 {
            return "每个别名最多 32 个字符";
        }
        let key = normalize(alias);
        if names.contains(&key) {
            return "名称或别名重复，请修改";
        }
        names.push(key);
    }
    if existing.groups.iter().filter(|g| g.id != current).any(|g| {
        std::iter::once(&g.name)
            .chain(&g.aliases)
            .any(|v| names.contains(&normalize(v)))
    }) {
        return "名称或别名已被其他组合使用";
    }
    ""
}

fn member_tile(id: &str, name: &str) -> LauncherItem {
    LauncherItem {
        id: id.into(),
        name: name.into(),
        fallback: name
            .chars()
            .next()
            .unwrap_or('?')
            .to_uppercase()
            .to_string()
            .into(),
        ..Default::default()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SaveIntent {
    SaveOnly,
    SaveAndRun,
}

const SAVE_SNAPSHOT_TIMEOUT: Duration = Duration::from_millis(2000);
const SAVED_MANUALLY: &str = "已保存，请手动启动";

struct PendingSave {
    request_id: u64,
    ticket: DraftTicket,
    group: Group,
    intent: SaveIntent,
    presentation: u64,
    deadline: Instant,
    publication: Option<Arc<Collection>>,
}

impl PendingSave {
    fn ready_to_run(
        &self,
        latest: Option<&Collection>,
        visible: bool,
        now: Instant,
    ) -> Option<bool> {
        let published = self.publication.as_ref()?;
        if !visible || now >= self.deadline {
            return Some(false);
        }
        latest
            .filter(|collection| std::ptr::eq(*collection, published.as_ref()))
            .filter(|collection| collection.groups.contains(&self.group))
            .map(|_| true)
    }
}

pub enum Command {
    Capture(Group, CaptureTicket),
    Restore(Group),
    Save(u64, Group, Arc<Collection>),
    Delete(String, Arc<Collection>),
    Detection(DraftTicket, PathBuf),
    Run {
        id: String,
        retry: Option<Retry>,
    },
    Activate {
        run_id: u64,
        group_id: String,
        item: Arc<AppItem>,
    },
    Cancel,
    FinishResultDraft,
    ReturnFromReport,
}

enum Confirm {
    Close,
    ClearLayout(DraftTicket),
    Delete(String, Arc<Collection>),
    Force(u64, String, u64),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ResultDraft {
    Picking,
    Editing,
}

enum PendingDetection {
    Choosing { ticket: DraftTicket, id: String },
    Checking { ticket: DraftTicket, id: String },
}

pub struct Controller {
    app: slint::Weak<AppWindow>,
    confirmations: Rc<confirmations::Controller>,
    snapshot: RefCell<Option<Arc<Snapshot>>>,
    draft: RefCell<Draft>,
    capture: RefCell<Option<layout::Session>>,
    draft_base: RefCell<Option<Arc<Collection>>>,
    result_draft: Cell<Option<ResultDraft>>,
    submit: Box<dyn Fn(Command) -> bool>,
    foreground: fn(&AppWindow) -> bool,
    detection: RefCell<Option<PendingDetection>>,
    folder_picker: Cell<Option<DraftTicket>>,
    pending_save: RefCell<Option<PendingSave>>,
    save_sequence: Cell<u64>,
    presentation: Cell<u64>,
    // Only the latest run can dispatch actions. Older rows are display snapshots.
    report: RefCell<Option<Report>>,
    unsaved_restore: Cell<bool>,
    report_base: RefCell<std::sync::Weak<Collection>>,
    activity: Rc<VecModel<GroupActivity>>,
}

impl Controller {
    pub fn connect(
        app: &AppWindow,
        confirmations: Rc<confirmations::Controller>,
        foreground: fn(&AppWindow) -> bool,
        submit: impl Fn(Command) -> bool + 'static,
    ) -> Rc<Self> {
        let this = Rc::new(Self {
            app: app.as_weak(),
            confirmations,
            snapshot: RefCell::default(),
            draft: RefCell::default(),
            capture: RefCell::default(),
            draft_base: RefCell::default(),
            result_draft: Cell::default(),
            submit: Box::new(submit),
            foreground,
            detection: RefCell::default(),
            folder_picker: Cell::default(),
            pending_save: RefCell::default(),
            save_sequence: Cell::default(),
            presentation: Cell::default(),
            report: RefCell::default(),
            unsaved_restore: Cell::default(),
            report_base: RefCell::default(),
            activity: Rc::new(VecModel::default()),
        });
        let weak = Rc::downgrade(&this);
        this.connect_targets(app);
        this.connect_layout(app);
        app.set_group_activity(this.activity.clone().into());
        app.on_groups_requested(move || {
            if let Some(this) = weak.upgrade() {
                this.sources();
            }
        });
        let weak = Rc::downgrade(&this);
        app.on_group_new(move || {
            if let Some(this) = weak.upgrade() {
                this.edit("");
            }
        });
        let weak = Rc::downgrade(&this);
        app.on_group_edit(move |id| {
            if let Some(this) = weak.upgrade() {
                this.edit(&id);
            }
        });
        let weak = Rc::downgrade(&this);
        app.on_group_validation(move |name, extra| {
            let Some(this) = weak.upgrade() else {
                return "编辑器已关闭".into();
            };
            let snapshot = this.snapshot.borrow();
            let Some(snapshot) = snapshot.as_ref() else {
                return "应用库尚未就绪".into();
            };
            let draft = this.draft.borrow();
            let current = draft.group().map_or("", |g| g.id.as_str());
            validate_names(&name, &extra, &snapshot.groups, current).into()
        });
        app.on_group_name_length(|name| name.chars().count() as i32);
        let weak = Rc::downgrade(&this);
        app.on_group_filter_changed(move || {
            if let Some(this) = weak.upgrade() {
                this.sources();
            }
        });
        let weak = Rc::downgrade(&this);
        app.on_group_add(move |id| {
            if let Some(this) = weak.upgrade() {
                this.add(&id);
            }
        });
        let weak = Rc::downgrade(&this);
        app.on_group_remove(move |id| {
            if let Some(this) = weak.upgrade() {
                this.remove(&id);
            }
        });
        let weak = Rc::downgrade(&this);
        app.on_group_admin_launch_changed(move |id, enabled| {
            if let Some(this) = weak.upgrade() {
                this.set_admin_launch(&id, enabled);
            }
        });
        let weak = Rc::downgrade(&this);
        app.on_group_save(move || {
            if let Some(this) = weak.upgrade() {
                this.save(SaveIntent::SaveOnly);
            }
        });
        let weak = Rc::downgrade(&this);
        app.on_group_save_and_run(move || {
            if let Some(this) = weak.upgrade() {
                this.save(SaveIntent::SaveAndRun);
            }
        });
        let weak = Rc::downgrade(&this);
        app.on_group_close(move || {
            if let Some(this) = weak.upgrade() {
                this.close();
            }
        });
        let weak = Rc::downgrade(&this);
        app.on_group_delete(move |id| {
            if let Some(this) = weak.upgrade() {
                let Some(base) = this.snapshot.borrow().as_ref().map(|s| s.groups.clone()) else {
                    return;
                };
                let preview = match base.deletion_preview(&id) {
                    Ok(preview) => preview,
                    Err(error) => {
                        this.notice(&validation_message(&error));
                        return;
                    }
                };
                let mut confirmation =
                    confirmations::question("删除启动组合？", preview, "删除组合", "delete");
                if let Some(group) = base.find(&id) {
                    confirmation.subject = group.name.as_str().into();
                }
                confirmation.destructive = true;
                this.ask(Confirm::Delete(id.into(), base), confirmation);
            }
        });
        let weak = Rc::downgrade(&this);
        app.on_group_detection_selected(move |path| {
            if let Some(this) = weak.upgrade() {
                this.select_detection(PathBuf::from(path.as_str()));
            }
        });
        let weak = Rc::downgrade(&this);
        app.on_group_detect(move |id| {
            if let Some(this) = weak.upgrade() {
                this.choose_detection(&id);
            }
        });
        let weak = Rc::downgrade(&this);
        app.on_group_picker_cancelled(move || {
            if let Some(this) = weak.upgrade() {
                this.folder_picker.take();
                if matches!(
                    *this.detection.borrow(),
                    Some(PendingDetection::Choosing { .. })
                ) {
                    this.detection.borrow_mut().take();
                }
            }
        });
        let weak = Rc::downgrade(&this);
        app.on_group_activate(move |run, group, id| {
            if let Some(this) = weak.upgrade()
                && let Ok(run_id) = run.parse()
            {
                this.activate(run_id, &group, &id);
            }
        });
        let weak = Rc::downgrade(&this);
        app.on_group_retry(move |run, token| {
            if let Some(this) = weak.upgrade()
                && let Ok(run) = run.parse()
            {
                this.retry(run, &token, None);
            }
        });
        let weak = Rc::downgrade(&this);
        app.on_group_force(move |run, id| {
            if let Some(this) = weak.upgrade()
                && let Ok(run) = run.parse()
            {
                this.ask(
                    Confirm::Force(run, id.into(), this.presentation.get()),
                    confirmations::question(
                        "仍然打开应用？",
                        "无法确认该应用是否已运行。继续打开可能创建重复窗口。",
                        "仍然打开",
                        "apps",
                    ),
                );
            }
        });
        let weak = Rc::downgrade(&this);
        app.on_group_cancel(move || {
            if let Some(this) = weak.upgrade() {
                (this.submit)(Command::Cancel);
            }
        });
        let weak = Rc::downgrade(&this);
        app.on_group_run(move |id| {
            if let Some(this) = weak.upgrade()
                && this.draft.borrow().group().is_none()
                && this.pending_save.borrow().is_none()
                && !(this.submit)(Command::Run {
                    id: id.into(),
                    retry: None,
                })
            {
                this.notice("正在处理启动或保存，请稍候");
            }
        });
        this
    }

    fn notice(&self, text: &str) {
        if let Some(app) = self.app.upgrade() {
            app.set_group_notice(text.into());
        }
    }

    pub fn snapshot(&self, snapshot: Arc<Snapshot>) {
        if let Some(app) = self.app.upgrade() {
            app.set_groups_available(snapshot.groups_available);
            app.set_group_items(
                Rc::new(VecModel::from(
                    snapshot
                        .groups
                        .groups
                        .iter()
                        .map(|group| GroupCard {
                            id: group.id.as_str().into(),
                            name: group.name.as_str().into(),
                            pinned: snapshot.groups.is_pinned(&group.id),
                            layout_summary: layout::card_summary(group).into(),
                            apps: Rc::new(VecModel::from(
                                group
                                    .members
                                    .iter()
                                    .map(|m| {
                                        member_tile(
                                            &m.app_id,
                                            m.reference()
                                                .and_then(|id| snapshot.groups.find(id))
                                                .map_or(&m.display_name, |g| &g.name),
                                        )
                                    })
                                    .collect::<Vec<_>>(),
                            ))
                            .into(),
                        })
                        .collect::<Vec<_>>(),
                ))
                .into(),
            );
        }
        *self.snapshot.borrow_mut() = Some(snapshot);
        if let Some(report) = self.report.borrow().as_ref()
            && report.done
            && let Some(app) = self.app.upgrade()
        {
            self.update_activity(&app, report);
        }
        self.sources();
        self.members();
        if let Some(app) = self.app.upgrade()
            && app.get_groups_open()
        {
            app.invoke_icon_viewport_changed();
        }
    }

    fn result_creation_available(&self) -> Result<AppWindow, &'static str> {
        let app = self.app.upgrade().ok_or("启动器尚未就绪")?;
        if app.get_group_busy() {
            return Err("正在检查运行程序或保存组合，请稍候");
        }
        if app.get_group_run_busy() {
            return Err("正在启动组合，请稍候");
        }
        let snapshot = self.snapshot.borrow();
        let snapshot = snapshot.as_ref().ok_or("应用库尚未就绪，请稍候")?;
        if !snapshot.groups_available {
            return Err("启动组合文件不可用，请检查数据文件");
        }
        if snapshot.groups.groups.len() >= MAX_GROUPS {
            return Err("已达到 50 个启动组合上限，请先删除不需要的组合");
        }
        Ok(app)
    }

    pub fn can_begin_picking(&self) -> Result<(), &'static str> {
        self.result_creation_available()?;
        if self.draft.borrow().group().is_some() {
            return Err("请先处理现有组合草稿");
        }
        Ok(())
    }

    pub fn can_begin_from_result(&self, id: &str) -> Result<(), &'static str> {
        self.can_begin_picking()?;
        if self.candidate(id).is_none() {
            return Err("此应用不可加入组合，请选择当前应用库中的可启动应用");
        }
        Ok(())
    }

    pub fn begin_from_result(&self, id: &str) -> Result<(), &'static str> {
        self.can_begin_from_result(id)?;
        let app = self.app.upgrade().ok_or("启动器尚未就绪")?;
        let first = self.member_from_candidate(id)?;
        let id = crate::platform::windows::interaction::new_group_id()
            .ok_or("无法创建组合标识，请重试")?;
        let mut draft = self.draft.borrow_mut();
        // Preselection is a change from the empty baseline and needs confirmation.
        self.draft_base
            .replace(self.snapshot.borrow().as_ref().map(|s| s.groups.clone()));
        draft.open(Group {
            id,
            ..Group::default()
        });
        let ticket = draft.ticket();
        draft.merge(ticket, vec![first]);
        drop(draft);

        self.result_draft.set(Some(ResultDraft::Picking));
        app.set_group_name("".into());
        app.set_group_aliases("".into());
        app.set_group_filter("".into());
        Ok(())
    }

    pub fn with_members<R>(&self, read: impl FnOnce(&[Member]) -> R) -> R {
        let draft = self.draft.borrow();
        read(draft.group().map_or(&[], |group| group.members.as_slice()))
    }

    pub fn toggle_picked(&self, id: &str) -> Result<(), &'static str> {
        if self.result_draft.get() != Some(ResultDraft::Picking) {
            return Err("当前没有勾选中的组合草稿");
        }
        // A member whose entry disappeared can still be removed from the draft.
        if self.with_members(|members| members.iter().any(|member| member.app_id == id)) {
            self.draft.borrow_mut().remove(id);
        } else {
            self.add_member(id)?;
        }
        Ok(())
    }

    pub fn edit_current_draft(&self, naming: bool) -> Result<(), &'static str> {
        if self.result_draft.get() != Some(ResultDraft::Picking) {
            return Err("当前没有勾选中的组合草稿");
        }
        if self.with_members(|members| members.len()) < if naming { 2 } else { 1 } {
            return Err("请至少勾选两个应用");
        }
        let app = self.result_creation_available()?;
        self.result_draft.set(Some(ResultDraft::Editing));
        app.set_group_can_return_to_picking(true);
        app.global::<GroupTargets>().set_start_naming(naming);
        app.set_group_mode(1);
        // Select the naming step before show_groups assigns keyboard focus.
        app.invoke_begin_group_editor(false);
        app.invoke_show_groups(true);
        self.notice("");
        self.members();
        Ok(())
    }

    pub fn return_to_picking(&self) -> Result<(), &'static str> {
        if self.result_draft.get() != Some(ResultDraft::Editing) {
            return Err("当前组合草稿没有勾选页面");
        }
        let app = self.editing_app().ok_or("正在处理组合，请稍候")?;
        if self.with_members(|members| members.iter().any(|m| !m.is_app()))
            || app.global::<GroupTargets>().get_active()
        {
            return Err("混合成员请在编辑器内修改");
        }
        self.cancel_capture();
        self.result_draft.set(Some(ResultDraft::Picking));
        Self::hide_result_editor(&app);
        Ok(())
    }

    pub fn request_discard_picking(self: &Rc<Self>, after_discard: impl FnOnce() + 'static) {
        if self.result_draft.get() == Some(ResultDraft::Picking) {
            self.request_discard_result(after_discard);
        }
    }

    fn request_discard_result(self: &Rc<Self>, after_discard: impl FnOnce() + 'static) {
        let edited = self.edited_group();
        let (dirty, ticket) = {
            let draft = self.draft.borrow();
            (
                draft.dirty() || edited.as_ref() != draft.group(),
                draft.ticket(),
            )
        };
        if !dirty {
            self.finish_result_draft();
            after_discard();
            return;
        }

        let mut confirmation = confirmations::question(
            "放弃组合修改？",
            "当前草稿尚未保存。放弃后将回到开始建组合时的搜索结果。",
            "放弃修改",
            "edit",
        );
        confirmation.cancel_label = "继续编辑".into();
        let weak = Rc::downgrade(self);
        self.confirmations
            .show(confirmation, false, move |accepted| {
                if accepted && let Some(this) = weak.upgrade() {
                    let current_ticket = this.draft.borrow().ticket();
                    if current_ticket == ticket && this.result_draft.get().is_some() {
                        this.finish_result_draft();
                        after_discard();
                    }
                }
            });
    }

    fn finish_result_draft(&self) {
        let stage = self.result_draft.take();
        self.close_draft();
        self.detection.borrow_mut().take();
        if stage == Some(ResultDraft::Editing)
            && let Some(app) = self.app.upgrade()
        {
            Self::hide_result_editor(&app);
        }
    }

    fn hide_result_editor(app: &AppWindow) {
        app.invoke_show_groups(false);
        app.set_group_mode(0);
        app.set_group_can_return_to_picking(false);
    }

    fn edit(&self, id: &str) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        if app.get_group_busy() || app.get_group_run_busy() || !app.get_groups_available() {
            return;
        }
        if self.draft.borrow().group().is_some() {
            self.notice("请先处理现有组合草稿");
            return;
        }
        let group = if id.is_empty() {
            if let Err(reason) = self.can_begin_picking() {
                self.notice(reason);
                return;
            }
            let Some(id) = crate::platform::windows::interaction::new_group_id() else {
                self.notice("无法创建组合标识，请重试");
                return;
            };
            Group {
                id,
                ..Group::default()
            }
        } else {
            let Some(group) = self
                .snapshot
                .borrow()
                .as_ref()
                .and_then(|snapshot| snapshot.groups.groups.iter().find(|group| group.id == id))
                .cloned()
            else {
                self.notice("组合已删除，无法再编辑");
                return;
            };
            group
        };
        app.global::<GroupTargets>().set_start_naming(false);
        app.set_group_name(group.name.as_str().into());
        app.set_group_aliases(group.aliases.join("，").into());
        self.draft_base
            .replace(self.snapshot.borrow().as_ref().map(|s| s.groups.clone()));
        self.draft.borrow_mut().open(group);
        self.detection.borrow_mut().take();
        app.set_group_mode(1);
        app.set_group_filter("".into());
        self.notice("");
        self.members();
        self.sources();
        app.invoke_begin_group_editor(!id.is_empty());
    }

    fn sources(&self) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        if !app.get_groups_open() || app.get_group_mode() != 1 {
            return;
        }
        let Some(snapshot) = self.snapshot.borrow().clone() else {
            return;
        };
        let query = app.get_group_filter();
        if app.global::<GroupTargets>().get_groups_tab() {
            self.group_sources(&app, &snapshot.groups, &query);
            return;
        }
        let mut frequent = 0;
        let items: Vec<_> = if query.trim().is_empty() {
            let mut items: Vec<_> = snapshot
                .catalog
                .applications()
                .filter(|item| Member::is_eligible(item))
                .cloned()
                .collect();
            // Preserve the launcher's ordering, excluding groups and other non-app entries.
            let recent: Vec<_> = app
                .get_frequent_items()
                .iter()
                .filter(|row| snapshot.catalog.group_candidate(row.id.as_str()).is_some())
                .take(6)
                .map(|row| row.id)
                .collect();
            frequent = recent.len() as i32;
            let rank = |item: &AppItem| {
                recent
                    .iter()
                    .position(|id| id.as_str() == item.id)
                    .unwrap_or(recent.len())
            };
            items.sort_by(|a, b| {
                rank(a)
                    .cmp(&rank(b))
                    .then_with(|| a.name.cmp(&b.name))
                    .then_with(|| a.id.cmp(&b.id))
            });
            items
        } else {
            snapshot
                .catalog
                .search_group_candidates(
                    &query,
                    &snapshot.config,
                    &snapshot.history,
                    velo_slint::core::service::now(),
                )
                .unwrap_or_default()
                .into_iter()
                .map(|result| result.item)
                .collect()
        };
        app.set_group_frequent(frequent);
        let rows = self.with_members(|members| {
            items
                .iter()
                .map(|item| {
                    let mut row = member_tile(&item.id, &item.name);
                    row.checked = members.iter().any(|m| m.app_id == item.id);
                    row
                })
                .collect::<Vec<_>>()
        });
        app.set_group_sources(Rc::new(VecModel::from(rows)).into());
        app.invoke_icon_viewport_changed();
    }

    fn members(&self) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        if !app.get_groups_open() || app.get_group_mode() != 1 {
            return;
        }
        let draft = self.draft.borrow();
        let snapshot = self.snapshot.borrow();
        let rows: Vec<GroupMemberRow> = draft
            .group()
            .map(|group| {
                group
                    .members
                    .iter()
                    .map(|member| {
                        if !member.is_app() {
                            return targets::row(
                                member,
                                snapshot.as_ref().map(|s| s.groups.as_ref()),
                            );
                        }
                        let item = snapshot.as_ref().and_then(|snapshot| {
                            snapshot
                                .catalog
                                .group_candidate(&member.app_id)
                                .map(AsRef::as_ref)
                        });
                        let running_program = item.and_then(|item| member.running_program(item));
                        let status = if item.is_none() {
                            "应用入口失效，请移除后重新添加"
                        } else if running_program.is_some() {
                            "自动跳过已运行应用"
                        } else {
                            "需要选择实际运行程序"
                        };
                        GroupMemberRow {
                            id: member.app_id.as_str().into(),
                            name: member.display_name.as_str().into(),
                            status: status.into(),
                            member_kind: "应用".into(),
                            review: item.is_some() && running_program.is_none(),
                            admin_supported: item.is_some_and(supports_admin_launch),
                            launch_as_admin: member.launch_as_admin,
                            ..Default::default()
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        if let (Some(group), Some(snapshot)) = (draft.group(), snapshot.as_ref()) {
            targets::summary(&app, &snapshot.groups, group);
        }
        drop(snapshot);
        drop(draft);
        let selected = rows
            .iter()
            .map(|row| {
                let mut tile = member_tile(&row.id, &row.name);
                tile.subtitle = row.member_kind.clone();
                if row.member_kind != "应用" {
                    tile.fallback = row
                        .member_kind
                        .chars()
                        .next()
                        .unwrap_or('?')
                        .to_string()
                        .into();
                }
                tile
            })
            .collect::<Vec<_>>();
        app.set_group_selected(Rc::new(VecModel::from(selected)).into());
        app.set_group_members(Rc::new(VecModel::from(rows)).into());
        self.refresh_layout(&app);
        app.invoke_icon_viewport_changed();
    }

    fn editing_app(&self) -> Option<AppWindow> {
        let app = self.app.upgrade()?;
        (app.get_groups_open()
            && app.get_group_mode() == 1
            && !app.get_group_busy()
            && !app.get_group_run_busy()
            && !app.get_native_dialog_active())
        .then_some(app)
    }

    fn set_admin_launch(&self, id: &str, enabled: bool) {
        let Some(app) = self.editing_app() else {
            return;
        };
        let rows = app.get_group_members();
        let Some((index, mut row)) = rows
            .iter()
            .enumerate()
            .find(|(_, row)| row.id.as_str() == id)
        else {
            return;
        };
        if enabled && !row.admin_supported {
            return;
        }
        if self.draft.borrow_mut().set_launch_as_admin(id, enabled) {
            row.launch_as_admin = enabled;
            rows.set_row_data(index, row);
            self.refresh_summary(&app);
            self.refresh_layout(&app);
            self.notice("启动权限已修改，保存组合后生效");
        }
    }

    fn candidate(&self, id: &str) -> Option<Arc<AppItem>> {
        self.snapshot
            .borrow()
            .as_ref()
            .and_then(|snapshot| snapshot.catalog.group_candidate(id))
            .cloned()
    }

    fn member_from_candidate(&self, id: &str) -> Result<Member, &'static str> {
        let item = self.candidate(id).ok_or("应用入口已不可用，请重新选择")?;
        Member::from_app(&item).map_err(|_| "此应用不可加入组合")
    }

    fn add_member(&self, id: &str) -> Result<(), &'static str> {
        let member = self.member_from_candidate(id)?;
        let mut draft = self.draft.borrow_mut();
        let ticket = draft.ticket();
        let merged = draft.merge(ticket, vec![member]);
        if merged.duplicate > 0 {
            Err("此应用已经在组合中")
        } else if merged.overflow > 0 {
            Err("每个组合最多 20 项")
        } else if merged.stale {
            Err("组合草稿已关闭，请重新打开")
        } else {
            Ok(())
        }
    }

    fn update_selection(&self, id: &str, checked: bool) {
        if let Some(app) = self.app.upgrade() {
            let sources = app.get_group_sources();
            if let Some((i, mut row)) = sources
                .iter()
                .enumerate()
                .find(|(_, r)| r.id.as_str() == id)
            {
                row.checked = checked;
                sources.set_row_data(i, row);
            }
        }
        self.members();
    }

    fn add(&self, id: &str) {
        let Some(app) = self.editing_app() else {
            return;
        };
        if app.global::<GroupTargets>().get_active() {
            return;
        }
        if app.global::<GroupTargets>().get_groups_tab() {
            self.toggle_group(id, true);
            return;
        }
        let message = match self.add_member(id) {
            Ok(()) => {
                self.update_selection(id, true);
                ""
            }
            Err(reason) => reason,
        };
        self.notice(message);
    }

    fn remove(&self, id: &str) {
        if let Some(app) = self.editing_app() {
            if app.global::<GroupTargets>().get_active() {
                return;
            }
            if app.global::<GroupTargets>().get_groups_tab() {
                self.toggle_group(id, false);
                return;
            }
            self.draft.borrow_mut().remove(id);
            self.update_selection(id, false);
            self.notice("");
        }
    }

    fn choose_detection(&self, id: &str) {
        let Some(app) = self.editing_app() else {
            return;
        };
        if !self.with_members(|members| {
            members
                .iter()
                .any(|member| member.is_app() && member.app_id == id)
        }) {
            return;
        }
        let ticket = self.draft.borrow().ticket();
        self.detection.replace(Some(PendingDetection::Choosing {
            ticket,
            id: id.into(),
        }));
        app.invoke_import_native_requested(
            crate::platform::windows::interaction::BROWSE_EXECUTABLE,
        );
        if !app.get_native_dialog_active()
            && matches!(
                *self.detection.borrow(),
                Some(PendingDetection::Choosing { .. })
            )
        {
            self.detection.borrow_mut().take();
            self.notice("无法打开运行程序选择器，请重试");
        }
    }

    fn select_detection(&self, path: PathBuf) {
        let Some(app) = self.editing_app() else {
            return;
        };
        let Some(PendingDetection::Choosing { ticket, id }) = self.detection.borrow_mut().take()
        else {
            return;
        };
        if ticket != self.draft.borrow().ticket() {
            return;
        }
        if (self.submit)(Command::Detection(ticket, path)) {
            self.detection
                .replace(Some(PendingDetection::Checking { ticket, id }));
            app.set_group_busy(true);
            self.notice("正在检查运行程序…");
        } else {
            self.notice("其他操作正在进行，请稍后重新选择运行程序");
        }
    }

    pub fn detection_ready(&self, ticket: DraftTicket, result: velo_slint::core::Result<String>) {
        if !matches!(self.detection.borrow().as_ref(), Some(PendingDetection::Checking { ticket: expected, .. }) if *expected == ticket)
        {
            return;
        }
        let pending = self.detection.borrow_mut().take();
        if let Some(app) = self.app.upgrade() {
            app.set_group_busy(false);
        }
        if ticket != self.draft.borrow().ticket() {
            return;
        }
        if let Some(PendingDetection::Checking { id, .. }) = pending {
            match result {
                Ok(path) => {
                    self.draft.borrow_mut().set_running_rule(
                        &id,
                        RunningRule {
                            kind: Detection::Executable,
                            path,
                            ..RunningRule::default()
                        },
                    );
                    self.notice("运行检测已设置，保存组合后生效");
                }
                Err(_) => self.notice("请选择可读取的实际 .exe 主程序"),
            }
        }
        self.members();
    }

    fn edited_group(&self) -> Option<Group> {
        let app = self.app.upgrade()?;
        let mut group = self.draft.borrow().group()?.clone();
        group.name = app.get_group_name().trim().to_owned();
        group.aliases = aliases(&app.get_group_aliases())
            .map(str::to_owned)
            .collect();
        Some(group)
    }

    fn save(&self, intent: SaveIntent) {
        let Some(app) = self.editing_app() else {
            return;
        };
        if self.pending_save.borrow().is_some()
            || self.capture.borrow().is_some()
            || app.global::<GroupTargets>().get_active()
            || app.get_confirmation_open()
            || !app.get_presented()
            || app.get_has_preedit()
            || app.get_native_composing()
        {
            return;
        }
        let Some(group) = self.edited_group() else {
            return;
        };
        let Some(snapshot) = self.snapshot.borrow().clone() else {
            self.notice("应用库尚未就绪，请稍候");
            return;
        };
        if !snapshot.groups_available {
            self.notice("启动组合文件不可用，请检查数据文件");
            return;
        }
        let unavailable = {
            let draft = self.draft.borrow();
            group.members.iter().find(|member| {
                member.is_app()
                    && draft.is_new_member(&member.app_id)
                    && snapshot.catalog.group_candidate(&member.app_id).is_none()
            })
        };
        if let Some(member) = unavailable {
            self.notice(&format!(
                "「{}」的应用入口已失效，请移除后重新添加",
                member.display_name
            ));
            return;
        }
        let Some(base) = self
            .draft_base
            .borrow()
            .clone()
            .filter(|base| Arc::ptr_eq(base, &snapshot.groups))
        else {
            self.notice("组合已变化，请重新打开编辑");
            return;
        };
        if let Err(error) = snapshot.groups.with_group(group.clone()) {
            self.notice(&validation_message(&error));
            return;
        }
        let request_id = self.save_sequence.get().wrapping_add(1);
        self.save_sequence.set(request_id);
        let ticket = self.draft.borrow().ticket();
        self.pending_save.replace(Some(PendingSave {
            request_id,
            ticket,
            group: group.clone(),
            intent,
            presentation: self.presentation.get(),
            deadline: Instant::now() + SAVE_SNAPSHOT_TIMEOUT,
            publication: None,
        }));
        app.set_group_busy(true);
        if !(self.submit)(Command::Save(request_id, group, base)) {
            self.pending_save.take();
            app.set_group_busy(false);
            self.notice("其他操作正在进行，请稍后保存");
        }
    }

    pub fn interaction_left(&self) {
        self.presentation
            .set(self.presentation.get().wrapping_add(1));
        if self
            .app
            .upgrade()
            .is_some_and(|app| !app.get_native_dialog_active())
        {
            self.folder_picker.take();
        }
        self.check_saved_snapshot();
    }

    pub fn presentation(&self) -> u64 {
        self.presentation.get()
    }

    pub fn saved(self: &Rc<Self>, request_id: u64, result: velo_slint::core::Result<GroupSave>) {
        let Some(pending) = self.pending_save.take() else {
            return;
        };
        if pending.request_id != request_id || pending.publication.is_some() {
            self.pending_save.replace(Some(pending));
            return;
        }
        let mut pending = pending;
        match result {
            Ok(GroupSave::Published(groups)) if pending.intent == SaveIntent::SaveAndRun => {
                pending.publication = Some(groups);
                self.pending_save.replace(Some(pending));
                self.check_saved_snapshot();
                self.schedule_save_timeout(request_id);
            }
            Ok(GroupSave::Published(_)) => {
                self.finish_save(pending, false, "组合已保存，输入名称即可搜索启动")
            }
            Ok(GroupSave::RefreshFailed) => {
                self.finish_save(pending, false, "已保存，列表刷新失败");
            }
            Err(error) if self.draft.borrow().ticket() == pending.ticket => {
                if let Some(app) = self.app.upgrade() {
                    app.set_group_busy(false);
                }
                if let Some(conflict) = std::error::Error::source(&error)
                    .and_then(|source| source.downcast_ref::<AliasSaveError>())
                {
                    self.notice(&conflict.to_string());
                    return;
                }
                let message = match error.operation {
                    "stale launch group" => "组合已变化，请重新打开编辑",
                    "validate launch group member" => "应用入口已失效，请移除后重新添加",
                    "validate launch groups" | "validate launch group" => {
                        "请检查名称、别名是否重复，以及成员数量（2–20 个）"
                    }
                    _ => "保存未完成，原文件与草稿已保留；请检查目录权限后重试",
                };
                self.notice(message);
            }
            Err(_) => {}
        }
    }

    fn schedule_save_timeout(self: &Rc<Self>, request_id: u64) {
        let pending = self.pending_save.borrow();
        let deadline = pending
            .as_ref()
            .filter(|pending| pending.request_id == request_id)
            .and_then(|pending| pending.publication.as_ref().map(|_| pending.deadline));
        drop(pending);
        let Some(deadline) = deadline else { return };
        let weak = Rc::downgrade(self);
        slint::Timer::single_shot(
            deadline
                .saturating_duration_since(Instant::now())
                .max(Duration::from_millis(1)),
            move || {
                if let Some(this) = weak.upgrade() {
                    this.check_saved_snapshot();
                    this.schedule_save_timeout(request_id);
                }
            },
        );
    }

    pub fn check_saved_snapshot(&self) {
        let ready = {
            let pending = self.pending_save.borrow();
            let Some(pending) = pending.as_ref() else {
                return;
            };
            let active = self.app.upgrade().is_some_and(|app| {
                pending.presentation == self.presentation.get()
                    && self.draft.borrow().ticket() == pending.ticket
                    && self.edited_group().as_ref() == Some(&pending.group)
                    && app.get_groups_open()
                    && app.get_group_mode() == 1
                    && !app.get_native_dialog_active()
                    && (self.foreground)(&app)
            });
            let snapshot = self.snapshot.borrow();
            let groups = snapshot.as_ref().map(|snapshot| snapshot.groups.as_ref());
            pending.ready_to_run(groups, active, Instant::now())
        };
        if let Some(run) = ready
            && let Some(pending) = self.pending_save.take()
        {
            self.finish_save(pending, run, SAVED_MANUALLY);
        }
    }

    fn finish_save(&self, pending: PendingSave, run: bool, message: &str) {
        if self.draft.borrow().ticket() != pending.ticket {
            return;
        }
        let Some(app) = self.app.upgrade() else {
            return;
        };
        app.set_group_busy(false);
        if self.result_draft.get() == Some(ResultDraft::Editing) {
            self.finish_result_draft();
            (self.submit)(Command::FinishResultDraft);
        } else {
            self.close_draft();
            if app.get_group_mode() == 1 {
                app.set_group_mode(0);
            }
        }
        if run
            && (self.submit)(Command::Run {
                id: pending.group.id,
                retry: None,
            })
        {
            return;
        }
        app.set_selection_notice(message.into());
        self.notice(message);
    }

    pub fn deleted(&self, success: bool) {
        if let Some(app) = self.app.upgrade() {
            app.set_group_busy(false);
            self.notice(if success {
                "组合已删除"
            } else {
                "删除未完成，原文件已保留；请检查目录权限后重试"
            });
        }
    }

    fn close(self: &Rc<Self>) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        if app.get_group_busy() {
            self.notice("正在检查或保存，请稍候");
            return;
        }
        if app.get_group_mode() == 1 {
            if app.get_group_run_busy() {
                (self.submit)(Command::Cancel);
                return;
            }
            if app.global::<GroupTargets>().get_active() {
                self.close_target(&app);
                return;
            }
            if self.result_draft.get() == Some(ResultDraft::Editing) {
                let weak = Rc::downgrade(self);
                self.request_discard_result(move || {
                    if let Some(this) = weak.upgrade() {
                        (this.submit)(Command::FinishResultDraft);
                    }
                });
                return;
            }
            let edited = self.edited_group();
            if self.draft.borrow().dirty() || edited.as_ref() != self.draft.borrow().group() {
                let mut confirmation = confirmations::question(
                    "放弃组合修改？",
                    "当前草稿的修改尚未保存。放弃后将回到启动组合列表。",
                    "放弃修改",
                    "edit",
                );
                confirmation.cancel_label = "继续编辑".into();
                self.ask(Confirm::Close, confirmation);
                return;
            }
            self.close_draft();
            app.set_group_mode(0);
        } else if !(self.submit)(Command::ReturnFromReport) {
            app.invoke_show_groups(false);
        }
    }

    fn ask(self: &Rc<Self>, action: Confirm, confirmation: Confirmation) {
        let weak = Rc::downgrade(self);
        self.confirmations
            .show(confirmation, false, move |accepted| {
                if accepted && let Some(this) = weak.upgrade() {
                    this.confirm(action);
                }
            });
    }

    fn confirm(&self, action: Confirm) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        match action {
            Confirm::ClearLayout(ticket) => {
                if self.editing_app().is_some()
                    && self.draft.borrow().ticket() == ticket
                    && self.capture.borrow().is_none()
                {
                    self.draft.borrow_mut().clear_layout();
                    self.refresh_layout(&app);
                    self.notice("布局已从草稿清除，保存组合后生效");
                }
            }
            Confirm::Close => {
                self.close_draft();
                app.set_group_mode(0);
            }
            Confirm::Delete(id, base) => {
                if (self.submit)(Command::Delete(id, base)) {
                    app.set_group_busy(true);
                }
            }
            Confirm::Force(run, id, view) => {
                if self.presentation.get() == view {
                    self.retry(run, "", Some(id));
                }
            }
        }
    }

    pub fn report(&self, report: Report) {
        if self.report.borrow().as_ref().is_some_and(|old| {
            old.run_id > report.run_id || (old.run_id == report.run_id && old.done)
        }) {
            return;
        }
        if self
            .report
            .borrow()
            .as_ref()
            .is_none_or(|old| old.run_id != report.run_id)
            && let Some(snapshot) = self.snapshot.borrow().as_ref()
        {
            if !report.restore_only()
                || !self
                    .app
                    .upgrade()
                    .is_some_and(|app| app.get_group_mode() == 1)
            {
                self.unsaved_restore.set(false);
            }
            self.report_base.replace(Arc::downgrade(&snapshot.groups));
        }
        if let Some(app) = self.app.upgrade() {
            app.set_group_run_busy(!report.done);
            app.set_group_report_id(report.group_id.as_str().into());
            let summary = report.summary();
            app.set_group_summary(if report.all_already_running() {
                format!("这组应用都已在运行 · {summary}").into()
            } else {
                summary.into()
            });
            self.update_activity(&app, &report);
        }
        *self.report.borrow_mut() = Some(report);
    }

    fn update_activity(&self, app: &AppWindow, report: &Report) {
        let snapshot = self.snapshot.borrow();
        let group = snapshot
            .as_ref()
            .and_then(|s| s.groups.groups.iter().find(|g| g.id == report.group_id));
        let same_collection = snapshot
            .as_ref()
            .is_some_and(|s| self.report_base.borrow().ptr_eq(&Arc::downgrade(&s.groups)));
        let plan = snapshot
            .as_ref()
            .filter(|_| same_collection && report.done)
            .and_then(|s| group.and_then(|g| s.groups.expand(g).ok()))
            .unwrap_or_default();
        let available = |entry: &velo_slint::core::group_run::Entry| {
            plan.iter().any(|leaf| leaf.entry_id() == entry.id)
        };
        let retryable = report.done
            && report
                .entries
                .iter()
                .any(|e| e.state.retryable() && available(e));
        app.set_group_retryable(retryable);
        app.set_group_results(
            Rc::new(VecModel::from(
                report
                    .entries
                    .iter()
                    .map(|entry| {
                        let can_switch = report.done
                            && entry.state == State::AlreadyRunning
                            && entry
                                .id
                                .app_id()
                                .and_then(|id| snapshot.as_ref()?.switch_target(&plan, id))
                                .is_some();
                        let plain_submission =
                            entry.state == State::Submitted && entry.id.app_id().is_none();
                        let (layout_label, layout_detail) = layout::status(entry.layout);
                        GroupMemberRow {
                            layout_label: layout_label.into(),
                            layout_detail: layout_detail.into(),
                            switch_run: if can_switch {
                                report.run_id.to_string().into()
                            } else {
                                Default::default()
                            },
                            switch_group: report.group_id.as_str().into(),
                            id: entry.id.app_id().unwrap_or_default().into(),
                            retry_token: if report.done
                                && entry.state.retryable()
                                && available(entry)
                            {
                                entry.id.token().into()
                            } else {
                                Default::default()
                            },
                            member_kind: entry.id.label().into(),
                            name: entry.name.as_str().into(),
                            status: format!(
                                "{}{}{}",
                                entry.state.label(),
                                if entry.message.is_empty() { "" } else { " · " },
                                entry.message
                            )
                            .into(),
                            detail: if plain_submission {
                                Default::default()
                            } else {
                                entry.message.into()
                            },
                            label: if plain_submission {
                                entry.message.into()
                            } else {
                                entry.state.label().into()
                            },
                            tone: match entry.state {
                                State::Submitted => "sent",
                                State::AlreadyRunning => "running",
                                State::Failed => "failed",
                                State::NeedsReview | State::NeedsConfiguration | State::Pending => {
                                    "review"
                                }
                                _ => "",
                            }
                            .into(),
                            review: report.done
                                && entry.state == State::NeedsReview
                                && entry.id.app_id().is_some()
                                && available(entry),
                            ..GroupMemberRow::default()
                        }
                    })
                    .collect::<Vec<_>>(),
            ))
            .into(),
        );
        let run_id = report.run_id.to_string();
        let current = self
            .activity
            .row_data(0)
            .filter(|row| row.run_id == run_id.as_str());
        let fresh = current.is_none();
        let mut row = current.unwrap_or_else(|| GroupActivity {
            run_id: run_id.into(),
            id: report.group_id.as_str().into(),
            name: report.name.as_str().into(),
            time: crate::platform::windows::preferences::local_hour_minute().into(),
            apps: Rc::new(VecModel::from(
                report
                    .entries
                    .iter()
                    .map(|e| member_tile(e.id.app_id().unwrap_or_default(), &e.name))
                    .collect::<Vec<_>>(),
            ))
            .into(),
            ..Default::default()
        });
        let (restored, total) = report.layout_counts();
        row.manual = report.restore_only();
        row.has_layout = total > 0;
        row.can_restore = !self.unsaved_restore.get()
            && report.done
            && same_collection
            && group.is_some_and(|g| {
                velo_slint::core::group_layout::layout_eligibility(
                    g,
                    velo_slint::core::group_layout::LayoutMode::RestoreOnly,
                )
                .is_ok()
            });
        row.results = app.get_group_results();
        row.summary = report.activity_summary().into();
        row.warning = report.done
            && (restored < total
                || !report.history_saved
                || report.entries.is_empty()
                || report.entries.iter().any(|e| e.state.retryable()));
        row.note = if self.unsaved_restore.get() {
            "本次使用未保存的草稿。请在编辑区重试，或保存后从组合菜单恢复。"
        } else if !report.history_saved {
            "使用次数保存失败，请检查数据目录权限"
        } else if group.is_none() {
            "组合已不可用，保留本次记录"
        } else if !same_collection || report.entries.is_empty() {
            "记录已失效，请重新运行组合"
        } else if !report.done {
            if row.has_layout {
                "正在处理窗口布局"
            } else {
                "正在检查应用的运行状态"
            }
        } else if row.warning {
            "请查看未完成项的原因"
        } else if row.manual {
            "仅调整已打开的窗口，没有重新启动应用。"
        } else if report.has_submissions() {
            "Windows 已收到请求，应用可能仍在加载。"
        } else {
            "已跳过正在运行的应用，没有重复打开。"
        }
        .into();
        if fresh {
            if self.activity.row_count() == ACTIVITY_LIMIT {
                self.activity.remove(ACTIVITY_LIMIT - 1);
            }
            self.activity.insert(0, row);
            app.invoke_reset_group_activity();
        } else {
            self.activity.set_row_data(0, row);
        }
        if app.get_groups_open() && app.get_group_mode() == 2 {
            app.invoke_icon_viewport_changed();
        }
    }

    fn activate(&self, run_id: u64, group_id: &str, id: &str) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        if !app.get_groups_open()
            || app.get_group_mode() != 2
            || app.get_group_run_busy()
            || app.get_native_dialog_active()
            || app.get_confirmation_open()
            || !(self.foreground)(&app)
            || !self.report.borrow().as_ref().is_some_and(|report| {
                report.done
                    && report.run_id == run_id
                    && report.group_id == group_id
                    && report.entries.iter().any(|entry| {
                        entry.id.app_id() == Some(id) && entry.state == State::AlreadyRunning
                    })
            })
        {
            return;
        }
        let item = self.snapshot.borrow().as_ref().and_then(|snapshot| {
            if !self
                .report_base
                .borrow()
                .ptr_eq(&Arc::downgrade(&snapshot.groups))
            {
                return None;
            }
            snapshot.switch_member(group_id, id)?;
            snapshot.catalog.item(id).cloned()
        });
        let Some(item) = item else {
            self.notice("成员已变化，请重新检查组合");
            return;
        };
        self.notice("");
        if !(self.submit)(Command::Activate {
            run_id,
            group_id: group_id.into(),
            item,
        }) {
            self.notice("正在处理启动或保存，请稍候");
        }
    }

    fn retry(&self, run_id: u64, token: &str, force: Option<String>) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        if !app.get_groups_open()
            || app.get_group_mode() != 2
            || app.get_group_run_busy()
            || app.get_native_dialog_active()
            || app.get_confirmation_open()
            || !(self.foreground)(&app)
        {
            return;
        }
        let Some(report) = self.report.borrow().clone() else {
            return;
        };
        let mut only = report.retry_ids();
        only.retain(|id| {
            (token.is_empty() || id.token() == token)
                && force.as_deref().is_none_or(|app| id.app_id() == Some(app))
        });
        let retry = Retry {
            run_id,
            only,
            force,
        };
        let valid = self
            .snapshot
            .borrow()
            .as_ref()
            .filter(|s| self.report_base.borrow().ptr_eq(&Arc::downgrade(&s.groups)))
            .and_then(|s| {
                s.groups
                    .find(&report.group_id)
                    .and_then(|g| s.groups.expand(g).ok())
            })
            .is_some_and(|plan| {
                retry
                    .only
                    .iter()
                    .all(|id| plan.iter().any(|leaf| leaf.entry_id() == *id))
            });
        if !valid || !report.accepts(&report.group_id, &retry) {
            self.notice("组合成员已变化，请从启动列表重新启动");
            return;
        }
        if !(self.submit)(Command::Run {
            id: report.group_id,
            retry: Some(retry),
        }) {
            self.notice("当前还有操作正在进行，请稍后重试");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_accepts_own_alias_but_rejects_empty_or_conflicting_names() {
        let mut existing = Collection::default();
        existing.groups.push(Group {
            id: "group:work".into(),
            name: "办公".into(),
            aliases: vec!["work".into()],
            ..Group::default()
        });
        let valid = |name: &str, extra: &str, id: &str| {
            validate_names(name, extra, &existing, id).is_empty()
        };
        assert!(valid("办公", "work，w", "group:work"));
        assert!(!valid(" 　", "game", ""));
        assert!(!valid(" Work ", "", ""));
        assert!(!valid("阅读", "read, 办公", ""));
        assert!(!valid("阅读", "read，READ", ""));
        assert!(!valid("阅读", "1,2,3,4,5,6,7,8,9", ""));
        assert!(valid(&"书".repeat(32), "", ""));
        assert!(!valid(&"书".repeat(33), "", ""));
    }

    #[test]
    fn a_save_and_run_waits_for_its_own_publication_until_the_deadline() {
        let start = Instant::now();
        let deadline = start + SAVE_SNAPSHOT_TIMEOUT;
        let group = Group {
            id: "group:phase-two".into(),
            ..Group::default()
        };
        let mut groups = Collection::default();
        groups.groups.push(group.clone());
        let published = Arc::new(groups);
        let old = published.as_ref().clone();
        let mut pending = PendingSave {
            request_id: 1,
            ticket: Draft::default().ticket(),
            group,
            intent: SaveIntent::SaveAndRun,
            presentation: 1,
            deadline,
            publication: None,
        };
        assert_eq!(pending.ready_to_run(Some(&published), true, start), None);
        pending.publication = Some(published.clone());
        assert_eq!(pending.ready_to_run(Some(&old), true, start), None);
        assert_eq!(
            pending.ready_to_run(Some(&published), true, start),
            Some(true)
        );
        assert_eq!(
            pending.ready_to_run(Some(&published), false, start),
            Some(false)
        );
        assert_eq!(
            pending.ready_to_run(Some(&published), true, deadline),
            Some(false)
        );
        assert_eq!(pending.ready_to_run(None, true, deadline), Some(false));
    }
}
