//! The only privileged operations. The immutable plan is committed before
//! consent. Later messages can narrow the operation, never supply a program.
use super::*;
use crate::core::group_layout::WindowLayout;
use crate::platform::windows::processes;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::platform::windows) enum Kind {
    Capture,
    Only,
    Full,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::platform::windows) struct Image {
    pub path: PathBuf,
    pub identity: FileIdentity,
    pub restricted: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::platform::windows) struct Plan {
    pub kind: Kind,
    pub images: BTreeMap<String, Image>,
    pub layout: Option<WindowLayout>,
    pub launches: BTreeMap<String, elevation::Target>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::platform::windows) enum Step {
    Capture,
    Submit,
    Position(BTreeSet<String>),
    Order(restore::Claims),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::platform::windows) enum Reply {
    Ready,
    Captured(Capture),
    Submitted(Vec<(String, bool)>),
    Positioned(restore::Report),
    Ordered(restore::Report),
}

#[derive(PartialEq, Eq)]
enum Next {
    Capture,
    Submit,
    Position,
    Order,
    Done,
}

pub(in crate::platform::windows) struct Broker {
    group: Group,
    items: BTreeMap<String, AppItem>,
    images: BTreeMap<String, FileIdentity>,
    restricted: BTreeSet<String>,
    launches: BTreeMap<String, elevation::Target>,
    _files: Vec<File>,
    before: Baseline,
    submitted: BTreeMap<String, Launch>,
    claims: restore::Claims,
    full: bool,
    next: Next,
}

type Result<T> = std::result::Result<T, Failure>;

fn pin(path: &std::path::Path, expected: FileIdentity) -> Result<File> {
    if !elevation::filesystem_path(path)
        || !elevation::unchanged_path(path, true)
        || !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        || crate::core::launch_groups::generic_host(&path.to_string_lossy())
    {
        return Err(Failure::InvalidRequest);
    }
    let (actual, file) =
        processes::protect_launch_image(path).map_err(|_| Failure::InvalidRequest)?;
    if actual != expected {
        return Err(Failure::InvalidRequest);
    }
    Ok(file)
}

impl Broker {
    pub fn new(plan: Plan, sta: &shell::Apartment) -> Result<Self> {
        let Plan {
            kind,
            images,
            layout,
            launches,
        } = plan;
        let invalid = Failure::InvalidRequest;
        let ids: BTreeSet<_> = images.keys().chain(launches.keys()).collect();
        if !(1..=MAX_MEMBERS).contains(&ids.len())
            || ids
                .iter()
                .any(|id| id.trim().is_empty() || id.contains('\0'))
            || (kind != Kind::Full && !launches.is_empty())
            || (kind == Kind::Capture && layout.is_some())
            || (kind == Kind::Only && layout.is_none())
        {
            return Err(invalid);
        }
        let mut files = Vec::new();
        for (id, target) in &launches {
            if images.get(id).is_some_and(|i| !i.restricted)
                || !elevation::valid_target(target)
                || !elevation::unchanged_path(&target.directory, false)
                || target.arguments.encode_utf16().count() >= 32767
            {
                return Err(invalid);
            }
            files.push(pin(&target.path, target.identity)?);
        }
        let mut group = Group {
            layout,
            ..Default::default()
        };
        let mut items = BTreeMap::new();
        let mut verified = BTreeMap::new();
        let mut restricted = BTreeSet::new();
        for (id, image) in images {
            files.push(pin(&image.path, image.identity)?);
            // Never resolve caller-supplied shortcuts or invoke a Shell verb here.
            let path = image.path.to_str().ok_or(invalid)?.to_owned();
            let item = AppItem {
                id: id.clone(),
                exec_path: path.clone(),
                path,
                ..Default::default()
            };
            let member = Member {
                app_id: id.clone(),
                ..Default::default()
            };
            if targets::resolve(&member, &item, sta)
                .map_err(|_| invalid)?
                .image
                != image.identity
            {
                return Err(invalid);
            }
            if image.restricted {
                restricted.insert(id.clone());
            }
            verified.insert(id.clone(), image.identity);
            group.members.push(member);
            items.insert(id, item);
        }
        if restricted.is_empty() && launches.is_empty() {
            return Err(invalid);
        }
        if kind != Kind::Capture && !items.is_empty() {
            let mode = if kind == Kind::Full {
                LayoutMode::FullLaunch
            } else {
                LayoutMode::RestoreOnly
            };
            layout_eligibility(&group, mode).map_err(|_| invalid)?;
            let layout = group.layout.as_ref().ok_or(invalid)?;
            if layout.windows.len() != items.len()
                || !layout.unknown.is_empty()
                || layout.windows.iter().any(|w| !w.unknown.is_empty())
            {
                return Err(invalid);
            }
        } else if group.layout.is_some() {
            return Err(invalid);
        }
        Ok(Self {
            group,
            items,
            images: verified,
            restricted,
            launches,
            _files: files,
            before: Baseline::default(),
            submitted: BTreeMap::new(),
            claims: BTreeMap::new(),
            full: kind == Kind::Full,
            next: match kind {
                Kind::Only => Next::Position,
                Kind::Full => Next::Submit,
                Kind::Capture => Next::Capture,
            },
        })
    }

