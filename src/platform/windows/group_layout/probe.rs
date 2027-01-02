//! A single process and Z-order sample for all members, including hard links.
use std::collections::BTreeMap;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};

use super::super::{
    processes::{self, AppProcess, ProcessScope},
    window_probe,
    workspace::Foreground,
};
use super::{FileIdentity, Skip, targets::Target};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Identity {
    image: FileIdentity,
    born: u64,
    level: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Candidate {
    pub window: Foreground,
    identity: Identity,
    pub order: usize,
}

fn failure(error: io::Error) -> Skip {
    match error.kind() {
        io::ErrorKind::PermissionDenied => Skip::ElevationRequired,
        _ => Skip::Unverified,
    }
}

// Call only after matching the image. A same-name process alone cannot justify elevation.
fn identity(
    scope: &ProcessScope,
    pid: u32,
    process: &AppProcess,
    image: FileIdentity,
) -> io::Result<Option<Identity>> {
    let Some(level) = scope.level(pid, process)? else {
        return Ok(None);
    };
    Ok(Some(Identity {
        image,
        born: process.checked_born()?,
        level,
    }))
}

impl Candidate {
    pub fn key(self) -> crate::core::group_layout::WindowKey {
        use crate::core::group_layout::{ProcessHint, WindowKey};
        WindowKey {
            handle: self.window.hwnd() as usize,
            thread: self.window.thread(),
            process: ProcessHint {
                pid: self.window.process(),
                born: self.identity.born,
            },
        }
    }

    pub fn image(&self) -> FileIdentity {
        self.identity.image
    }

    pub fn verify(&self, scope: &ProcessScope) -> Result<(), Skip> {
        if !self.window.exists() {
            return Err(Skip::Unverified);
        }
        let pid = self.window.process();
        let process = AppProcess::open(pid).map_err(failure)?;
        let image = process.image_identity().map_err(failure)?;
        if image != self.identity.image {
            return Err(Skip::Unverified);
        }
        let current = identity(scope, pid, &process, image).map_err(failure)?;
        if !self.matches(current, Foreground::identify(self.window.hwnd()))
            || window_probe::eligible(self.window) != Some(true)
            || !self.window.exists()
        {
            return Err(Skip::Unverified);
        }
        Ok(())
    }

    fn matches(&self, current: Option<Identity>, window: Option<Foreground>) -> bool {
        current == Some(self.identity) && window == Some(self.window)
    }
}

#[derive(Default)]
pub(super) struct Evidence {
    running: usize,
    higher_integrity: bool,
    blocked: Option<Skip>,
    windows: Vec<Candidate>,
}

impl Evidence {
    // A process can lose its main window and even deny queries during teardown.
    // A verified higher integrity level, unlike a failed query, is conclusive.
    pub(super) fn may_be_exiting(&self) -> bool {
        self.windows.is_empty()
            && !self.higher_integrity
            && (self.running > 0 || self.blocked.is_some())
    }

    pub fn candidates(&self) -> Result<&[Candidate], Skip> {
        match self.blocked {
            Some(reason) => Err(reason),
            None => Ok(&self.windows),
        }
    }

    fn block(&mut self, reason: Skip) {
        if self.blocked != Some(Skip::ElevationRequired) {
            self.blocked = Some(reason);
        }
    }

    fn process(&mut self, own: u32, observed: io::Result<Option<Identity>>) -> Option<Identity> {
        match observed {
            Ok(Some(id)) if id.level > own => {
                self.higher_integrity = true;
                self.block(Skip::ElevationRequired);
            }
            Ok(Some(id)) => {
                self.running += 1;
                return Some(id);
            }
            Ok(None) => (),
            Err(error) => self.block(failure(error)),
        }
        None
    }

    pub fn unique(&self) -> Result<Candidate, Skip> {
        if let Some(reason) = self.blocked {
            return Err(reason);
        }
        match self.windows.as_slice() {
            [] if self.running > 0 => Err(Skip::RunningWithoutWindow),
            [] => Err(Skip::NotRunning),
            [one] => Ok(*one),
            _ => Err(Skip::MultipleCandidates),
        }
    }
}

/// Track only the initially windowless images. Fewer matching processes
/// suggests a multi-process app is shutting down, not that it is safe to start.
pub(super) struct ExitWatch {
    previous: usize,
    shrinking: bool,
}

impl ExitWatch {
    pub fn new(sample: &Evidence) -> Option<Self> {
        sample.may_be_exiting().then_some(Self {
            previous: sample.running,
            shrinking: false,
        })
    }

    pub fn pending(&mut self, sample: &Evidence, extended: bool) -> bool {
        self.shrinking |= sample.running < self.previous;
        self.previous = sample.running;
        sample.may_be_exiting() && (!extended || self.shrinking)
    }
}

pub(super) fn sample<'a>(
    targets: impl Iterator<Item = &'a Target>,
    scope: &ProcessScope,
    cancelled: &AtomicBool,
) -> Option<BTreeMap<FileIdentity, Evidence>> {
    let mut images = BTreeMap::new();
    let mut names = BTreeMap::<&str, Vec<FileIdentity>>::new();
    for target in targets {
        images.entry(target.image).or_insert_with(Evidence::default);
        names.entry(&target.name).or_default().push(target.image);
    }
    if images.is_empty() {
        return Some(images);
    }
    let mut owners = BTreeMap::new();
    processes::visit_processes(|pid, raw| {
        if cancelled.load(Ordering::Acquire) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        if pid == std::process::id() {
            return Ok(());
        }
        let opened = AppProcess::open_image(pid);
        let Ok((process, image)) = opened else {
            // A name only limits the impact of incomplete enumeration.
            if let Some(possible) = names.get(String::from_utf16_lossy(raw).to_lowercase().as_str())
            {
                for image in possible {
                    if let Some(evidence) = images.get_mut(image) {
                        // Only an actual access denial in this login session
                        // warrants consent. A vanished process is not evidence.
                        let denied = opened
                            .as_ref()
                            .is_err_and(|e| e.kind() == io::ErrorKind::PermissionDenied)
                            && scope.same_session(pid);
                        evidence.block(if denied {
                            Skip::ElevationRequired
                        } else {
                            Skip::Unverified
                        });
                    }
                }
            }
            return Ok(());
        };
        if let Some(evidence) = images.get_mut(&image)
            && let Some(id) =
                evidence.process(scope.integrity, identity(scope, pid, &process, image))
        {
            owners.insert(pid, id);
        }
        Ok(())
    })
    .ok()?;
    if !owners.is_empty() {
        let windows = window_probe::enumerate(&|pid| owners.contains_key(&pid), cancelled)?;
        for (order, (window, eligible)) in windows.into_iter().enumerate() {
            let identity = owners[&window.process()];
            let evidence = images.get_mut(&identity.image)?;
            match eligible {
                Some(true) => evidence.windows.push(Candidate {
                    window,
                    identity,
                    order,
                }),
                Some(false) => (),
                None => evidence.block(Skip::Unverified),
            }
        }
    }
    Some(images)
}

