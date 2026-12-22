//! Editing never probes the disk or contacts a target. Folder selection only
//! copies text into the current form. The draft changes on explicit acceptance.
use super::*;
use velo_slint::core::direct_open::{folder_path, web_address};

fn reference(id: &str) -> Member {
    Member {
        target: Target::SubGroup {
            group_id: id.into(),
        },
        ..Default::default()
    }
}

fn host(text: &str) -> Option<String> {
    let url = url::Url::parse(&web_address(text)?).ok()?;
    Some(url.host_str()?.into())
}

fn target_member(
    web: bool,
    text: &str,
    name: &str,
    member_id: String,
) -> Result<Member, &'static str> {
    let (target, fallback) = if web {
        let title = host(text).ok_or("请填写完整的 HTTP(S) 网址，不能包含用户名、密码或空白")?;
        (
            Target::Url {
                member_id,
                url: text.into(),
            },
            title,
        )
    } else {
        let path = folder_path(text).ok_or("请填写本地文件夹的绝对路径，例如 D:\\项目")?;
        let title = path
            .rsplit('\\')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(&path)
            .to_owned();
        (Target::Folder { member_id, path }, title)
    };
    Ok(Member {
        target,
        display_name: if name.trim().is_empty() {
            fallback
        } else {
            name.trim().into()
        },
        ..Default::default()
    })
}

pub(super) fn row(member: &Member, groups: Option<&Collection>) -> GroupMemberRow {
    let (kind, name, detail) = match &member.target {
        Target::SubGroup { group_id } => {
            let group = groups.and_then(|g| g.find(group_id));
            let count = groups
                .zip(group)
                .and_then(|(groups, g)| groups.expand(g).ok())
                .map_or(0, |v| v.len());
            (
                "组合",
                group.map_or("组合已移除", |g| &g.name),
                format!("展开后 {count} 项"),
            )
        }
        Target::Folder { path, .. } => ("文件夹", member.display_name.as_str(), path.clone()),
        Target::Url { url, .. } => (
            "网页",
            member.display_name.as_str(),
            format!("{} · {url}", host(url).unwrap_or_default()),
        ),
        Target::App => unreachable!(),
    };
    GroupMemberRow {
        member_kind: kind.into(),
        name: name.into(),
        detail: detail.into(),
        ..Default::default()
    }
}

fn new_admin<'a>(before: &[Leaf], after: &'a [Leaf]) -> Vec<&'a str> {
    after
        .iter()
        .filter(|leaf| {
            leaf.member.launch_as_admin
                && !before
                    .iter()
                    .any(|old| old.key == leaf.key && old.member.launch_as_admin)
        })
        .map(|l| l.member.display_name.as_str())
        .collect()
}

pub(super) fn summary(app: &AppWindow, groups: &Collection, group: &Group) {
    let ui = app.global::<GroupTargets>();
    ui.set_mixed(group.members.iter().any(|m| !m.is_app()));
    let mut notes = Vec::new();
    match groups.preview(group) {
        Ok(leaves) => {
            ui.set_count(leaves.len() as i32);
            ui.set_problem("".into());
            if leaves.iter().any(|l| !l.member.is_app()) {
                notes.push("文件夹和网页每次都会打开".to_owned());
            }
            if leaves
                .iter()
                .any(|l| matches!(l.member.target, Target::Url { .. }))
            {
                notes.push("网址随配置备份，请勿包含凭据".into());
            }
            if groups.version == 1 && ui.get_mixed() {
                notes.push("保存将升级组合格式，回退到 v0.14.1 需恢复升级前备份".into());
            }
            let before = groups
                .find(&group.id)
                .and_then(|g| groups.expand(g).ok())
                .unwrap_or_default();
            let added = new_admin(&before, &leaves);
            if !added.is_empty() {
                notes.push(format!("新增管理员请求 · {}", added.join("、")));
            }
        }
        Err(e) => {
            ui.set_count(-1);
            ui.set_problem(validation_message(&e).into());
        }
    }
    let parents = groups
        .parents(&group.id)
        .map(|g| g.name.as_str())
        .collect::<Vec<_>>();
    if !parents.is_empty() {
        notes.push(format!("修改会影响 · {}", parents.join("、")));
    }
    ui.set_notes(notes.join("\n").into());
}

