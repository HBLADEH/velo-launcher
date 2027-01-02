use super::*;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MemberKey {
    App(String),
    Folder(String),
    Url(String),
    Group(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Leaf {
    pub key: MemberKey,
    pub member: Member,
    // Keep all paths, including both arms of a diamond. A retry must still
    // refer to the same sources, even if their effective permissions agree.
    pub sources: Vec<Source>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub groups: Vec<String>,
    pub member_id: Option<String>,
    pub admin: bool,
}

impl Leaf {
    pub fn entry_id(&self) -> crate::core::group_run::EntryId {
        use crate::core::group_run::EntryId;
        // Group IDs cannot contain a second colon. Stable member IDs are local
        // to their containing group and independent of the current row index.
        let scoped = |id: &str| {
            format!(
                "{}:{id}",
                self.sources[0].groups.last().map_or("", String::as_str)
            )
        };
        match &self.member.target {
            Target::App => EntryId::App(self.member.app_id.clone()),
            Target::Folder { member_id, .. } => EntryId::Folder(scoped(member_id)),
            Target::Url { member_id, .. } => EntryId::Url(scoped(member_id)),
            Target::SubGroup { .. } => unreachable!("expanded leaves have no group references"),
        }
    }
}

impl Collection {
    pub fn find(&self, id: &str) -> Option<&Group> {
        self.groups.iter().find(|g| g.id == id)
    }

    pub fn plan(&self, id: &str) -> Result<Vec<Leaf>> {
        self.validate()?;
        self.expand(self.find(id).ok_or_else(|| invalid("组合已删除"))?)
    }

    pub fn expand(&self, root: &Group) -> Result<Vec<Leaf>> {
        let mut leaves = Vec::new();
        self.visit(root, None, &mut Vec::new(), &mut leaves)?;
        if !(2..=MAX_MEMBERS).contains(&leaves.len()) {
            return Err(invalid(format!(
                "「{}」展开后有 {} 项，请保留 2–20 项",
                root.name,
                leaves.len()
            )));
        }
        Ok(leaves)
    }

    /// A draft can still be unnamed or have just one member. Substitute it
    /// during traversal so even indirect parents see the candidate subtree.
    pub fn preview(&self, draft: &Group) -> Result<Vec<Leaf>> {
        let mut leaves = Vec::new();
        self.visit(draft, Some(draft), &mut Vec::new(), &mut leaves)?;
        for parent in self.parents(&draft.id) {
            let mut expanded = Vec::new();
            self.visit(parent, Some(draft), &mut Vec::new(), &mut expanded)?;
            if expanded.len() > MAX_MEMBERS {
                return Err(invalid(format!(
                    "「{}」展开后有 {} 项，最多 20 项",
                    parent.name,
                    expanded.len()
                )));
            }
        }
        if leaves.len() > MAX_MEMBERS {
            return Err(invalid(format!("展开后有 {} 项，最多 20 项", leaves.len())));
        }
        Ok(leaves)
    }

    pub fn parents<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a Group> {
        // Valid saved graphs have at most three levels.
        self.groups.iter().filter(move |root| {
            root.members
                .iter()
                .filter_map(Member::reference)
                .any(|child| {
                    child == id
                        || self
                            .find(child)
                            .is_some_and(|g| g.members.iter().any(|m| m.reference() == Some(id)))
                })
        })
    }

    fn visit<'a>(
        &'a self,
        group: &'a Group,
        draft: Option<&'a Group>,
        path: &mut Vec<&'a Group>,
        leaves: &mut Vec<Leaf>,
    ) -> Result<()> {
        let cycle = path.iter().any(|g| g.id == group.id);
        path.push(group);
        if cycle || path.len() > 3 {
            let names = path
                .iter()
                .map(|g| g.name.as_str())
                .collect::<Vec<_>>()
                .join(" → ");
            return Err(invalid(format!(
                "{names} {}",
                if cycle {
                    "形成循环"
                } else {
                    "超过 3 层"
                }
            )));
        }
        for member in &group.members {
            if let Some(id) = member.reference() {
                let child = draft
                    .filter(|g| g.id == id)
                    .or_else(|| self.find(id))
                    .ok_or_else(|| invalid(format!("「{}」引用的组合不存在", group.name)))?;
                self.visit(child, draft, path, leaves)?;
                continue;
            }
            let key = member.key()?;
            let source = Source {
                groups: path.iter().map(|g| g.id.clone()).collect(),
                member_id: match &member.target {
                    Target::Folder { member_id, .. } | Target::Url { member_id, .. } => {
                        Some(member_id.clone())
                    }
                    _ => None,
                },
                admin: member.launch_as_admin,
            };
            if let Some(first) = leaves.iter_mut().find(|l| l.key == key) {
                let rule = &first.member.running_rule;
                if rule.kind != member.running_rule.kind || rule.path != member.running_rule.path {
                    let from = first
                        .sources
                        .first()
                        .and_then(|s| s.groups.last())
                        .and_then(|id| self.find(id))
                        .map_or("", |g| &g.name);
                    return Err(invalid(format!(
                        "「{}」中「{}」与「{}」的检测规则冲突，请先统一",
                        path[0].name, from, group.name
                    )));
                }
                first.member.launch_as_admin |= member.launch_as_admin;
                first.sources.push(source);
            } else {
                leaves.push(Leaf {
                    key,
                    member: member.clone(),
                    sources: vec![source],
                });
            }
        }
        path.pop();
        Ok(())
    }

    pub fn deletion_preview(&self, id: &str) -> Result<String> {
        let target = self.find(id).ok_or_else(|| invalid("组合已删除"))?;
        let mut direct = Vec::new();
        let mut indirect = Vec::new();
        let mut blocked = Vec::new();
        for group in &self.groups {
            if group.members.iter().any(|m| m.reference() == Some(id)) {
                direct.push(group.name.as_str());
                if group.members.len() <= 2 {
                    blocked.push(group.name.as_str());
                }
            } else if group
                .members
                .iter()
                .filter_map(Member::reference)
                .filter_map(|child| self.find(child))
                .any(|child| child.members.iter().any(|m| m.reference() == Some(id)))
            {
                indirect.push(group.name.as_str());
            }
        }
        if !blocked.is_empty() {
            return Err(invalid(format!(
                "删除「{}」后「{}」不足两项，请先补齐成员",
                target.name,
                blocked.join("、")
            )));
        }
        let mut message = if self.is_pinned(id) {
            "将同时取消固定。"
        } else {
            "此组合未固定。"
        }
        .to_owned();
        if !direct.is_empty() {
            message.push_str(&format!("将移除 {} 中的引用。", direct.join("、")));
        }
        if !indirect.is_empty() {
            message.push_str(&format!("间接影响 {}。", indirect.join("、")));
        }
        message.push_str("保留应用文件和工作台设置。");
        Ok(message)
    }
}

#[test]
fn nested_layouts_never_participate_in_expansion_or_admin_merge() {
    use super::layout_tests::{app, child, group, layout};
    use crate::core::group_layout::{EligibilityReason::ContainsSubGroup, LayoutMode::*};

    let mut admin = app("editor");
    admin.launch_as_admin = true;
    let mut groups = Collection::default()
        .with_group(group("leaf", vec![admin, app("browser")]))
        .unwrap()
        .with_group(group("mid", vec![child("leaf"), app("terminal")]))
        .unwrap()
        .with_group(group("root", vec![app("editor"), child("mid")]))
        .unwrap();
    let before = groups.plan("group:root").unwrap();
    assert_eq!(before.len(), 3);
    assert!(before[0].member.launch_as_admin);
    assert_eq!(before[0].sources.len(), 2);
    assert!(!before[0].sources[0].admin);
    assert!(before[0].sources[1].admin);

    // Bypass save normalization to model externally enabled nested groups.
    groups.version = 3;
    groups.groups[0].layout = Some(layout(&["browser"]));
    groups.groups[1].layout = Some(layout(&["terminal"]));
    groups.groups[2].layout = Some(layout(&["editor"]));
    let groups = Collection::decode(&serde_json::to_vec(&groups).unwrap()).unwrap();
    assert_eq!(groups.plan("group:root").unwrap(), before);
    for raw in &groups.groups[1..] {
        assert!(raw.layout.as_ref().unwrap().enabled);
        for mode in [Capture, RestoreOnly, FullLaunch, Retry, ForceLaunch] {
            assert_eq!(layout_eligibility(raw, mode), Err(ContainsSubGroup));
        }
    }
    assert_eq!(layout_eligibility(&groups.groups[0], FullLaunch), Ok(()));
}
