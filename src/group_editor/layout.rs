//! Capture receipts stay outside the editable group until the selection is confirmed.
use super::*;
use crate::{LayoutAction, LayoutDetail, LayoutEditor, LayoutRect, LayoutView};
use std::collections::BTreeSet;
use velo_slint::core::group_layout::{
    EligibilityReason, LayoutMode, RectPx, ShowState, UnitRect, WindowPlacementRecord,
    layout_eligibility, project_desktop,
};
use velo_slint::core::group_run::LayoutState;
use velo_slint::platform::windows::group_layout::{Capture, CaptureError};

pub(super) struct Session {
    ticket: CaptureTicket,
    preview: Option<Preview>,
}

#[derive(Default)]
struct Preview {
    capture: Capture,
    // A checked hit updates the record. An unchecked miss removes the old record.
    unchecked: BTreeSet<String>,
}

impl Preview {
    fn selected(&self) -> Vec<WindowPlacementRecord> {
        let mut windows: Vec<_> = self
            .capture
            .windows
            .iter()
            .filter(|w| !self.unchecked.contains(&w.app_id))
            .cloned()
            .collect();
        windows.sort_by_key(|w| w.z_rank);
        for (i, w) in windows.iter_mut().enumerate() {
            w.z_rank = i;
        }
        windows
    }

    fn removed(&self) -> BTreeSet<String> {
        self.unchecked
            .iter()
            .filter(|id| !self.capture.windows.iter().any(|w| w.app_id == **id))
            .cloned()
            .collect()
    }
}

fn summary(group: &Group, count: usize, screens: usize) -> String {
    let apps = group
        .members
        .iter()
        .filter(|m| m.is_app())
        .map(|m| &m.app_id)
        .collect::<BTreeSet<_>>()
        .len();
    format!("已记录 {count}/{apps} 个应用 · {screens} 台显示器")
}

pub(super) fn card_summary(group: &Group) -> String {
    if layout_eligibility(group, LayoutMode::RestoreOnly).is_err() {
        return String::new();
    }
    group
        .layout
        .as_ref()
        .and_then(|l| {
            project_desktop(&l.windows)
                .map(|map| summary(group, l.windows.len(), map.screens.len()))
        })
        .unwrap_or_default()
}

fn rect(r: UnitRect, member: i32, rank: i32) -> LayoutRect {
    LayoutRect {
        left: r.x,
        top: r.y,
        w: r.width,
        h: r.height,
        member,
        rank,
    }
}

fn geometry(w: &WindowPlacementRecord, screen: usize, rank: usize) -> String {
    let RectPx(x, y, width, height) = w.normal_px;
    let state = if w.show == ShowState::Maximized {
        "最大化 · 还原位置"
    } else {
        "普通"
    };
    let primary = if w.primary { "（主屏）" } else { "" };
    format!("#{rank} · 屏幕 {screen}{primary} · {state} · ({x}, {y}) · {width} × {height}")
}