impl Controller {
    pub(super) fn connect_targets(self: &Rc<Self>, app: &AppWindow) {
        let ui = app.global::<GroupTargets>();
        ui.on_host(|value| host(&value).unwrap_or_default().into());
        let weak = Rc::downgrade(self);
        ui.on_open(move |web, index| {
            if let Some(this) = weak.upgrade() {
                this.open_target(web, index);
            }
        });
        let weak = Rc::downgrade(self);
        ui.on_cancel(move || {
            if let Some(this) = weak.upgrade()
                && let Some(app) = this.editing_app()
            {
                this.close_target(&app);
            }
        });
        let weak = Rc::downgrade(self);
        ui.on_accept(move || {
            if let Some(this) = weak.upgrade() {
                this.accept_target();
            }
        });
        let weak = Rc::downgrade(self);
        ui.on_browse(move || {
            if let Some(this) = weak.upgrade()
                && let Some(app) = this.editing_app()
            {
                let ui = app.global::<GroupTargets>();
                if !ui.get_active() || ui.get_web() {
                    return;
                }
                this.folder_picker.set(Some(this.draft.borrow().ticket()));
                app.invoke_import_native_requested(
                    crate::platform::windows::interaction::BROWSE_FOLDER,
                );
                if !app.get_native_dialog_active() {
                    this.folder_picker.take();
                    this.notice("无法打开文件夹选择器，请粘贴路径");
                }
            }
        });
        let weak = Rc::downgrade(self);
        ui.on_selected(move |path| {
            if let Some(this) = weak.upgrade()
                && this.folder_picker.take() == Some(this.draft.borrow().ticket())
                && let Some(app) = this.editing_app()
                && app.get_presented()
                && app.global::<GroupTargets>().get_active()
                && !app.global::<GroupTargets>().get_web()
            {
                app.global::<GroupTargets>().set_value(path);
            }
        });
        let weak = Rc::downgrade(self);
        ui.on_remove_at(move |index| {
            if let Some(this) = weak.upgrade()
                && let Some(app) = this.editing_app()
                && !app.global::<GroupTargets>().get_active()
                && let Ok(i) = usize::try_from(index)
            {
                this.draft.borrow_mut().remove_at(i);
                this.members();
                this.sources();
                this.notice("");
            }
        });
    }

    fn open_target(&self, web: bool, index: i32) {
        let Some(app) = self.editing_app() else {
            return;
        };
        let ui = app.global::<GroupTargets>();
        if ui.get_active() {
            return;
        }
        let draft = self.draft.borrow();
        let Some(group) = draft.group() else { return };
        let (name, value) = if index < 0 {
            ("", "")
        } else {
            let Some(m) = group.members.get(index as usize) else {
                return;
            };
            let text = match &m.target {
                Target::Folder { path, .. } if !web => path,
                Target::Url { url, .. } if web => url,
                _ => return,
            };
            (m.display_name.as_str(), text.as_str())
        };
        ui.set_index(index);
        ui.set_web(web);
        ui.set_label(name.into());
        ui.set_value(value.into());
        if !web && let Some(snapshot) = self.snapshot.borrow().as_ref() {
            let mut folders = snapshot
                .catalog
                .folders()
                .map(|item| LauncherItem {
                    name: item.name.as_str().into(),
                    subtitle: item.path.as_str().into(),
                    ..Default::default()
                })
                .collect::<Vec<_>>();
            folders.sort_by(|a, b| a.name.cmp(&b.name));
            ui.set_folders(Rc::new(VecModel::from(folders)).into());
        }
        self.notice("");
        ui.set_active(true);
    }

