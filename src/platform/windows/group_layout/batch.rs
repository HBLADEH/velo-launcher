//! One-shot layout operations on a caller-owned background STA.
pub(in crate::platform::windows) mod broker;
#[cfg(test)]
mod tests;
use super::super::{
    group_elevation::{self as elevation, Failure},
    group_launch, interaction,
};
use super::*;
use crate::core::group_run::Report;
use broker::{Broker, Image, Kind, Plan, Reply, Step};
use elevation::session::Client;
use std::path::PathBuf;
use std::sync::atomic::AtomicUsize;
use std::time::{Duration, Instant};

/// The caller retains the owner for this synchronous dispatch and all scoped
/// Shell workers. Only original direct groups are accepted.
pub struct Batch<'a> {
    pub group: &'a Group,
    pub items: &'a BTreeMap<String, AppItem>,
    pub apartment: &'a shell::Apartment,
    pub cancel: &'a Cancellation,
    pub owner: isize,
    pub run_id: u64,
}

#[derive(Default)]
pub struct Pending(pub(crate) group_launch::Pending);

/// Owned handoff between STAs. Never transfer an apartment or the Shell owner.
pub(crate) struct Continuation {
    frozen: Frozen,
    session: Session,
    before: Result<Baseline, RestoreError>,
    launches: BTreeMap<String, Launch>,
    finished: Instant,
}

pub struct Authorization {
    pub name: String,
    pub launch: Option<PathBuf>,
    pub window: Option<PathBuf>,
    pub read_only: bool,
}

pub struct Launched {
    pub dispatch: Report,
    pub windows: Result<BTreeMap<String, Outcome>, RestoreError>,
}

struct Frozen {
    images: BTreeMap<String, Image>,
    skipped: BTreeMap<String, Skip>,
}

enum Session {
    Local,
    Remote(Client),
    Denied(Skip),
}

impl Frozen {
    fn allowed(&self, session: &Session) -> BTreeMap<String, FileIdentity> {
        self.images
            .iter()
            .filter(|(_, image)| !image.restricted || matches!(session, Session::Local))
            .map(|(id, image)| (id.clone(), image.identity))
            .collect()
    }

    fn plan(
        &self,
        group: &Group,
        kind: Kind,
        launches: BTreeMap<String, elevation::Target>,
    ) -> Plan {
        let layout = if kind == Kind::Capture {
            None
        } else {
            group.layout.clone().and_then(|mut layout| {
                layout.unknown.clear();
                layout
                    .windows
                    .retain(|w| self.images.contains_key(&w.app_id));
                layout.windows.sort_by_key(|w| w.z_rank);
                for (rank, w) in layout.windows.iter_mut().enumerate() {
                    w.z_rank = rank;
                    w.unknown.clear();
                }
                (!layout.windows.is_empty()).then_some(layout)
            })
        };
        Plan {
            kind,
            images: self.images.clone(),
            layout,
            launches,
        }
    }

    fn requests(
        &self,
        group: &Group,
        kind: Kind,
        launches: &BTreeMap<String, elevation::Target>,
    ) -> Vec<Authorization> {
        group
            .members
            .iter()
            .filter(|m| m.is_app())
            .filter_map(|m| {
                let window = self
                    .images
                    .get(&m.app_id)
                    .filter(|image| image.restricted)
                    .map(|image| image.path.clone());
                let launch = launches.get(&m.app_id).map(|target| target.path.clone());
                (window.is_some() || launch.is_some()).then(|| Authorization {
                    name: m.display_name.clone(),
                    launch,
                    window,
                    read_only: kind == Kind::Capture,
                })
            })
            .collect()
    }
}