fn view(
    group: &Group,
    base: &Collection,
    session: Option<&Session>,
    available: impl Fn(&str) -> bool,
) -> LayoutView {
    let preview = session.and_then(|s| s.preview.as_ref());
    let old = group.layout.as_ref();
    let previous = old.map_or(&[][..], |l| l.windows.as_slice());
    let blocked = layout_eligibility(group, LayoutMode::Capture).err();
    let mut data = LayoutView {
        blocked: blocked.is_some(),
        recorded: old.is_some(),
        automatic: old.is_some_and(|l| l.enabled),
        existing: old.is_some_and(|l| l.move_existing),
        order: old.is_some_and(|l| l.restore_z_order),
        capturing: session.is_some() && preview.is_none(),
        preview: preview.is_some(),
        summary: match blocked {
            Some(EligibilityReason::ContainsSubGroup) => "包含子组合，暂不支持窗口布局",
            Some(_) => "文件夹和网页无法单独定位窗口",
            None if old.is_none() && preview.is_none() => "摆好窗口后，记录当前布局",
            _ => "",
        }
        .into(),
        ..Default::default()
    };
    let mut hints = Vec::new();
    if data.blocked && data.recorded {
        hints.push(
            if base
                .find(&group.id)
                .is_some_and(|g| g.members.iter().any(|m| m.reference().is_some()))
            {
                "已有记录仅可查看或清除。移除子组合后可手动开启自动恢复。"
            } else {
                "保存后将停用布局，已有记录会保留"
            },
        );
    }
    if base
        .find(&group.id)
        .and_then(|g| g.layout.as_ref())
        .is_some_and(|l| {
            l.windows.iter().any(|w| {
                !group
                    .members
                    .iter()
                    .any(|m| m.is_app() && m.app_id == w.app_id)
            })
        })
    {
        hints.push("保存时将移除已删除应用的窗口记录。");
    }
    if data.capturing {
        hints.push("正在读取窗口位置…");
    }
    let mut windows = preview.map(Preview::selected).unwrap_or_default();
    let selected = windows.len();
    let removed = preview.map(Preview::removed).unwrap_or_default();
    let mut retained: Vec<_> = previous
        .iter()
        .filter(|w| {
            !removed.contains(&w.app_id) && !windows.iter().any(|new| new.app_id == w.app_id)
        })
        .cloned()
        .collect();
    retained.sort_by_key(|w| w.z_rank);
    if let Some(p) = preview {
        let replaced = windows
            .iter()
            .filter(|w| previous.iter().any(|old| old.app_id == w.app_id))
            .count();
        data.can_apply = selected > 0;
        data.difference = format!(
            "新增 {}　替换 {replaced}　保留 {}　移除 {}",
            selected - replaced,
            retained.len(),
            removed.len()
        )
        .into();
        hints.push(if p.capture.windows.is_empty() {
            "没有可记录的窗口，原草稿已保留。请查看下方原因。"
        } else if selected == 0 {
            "请至少选择一个本次找到的窗口。"
        } else if old.is_none() {
            "勾选要记录的窗口，保存组合后生效。"
        } else {
            "勾选本次记录。未找到的旧项默认保留，可逐项取消保留。"
        });
    }
    if base.version < 3 && (old.is_some() || selected > 0) {
        hints.push("首次保存布局将升级到 v3，旧版 Velo 无法读取新版组合文件。");
    }
    data.hint = hints.join(" ").into();
    windows.extend(retained);
    let map = project_desktop(&windows);
    if let Some(map) = &map {
        if !data.blocked {
            data.summary = if data.preview {
                format!(
                    "预览 · {} 个窗口 · {} 台显示器",
                    windows.len(),
                    map.screens.len()
                )
            } else {
                summary(group, windows.len(), map.screens.len())
            }
            .into();
        }
        data.aspect = map.aspect;
        data.screens = Rc::new(VecModel::from(
            map.screens
                .iter()
                .map(|r| rect(*r, -1, 0))
                .collect::<Vec<_>>(),
        ))
        .into();
        let frames = windows
            .iter()
            .enumerate()
            .rev()
            .filter_map(|(i, w)| {
                let member = group
                    .members
                    .iter()
                    .position(|m| m.is_app() && m.app_id == w.app_id)?;
                Some(rect(map.frames[i].1, member as i32, i as i32 + 1))
            })
            .collect::<Vec<_>>();
        let mut icons = vec![false; group.members.len()];
        for frame in &frames {
            icons[frame.member as usize] = true;
        }
        data.icon_members = Rc::new(VecModel::from(icons)).into();
        data.frames = Rc::new(VecModel::from(frames)).into();
    }
    let mut rows = Vec::new();
    for (index, member) in group.members.iter().enumerate().filter(|(_, m)| m.is_app()) {
        let id = &member.app_id;
        let before = previous.iter().find(|w| w.app_id == *id);
        let hit = preview.and_then(|p| p.capture.windows.iter().find(|w| w.app_id == *id));
        if preview.is_none() && before.is_none() {
            continue;
        }
        let checked = preview.is_some_and(|p| !p.unchecked.contains(id));
        let selectable = hit.is_some()
            || (before.is_some() && preview.is_some_and(|p| !p.capture.windows.is_empty()));
        let choice = match (hit.is_some(), before.is_some(), checked) {
            _ if preview.is_none() => "",
            (true, true, true) => "☑ 替换",
            (true, false, true) => "☑ 新增",
            (true, true, false) => "☐ 保留旧项",
            (true, false, false) => "☐ 不记录",
            (false, true, true) if selectable => "☑ 保留旧项",
            (false, true, true) => "保留旧项",
            (false, true, false) => "☐ 移除旧项",
            _ => "未记录",
        };
        let reason = preview
            .and_then(|p| p.capture.skipped.get(id))
            .map(|skip| skip.message())
            .unwrap_or_else(|| {
                if !available(id) {
                    "应用入口不可用，记录仍保留"
                } else {
                    ""
                }
            });
        let info = windows
            .iter()
            .position(|w| w.app_id == *id)
            .zip(map.as_ref())
            .map(|(i, map)| geometry(&windows[i], map.frames[i].0 + 1, i + 1))
            .unwrap_or_default();
        let retained = preview.is_some() && before.is_some() && (hit.is_none() || !checked);
        rows.push(LayoutDetail {
            member: index as i32,
            title: format!(
                "{}{}",
                if retained { "上次记录 · " } else { "" },
                member.display_name
            )
            .into(),
            geometry: info.into(),
            reason: reason.into(),
            selectable,
            checked: selectable && checked,
            choice: choice.into(),
        });
    }
    data.rows = Rc::new(VecModel::from(rows)).into();
    data
}

