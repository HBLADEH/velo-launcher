//! A panel edit is one transaction. Its preview never becomes dispatchable
//! until the settings worker has committed both the library and the slots.
use super::{Controller, DualConfig, Matrix, Phase, Scene, View, WorkspaceAction, WorkspaceWindow};
use crate::workspace_preview::editor::parse_form;
use crate::{WorkspaceActionDraft, WorkspaceChoice};
use slint::{ModelRc, SharedString, VecModel};
use std::rc::Rc;
use std::time::Instant;
use velo_slint::core::workspace::config::{AppKey, WorkspaceConfig};
use velo_slint::platform::windows::interaction;

pub(super) struct Draft {
    config: WorkspaceConfig,
    choices: Vec<String>,
    groups: Vec<String>,
}

fn matrix<'a>(dual: &'a mut DualConfig, app: Option<&AppKey>, index: usize) -> &'a mut Matrix {
    if index < 10 {
        &mut dual.global
    } else {
        dual.panel_profiles
            .iter_mut()
            .find(|p| Some(&p.app) == app)
            .map_or(&mut dual.default_panel, |p| &mut p.matrix)
    }
}

impl Draft {
    fn choose(&mut self, view: &WorkspaceWindow, scene: &Scene, index: usize) {
        let dual = &self.config.dual;
        let template = (index >= 10)
            .then(|| dual.panel(scene.target.key()))
            .flatten()
            .and_then(|p| p.template);
        let actions = dual
            .actions
            .iter()
            .map(|(id, spec)| (id.as_str(), spec.label.as_str(), spec.glyph()))
            .chain(
                WorkspaceAction::ALL
                    .into_iter()
                    .filter(|a| a.template().is_none_or(|t| Some(t) == template))
                    .map(|a| (a.id(), a.label(), a.glyph())),
            );
        self.choices.clear();
        let choices = actions
            .enumerate()
            .map(|(i, (id, label, glyph))| {
                self.choices.push(id.to_owned());
                WorkspaceChoice {
                    id: i as i32,
                    label: label.into(),
                    glyph: glyph.into(),
                }
            })
            .collect::<Vec<_>>();
        view.set_choices(ModelRc::new(VecModel::from(choices)));
        view.set_picked(index as i32);
        view.set_edit_notice("".into());
    }

    fn assign(&mut self, app: Option<&AppKey>, index: usize, id: Option<String>) {
        let matrix = matrix(&mut self.config.dual, app, index);
        if let Some(slot) = matrix.slots.get_mut(index % 10) {
            *slot = id;
        }
    }

    fn create(&mut self, form: &WorkspaceActionDraft) -> Result<String, &'static str> {
        if self.config.dual.actions.len() >= 128 {
            return Err("动作库已达到 128 项上限");
        }
        let action = parse_form(form, None, &self.groups)?;
        let id = interaction::new_group_id()
            .ok_or("无法创建动作，请重试")?
            .replacen("group:", "action:", 1);
        self.config.dual.actions.insert(id.clone(), action);
        Ok(id)
    }
}

impl Controller {
    pub(crate) fn is_editing_panel(&self) -> bool {
        self.dual.edit.borrow().is_some()
    }

    pub(crate) fn reset_edit(&self) {
        if self.dual.edit.take().is_some()
            && let Some(view) = self.window()
        {
            self.suspend_input(self.launcher.upgrade().is_some_and(|app| {
                app.get_native_dialog_active()
                    || app.get_hotkey_recording()
                    || app.get_workspace_recording()
            }));
            view.set_editing(false);
            view.set_save_failed(false);
            view.set_saving(false);
            view.set_choices(Default::default());
            view.set_groups(Default::default());
            view.set_form(Default::default());
            view.set_creating(false);
            view.set_picked(-1);
        }
        if let Some(view) = self.window() {
            view.set_edit_notice("".into());
        }
    }

    pub(crate) fn dismiss_panel(&self, reason: &str) {
        if self.is_editing_panel() {
            if self.pending.borrow().is_some() {
                return;
            }
            if self.window().is_some_and(|view| view.get_picked() >= 0) {
                self.pick_action("back", 0);
            } else {
                self.reset_edit();
                if let (Some(scene), Some(view)) =
                    (self.dual.scene.borrow().as_ref(), self.window())
                {
                    scene.show(&view);
                }
            }
        } else {
            self.hide(reason, true);
        }
    }