#[cfg(test)]
mod tests {
    use super::*;
    const MAIN: Identity = Identity {
        image: FileIdentity {
            volume: 1,
            index: [9; 16],
        },
        born: 10,
        level: 0x2000,
    };
    fn candidate(hwnd: isize) -> Candidate {
        Candidate {
            window: Foreground::synthetic(hwnd, 42, 7),
            identity: MAIN,
            order: 0,
        }
    }

    #[test]
    fn only_a_shrinking_windowless_process_group_gets_extra_time() {
        let mut sample = Evidence::default();
        assert!(ExitWatch::new(&sample).is_none());
        for _ in 0..3 {
            sample.process(MAIN.level, Ok(Some(MAIN)));
        }
        let mut watch = ExitWatch::new(&sample).unwrap();
        assert!(watch.pending(&sample, false));
        assert!(!watch.pending(&sample, true));

        let mut watch = ExitWatch::new(&sample).unwrap();
        sample.running = 2;
        assert!(watch.pending(&sample, false));
        assert!(watch.pending(&sample, true));
        sample.windows.push(candidate(1));
        assert!(!watch.pending(&sample, true));
        assert!(!watch.pending(&Evidence::default(), true));
    }

    #[test]
    fn shutdown_can_look_like_background_activity_or_a_transient_access_denial() {
        let mut sample = Evidence::default();
        assert!(!sample.may_be_exiting());
        sample.process(MAIN.level, Ok(Some(MAIN)));
        assert!(sample.may_be_exiting());
        sample.windows.push(candidate(1));
        assert!(!sample.may_be_exiting());

        let mut denied = Evidence::default();
        denied.process(MAIN.level, Err(io::ErrorKind::PermissionDenied.into()));
        assert!(denied.may_be_exiting());
        assert_eq!(denied.unique(), Err(Skip::ElevationRequired));
        denied.process(
            MAIN.level,
            Ok(Some(Identity {
                level: 0x3000,
                ..MAIN
            })),
        );
        assert!(!denied.may_be_exiting());
        assert_eq!(denied.unique(), Err(Skip::ElevationRequired));
    }