    pub(super) fn close_target(&self, app: &AppWindow) {
        self.folder_picker.take();
        let ui = app.global::<GroupTargets>();
        ui.set_active(false);
        ui.set_value("".into());
        ui.set_label("".into());
        ui.set_folders(Default::default());
        self.notice("");
    }

    fn accept_target(&self) {
        let Some(app) = self.editing_app() else {
            return;
        };
        let ui = app.global::<GroupTargets>();
        if !ui.get_active() || app.get_has_preedit() || app.get_native_composing() {
            return;
        }
        let Some(id) = crate::platform::windows::interaction::new_group_id() else {
            self.notice("无法创建成员标识，请重试");
            return;
        };
        let member = match target_member(ui.get_web(), &ui.get_value(), &ui.get_label(), id) {
            Ok(m) => m,
            Err(e) => {
                self.notice(e);
                return;
            }
        };
        let index = usize::try_from(ui.get_index()).ok();
        if let Err(e) = self.draft.borrow_mut().set_target(index, member) {
            self.notice(&validation_message(&e));
            return;
        }
        self.close_target(&app);
        self.members();
        if ui.get_groups_tab() {
            self.sources();
        }
    }

    pub(super) fn refresh_summary(&self, app: &AppWindow) {
        if let Some(group) = self.draft.borrow().group()
            && let Some(snapshot) = self.snapshot.borrow().as_ref()
        {
            summary(app, &snapshot.groups, group);
        }
        if app.global::<GroupTargets>().get_groups_tab() {
            self.sources();
        }
    }

    pub(super) fn group_sources(&self, app: &AppWindow, groups: &Collection, query: &str) {
        let Some(mut draft) = self.edited_group() else {
            return;
        };
        if draft.name.is_empty() {
            draft.name = "新组合".into();
        }
        let query = normalize(query);
        let current = groups.preview(&draft).unwrap_or_default();
        let rows = groups
            .groups
            .iter()
            .filter(|g| {
                std::iter::once(&g.name)
                    .chain(&g.aliases)
                    .any(|s| normalize(s).contains(&query))
            })
            .map(|g| {
                let mut tile = member_tile(&g.id, &g.name);
                tile.checked = draft.members.iter().any(|m| m.reference() == Some(&g.id));
                let leaves = groups.expand(g).unwrap_or_default();
                let admin = new_admin(&current, &leaves);
                let mut detail = format!("展开后 {} 项", leaves.len());
                if !admin.is_empty() {
                    detail.push_str(&format!(" · 新增管理员 {} 项", admin.len()));
                }
                if !tile.checked {
                    draft.members.push(reference(&g.id));
                    if let Err(e) = groups.preview(&draft) {
                        tile.unavailable = true;
                        detail = validation_message(&e);
                    }
                    draft.members.pop();
                }
                tile.subtitle = detail.into();
                tile
            })
            .collect::<Vec<_>>();
        app.set_group_frequent(0);
        app.set_group_sources(Rc::new(VecModel::from(rows)).into());
    }

    pub(super) fn toggle_group(&self, id: &str, add: bool) {
        let Some(mut draft) = self.edited_group() else {
            return;
        };
        if add {
            let Some(groups) = self.snapshot.borrow().as_ref().map(|s| s.groups.clone()) else {
                return;
            };
            if groups.find(id).is_none() {
                return;
            }
            draft.members.push(reference(id));
            if let Err(e) = groups.preview(&draft) {
                self.notice(&validation_message(&e));
                return;
            }
            let ticket = self.draft.borrow().ticket();
            let result = self.draft.borrow_mut().merge(ticket, vec![reference(id)]);
            if result.added == 0 {
                self.notice("组合已选或已达到 20 项上限");
                return;
            }
        } else if let Some(i) = draft.members.iter().position(|m| m.reference() == Some(id)) {
            self.draft.borrow_mut().remove_at(i);
        }
        self.members();
        self.sources();
        self.notice("");
    }
}
