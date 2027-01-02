//! Window operations run at the caller's integrity level. No Shell dispatch here.
use super::{events::Pump, targets::Target, *};
use crate::core::group_layout::*;
use std::time::{Duration, Instant};
mod order;

#[derive(Default)]
pub struct Baseline {
    windows: BTreeMap<FileIdentity, Vec<WindowKey>>,
}

pub enum Launch {
    Submitted {
        at: Instant,
        hint: Option<ProcessHint>,
    },
    AlreadyRunning,
}

#[derive(Clone, Copy)]
pub enum RestoreMode<'a> {
    Only,
    /// Only include successfully submitted and already-running members.
    Full {
        before: &'a Baseline,
        launches: &'a BTreeMap<String, Launch>,
        finished: Instant,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum RestoreError {
    InvalidGroup,
    Ineligible(EligibilityReason),
    TooManyMembers,
    DesktopUnavailable,
    DisplaysUnavailable,
    HookUnavailable,
    WaitFailed,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Outcome {
    Restored,
    MonitorFallback,
    PartialRestore,
    Skipped(Skip),
    ExistingDisabled,
    UserMoved,
    Timeout,
    WriteFailed,
}

pub(super) type Report = BTreeMap<String, Outcome>;
pub(super) type Claims = BTreeMap<String, [u8; 32]>;

// Only compare these fingerprints to independently enumerated candidates.
// The protocol contains no usable HWND or insertion anchor.
fn fingerprint(c: Candidate) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let key = c.key();
    Sha256::new()
        .chain_update(key.handle.to_le_bytes())
        .chain_update(key.thread.to_le_bytes())
        .chain_update(key.process.pid.to_le_bytes())
        .chain_update(key.process.born.to_le_bytes())
        .chain_update(c.image().volume.to_le_bytes())
        .chain_update(c.image().index)
        .finalize()
        .into()
}

pub(super) enum Phase<'a> {
    Complete,
    Position(&'a mut Claims),
    Order(&'a Claims),
}

fn eligible(group: &Group, mode: LayoutMode) -> Result<&WindowLayout, RestoreError> {
    layout_eligibility(group, mode).map_err(RestoreError::Ineligible)?;
    if group.members.len() > MAX_MEMBERS {
        return Err(RestoreError::TooManyMembers);
    }
    group
        .layout
        .as_ref()
        .ok_or(RestoreError::Ineligible(EligibilityReason::NoLayout))
}

fn scope() -> Result<ProcessScope, RestoreError> {
    if !current_input_desktop() {
        return Err(RestoreError::DesktopUnavailable);
    }
    ProcessScope::current().ok_or(RestoreError::DesktopUnavailable)
}

fn sample<'a>(
    targets: impl Iterator<Item = &'a Target>,
    scope: &ProcessScope,
    cancel: &Cancellation,
) -> Result<BTreeMap<FileIdentity, probe::Evidence>, RestoreError> {
    cancel.check()?;
    let images = probe::sample(targets, scope, &cancel.flag);
    cancel.check()?;
    images.ok_or(RestoreError::DesktopUnavailable)
}

/// Take before the first submission. Absence of evidence is distinct from an empty baseline.
pub fn baseline<'a>(
    group: &Group,
    lookup: impl Fn(&str) -> Option<&'a AppItem>,
    apartment: &shell::Apartment,
    cancel: &Cancellation,
) -> Result<Baseline, RestoreError> {
    let layout = eligible(group, LayoutMode::FullLaunch)?;
    let mut targets = Vec::new();
    for m in &group.members {
        cancel.check()?;
        if m.is_app()
            && layout.windows.iter().any(|w| w.app_id == m.app_id)
            && let Some(item) = lookup(&m.app_id)
            && let Ok(target) = targets::resolve(m, item, apartment)
        {
            targets.push(target);
        }
    }
    let images = sample(targets.iter(), &scope()?, cancel)?;
    let mut before = Baseline::default();
    for (image, evidence) in images {
        if let Ok(windows) = evidence.candidates() {
            before
                .windows
                .insert(image, windows.iter().map(|c| c.key()).collect());
        }
    }
    Ok(before)
}

struct Job<'a> {
    index: usize,
    member: &'a Member,
    item: &'a AppItem,
    record: &'a WindowPlacementRecord,
    target: Target,
    dest: Destination,
    deadline: Instant,
    submitted: Option<Submission<'a>>,
    allow_existing: bool,
    claim: Option<Candidate>,
    motion: Motion,
    normal: Option<placement::NormalFrame>,
    maximizing: Option<placement::Pending>,
    outcome: Option<Outcome>,
    last_missing: Option<Outcome>,
}