impl Batch<'_> {
    fn freeze(&self, mode: LayoutMode) -> Result<Frozen, RestoreError> {
        layout_eligibility(self.group, mode).map_err(RestoreError::Ineligible)?;
        if self.group.members.len() > MAX_MEMBERS {
            return Err(RestoreError::TooManyMembers);
        }
        self.cancel.check()?;
        let mut seen = BTreeSet::new();
        let mut skipped = BTreeMap::new();
        let mut targets = Vec::new();
        for member in &self.group.members {
            self.cancel.check()?;
            if !member.is_app() {
                if member.launch_as_admin {
                    return Err(RestoreError::InvalidGroup);
                }
                continue;
            }
            let id = &member.app_id;
            if !seen.insert(id) {
                return Err(RestoreError::InvalidGroup);
            }
            if mode != LayoutMode::Capture
                && !self
                    .group
                    .layout
                    .as_ref()
                    .is_some_and(|layout| layout.windows.iter().any(|w| w.app_id == *id))
            {
                continue;
            }
            let resolved = self
                .items
                .get(id)
                .ok_or(Skip::EntryUnavailable)
                .and_then(|item| {
                    let target = targets::resolve(member, item, self.apartment)?;
                    let path = member
                        .running_program(item)
                        .and_then(|path| path.canonicalize().ok())
                        .ok_or(Skip::EntryUnavailable)?;
                    Ok((member, target, path))
                });
            match resolved {
                Ok(row) => targets.push(row),
                Err(reason) => {
                    skipped.insert(id.clone(), reason);
                }
            }
        }
        if !current_input_desktop() {
            return Err(RestoreError::DesktopUnavailable);
        }
        let scope = ProcessScope::current().ok_or(RestoreError::DesktopUnavailable)?;
        let read = || {
            self.cancel.check()?;
            let sample = probe::sample(
                targets.iter().map(|(_, target, _)| target),
                &scope,
                &self.cancel.flag,
            );
            self.cancel.check()?;
            sample.ok_or(RestoreError::DesktopUnavailable)
        };
        let mut sample = read()?;
        if mode == LayoutMode::FullLaunch {
            // Share one grace period across the batch, before consent or any
            // dispatch. A timeout never authorizes launching over a live process.
            let mut watches = BTreeMap::new();
            for (member, target, _) in &targets {
                if !member.launch_as_admin
                    && let Some(watch) = probe::ExitWatch::new(&sample[&target.image])
                {
                    watches.insert(target.image, watch);
                }
            }
            const BACKGROUND_LIMIT_MS: u64 = 3000;
            let start = Instant::now();
            for ms in [
                120,
                400,
                900,
                1700,
                BACKGROUND_LIMIT_MS,
                4500,
                6000,
                8000,
                10000,
            ] {
                watches
                    .retain(|image, watch| watch.pending(&sample[image], ms > BACKGROUND_LIMIT_MS));
                if watches.is_empty() {
                    break;
                }
                self.cancel.wait(start + Duration::from_millis(ms))?;
                if !current_input_desktop() {
                    return Err(RestoreError::DesktopUnavailable);
                }
                sample = read()?;
            }
        }
        let mut images = BTreeMap::new();
        let mut elevated_images = BTreeSet::new();
        for (member, target, path) in targets {
            let restricted = member.launch_as_admin
                || sample[&target.image].candidates().err() == Some(Skip::ElevationRequired);
            if restricted {
                elevated_images.insert(target.image);
            }
            images.insert(
                member.app_id.clone(),
                Image {
                    identity: target.image,
                    path,
                    restricted,
                },
            );
        }
        // Never split aliases between two independent claim sets.
        for image in images.values_mut() {
            image.restricted = elevated_images.contains(&image.identity);
        }
        Ok(Frozen { images, skipped })
    }

    fn authorize(
        &self,
        frozen: &Frozen,
        kind: Kind,
        launches: BTreeMap<String, elevation::Target>,
        calls: &AtomicUsize,
        confirm: impl FnOnce(&[Authorization]) -> bool,
        ready: impl FnOnce(),
    ) -> Result<(Session, Vec<(String, bool)>), Failure> {
        let requests = frozen.requests(self.group, kind, &launches);
        if requests.is_empty() {
            return Ok((Session::Local, Vec::new()));
        }
        if self.cancel.check().is_err() || !confirm(&requests) || self.cancel.check().is_err() {
            return Err(Failure::Cancelled);
        }
        let plan = frozen.plan(self.group, kind, launches);
        let (session, reply) = if interaction::elevated() {
            ready();
            let result = if kind == Kind::Full {
                Some(Broker::new(plan, self.apartment)?.apply(
                    Step::Submit,
                    self.apartment,
                    self.cancel,
                )?)
            } else {
                None
            };
            (Session::Local, result)
        } else {
            let mut client = Client::start(
                self.apartment,
                self.owner,
                calls,
                self.run_id,
                plan,
                self.cancel,
            )?;
            ready();
            let result = if kind == Kind::Full {
                client.send(Step::Submit, self.cancel)?;
                Some(client.receive(self.cancel)?)
            } else {
                None
            };
            (Session::Remote(client), result)
        };
        match reply {
            None => Ok((session, Vec::new())),
            Some(Reply::Submitted(rows)) => Ok((session, rows)),
            _ => Err(Failure::Broker),
        }
    }

    fn read_session(
        &self,
        frozen: &Frozen,
        kind: Kind,
        confirm: impl FnOnce(&[Authorization]) -> bool,
    ) -> Session {
        match self.authorize(
            frozen,
            kind,
            BTreeMap::new(),
            &AtomicUsize::new(0),
            confirm,
            || {},
        ) {
            Ok((session, _)) => session,
            Err(e) => denied(e),
        }
    }

    pub fn capture(
        &self,
        confirm: impl FnOnce(&[Authorization]) -> bool,
    ) -> Result<Capture, CaptureError> {
        let frozen = self.freeze(LayoutMode::Capture).map_err(|err| match err {
            RestoreError::Ineligible(reason) => CaptureError::Ineligible(reason),
            RestoreError::Cancelled => CaptureError::Cancelled,
            RestoreError::TooManyMembers => CaptureError::TooManyMembers,
            RestoreError::InvalidGroup => CaptureError::InvalidGroup,
            _ => CaptureError::DesktopUnavailable,
        })?;
        let mut session = self.read_session(&frozen, Kind::Capture, confirm);
        if let Session::Remote(client) = &mut session {
            // A single read-only sample preserves a common Z rank across both levels.
            let reply = client
                .send(Step::Capture, self.cancel)
                .and_then(|_| client.receive(self.cancel));
            if self.cancel.check().is_err() {
                return Err(CaptureError::Cancelled);
            }
            if let Ok(Reply::Captured(mut result)) = reply {
                result.skipped.extend(frozen.skipped);
                return Ok(result);
            }
            session = Session::Denied(Skip::SessionLost);
        }
        let allowed = frozen.allowed(&session);
        let mut result = super::capture(
            self.group,
            |id| {
                allowed
                    .contains_key(id)
                    .then(|| self.items.get(id))
                    .flatten()
            },
            self.apartment,
            &self.cancel.flag,
        )?;
        result.skipped.extend(frozen.skipped);
        if let Session::Denied(reason) = session {
            for (id, image) in frozen.images {
                if image.restricted {
                    result.skipped.insert(id, reason);
                }
            }
        }
        Ok(result)
    }

    pub fn restore_only(
        &self,
        confirm: impl FnOnce(&[Authorization]) -> bool,
    ) -> Result<BTreeMap<String, Outcome>, RestoreError> {
        let frozen = self.freeze(LayoutMode::RestoreOnly)?;
        let session = self.read_session(&frozen, Kind::Only, confirm);
        self.position(frozen, session, RestoreMode::Only)
    }

    pub fn launch(
        &self,
        pending: &Pending,
        confirm: impl FnOnce(&[Authorization]) -> bool,
        progress: impl Fn(Report) + Sync,
        dispatched: impl FnOnce(&Report),
    ) -> Result<Launched, RestoreError> {
        let (dispatch, next) = self.dispatch(pending, confirm, progress)?;
        dispatched(&dispatch);
        let windows = self.resume(next);
        Ok(Launched { dispatch, windows })
    }

    pub(crate) fn dispatch(
        &self,
        pending: &Pending,
        confirm: impl FnOnce(&[Authorization]) -> bool,
        progress: impl Fn(Report) + Sync,
    ) -> Result<(Report, Continuation), RestoreError> {
        let frozen = self.freeze(LayoutMode::FullLaunch)?;
        let mut session = Session::Local;
        let mut before = None;
        let (dispatch, launches) =
            group_launch::layout::dispatch(self, &pending.0, progress, |targets, calls| {
                // Consent can outlive an existing window. Sample only after
                // runas returns and before either side starts submitting.
                let sample = || {
                    baseline(
                        self.group,
                        |id| self.items.get(id),
                        self.apartment,
                        self.cancel,
                    )
                };
                let authorization =
                    self.authorize(&frozen, Kind::Full, targets, calls, confirm, || {
                        before = Some(sample())
                    });
                before.get_or_insert_with(sample);
                match authorization {
                    Ok((active, rows)) => {
                        session = active;
                        Ok(rows)
                    }
                    Err(e) => {
                        session = denied(e);
                        Err(e)
                    }
                }
            });
        Ok((
            dispatch,
            Continuation {
                frozen,
                session,
                before: before.unwrap_or(Err(RestoreError::Cancelled)),
                launches,
                finished: Instant::now(),
            },
        ))
    }

    pub(crate) fn resume(&self, next: Continuation) -> Result<restore::Report, RestoreError> {
        let before = next.before?;
        self.position(
            next.frozen,
            next.session,
            RestoreMode::Full {
                before: &before,
                launches: &next.launches,
                finished: next.finished,
            },
        )
    }
}