    #[test]
    fn sandbox_children_do_not_require_elevation_or_hide_a_unique_main_window() {
        let mut sample = Evidence::default();
        sample.process(MAIN.level, Ok(None)); // another login
        assert_eq!(sample.unique(), Err(Skip::NotRunning));
        for level in [0, 0x1000, 0x2000] {
            sample.process(MAIN.level, Ok(Some(Identity { level, ..MAIN })));
        }
        assert_eq!(sample.unique(), Err(Skip::RunningWithoutWindow));
        sample.windows.push(candidate(1));
        assert_eq!(sample.unique(), Ok(candidate(1)));
        sample.process(
            MAIN.level,
            Ok(Some(Identity {
                level: 0x3000,
                ..MAIN
            })),
        );
        assert_eq!(sample.unique(), Err(Skip::ElevationRequired));
    }

    #[test]
    fn only_an_access_denied_match_requires_authorization() {
        for (error, reason) in [
            (io::ErrorKind::PermissionDenied, Skip::ElevationRequired),
            (io::ErrorKind::InvalidData, Skip::Unverified),
            (io::ErrorKind::NotFound, Skip::Unverified),
        ] {
            let mut sample = Evidence::default();
            sample.windows.push(candidate(1));
            sample.process(MAIN.level, Err(error.into()));
            assert_eq!(sample.unique(), Err(reason));
        }
    }

    #[test]
    fn changed_thread_birth_image_or_disappeared_window_invalidates_a_reused_handle() {
        let c = candidate(1);
        assert!(c.matches(Some(MAIN), Some(c.window)));
        assert!(!c.matches(Some(MAIN), None));
        assert!(!c.matches(Some(MAIN), Some(Foreground::synthetic(1, 42, 8))));
        assert!(!c.matches(Some(MAIN), Some(Foreground::synthetic(1, 43, 7))));
        for changed in [
            Identity { born: 11, ..MAIN },
            Identity { level: 0, ..MAIN },
            Identity {
                image: FileIdentity {
                    volume: 2,
                    ..MAIN.image
                },
                ..MAIN
            },
        ] {
            assert!(!c.matches(Some(changed), Some(c.window)));
        }
    }

    #[test]
    fn simulated_desktop_skips_contested_and_stale_windows_before_ranking_survivors() {
        use super::super::{Capture, RectPx, WindowPlacementRecord, collect};
        use crate::core::{
            group_layout::{RelativeBp, ShowState},
            launch_groups::Member,
            model::AppItem,
        };
        let item = AppItem::default();
        let members = [
            "back",
            "conflict-a",
            "gone",
            "front",
            "conflict-b",
            "minimized",
        ]
        .map(|id| Member {
            app_id: id.into(),
            ..Default::default()
        });
        let mut images = BTreeMap::new();
        let mut targets = Vec::new();
        for (member, order) in members.iter().zip([22, 4, 15, 3, 4, 6]) {
            let image = FileIdentity {
                volume: order,
                index: [1; 16],
            };
            let mut c = candidate(order as isize);
            c.identity.image = image;
            c.order = order as usize;
            images.insert(
                image,
                Evidence {
                    windows: vec![c],
                    ..Default::default()
                },
            );
            targets.push((
                member,
                &item,
                Target {
                    image,
                    name: String::new(),
                },
            ));
        }
        let mut result = Capture::default();
        collect(
            &mut result,
            targets,
            &images,
            || Ok(()),
            |member, _, c, _| {
                match c.order {
                    4 => panic!("contested window sampled"),
                    6 => return Err(Skip::Minimized),
                    15 => return Err(Skip::Unverified),
                    _ => (),
                }
                Ok(WindowPlacementRecord {
                    app_id: member.app_id.clone(),
                    monitor_key: "fixture".into(),
                    primary: true,
                    work_px: RectPx(0, 0, 1000, 800),
                    dpi: 96,
                    normal_px: RectPx(0, 0, 500, 800),
                    relative_bp: RelativeBp(0, 0, 5000, 10000),
                    show: ShowState::Normal,
                    z_rank: usize::MAX,
                    unknown: Default::default(),
                })
            },
        )
        .unwrap();
        assert_eq!(
            result
                .windows
                .iter()
                .map(|r| (r.app_id.as_str(), r.z_rank))
                .collect::<Vec<_>>(),
            [("front", 0), ("back", 1)]
        );
        for id in ["conflict-a", "conflict-b"] {
            assert_eq!(result.skipped[id], Skip::ConflictingClaims);
        }
        assert_eq!(result.skipped["gone"], Skip::Unverified);
        assert_eq!(result.skipped["minimized"], Skip::Minimized);
    }

    #[test]
    fn ambiguity_and_competing_claims_do_not_select_a_first_winner() {
        let sample = Evidence {
            windows: vec![candidate(1), candidate(2)],
            ..Default::default()
        };
        assert_eq!(sample.unique(), Err(Skip::MultipleCandidates));
        let claims = [candidate(1), candidate(3), candidate(1), candidate(1)];
        assert_eq!(super::super::conflicts(claims.iter()), [1].into());
    }
}