#[derive(Clone, Copy, Default)]
struct Submission<'a> {
    before: Option<&'a [WindowKey]>,
    hint: Option<ProcessHint>,
}

impl Job<'_> {
    fn select(&mut self, evidence: &probe::Evidence, now: Instant) -> Result<(), Outcome> {
        let candidates = evidence.candidates().map_err(Outcome::Skipped)?;
        let keys: Vec<_> = candidates.iter().map(|c| c.key()).collect();
        let Submission { before, hint } = self.submitted.unwrap_or_default();
        let choice = choose(
            &keys,
            before,
            hint,
            self.allow_existing,
            self.claim.map(Candidate::key),
            self.deadline.saturating_duration_since(now),
        );
        let missing = match choice {
            Selection::Pending => return Ok(()),
            Selection::Claim(key) => {
                // Retain the original identity (including integrity level) for
                // command-time verification, regardless of later Z-order samples.
                if self.claim.is_none() {
                    self.claim = candidates.iter().copied().find(|c| c.key() == key);
                }
                self.last_missing = None;
                return Ok(());
            }
            Selection::Missing => {
                Outcome::Skipped(evidence.unique().err().unwrap_or(Skip::Unverified))
            }
            Selection::Existing => Outcome::ExistingDisabled,
            Selection::Ambiguous => return Err(Outcome::Skipped(Skip::MultipleCandidates)),
            Selection::Invalidated => return Err(Outcome::Skipped(Skip::Unverified)),
        };
        if self.submitted.is_none() {
            return Err(missing);
        }
        self.last_missing = Some(missing);
        Ok(())
    }

    fn expired(&self) -> Outcome {
        if self.maximizing.is_some() {
            // An unacknowledged write must not authorize any Z-order changes.
            return Outcome::Timeout;
        }
        if self.motion.wrote() {
            return Outcome::PartialRestore;
        }
        match self.last_missing {
            Some(
                o @ (Outcome::ExistingDisabled | Outcome::Skipped(Skip::RunningWithoutWindow)),
            ) => o,
            _ => Outcome::Timeout,
        }
    }

    fn placed(&self) -> bool {
        matches!(
            self.outcome,
            Some(Outcome::Restored | Outcome::MonitorFallback | Outcome::PartialRestore)
        )
    }
}

struct Worker<'a> {
    pump: Pump<'a>,
    scope: ProcessScope,
    apartment: &'a shell::Apartment,
    desktop: Desktop,
    end: Instant,
}