impl Controller {
    pub(super) fn connect_layout(self: &Rc<Self>, app: &AppWindow) {
        let weak = Rc::downgrade(self);
        app.global::<LayoutEditor>().on_act(move |action, index| {
            if let Some(this) = weak.upgrade() {
                this.layout_action(action, index);
            }
        });
        let weak = Rc::downgrade(self);
        app.global::<LayoutEditor>().on_restore_report(move |run| {
            let Some(this) = weak.upgrade() else { return };
            let Some(app) = this.app.upgrade() else {
                return;
            };
            if !app.get_groups_open()
                || app.get_group_mode() != 2
                || app.get_group_busy()
                || app.get_group_run_busy()
                || app.get_native_dialog_active()
                || app.get_confirmation_open()
                || !(this.foreground)(&app)
            {
                return;
            }
            let Some(row) = this
                .activity
                .row_data(0)
                .filter(|r| r.run_id == run && r.can_restore)
            else {
                return;
            };
            let Some(base) = this.report_base.borrow().upgrade() else {
                return;
            };
            if !this
                .snapshot
                .borrow()
                .as_ref()
                .is_some_and(|s| Arc::ptr_eq(&base, &s.groups))
            {
                return;
            }
            if let Some(group) = base.find(&row.id)
                && layout_eligibility(group, LayoutMode::RestoreOnly).is_ok()
                && !(this.submit)(Command::Restore(group.clone()))
            {
                this.notice("暂时无法恢复，请稍后重试");
            }
        });
    }

    pub(super) fn cancel_capture(&self) {
        if let Some(session) = self.capture.take() {
            self.draft.borrow_mut().cancel_capture();
            if session.preview.is_none() {
                (self.submit)(Command::Cancel);
            }
        }
    }

    pub(super) fn close_draft(&self) {
        self.cancel_capture();
        self.draft.borrow_mut().close();
        if let Some(app) = self.app.upgrade() {
            app.global::<LayoutEditor>().set_view(LayoutView::default());
        }
    }

    pub(super) fn refresh_layout(&self, app: &AppWindow) {
        if self
            .capture
            .borrow()
            .as_ref()
            .is_some_and(|s| !self.draft.borrow().capture_current(s.ticket))
        {
            self.cancel_capture();
            app.global::<LayoutEditor>().set_selected(-1);
        }
        let draft = self.draft.borrow();
        let base = self.draft_base.borrow();
        if let (Some(group), Some(base)) = (draft.group(), base.as_ref()) {
            let data = view(group, base, self.capture.borrow().as_ref(), |id| {
                self.candidate(id).is_some()
            });
            app.global::<LayoutEditor>().set_view(data);
        }
    }

