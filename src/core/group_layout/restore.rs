use super::{Destination, Monitor, RectPx, ShowState};
use std::time::Duration;

pub(crate) const TICK: Duration = Duration::from_millis(150);
pub(crate) const LIMIT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessHint {
    pub pid: u32,
    pub born: u64,
}

/// Ephemeral and scoped to one verified executable identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WindowKey {
    pub handle: usize,
    pub thread: u32,
    pub process: ProcessHint,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Selection {
    Claim(WindowKey),
    Pending,
    Missing,
    Existing,
    Ambiguous,
    Invalidated,
}

pub(crate) fn contested_handles(
    claims: impl Iterator<Item = WindowKey>,
) -> std::collections::BTreeSet<usize> {
    let mut seen = std::collections::BTreeSet::new();
    claims
        .map(|key| key.handle)
        .filter(|handle| !seen.insert(*handle))
        .collect()
}

pub(crate) fn choose(
    windows: &[WindowKey],
    baseline: Option<&[WindowKey]>,
    hint: Option<ProcessHint>,
    allow_existing: bool,
    locked: Option<WindowKey>,
    remaining: Duration,
) -> Selection {
    use Selection::*;
    fn unique(mut candidates: impl Iterator<Item = WindowKey>) -> Selection {
        match (candidates.next(), candidates.next()) {
            (None, _) => Missing,
            (Some(one), None) => Claim(one),
            _ => Ambiguous,
        }
    }
    if let Some(key) = locked
        && !windows.contains(&key)
    {
        return Invalidated;
    }
    let fresh = windows
        .iter()
        .copied()
        .filter(|key| baseline.is_some_and(|old| !old.contains(key)));
    let mut choice = unique(fresh.clone().filter(|key| Some(key.process) == hint));
    if choice == Missing {
        choice = unique(fresh);
    }
    if choice == Missing && !windows.is_empty() {
        if !allow_existing {
            return Existing;
        }
        // A submitted process may still open a new window. Reserve the final
        // ten ticks for confirming and moving a single-instance fallback.
        if baseline.is_some() && locked.is_none() && remaining > TICK * 10 {
            return Pending;
        }
        choice = unique(windows.iter().copied());
    }
    if let Claim(key) = choice
        && locked.is_some_and(|old| old != key)
    {
        return Invalidated;
    }
    choice
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Frame {
    pub monitor: usize,
    pub visual: RectPx,
    pub show: Option<ShowState>, // None while iconic
    pub dpi: u32,
}

impl Frame {
    pub fn matches(self, dest: Destination, show: ShowState) -> bool {
        self.monitor == dest.monitor
            && self.show == Some(show)
            && self.visual.error(dest.visual) <= 2
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Wait,
    Write(RectPx, ShowState),
    Restored,
    PartialRestore,
    UserMoved,
    Cancelled,
    Timeout,
}

#[derive(Default)]
pub(crate) struct Motion {
    last: Option<Frame>,
    stable: u8,
    // Only our own commands can arm a DPI compensation or a verification pass.
    written: Option<(u32, ShowState)>,
    compensated: bool,
    corrected: bool,
    matched: bool,
}

impl Motion {
    pub fn wrote(&self) -> bool {
        self.written.is_some()
    }

    pub fn observe(
        &mut self,
        sample: Observation,
        dest: Destination,
        show: ShowState,
        work: RectPx,
    ) -> Step {
        use Step::*;
        if sample.cancelled {
            return Cancelled;
        }
        if sample.dragged {
            return UserMoved;
        }
        if sample.remaining.is_zero() {
            return if self.wrote() {
                PartialRestore
            } else {
                Timeout
            };
        }
        let Some(frame) = sample.frame else {
            self.last = None;
            self.stable = 0;
            return Wait;
        };
        let same = self.last == Some(frame);
        self.stable = if same {
            self.stable.saturating_add(1)
        } else {
            1
        };
        self.last = Some(frame);
        let matches = frame.matches(dest, show);
        if let Some((dpi, requested)) = self.written {
            if self.matched && !matches {
                // A later move (even to a different DPI) is no longer our write.
                return PartialRestore;
            }
            // Small opposing errors can open a gap between adjacent windows.
            // Re-measure once on a DPI transition, before accepting the landing.
            if !self.matched
                && !self.compensated
                && frame.dpi != dpi
                && frame.monitor == dest.monitor
                && frame.show == Some(requested)
                && frame.visual != dest.visual
            {
                self.compensated = true;
                return self.write(frame, dest.visual, requested);
            }
            self.matched |= matches;
        }
        if self.stable < 3 {
            return Wait;
        }
        if matches {
            return Restored;
        }
        if let Some((_, requested)) = self.written {
            if requested != show && frame.show == Some(requested) && frame.monitor == dest.monitor {
                return self.write(frame, dest.visual, show);
            }
            if self.corrected || requested != show {
                return PartialRestore;
            }
            self.corrected = true;
            return self.write(frame, dest.visual.constrained(frame.visual, work), show);
        }
        // Direct SW_SHOWMAXIMIZED from iconic can take foreground. Both iconic
        // and zoomed frames also lack a measurable normal border.
        // Crossing DPI also needs the destination's normal inset before zooming.
        let stage_normal = show == ShowState::Maximized
            && (frame.show != Some(ShowState::Normal)
                || (frame.monitor != dest.monitor && frame.dpi != dest.dpi));
        self.write(
            frame,
            dest.visual,
            if stage_normal {
                ShowState::Normal
            } else {
                show
            },
        )
    }

    fn write(&mut self, frame: Frame, visual: RectPx, show: ShowState) -> Step {
        self.written = Some((frame.dpi, show));
        self.stable = 0;
        self.last = None;
        Step::Write(visual, show)
    }
}

pub(crate) struct Observation {
    pub remaining: Duration,
    pub frame: Option<Frame>,
    pub dragged: bool,
    pub cancelled: bool,
}

pub(crate) struct Desktop {
    pub screens: Vec<Monitor>,
    refreshed: bool,
}

impl Desktop {
    pub fn new(screens: Vec<Monitor>) -> Self {
        Self {
            screens,
            refreshed: false,
        }
    }
    pub fn refresh(&mut self, screens: Vec<Monitor>) -> Option<bool> {
        if screens == self.screens {
            return Some(false);
        }
        if self.refreshed {
            return None;
        }
        self.refreshed = true;
        self.screens = screens;
        Some(true)
    }
}