impl Worker<'_> {
    fn verify(&self, job: &Job, c: Candidate) -> Result<(), Outcome> {
        if self.pump.dragged(c) {
            return Err(Outcome::UserMoved);
        }
        if !current_input_desktop()
            || targets::resolve(job.member, job.item, self.apartment)
                .map_err(Outcome::Skipped)?
                .image
                != c.image()
        {
            return Err(Outcome::Skipped(Skip::Unverified));
        }
        c.verify(&self.scope).map_err(Outcome::Skipped)
    }

    fn advance(&self, job: &mut Job) -> Result<(), RestoreError> {
        let Some(c) = job.claim else {
            return Ok(());
        };
        if let Some(pending) = &job.maximizing {
            if self.pump.dragged(c) {
                job.maximizing = None;
                job.outcome = Some(Outcome::UserMoved);
                return Ok(());
            }
            let Some(result) = pending.result() else {
                return Ok(());
            };
            job.maximizing = None;
            if let Err(reason) = result {
                job.outcome = Some(reason);
                return Ok(());
            }
        }
        let screens = &self.desktop.screens;
        let frame = placement::sample(c, screens, job.normal);
        self.pump.drain()?;
        let step = job.motion.observe(
            Observation {
                frame,
                dragged: self.pump.dragged(c),
                cancelled: self.pump.cancel.flag.load(Ordering::Acquire),
                remaining: job.deadline.saturating_duration_since(Instant::now()),
            },
            job.dest,
            job.record.show,
            screens[job.dest.monitor].work_px,
        );
        job.outcome = match step {
            Step::Wait => None,
            Step::Cancelled => return Err(RestoreError::Cancelled),
            Step::UserMoved => Some(Outcome::UserMoved),
            Step::Timeout => Some(job.expired()),
            Step::PartialRestore => Some(Outcome::PartialRestore),
            Step::Restored => Some(if job.dest.fallback {
                Outcome::MonitorFallback
            } else {
                Outcome::Restored
            }),
            Step::Write(target, show) => {
                if let Err(o) = self.verify(job, c) {
                    job.outcome = Some(o);
                    return Ok(());
                }
                self.pump.drain()?;
                if self.pump.dragged(c) {
                    Some(Outcome::UserMoved)
                } else if Instant::now() >= job.deadline {
                    Some(Outcome::Timeout)
                } else {
                    let command = frame
                        .and_then(|f| {
                            placement::prepare(c, screens, f, target, show, &mut job.normal)
                        })
                        .ok_or(Outcome::WriteFailed);
                    match command.and_then(|cmd| cmd.submit(c, self.pump.cancel, job.deadline)) {
                        Ok(pending) => {
                            job.maximizing = pending;
                            None
                        }
                        Err(reason) => Some(reason),
                    }
                }
            }
        };
        Ok(())
    }

    fn run(
        &mut self,
        jobs: &mut [Job],
        layout: &WindowLayout,
        phase: Phase<'_>,
    ) -> Result<(), RestoreError> {
        if let Phase::Order(claims) = phase {
            let images = sample(
                jobs.iter().map(|j| &j.target),
                &self.scope,
                self.pump.cancel,
            )?;
            for job in jobs.iter_mut() {
                let expected = claims.get(&job.record.app_id);
                job.claim = images[&job.target.image]
                    .unique()
                    .ok()
                    .filter(|c| Some(&fingerprint(*c)) == expected);
                job.outcome = Some(if job.claim.is_some() {
                    Outcome::Restored
                } else {
                    Outcome::Skipped(Skip::Unverified)
                });
            }
            let contested = conflicts(jobs.iter().filter_map(|j| j.claim.as_ref()));
            for job in jobs.iter_mut() {
                if job
                    .claim
                    .is_some_and(|c| contested.contains(&c.key().handle))
                {
                    job.outcome = Some(Outcome::Skipped(Skip::ConflictingClaims));
                }
            }
            return self.finish(jobs, true);
        }
        loop {
            self.pump.drain()?;
            let tick = Instant::now();
            for job in jobs
                .iter_mut()
                .filter(|j| j.outcome.is_none() && tick >= j.deadline)
            {
                job.outcome = Some(job.expired());
            }
            if jobs.iter().all(|j| j.outcome.is_some()) {
                break;
            }
            let images = sample(
                jobs.iter().map(|j| &j.target),
                &self.scope,
                self.pump.cancel,
            )?;
            let screens = displays::monitors().ok_or(RestoreError::DisplaysUnavailable)?;
            if self
                .desktop
                .refresh(screens)
                .ok_or(RestoreError::DisplaysUnavailable)?
            {
                let mapped = layout
                    .destinations(&self.desktop.screens)
                    .ok_or(RestoreError::DisplaysUnavailable)?;
                for job in jobs.iter_mut() {
                    if job.outcome.is_none() || job.placed() {
                        // A pending maximize must finish before remapping triggers another write.
                        job.dest = mapped[job.index];
                        job.motion = Motion::default();
                        job.normal = None;
                        job.outcome = None;
                    }
                }
                continue;
            }
            for job in jobs.iter_mut().filter(|j| j.outcome.is_none()) {
                if let Err(o) = job.select(&images[&job.target.image], tick) {
                    job.outcome = Some(o);
                }
            }
            let contested = conflicts(jobs.iter().filter_map(|j| j.claim.as_ref()));
            // Two aliases can have different submission times. Do not let the
            // first one move an old window while its peer still awaits a new one.
            let pending_images: BTreeSet<_> = jobs
                .iter()
                .filter(|j| j.outcome.is_none() && j.claim.is_none() && j.allow_existing)
                .map(|j| j.target.image)
                .collect();
            for job in jobs.iter_mut() {
                if job
                    .claim
                    .is_some_and(|c| contested.contains(&c.key().handle))
                {
                    job.outcome = Some(Outcome::Skipped(Skip::ConflictingClaims));
                } else if job.outcome.is_none() && !pending_images.contains(&job.target.image) {
                    self.advance(job)?;
                }
                if job.outcome.is_some() {
                    job.maximizing = None;
                }
            }
            let Some(next) = jobs
                .iter()
                .filter(|j| j.outcome.is_none())
                .map(|j| j.deadline)
                .min()
            else {
                break;
            };
            self.pump.wait(next.min(tick + TICK))?;
        }
        self.finish(
            jobs,
            layout.restore_z_order && matches!(phase, Phase::Complete),
        )?;
        if let Phase::Position(claims) = phase {
            for job in jobs.iter().filter(|job| job.placed()) {
                if let Some(c) = job.claim {
                    claims.insert(job.record.app_id.clone(), fingerprint(c));
                }
            }
        }
        Ok(())
    }
}

