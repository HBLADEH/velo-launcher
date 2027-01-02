//! Versioned group documents, graph validation and editor drafts.

mod graph;
#[cfg(test)]
pub(crate) mod layout_tests;
#[cfg(test)]
mod mixed_tests;
mod wire;
pub use graph::{Leaf, MemberKey};

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::group_layout::{LayoutMode, WindowLayout, WindowPlacementRecord, layout_eligibility};
use super::indexer;
use super::model::{AppItem, LAUNCH_GROUP_SOURCE};
use super::normalize::normalize;
use super::storage::Store;
use super::{DataError, JsonDocument, Result, UnknownFields};

pub const MAX_GROUPS: usize = 50;
pub const MAX_MEMBERS: usize = 20;
pub(super) const GROUPS_FILE: &str = "launch-groups.json";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Detection {
    #[default]
    Auto,
    Executable,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RunningRule {
    pub kind: Detection,
    pub path: String,
    #[serde(flatten)]
    pub unknown: UnknownFields,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Member {
    #[serde(skip)]
    pub target: Target,
    pub app_id: String,
    pub display_name: String,
    pub running_rule: RunningRule,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub launch_as_admin: bool,
    #[serde(flatten)]
    pub unknown: UnknownFields,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Target {
    #[default]
    App,
    Folder {
        member_id: String,
        path: String,
    },
    Url {
        member_id: String,
        url: String,
    },
    SubGroup {
        group_id: String,
    },
}

impl Member {
    pub fn is_app(&self) -> bool {
        self.target == Target::App
    }

    pub fn reference(&self) -> Option<&str> {
        match &self.target {
            Target::SubGroup { group_id } => Some(group_id),
            _ => None,
        }
    }

    pub fn key(&self) -> Result<MemberKey> {
        use super::direct_open::{folder_path, web_address};
        Ok(match &self.target {
            Target::App => MemberKey::App(self.app_id.clone()),
            Target::SubGroup { group_id } => MemberKey::Group(group_id.clone()),
            Target::Folder { path, .. } => {
                MemberKey::Folder(folder_path(path).ok_or_else(|| invalid("请输入本地绝对目录"))?)
            }
            Target::Url { url, .. } => MemberKey::Url(
                web_address(url).ok_or_else(|| invalid("请输入完整的 HTTP(S) 地址"))?,
            ),
        })
    }

    pub fn is_eligible(item: &AppItem) -> bool {
        supports_entry(item) && has_member_identity(&item.id, &item.name)
    }

    pub fn from_app(item: &AppItem) -> Result<Self> {
        if !supports_entry(item) {
            return Err(invalid("unsupported local application"));
        }
        let member = Self {
            app_id: item.id.clone(),
            display_name: item.name.clone(),
            ..Self::default()
        };
        member.validate()?;
        Ok(member)
    }

    fn validate(&self) -> Result<()> {
        if !self.is_app() {
            if self.launch_as_admin
                || self.running_rule != RunningRule::default()
                || !self.app_id.is_empty()
                || ["app_id", "running_rule", "launch_as_admin"]
                    .iter()
                    .any(|k| self.unknown.contains_key(*k))
            {
                return Err(invalid("只有应用可以设置运行检测或管理员权限"));
            }
            match &self.target {
                Target::Folder { member_id, .. } | Target::Url { member_id, .. }
                    if has_member_identity(member_id, &self.display_name) => {}
                Target::SubGroup { group_id }
                    if !group_id.is_empty() && self.display_name.is_empty() => {}
                _ => return Err(invalid("成员缺少标识或名称")),
            }
            return Ok(());
        }
        if !has_member_identity(&self.app_id, &self.display_name) {
            return Err(invalid("member identity and name required"));
        }
        if self.running_rule.kind == Detection::Executable
            && !executable_path(&self.running_rule.path)
        {
            return Err(invalid("absolute detection executable required"));
        }
        Ok(())
    }

    /// Returns the actual process to check, never the Shell host of a command.
    /// Parameterized entries need an explicit rule: a running host cannot prove
    /// that a particular game, document or profile has already opened.
    pub fn running_program(&self, item: &AppItem) -> Option<PathBuf> {
        if item.id != self.app_id {
            return None;
        }
        let path = match self.running_rule.kind {
            Detection::Executable => &self.running_rule.path,
            Detection::Auto if item.arguments.is_empty() => target(item),
            Detection::Auto => return None,
        };
        if !executable_path(path) || generic_host(path) {
            return None;
        }
        Some(PathBuf::from(path))
    }
}

fn has_member_identity(id: &str, name: &str) -> bool {
    !id.trim().is_empty() && !name.trim().is_empty() && !id.contains('\0') && !name.contains('\0')
}

fn target(item: &AppItem) -> &str {
    if item.exec_path.is_empty() {
        &item.path
    } else {
        &item.exec_path
    }
}

fn executable_path(path: &str) -> bool {
    Path::new(path).is_absolute() && indexer::extension(path, "exe") && !path.contains('\0')
}

pub(crate) fn generic_host(path: &str) -> bool {
    Path::new(path).file_name().is_some_and(|name| {
        [
            "explorer.exe",
            "cmd.exe",
            "powershell.exe",
            "pwsh.exe",
            "rundll32.exe",
            "wscript.exe",
            "cscript.exe",
            "mshta.exe",
        ]
        .iter()
        .any(|host| name.to_string_lossy().eq_ignore_ascii_case(host))
    })
}

pub fn supports_admin_launch(item: &AppItem) -> bool {
    (indexer::extension(&item.path, "exe") || indexer::extension(&item.path, "lnk"))
        && supports_entry(item)
        && !generic_host(target(item))
}

fn supports_entry(item: &AppItem) -> bool {
    let supported = if indexer::extension(&item.path, "url") {
        target(item) == item.path && item.arguments.is_empty()
    } else {
        executable_path(target(item))
            && (indexer::extension(&item.path, "exe") || indexer::extension(&item.path, "lnk"))
    };
    supported
        && !item.id.is_empty()
        && item.source != "System"
        && !item.is_folder()
        && !item.is_launch_group()
        && Path::new(&item.path).is_absolute()
        && !item.path.contains('\0')
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Group<M = Member> {
    pub id: String,
    pub name: String,
    pub aliases: Vec<String>,
    pub members: Vec<M>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "wire::layout"
    )]
    pub layout: Option<WindowLayout>,
    #[serde(flatten)]
    pub unknown: UnknownFields,
}

impl Group {
    pub(super) fn contains_sub_group(&self) -> bool {
        self.members.iter().any(|m| m.reference().is_some())
    }

    fn prune_layout(&mut self) {
        let Some(layout) = &mut self.layout else {
            return;
        };
        let count = layout.windows.len();
        layout.windows.retain(|w| {
            self.members
                .iter()
                .any(|m| m.is_app() && m.app_id == w.app_id)
        });
        if layout.windows.is_empty() {
            self.layout = None;
        } else if layout.windows.len() != count {
            layout.windows.sort_by_key(|w| w.z_rank);
            layout.renumber();
        }
    }

    fn disable_layout(&mut self) {
        if let Some(layout) = &mut self.layout {
            layout.enabled = false;
        }
    }

    pub(super) fn catalog_item(&self, pinned: bool) -> AppItem {
        AppItem {
            id: self.id.clone(),
            name: self.name.clone(),
            keywords: Some(self.aliases.clone()),
            source: LAUNCH_GROUP_SOURCE.into(),
            description: format!(
                "启动组合 · {} {}",
                self.members.len(),
                if self.members.iter().all(Member::is_app) {
                    "个应用"
                } else {
                    "项"
                }
            ),
            pinned,
            ..AppItem::default()
        }
    }

    fn validate(&self) -> Result<()> {
        if !self.id.starts_with("group:")
            || self.id.len() <= 6
            || self.id.len() > 80
            || !self.id[6..]
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            return Err(invalid("invalid group identity"));
        }
        if self.name.trim().is_empty()
            || self.name.chars().count() > 32
            || self.name.contains('\0')
            || self.aliases.len() > 8
            || self.aliases.iter().any(|alias| {
                alias.trim().is_empty() || alias.chars().count() > 32 || alias.contains('\0')
            })
        {
            return Err(invalid("请检查组合名称和别名"));
        }
        if !(2..=MAX_MEMBERS).contains(&self.members.len()) {
            return Err(invalid(format!(
                "「{}」有 {} 项，请保留 2–20 个直接成员",
                self.name,
                self.members.len()
            )));
        }
        let mut ids = BTreeSet::new();
        let mut stable = BTreeSet::new();
        for member in &self.members {
            member.validate()?;
            if let Target::Folder { member_id, .. } | Target::Url { member_id, .. } = &member.target
                && !stable.insert(member_id)
            {
                return Err(invalid("成员标识重复"));
            }
            if !ids.insert(member.key()?) {
                return Err(invalid(format!("「{}」中存在重复成员", self.name)));
            }
        }
        if let Some(layout) = &self.layout {
            layout.validate(&self.members)?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(try_from = "wire::Document")]
pub struct Collection {
    pub version: u32,
    pub groups: Vec<Group>,
    pinned: Vec<String>,
    pub unknown: UnknownFields,
}

impl Default for Collection {
    fn default() -> Self {
        Self {
            version: 1,
            groups: Vec::new(),
            pinned: Vec::new(),
            unknown: UnknownFields::new(),
        }
    }
}

impl JsonDocument for Collection {
    fn normalize(_value: &mut Value) -> Result<()> {
        // This is a new format, not a Go contract. Serde defaults only fill
        // absent fields; explicit nulls and invalid types must stay errors.
        Ok(())
    }

    fn before_commit(&self, path: &Path, current: &Self, original: Option<&[u8]>) -> Result<()> {
        if self.version > current.version
            && let Some(bytes) = original
        {
            use std::os::windows::fs::MetadataExt;
            use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
            let directory = path.with_file_name("backups");
            std::fs::create_dir_all(&directory)
                .map_err(|e| DataError::new("create group backup directory", e))?;
            let metadata = std::fs::symlink_metadata(&directory)
                .map_err(|e| DataError::new("check group backup directory", e))?;
            if !metadata.is_dir() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
            {
                return Err(invalid("备份目录不可用，已取消升级"));
            }
            let prefix = format!("launch-groups-v{}", current.version);
            super::storage::preserve_bytes(&directory, &prefix, bytes)?;
        }
        Ok(())
    }

    fn validate(&self) -> Result<()> {
        if !matches!(self.version, 1..=3)
            || self.groups.len() > MAX_GROUPS
            || self.pinned.len() > MAX_GROUPS
        {
            return Err(invalid("组合版本不支持或已超过 50 组"));
        }
        let mut ids = BTreeSet::new();
        let mut names = BTreeSet::new();
        for group in &self.groups {
            group.validate()?;
            if self.version < 3 && group.layout.is_some() {
                return Err(invalid("窗口布局必须使用版本 3"));
            }
            if self.version == 3 && group.unknown.contains_key("layout") {
                return Err(invalid("窗口布局字段冲突"));
            }
            if self.version == 1 && group.members.iter().any(|m| !m.is_app()) {
                return Err(invalid("新版成员必须使用版本 2"));
            }
            if !ids.insert(&group.id) {
                return Err(invalid("duplicate group identity"));
            }
            for name in std::iter::once(&group.name).chain(&group.aliases) {
                if !names.insert(normalize(name)) {
                    return Err(invalid("组合名称或别名重复"));
                }
            }
        }
        for root in &self.groups {
            self.expand(root)?;
        }
        let pins: BTreeSet<_> = self.pinned.iter().collect();
        if pins.len() != self.pinned.len() {
            return Err(invalid("invalid or duplicate pinned launch group"));
        }
        Ok(())
    }
}

impl Collection {
    pub fn summary(&self, id: &str) -> Option<(usize, bool)> {
        let root = self.groups.iter().find(|group| group.id == id)?;
        let leaves = self.expand(root).ok()?;
        Some((
            leaves.len(),
            leaves.iter().any(|leaf| leaf.member.launch_as_admin),
        ))
    }

    pub fn is_pinned(&self, id: &str) -> bool {
        self.pinned.iter().any(|pinned| pinned == id)
    }

    pub(super) fn pinned_ids(&self) -> impl Iterator<Item = &str> {
        // Older Velo builds can delete a group while preserving this field.
        self.pinned
            .iter()
            .filter(|id| self.groups.iter().any(|group| &group.id == *id))
            .map(String::as_str)
    }

    pub(super) fn with_pin(&self, id: &str, pinned: bool) -> Result<Self> {
        let mut next = self.clone();
        next.pinned = self.pinned_ids().map(str::to_owned).collect();
        if pinned {
            if !self.groups.iter().any(|group| group.id == id) {
                return Err(DataError::new(
                    "pin launch group",
                    "group no longer available",
                ));
            }
            if !self.is_pinned(id) {
                next.pinned.push(id.into());
            }
        } else {
            next.pinned.retain(|pinned| pinned != id);
        }
        Ok(next)
    }

    pub fn with_group(&self, mut group: Group) -> Result<Self> {
        let mut next = self.clone();
        if group.contains_sub_group() {
            group.disable_layout();
            group.prune_layout();
        } else if group.layout.as_ref().is_some_and(|l| l.windows.is_empty()) {
            group.layout = None;
        }
        if group.layout.is_some() {
            next.version = 3;
        } else if group.members.iter().any(|m| !m.is_app()) {
            next.version = next.version.max(2);
        }
        if let Some(existing) = next.groups.iter_mut().find(|old| old.id == group.id) {
            *existing = group;
        } else {
            next.groups.push(group);
        }
        if self.version < 3 && next.version == 3 {
            for group in &mut next.groups {
                group.preserve_legacy_layout();
            }
        }
        next.validate()?;
        Ok(next)
    }

    pub fn without_group(&self, id: &str) -> Result<Self> {
        let mut next = self.clone();
        if !self.groups.iter().any(|g| g.id == id) {
            return Err(invalid("组合已删除"));
        }
        next.groups.retain(|group| group.id != id);
        for group in &mut next.groups {
            if group.members.iter().any(|m| m.reference() == Some(id)) {
                group.disable_layout();
            }
            group.members.retain(|m| m.reference() != Some(id));
        }
        next.pinned.retain(|pinned| pinned != id);
        next.validate()?;
        Ok(next)
    }
}

/// Failure only disables this optional feature. The caller can retain the error
/// and continue loading the normal application catalogue; no source is rewritten.
pub fn open(directory: &Path) -> Result<Store<Collection>> {
    let path = directory.join(GROUPS_FILE);
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(DataError::new("read launch groups", error)),
    };
    let collection = bytes
        .as_deref()
        .map(Collection::decode)
        .transpose()?
        .unwrap_or_default();
    Ok(Store::from_loaded(path, collection).tracking_source(bytes.as_deref()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DraftTicket(u64);

/// Capture invalidation must not discard unrelated files from the same drag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaptureTicket(u64);

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Merge {
    pub added: usize,
    pub duplicate: usize,
    pub overflow: usize,
    pub stale: bool,
}

/// One editor owns its generation across group switches. Recreating a draft
/// with generation zero could accept another group's delayed file inspection.
#[derive(Default)]
pub struct Draft {
    generation: u64,
    capture_generation: u64,
    enabled_before_sub_group: Option<bool>,
    group: Option<Group>,
    baseline: Option<Group>,
}

impl Draft {
    pub fn open(&mut self, mut group: Group) {
        self.generation = self.generation.wrapping_add(1);
        self.cancel_capture();
        self.enabled_before_sub_group = None;
        if group.contains_sub_group() {
            group.disable_layout();
            group.prune_layout();
        }
        self.baseline = Some(group.clone());
        self.group = Some(group);
    }

    pub fn close(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.cancel_capture();
        self.enabled_before_sub_group = None;
        self.group = None;
        self.baseline = None;
    }

    pub fn group(&self) -> Option<&Group> {
        self.group.as_ref()
    }

    pub fn ticket(&self) -> DraftTicket {
        DraftTicket(self.generation)
    }

    pub fn begin_capture(&mut self) -> Result<CaptureTicket> {
        let group = self.group().ok_or_else(|| invalid("组合草稿已关闭"))?;
        layout_eligibility(group, LayoutMode::Capture)
            .map_err(|reason| invalid(format!("无法记录窗口布局：{reason:?}")))?;
        self.cancel_capture();
        Ok(CaptureTicket(self.capture_generation))
    }

    pub fn cancel_capture(&mut self) {
        self.capture_generation = self.capture_generation.wrapping_add(1);
    }

    pub fn capture_current(&self, ticket: CaptureTicket) -> bool {
        ticket.0 == self.capture_generation && self.group.is_some()
    }

    /// The confirmed selection is ranked independently. Unmatched old windows
    /// keep their original monitor data and follow the new ones in old Z order.
    pub fn apply_capture(
        &mut self,
        ticket: CaptureTicket,
        windows: Vec<WindowPlacementRecord>,
    ) -> Result<bool> {
        self.apply_selection(ticket, windows, &BTreeSet::new())
    }

    pub fn apply_selection(
        &mut self,
        ticket: CaptureTicket,
        windows: Vec<WindowPlacementRecord>,
        removed: &BTreeSet<String>,
    ) -> Result<bool> {
        if !self.capture_current(ticket) {
            return Ok(false);
        }
        self.cancel_capture();
        let Some(group) = &mut self.group else {
            return Ok(false);
        };
        if windows.is_empty() || layout_eligibility(group, LayoutMode::Capture).is_err() {
            return Ok(false);
        }
        let mut next = WindowLayout {
            enabled: true,
            move_existing: true,
            restore_z_order: true,
            windows,
            unknown: UnknownFields::new(),
        };
        next.validate(&group.members)?;
        next.windows.sort_by_key(|w| w.z_rank);
        if let Some(old) = group.layout.take() {
            next.enabled = old.enabled;
            next.move_existing = old.move_existing;
            next.restore_z_order = old.restore_z_order;
            next.unknown = old.unknown;
            let mut retained = old.windows;
            retained.sort_by_key(|w| w.z_rank);
            for window in retained {
                if let Some(updated) = next.windows.iter_mut().find(|w| w.app_id == window.app_id) {
                    for (key, value) in window.unknown {
                        updated.unknown.entry(key).or_insert(value);
                    }
                } else if !removed.contains(&window.app_id) {
                    next.windows.push(window);
                }
            }
            next.renumber();
        }
        // The saved group must compare equal to the draft even on v1/v2 collisions.
        group.preserve_legacy_layout();
        group.layout = Some(next);
        Ok(true)
    }

    pub fn set_layout_options(
        &mut self,
        enabled: bool,
        move_existing: bool,
        restore_z_order: bool,
    ) -> bool {
        let Some(group) = &mut self.group else {
            return false;
        };
        if layout_eligibility(group, LayoutMode::RestoreOnly).is_err() {
            return false;
        }
        let Some(layout) = &mut group.layout else {
            return false;
        };
        layout.enabled = enabled;
        layout.move_existing = move_existing;
        layout.restore_z_order = restore_z_order;
        true
    }

    pub fn clear_layout(&mut self) {
        self.cancel_capture();
        self.enabled_before_sub_group = None;
        if let Some(group) = &mut self.group {
            group.layout = None;
        }
        self.restore_legacy_extension();
    }

    fn restore_legacy_extension(&mut self) {
        // Clearing an unsaved first capture also undoes the extension rename.
        if let (Some(group), Some(base)) = (&mut self.group, &self.baseline)
            && group.layout.is_none()
            && base.unknown.contains_key("layout")
            && !group.unknown.contains_key("layout")
        {
            group.unknown.clone_from(&base.unknown);
        }
    }

    fn members_changed(&mut self, had_sub_group: bool) {
        self.cancel_capture();
        let Some(group) = &mut self.group else { return };
        group.prune_layout();
        match (had_sub_group, group.contains_sub_group()) {
            (false, true) => {
                self.generation = self.generation.wrapping_add(1);
                self.enabled_before_sub_group = group.layout.as_ref().map(|l| l.enabled);
                group.disable_layout();
            }
            (true, false) => {
                if let Some(layout) = &mut group.layout {
                    layout.enabled = self.enabled_before_sub_group.take().unwrap_or(false);
                }
            }
            _ => {}
        }
        self.restore_legacy_extension();
    }

    pub fn dirty(&self) -> bool {
        self.group != self.baseline
    }

    pub fn is_new_member(&self, app_id: &str) -> bool {
        self.baseline
            .as_ref()
            .is_none_or(|group| !group.members.iter().any(|member| member.app_id == app_id))
    }

    pub fn rename(&mut self, name: String) {
        if let Some(group) = &mut self.group {
            group.name = name;
        }
    }

    pub fn merge(&mut self, ticket: DraftTicket, members: Vec<Member>) -> Merge {
        let mut result = Merge::default();
        if ticket != self.ticket() || self.group.is_none() {
            result.stale = true;
            return result;
        }
        if let Some(group) = &mut self.group {
            let had_sub_group = group.contains_sub_group();
            for member in members {
                let key = member.key().ok();
                if group.members.iter().any(|old| old.key().ok() == key) {
                    result.duplicate += 1;
                } else if group.members.len() == MAX_MEMBERS {
                    result.overflow += 1;
                } else {
                    group.members.push(member);
                    result.added += 1;
                }
            }
            if result.added > 0 {
                self.members_changed(had_sub_group);
            }
        }
        result
    }

    pub fn remove(&mut self, app_id: &str) {
        if let Some(group) = &mut self.group {
            let had_sub_group = group.contains_sub_group();
            group
                .members
                .retain(|member| !member.is_app() || member.app_id != app_id);
            // A file already queued for inspection must not re-add a removed
            // member. Other late files can be explicitly dragged again.
            self.generation = self.generation.wrapping_add(1);
            self.members_changed(had_sub_group);
        }
    }

    pub fn remove_at(&mut self, index: usize) {
        if let Some(group) = &mut self.group
            && index < group.members.len()
        {
            let had_sub_group = group.contains_sub_group();
            group.members.remove(index);
            self.generation = self.generation.wrapping_add(1);
            self.members_changed(had_sub_group);
        }
    }

    /// Editing a local target preserves its stable identity and extension fields.
    pub fn set_target(&mut self, index: Option<usize>, member: Member) -> Result<()> {
        member.validate()?;
        let key = member.key()?;
        let group = self
            .group
            .as_mut()
            .ok_or_else(|| invalid("组合草稿已关闭"))?;
        if group
            .members
            .iter()
            .enumerate()
            .any(|(i, old)| Some(i) != index && old.key().ok().as_ref() == Some(&key))
        {
            return Err(invalid("该目标已经在组合中"));
        }
        let had_sub_group = group.contains_sub_group();
        if let Some(index) = index {
            let old = group
                .members
                .get_mut(index)
                .ok_or_else(|| invalid("成员已移除"))?;
            match (&mut old.target, member.target) {
                (Target::Folder { path, .. }, Target::Folder { path: new, .. }) => *path = new,
                (Target::Url { url, .. }, Target::Url { url: new, .. }) => *url = new,
                _ => return Err(invalid("成员类型已变化")),
            }
            old.display_name = member.display_name;
        } else {
            if group.members.len() >= MAX_MEMBERS {
                return Err(invalid("每组最多 20 项"));
            }
            group.members.push(member);
        }
        self.members_changed(had_sub_group);
        Ok(())
    }

    pub fn set_running_rule(&mut self, app_id: &str, mut rule: RunningRule) {
        if let Some(member) = self.group.as_mut().and_then(|group| {
            group
                .members
                .iter_mut()
                .find(|member| member.is_app() && member.app_id == app_id)
        }) {
            for (key, value) in &member.running_rule.unknown {
                rule.unknown
                    .entry(key.clone())
                    .or_insert_with(|| value.clone());
            }
            member.running_rule = rule;
            self.cancel_capture();
        }
    }

    pub fn set_launch_as_admin(&mut self, app_id: &str, enabled: bool) -> bool {
        let Some(member) = self.group.as_mut().and_then(|group| {
            group
                .members
                .iter_mut()
                .find(|member| member.is_app() && member.app_id == app_id)
        }) else {
            return false;
        };
        let changed = member.launch_as_admin != enabled;
        member.launch_as_admin = enabled;
        if changed {
            self.cancel_capture();
        }
        changed
    }

    /// Call only with the group returned by a successful durable commit.
    pub fn committed(&mut self, saved: &Group) {
        if self.group.as_ref() == Some(saved) {
            self.cancel_capture();
            self.enabled_before_sub_group = None;
            self.baseline = Some(saved.clone());
        }
    }
}

fn invalid(reason: impl Into<String>) -> DataError {
    DataError::new("validate launch groups", reason.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::identity;

    fn app(name: &str) -> AppItem {
        let path = format!(r"C:\SyntheticApps\{name}.exe");
        AppItem {
            id: identity(&path, ""),
            name: name.into(),
            path: path.clone(),
            exec_path: path,
            ..AppItem::default()
        }
    }

    fn group() -> Group {
        Group {
            id: "group:synthetic".into(),
            name: "开黑".into(),
            members: ["游戏", "语音"]
                .map(|name| Member::from_app(&app(name)).unwrap())
                .into(),
            ..Group::default()
        }
    }

    #[test]
    fn drag_deduplicates_bounds_and_rejects_previous_group_and_removed_member_results() {
        let mut draft = Draft::default();
        draft.open(group());
        let ticket = draft.ticket();
        let voice = Member::from_app(&app("语音")).unwrap();
        let accelerator = Member::from_app(&app("加速器")).unwrap();
        let merged = draft.merge(ticket, vec![voice.clone(), accelerator]);
        assert_eq!((merged.added, merged.duplicate), (1, 1));
        assert!(draft.dirty());
        draft.remove(&voice.app_id);
        assert!(draft.merge(ticket, vec![voice.clone()]).stale);
        let removed_ticket = draft.ticket();
        let mut other = group();
        other.id = "group:other".into();
        draft.open(other);
        assert!(draft.merge(removed_ticket, vec![voice]).stale);
        let too_many = (0..MAX_MEMBERS)
            .map(|i| Member::from_app(&app(&format!("App{i}"))).unwrap())
            .collect();
        let merged = draft.merge(draft.ticket(), too_many);
        assert_eq!(merged.overflow, 2);
        assert_eq!(draft.group().unwrap().members.len(), MAX_MEMBERS);
        let ticket = draft.ticket();
        draft.close();
        assert!(draft.merge(ticket, Vec::new()).stale);
        assert!(!draft.dirty());
    }

    #[test]
    fn result_draft_marks_the_preselection_dirty_and_expires_its_ticket_on_cancel() {
        let mut draft = Draft::default();
        let blank = Group {
            id: "group:picking".into(),
            ..Group::default()
        };
        let first = Member::from_app(&app("A")).unwrap();
        draft.open(blank.clone());
        let ticket = draft.ticket();
        assert!(!draft.dirty());
        assert_eq!(draft.merge(ticket, vec![first.clone()]).added, 1);
        assert!(draft.dirty());
        assert!(draft.is_new_member(&first.app_id));
        assert_eq!(draft.merge(ticket, vec![first.clone()]).duplicate, 1);

        let remaining = (1..=MAX_MEMBERS)
            .map(|i| Member::from_app(&app(&format!("App{i}"))).unwrap())
            .collect();
        assert_eq!(
            draft.merge(ticket, remaining),
            Merge {
                added: MAX_MEMBERS - 1,
                overflow: 1,
                ..Merge::default()
            }
        );
        draft.remove(&first.app_id);
        assert_eq!(draft.group().unwrap().members.len(), MAX_MEMBERS - 1);

        let last_ticket = draft.ticket();
        draft.close();
        draft.open(Group {
            id: "group:another".into(),
            ..blank
        });
        assert!(draft.merge(last_ticket, vec![first]).stale);
        assert!(draft.group().unwrap().members.is_empty());
    }

    #[test]
    fn existing_members_are_distinguished_from_same_name_additions_by_id() {
        let existing = group();
        let original = existing.members[0].clone();
        let replacement = Member {
            app_id: "different-entry".into(),
            ..original.clone()
        };
        let mut draft = Draft::default();
        draft.open(existing);
        draft.merge(draft.ticket(), vec![replacement.clone()]);
        assert!(!draft.is_new_member(&original.app_id));
        assert!(draft.is_new_member(&replacement.app_id));
    }

    #[test]
    fn name_edits_and_failed_or_late_saves_preserve_draft_and_unknown_fields() {
        let mut draft = Draft::default();
        let mut initial = group();
        initial
            .unknown
            .insert("future".into(), serde_json::json!({"value": 7}));
        draft.open(initial.clone());
        draft.rename("游戏时间".into());
        draft.committed(&initial);
        assert!(draft.dirty());
        let saved = draft.group().unwrap().clone();
        draft.committed(&saved);
        assert!(!draft.dirty());
        assert_eq!(draft.group().unwrap().id, initial.id);
        assert_eq!(draft.group().unwrap().unknown, initial.unknown);
    }

    #[test]
    fn admin_launch_is_opt_in_and_preserves_the_running_rule() {
        let mut original = group();
        original.members[0].running_rule = RunningRule {
            kind: Detection::Executable,
            path: app("ActualGame").path,
            ..RunningRule::default()
        };
        let original_json = serde_json::to_value(&original).unwrap();
        assert!(original_json["members"][0].get("launch_as_admin").is_none());
        let original: Group = serde_json::from_value(original_json).unwrap();
        assert!(!original.members[0].launch_as_admin);

        let mut draft = Draft::default();
        draft.open(original.clone());
        assert!(draft.set_launch_as_admin(&original.members[0].app_id, true));
        assert!(draft.dirty());
        let saved = serde_json::to_vec(draft.group().unwrap()).unwrap();
        let saved: Group = serde_json::from_slice(&saved).unwrap();
        assert!(saved.members[0].launch_as_admin);
        assert_eq!(
            saved.members[0].running_rule,
            original.members[0].running_rule
        );
        assert_eq!(saved.members[1], original.members[1]);
    }

    #[test]
    fn admin_launch_requires_an_executable_target() {
        let executable = app("Game");
        assert!(supports_admin_launch(&executable));
        let mut shortcut = AppItem {
            path: r"C:\SyntheticApps\Game.lnk".into(),
            arguments: "--profile test".into(),
            ..executable
        };
        assert!(supports_admin_launch(&shortcut));
        shortcut.exec_path.clone_from(&shortcut.path);
        assert!(!supports_admin_launch(&shortcut));

        let mut internet_shortcut = app("Game");
        internet_shortcut.path = r"C:\SyntheticApps\Game.url".into();
        internet_shortcut
            .exec_path
            .clone_from(&internet_shortcut.path);
        assert!(Member::from_app(&internet_shortcut).is_ok());
        assert!(!supports_admin_launch(&internet_shortcut));
    }

    #[test]
    fn persistence_preserves_unknown_fields_and_does_not_create_an_unused_file() {
        let directory = tempfile::tempdir().unwrap();
        let store = open(directory.path()).unwrap();
        let path = directory.path().join("launch-groups.json");
        assert!(!path.exists());
        let group = group();
        let next = Collection::default().with_group(group).unwrap();
        let mut value = serde_json::to_value(&next).unwrap();
        value["future"] = serde_json::json!([1, 2, 3]);
        value["groups"][0]["future"] = serde_json::json!({"enabled": true});
        value["groups"][0]["members"][0]["future"] =
            serde_json::json!(123456789012345678901234567890u128);
        value["groups"][0]["members"][0]["running_rule"]["future"] = serde_json::json!("keep");
        let decoded = Collection::decode(&serde_json::to_vec(&value).unwrap()).unwrap();
        store.update(|_| Ok(decoded)).unwrap();
        let original = std::fs::read(&path).unwrap();
        let loaded = open(directory.path()).unwrap();
        let snapshot = loaded.snapshot().unwrap();
        let mut edited = snapshot.groups[0].clone();
        edited.name = "游戏时间".into();
        loaded.update(|current| current.with_group(edited)).unwrap();
        let changed: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(changed["future"], value["future"]);
        assert_eq!(
            changed["groups"][0]["members"],
            value["groups"][0]["members"]
        );
        assert_eq!(changed["groups"][0]["future"], value["groups"][0]["future"]);
        assert!(!original.is_empty());
    }

    #[test]
    fn damaged_future_and_invalid_documents_are_never_rewritten() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("launch-groups.json");
        for bytes in [
            b"{ invalid original\r\n".as_slice(),
            br#"{"version":4,"groups":[],"future":"keep"}"#,
            br#"{"version":1,"groups":null}"#,
        ] {
            std::fs::write(&path, bytes).unwrap();
            assert!(open(directory.path()).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
        }
    }

    #[test]
    fn failed_atomic_save_keeps_the_old_file_snapshot_and_dirty_draft() {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;

        let directory = tempfile::tempdir().unwrap();
        let store = open(directory.path()).unwrap();
        let initial = group();
        store
            .update(|current| current.with_group(initial.clone()))
            .unwrap();
        let path = directory.path().join("launch-groups.json");
        let original = std::fs::read(&path).unwrap();
        let before = store.snapshot().unwrap();
        let mut draft = Draft::default();
        draft.open(initial);
        draft.rename("新名称".into());
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&path)
            .unwrap();
        let saved = draft.group().unwrap().clone();
        assert!(store.update(|current| current.with_group(saved)).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert_eq!(store.snapshot().unwrap(), before);
        assert!(draft.dirty());
        drop(lock);
        let saved = draft.group().unwrap().clone();
        store
            .update(|current| current.with_group(saved.clone()))
            .unwrap();
        draft.committed(&saved);
        assert!(!draft.dirty());
        assert_eq!(store.snapshot().unwrap().groups[0].name, "新名称");
    }

    #[test]
    fn catalogue_reference_keeps_a_legacy_id_without_creating_a_local_fallback() {
        let mut legacy = app("旧应用");
        legacy.id = "legacy-preserved-id".into();
        let member = Member::from_app(&legacy).unwrap();
        assert_eq!(member.app_id, legacy.id);
    }

    #[test]
    fn group_name_alias_and_member_validation_prevent_ambiguous_entries() {
        let first = group();
        let collection = Collection::default().with_group(first.clone()).unwrap();
        let mut second = first.clone();
        second.id = "group:second".into();
        second.name = "开发".into();
        second.aliases = vec![" 开黑 ".into()];
        assert!(collection.with_group(second).is_err());
        let mut duplicate = first.clone();
        duplicate.members.push(duplicate.members[0].clone());
        assert!(collection.with_group(duplicate).is_err());
        let mut one = first;
        one.members.pop();
        assert!(collection.with_group(one).is_err());
        assert!(
            Member::from_app(&AppItem {
                path: "velo-action:shutdown".into(),
                ..app("关机")
            })
            .is_err()
        );
    }

    #[test]
    fn parameterized_game_and_shell_hosts_need_explicit_detection() {
        let mut game = app("Steam");
        game.arguments = "-applaunch 123".into();
        game.id = identity(&game.exec_path, &game.arguments);
        let mut member = Member::from_app(&game).unwrap();
        assert!(member.running_program(&game).is_none());
        let mut shortcut = app("Steam 游戏");
        shortcut.path = r"C:\Games\Steam 游戏.url".into();
        shortcut.exec_path.clone_from(&shortcut.path);
        shortcut.id = identity(&shortcut.path, "");
        let mut url_member = Member::from_app(&shortcut).unwrap();
        assert!(url_member.running_program(&shortcut).is_none());
        member.running_rule = RunningRule {
            kind: Detection::Executable,
            path: app("Game").path,
            ..RunningRule::default()
        };
        assert_eq!(
            member.running_program(&game),
            Some(PathBuf::from(r"C:\SyntheticApps\Game.exe"))
        );
        url_member.running_rule = member.running_rule.clone();
        assert_eq!(
            url_member.running_program(&shortcut),
            member.running_program(&game)
        );
        let host = app("explorer");
        assert!(
            Member::from_app(&host)
                .unwrap()
                .running_program(&host)
                .is_none()
        );
        let voice = app("语音");
        assert_eq!(
            Member::from_app(&voice).unwrap().running_program(&voice),
            Some(PathBuf::from(voice.path))
        );
    }
}
