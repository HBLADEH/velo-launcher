use super::*;
use crate::platform::windows::window_probe;

impl Worker<'_> {
    fn order(&self, jobs: &[Job]) -> Result<Vec<usize>, RestoreError> {
        let matches = |pid| {
            jobs.iter()
                .any(|j| j.placed() && j.claim.is_some_and(|c| c.window.process() == pid))
        };
        let windows = window_probe::enumerate(&matches, &self.pump.cancel.flag);
        self.pump.drain()?;
        Ok(windows
            .ok_or(RestoreError::DesktopUnavailable)?
            .into_iter()
            .filter_map(|(w, eligible)| (eligible == Some(true)).then_some(w.hwnd() as usize))
            .collect())
    }

    fn check_member(&self, job: &Job, c: Candidate, topmost: bool) -> Result<(), Outcome> {
        self.verify(job, c)?;
        if topmost != placement::topmost(c) {
            return Err(Outcome::PartialRestore);
        }
        Ok(())
    }

    pub(super) fn finish(&self, jobs: &mut [Job], sort: bool) -> Result<(), RestoreError> {
        self.pump.drain()?;
        if !jobs.iter().any(Job::placed) {
            return Ok(());
        }
        if displays::monitors().as_ref() != Some(&self.desktop.screens) {
            return Err(RestoreError::DisplaysUnavailable);
        }
        let mut members = Vec::new();
        for (i, job) in jobs.iter_mut().enumerate().filter(|(_, j)| j.placed()) {
            if let Some(c) = job.claim {
                match self.verify(job, c) {
                    Ok(()) => members.push((i, c, placement::topmost(c))),
                    Err(reason) => job.outcome = Some(reason),
                }
            }
        }
        members.sort_by_key(|&(i, _, _)| jobs[i].record.z_rank);
        let mut order = self.order(jobs)?;
        if sort {
            for partition in [false, true] {
                let group: Vec<_> = members
                    .iter()
                    .copied()
                    .filter(|m| m.2 == partition)
                    .collect();
                if ordered(&group, &order) {
                    continue;
                }
                let mut previous: Option<(usize, Candidate)> = None;
                for &(i, c, top) in &group {
                    if let Err(reason) = self.check_member(&jobs[i], c, top) {
                        jobs[i].outcome = Some(reason);
                        continue;
                    }
                    if let Some((index, anchor)) = previous
                        && let Err(reason) = self.check_member(&jobs[index], anchor, top)
                    {
                        jobs[index].outcome = Some(reason);
                        break;
                    }
                    self.pump.drain()?;
                    if self.pump.dragged(c)
                        || previous.is_some_and(|(_, p)| self.pump.dragged(p))
                        || Instant::now() >= self.end
                    {
                        break;
                    }
                    if !placement::insert(c, previous.map(|(_, p)| p)) {
                        jobs[i].outcome = Some(Outcome::PartialRestore);
                        continue;
                    }
                    previous = Some((i, c));
                }
            }
            // Cross-thread SetWindowPos is queued. Inspect the actual order after dispatch.
            if !ordered(&members, &order) {
                self.pump.wait(self.end.min(Instant::now() + TICK))?;
                order = self.order(jobs)?;
            }
        }
        let mut last = None;
        for (i, c, top) in members {
            let job = &mut jobs[i];
            if !job.placed() {
                continue;
            }
            self.pump.drain()?;
            if let Err(reason) = self.check_member(job, c, top) {
                job.outcome = Some(reason);
                continue;
            }
            let position = order.iter().position(|h| *h == c.key().handle);
            if sort && (position.is_none() || last >= position) {
                job.outcome = Some(Outcome::PartialRestore);
            }
            last = last.max(position);
            if !placement::sample(c, &self.desktop.screens, job.normal)
                .is_some_and(|f| f.matches(job.dest, job.record.show))
            {
                job.outcome = Some(Outcome::PartialRestore);
            }
        }
        self.pump.drain()
    }
}

fn ordered(group: &[(usize, Candidate, bool)], order: &[usize]) -> bool {
    let mut iter = order.iter();
    group
        .iter()
        .all(|(_, c, _)| iter.any(|h| *h == c.key().handle))
}