pub fn restore<'a>(
    group: &Group,
    lookup: impl Fn(&str) -> Option<&'a AppItem>,
    apartment: &shell::Apartment,
    mode: RestoreMode<'_>,
    cancel: &Cancellation,
) -> Result<Report, RestoreError> {
    scoped(
        group,
        lookup,
        apartment,
        mode,
        cancel,
        None,
        Phase::Complete,
    )
}

pub(super) fn scoped<'a>(
    group: &Group,
    lookup: impl Fn(&str) -> Option<&'a AppItem>,
    apartment: &shell::Apartment,
    mode: RestoreMode<'_>,
    cancel: &Cancellation,
    allowed: Option<&BTreeMap<String, FileIdentity>>,
    phase: Phase<'_>,
) -> Result<Report, RestoreError> {
    let (kind, end) = match mode {
        RestoreMode::Only => (
            LayoutMode::RestoreOnly,
            Instant::now() + Duration::from_secs(3),
        ),
        RestoreMode::Full { finished, .. } => (LayoutMode::FullLaunch, finished + LIMIT),
    };
    let layout = eligible(group, kind)?;
    let mut report = Report::new();
    cancel.check()?;
    let _pixels = PhysicalPixels::enter().ok_or(RestoreError::DesktopUnavailable)?;
    let desktop = Desktop::new(displays::monitors().ok_or(RestoreError::DisplaysUnavailable)?);
    let mapped = layout
        .destinations(&desktop.screens)
        .ok_or(RestoreError::DisplaysUnavailable)?;
    let mut jobs = Vec::new();
    for (i, record) in layout.windows.iter().enumerate() {
        cancel.check()?;
        let id = &record.app_id;
        if allowed.is_some_and(|map| !map.contains_key(id))
            || matches!(&phase, Phase::Order(claims) if !claims.contains_key(id))
        {
            continue;
        }
        let (deadline, submitted, allow_existing) = match mode {
            RestoreMode::Only => (end, None, true),
            RestoreMode::Full {
                before, launches, ..
            } => match launches.get(id) {
                None => continue,
                Some(Launch::AlreadyRunning) if !layout.move_existing => {
                    report.insert(id.clone(), Outcome::ExistingDisabled);
                    continue;
                }
                Some(Launch::AlreadyRunning) => (end, None, true),
                Some(Launch::Submitted { at, hint }) => (
                    (*at + LIMIT).min(end),
                    Some((before, *hint)),
                    layout.move_existing,
                ),
            },
        };
        let Some(member) = group.members.iter().find(|m| m.is_app() && m.app_id == *id) else {
            continue;
        };
        let resolved = lookup(id).ok_or(Skip::EntryUnavailable).and_then(|item| {
            targets::resolve(member, item, apartment).map(|target| (item, target))
        });
        let (item, target) = match resolved {
            Ok((_, ref target)) if allowed.is_some_and(|map| map[id] != target.image) => {
                report.insert(id.clone(), Outcome::Skipped(Skip::Unverified));
                continue;
            }
            Ok(pair) => pair,
            Err(reason) => {
                report.insert(id.clone(), Outcome::Skipped(reason));
                continue;
            }
        };
        jobs.push(Job {
            index: i,
            member,
            item,
            record,
            dest: mapped[i],
            deadline,
            submitted: submitted.map(|(before, hint)| Submission {
                before: before.windows.get(&target.image).map(Vec::as_slice),
                hint,
            }),
            target,
            allow_existing,
            claim: None,
            motion: Motion::default(),
            normal: None,
            maximizing: None,
            outcome: None,
            last_missing: None,
        });
    }
    if jobs.is_empty() {
        return Ok(report);
    }
    let mut worker = Worker {
        pump: Pump::install(cancel)?,
        scope: scope()?,
        apartment,
        desktop,
        end,
    };
    worker.run(&mut jobs, layout, phase)?;
    for job in jobs {
        report.insert(
            job.record.app_id.clone(),
            job.outcome.unwrap_or(Outcome::Timeout),
        );
    }
    Ok(report)
}