fn denied(e: Failure) -> Session {
    Session::Denied(if e == Failure::Cancelled {
        Skip::ElevationSkipped
    } else {
        Skip::SessionLost
    })
}

impl Batch<'_> {
    fn position(
        &self,
        frozen: Frozen,
        mut session: Session,
        mode: RestoreMode<'_>,
    ) -> Result<restore::Report, RestoreError> {
        self.cancel.check()?;
        let eligible = |id: &String| match mode {
            RestoreMode::Only => true,
            RestoreMode::Full { launches, .. } => launches.contains_key(id),
        };
        let mut report: restore::Report = frozen
            .skipped
            .iter()
            .filter(|(id, _)| eligible(id))
            .map(|(id, &skip)| (id.clone(), Outcome::Skipped(skip)))
            .collect();
        let remote: BTreeSet<_> = frozen
            .images
            .iter()
            .filter(|(id, image)| image.restricted && eligible(id))
            .map(|(id, _)| id.clone())
            .collect();
        let allowed = frozen.allowed(&session);
        let sort = self
            .group
            .layout
            .as_ref()
            .is_some_and(|l| l.restore_z_order);
        let mut claims = restore::Claims::new();
        let mut phase = restore::Phase::Complete;
        if !remote.is_empty()
            && let Session::Remote(client) = &mut session
        {
            if client
                .send(Step::Position(remote.clone()), self.cancel)
                .is_err()
            {
                session = Session::Denied(Skip::SessionLost);
            } else if sort {
                phase = restore::Phase::Position(&mut claims);
            }
        }
        let local = restore::scoped(
            self.group,
            |id| self.items.get(id),
            self.apartment,
            mode,
            self.cancel,
            Some(&allowed),
            phase,
        )?;
        report.extend(local);
        self.cancel.check()?;
        if remote.is_empty() {
            return Ok(report);
        }
        match session {
            Session::Local => (),
            Session::Denied(reason) => {
                for id in remote {
                    report.insert(id, Outcome::Skipped(reason));
                }
            }
            Session::Remote(mut client) => {
                let positioned = client.receive(self.cancel);
                let complete = matches!(&positioned, Ok(Reply::Positioned(rows)) if rows.keys().eq(remote.iter()));
                if let Ok(Reply::Positioned(mut rows)) = positioned {
                    for id in remote {
                        report.insert(
                            id.clone(),
                            rows.remove(&id)
                                .unwrap_or(Outcome::Skipped(Skip::SessionLost)),
                        );
                    }
                } else {
                    for id in remote {
                        report.insert(id, Outcome::Skipped(Skip::SessionLost));
                    }
                }
                if sort {
                    let ordered = if complete {
                        client
                            .send(Step::Order(claims), self.cancel)
                            .and_then(|_| client.receive(self.cancel))
                    } else {
                        Err(Failure::Broker)
                    };
                    for (id, outcome) in &mut report {
                        if matches!(outcome, Outcome::Restored | Outcome::MonitorFallback) {
                            match &ordered {
                                Ok(Reply::Ordered(rows))
                                    if rows.get(id) == Some(&Outcome::Restored) => {}
                                _ => *outcome = Outcome::PartialRestore,
                            }
                        }
                    }
                }
            }
        }
        self.cancel.check()?;
        Ok(report)
    }
}