    pub fn apply(
        &mut self,
        step: Step,
        sta: &shell::Apartment,
        cancel: &Cancellation,
    ) -> Result<Reply> {
        cancel.check().map_err(|_| Failure::Cancelled)?;
        // Fail closed, including when a command fails after partial dispatch.
        let next = std::mem::replace(&mut self.next, Next::Done);
        let lookup = |id: &str| self.items.get(id);
        match (next, step) {
            (Next::Capture, Step::Capture) => {
                let result =
                    capture(&self.group, lookup, sta, &cancel.flag).map_err(|_| Failure::Broker)?;
                Ok(Reply::Captured(result))
            }
            (Next::Submit, Step::Submit) => {
                if self.group.layout.is_some() {
                    self.before =
                        baseline(&self.group, lookup, sta, cancel).map_err(|_| Failure::Broker)?;
                }
                let mut rows = Vec::new();
                for (id, target) in &self.launches {
                    cancel.check().map_err(|_| Failure::Cancelled)?;
                    let child = elevation::spawn_target(target);
                    if let Some(child) = &child {
                        self.submitted.insert(
                            id.clone(),
                            Launch::Submitted {
                                at: Instant::now(),
                                hint: processes::process_hint(child),
                            },
                        );
                    }
                    rows.push((id.clone(), child.is_some()));
                }
                self.next = Next::Position;
                Ok(Reply::Submitted(rows))
            }
            (Next::Position, Step::Position(ids)) => {
                if !ids.is_subset(&self.restricted) {
                    return Err(Failure::InvalidRequest);
                }
                let mut allowed = BTreeMap::new();
                for id in ids {
                    if self.launches.contains_key(&id) && !self.submitted.contains_key(&id) {
                        return Err(Failure::InvalidRequest);
                    }
                    allowed.insert(id.clone(), self.images[&id]);
                    self.submitted.entry(id).or_insert(Launch::AlreadyRunning);
                }
                let mode = if self.full {
                    RestoreMode::Full {
                        before: &self.before,
                        launches: &self.submitted,
                        finished: Instant::now(),
                    }
                } else {
                    RestoreMode::Only
                };
                let result = restore::scoped(
                    &self.group,
                    lookup,
                    sta,
                    mode,
                    cancel,
                    Some(&allowed),
                    restore::Phase::Position(&mut self.claims),
                )
                .map_err(|_| Failure::Broker)?;
                if self
                    .group
                    .layout
                    .as_ref()
                    .is_some_and(|layout| layout.restore_z_order)
                {
                    self.next = Next::Order;
                }
                Ok(Reply::Positioned(result))
            }
            (Next::Order, Step::Order(local)) => {
                if local
                    .keys()
                    .any(|id| self.restricted.contains(id) || !self.images.contains_key(id))
                {
                    return Err(Failure::InvalidRequest);
                }
                self.claims.extend(local);
                let result = restore::scoped(
                    &self.group,
                    lookup,
                    sta,
                    RestoreMode::Only,
                    cancel,
                    Some(&self.images),
                    restore::Phase::Order(&self.claims),
                )
                .map_err(|_| Failure::Broker)?;
                Ok(Reply::Ordered(result))
            }
            _ => Err(Failure::InvalidRequest),
        }
    }
}