    pub fn captured(&self, ticket: CaptureTicket, result: Result<Capture, CaptureError>) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        if !self.draft.borrow().capture_current(ticket)
            || !self
                .capture
                .borrow()
                .as_ref()
                .is_some_and(|s| s.ticket == ticket && s.preview.is_none())
        {
            return;
        }
        match result {
            Ok(capture) => {
                self.capture.replace(Some(Session {
                    ticket,
                    preview: Some(Preview {
                        capture,
                        ..Default::default()
                    }),
                }));
            }
            Err(error) => {
                self.capture.take();
                self.draft.borrow_mut().cancel_capture();
                self.notice(match error {
                    CaptureError::Cancelled => "记录已取消",
                    CaptureError::DesktopUnavailable | CaptureError::DisplaysUnavailable => {
                        "无法读取桌面或显示器，请稍后重试"
                    }
                    _ => "当前组合无法记录窗口布局，请检查成员",
                });
            }
        }
        self.refresh_layout(&app);
    }

    fn layout_action(self: &Rc<Self>, action: LayoutAction, index: i32) {
        let Some(app) = self.editing_app() else {
            return;
        };
        if !app.get_presented()
            || app.get_confirmation_open()
            || app.get_has_preedit()
            || app.get_native_composing()
            || app.global::<GroupTargets>().get_active()
            || !(self.foreground)(&app)
        {
            return;
        }
        let Some(group) = self.edited_group() else {
            return;
        };
        if self.capture.borrow().is_some() {
            match action {
                LayoutAction::Discard => self.cancel_capture(),
                LayoutAction::Toggle => {
                    let Some(member) = group.members.get(index as usize).filter(|m| m.is_app())
                    else {
                        return;
                    };
                    if !app
                        .global::<LayoutEditor>()
                        .get_view()
                        .rows
                        .iter()
                        .any(|row| row.member == index && row.selectable)
                    {
                        return;
                    }
                    if let Some(p) = self
                        .capture
                        .borrow_mut()
                        .as_mut()
                        .and_then(|s| s.preview.as_mut())
                        && !p.unchecked.remove(&member.app_id)
                    {
                        p.unchecked.insert(member.app_id.clone());
                    }
                }
                LayoutAction::Apply => {
                    if !app.global::<LayoutEditor>().get_view().can_apply {
                        return;
                    }
                    let Some(Session {
                        ticket,
                        preview: Some(p),
                    }) = self.capture.take()
                    else {
                        return;
                    };
                    let result =
                        self.draft
                            .borrow_mut()
                            .apply_selection(ticket, p.selected(), &p.removed());
                    if matches!(result, Ok(true)) {
                        self.notice("布局已加入草稿，保存组合后生效");
                    } else {
                        self.notice("记录已失效，请重新记录");
                    }
                }
                _ => return,
            }
        } else if action == LayoutAction::Record {
            let Ok(ticket) = self.draft.borrow_mut().begin_capture() else {
                return;
            };
            if (self.submit)(Command::Capture(group, ticket)) {
                self.capture.replace(Some(Session {
                    ticket,
                    preview: None,
                }));
                self.notice("");
            } else {
                self.draft.borrow_mut().cancel_capture();
                self.notice("暂时无法记录，请稍后重试");
            }
        } else if let Some(layout) = group.layout.as_ref() {
            if action == LayoutAction::Clear {
                let mut question = confirmations::question(
                    "清除窗口布局？",
                    "将从草稿移除全部窗口记录，保存组合后生效。",
                    "清除布局",
                    "delete",
                );
                question.destructive = true;
                self.ask(Confirm::ClearLayout(self.draft.borrow().ticket()), question);
                return;
            }
            if layout_eligibility(&group, LayoutMode::RestoreOnly).is_err() {
                return;
            }
            if action == LayoutAction::Restore {
                let unsaved = self
                    .draft_base
                    .borrow()
                    .as_ref()
                    .and_then(|base| base.find(&group.id))
                    .is_none_or(|saved| {
                        saved.layout != group.layout || saved.members != group.members
                    });
                if (self.submit)(Command::Restore(group)) {
                    self.unsaved_restore.set(unsaved);
                } else {
                    self.notice("暂时无法恢复，请稍后重试");
                }
                return;
            }
            if action == LayoutAction::Automatic
                || (layout.enabled
                    && matches!(action, LayoutAction::Existing | LayoutAction::Order))
            {
                self.draft.borrow_mut().set_layout_options(
                    layout.enabled ^ (action == LayoutAction::Automatic),
                    layout.move_existing ^ (action == LayoutAction::Existing),
                    layout.restore_z_order ^ (action == LayoutAction::Order),
                );
            }
        }
        self.refresh_layout(&app);
    }
}

pub(super) fn status(state: Option<LayoutState>) -> (&'static str, &'static str) {
    match state {
        None => ("—", ""),
        Some(LayoutState::Waiting) => ("等待中", ""),
        Some(LayoutState::Restored) => ("已恢复", ""),
        Some(LayoutState::Cancelled) => ("已取消", "已停止后续调整"),
        Some(LayoutState::Partial(reason)) => ("部分恢复", reason.message()),
        Some(LayoutState::Skipped(reason)) => ("已跳过", reason.message()),
        Some(LayoutState::Failed(reason)) => ("失败", reason.message()),
    }
}