    pub(super) fn edit_panel(self: &Rc<Self>, scene: &Scene, index: i32) {
        let Some(view) = self.window() else { return };
        if self.pending.borrow().is_some() {
            return;
        }
        if index == -5 {
            self.dismiss_panel("panel_close");
            return;
        }
        if index == -6 && !self.is_editing_panel() {
            if self.editor_window().is_some() {
                self.hide("editor_active", false);
                if let Some(editor) = self.show_editor() {
                    editor.set_workspace_notice("关闭配置窗口后即可直接编辑面板".into());
                }
                return;
            }
            let Some(config) = self.editable_config() else {
                view.set_edit_notice("配置不可读，原文件已保留".into());
                return;
            };
            let (groups, names): (Vec<_>, Vec<SharedString>) = self
                .business
                .upgrade()
                .and_then(|b| b.workspace_groups())
                .map(|collection| {
                    collection
                        .groups
                        .iter()
                        .map(|g| (g.id.clone(), g.name.as_str().into()))
                        .unzip()
                })
                .unwrap_or_default();
            view.set_groups(ModelRc::new(VecModel::from(names)));
            self.dual.edit.replace(Some(Draft {
                config,
                choices: Vec::new(),
                groups,
            }));
            self.suspend_input(true);
            view.set_editing(true);
            view.set_edit_notice("点选格子添加或替换动作".into());
            return;
        }
        let mut edit = self.dual.edit.borrow_mut();
        let Some(draft) = edit.as_mut() else { return };
        view.set_save_failed(false);
        match index {
            -6 => match self.save_settings(draft.config.clone()) {
                Ok(()) => {
                    view.set_saving(true);
                    view.set_edit_notice("正在保存…".into());
                }
                Err(error) => {
                    view.set_save_failed(true);
                    view.set_edit_notice(error.into());
                }
            },
            0..=19 => draft.choose(&view, scene, index as usize),
            _ => {}
        }
    }

    pub(crate) fn pick_action(&self, command: &str, arg: i32) {
        let Some(view) = self.window() else { return };
        let Some(scene) = self.dual.scene.borrow().clone() else {
            return;
        };
        let mut edit = self.dual.edit.borrow_mut();
        let Some(draft) = edit.as_mut() else { return };
        let index = view.get_picked();
        if !(0..20).contains(&index)
            || !matches!(self.state.borrow().phase, Phase::Shown(_))
            || view.get_saving()
        {
            return;
        }
        view.set_edit_notice("".into());
        let id = match command {
            "back" => {
                if view.get_creating() {
                    view.set_creating(false);
                } else {
                    view.set_picked(-1);
                }
                return;
            }
            "new" => {
                view.set_form(WorkspaceActionDraft {
                    timeout: "15".into(),
                    ..Default::default()
                });
                view.set_creating(true);
                return;
            }
            "assign" => {
                let Some(id) = draft.choices.get(arg as usize) else {
                    return;
                };
                Some(id.clone())
            }
            "create" => match draft.create(&view.get_form()) {
                Ok(id) => Some(id),
                Err(message) => {
                    view.set_edit_notice(message.into());
                    return;
                }
            },
            "clear" => None,
            _ => return,
        };
        draft.assign(scene.target.key(), index as usize, id);
        Scene::panel(
            &draft.config.dual,
            scene.target.clone(),
            scene.foreground.clone(),
            Instant::now(),
        )
        .show(&view);
        view.set_creating(false);
        view.set_picked(-1);
        view.set_edit_notice("待保存，锁定后生效".into());
    }

    pub(crate) fn panel_saved(&self, saved: bool, message: &SharedString) {
        if !self.is_editing_panel() {
            return;
        }
        let Some(view) = self.window() else { return };
        view.set_saving(false);
        if !saved {
            view.set_save_failed(true);
            view.set_edit_notice(message.clone());
            return;
        }
        self.reset_edit();
        let old = self.dual.scene.borrow().clone();
        if let (Some(old), Some(config)) = (old, self.committed_config())
            && matches!(old.view, View::Panel { .. })
        {
            let panel = Scene::panel(
                &config.dual,
                old.target.clone(),
                old.foreground.clone(),
                Instant::now(),
            );
            panel.show(&view);
            self.dual.scene.replace(Some(Rc::new(panel)));
            view.set_edit_notice("已保存并锁定".into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use velo_slint::core::workspace::dual::PanelProfile;

    #[test]
    fn changes_only_the_displayed_profile_and_keeps_the_original_until_save() {
        let app = AppKey::package("test!app").unwrap();
        let mut config = WorkspaceConfig::default();
        config.dual.panel_profiles.push(PanelProfile::new(
            app.clone(),
            "Test".into(),
            None,
            &config.dual.default_panel,
        ));
        let mut draft = Draft {
            config: config.clone(),
            choices: Vec::new(),
            groups: Vec::new(),
        };
        let form = WorkspaceActionDraft {
            label: "示例".into(),
            content: "text".into(),
            ..Default::default()
        };
        let id = draft.create(&form).unwrap();
        draft.assign(Some(&app), 15, Some(id.clone()));
        let dual = &draft.config.dual;
        assert_eq!(
            dual.panel(Some(&app)).unwrap().matrix.visible()[5],
            Some(id)
        );
        assert_eq!(config.dual.default_panel, dual.default_panel);
        assert_eq!(config.dual.global, dual.global);
        assert!(config.dual.actions.is_empty());
        assert!(draft.create(&WorkspaceActionDraft::default()).is_err());
        assert_eq!(draft.config.dual.actions.len(), 1);
    }
}
