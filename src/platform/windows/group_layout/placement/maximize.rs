//! A synchronous cross-thread maximize must never block the STA's hook and
//! cancellation pump. No queue: only the current job may consume the result.
use super::super::{
    Cancellation, Candidate, MAX_MEMBERS, Outcome, PhysicalPixels, ProcessScope, Skip,
    current_input_desktop, events,
};
use super::{ShowState, window_placement};
use std::os::windows::io::AsRawHandle;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::Instant;
use windows_sys::Win32::{
    Foundation::{RECT, WAIT_TIMEOUT},
    System::Threading::WaitForSingleObject,
    UI::WindowsAndMessaging::*,
};

// A recipient can stop responding even after a successful WM_NULL probe.
// Keep its slot until Win32 returns, including across cancellation and retries.
static ACTIVE: Mutex<Vec<usize>> = Mutex::new(Vec::new());
struct Slot(usize);

impl Slot {
    fn reserve(handle: usize) -> Option<Self> {
        let mut active = ACTIVE.lock().ok()?;
        if active.len() >= MAX_MEMBERS || active.contains(&handle) {
            return None;
        }
        active.push(handle);
        Some(Self(handle))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        ACTIVE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|h| *h != self.0);
    }
}

pub(in crate::platform::windows::group_layout) struct Pending {
    result: mpsc::Receiver<Result<(), Outcome>>,
    abandoned: Arc<AtomicBool>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.abandoned.store(true, Ordering::Release);
    }
}

impl Pending {
    pub(super) fn start(
        c: Candidate,
        rect: RECT,
        cancel: &Cancellation,
        deadline: Instant,
    ) -> Result<Self, Outcome> {
        let slot = Slot::reserve(c.key().handle).ok_or(Outcome::WriteFailed)?;
        let event = cancel.event.try_clone().map_err(|_| Outcome::WriteFailed)?;
        let (tx, result) = mpsc::sync_channel(1);
        let abandoned = Arc::new(AtomicBool::new(false));
        let stopped = abandoned.clone();
        std::thread::Builder::new()
            .name("velo-layout-maximize".into())
            .spawn(move || {
                let expired = || {
                    // SAFETY: the worker owns a duplicate of the cancellation event.
                    let signalled = unsafe { WaitForSingleObject(event.as_raw_handle(), 0) };
                    signalled != WAIT_TIMEOUT
                        || stopped.load(Ordering::Acquire)
                        || Instant::now() >= deadline
                };
                let outcome = maximize(c, rect, expired);
                drop(slot);
                // A closed receiver means this job has expired. Never publish elsewhere.
                let _ = tx.send(outcome);
            })
            .map_err(|_| Outcome::WriteFailed)?;
        Ok(Self { result, abandoned })
    }

    pub(in crate::platform::windows::group_layout) fn result(&self) -> Option<Result<(), Outcome>> {
        match self.result.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(Outcome::WriteFailed)),
        }
    }
}

fn maximize(c: Candidate, rect: RECT, expired: impl Fn() -> bool) -> Result<(), Outcome> {
    if expired() {
        return Err(Outcome::Timeout);
    }
    let invalid = Outcome::Skipped(Skip::Unverified);
    let _pixels = PhysicalPixels::enter().ok_or(invalid)?;
    let scope = ProcessScope::current().ok_or(invalid)?;
    c.verify(&scope).map_err(Outcome::Skipped)?;
    let hwnd = c.window.hwnd();
    if !responsive(hwnd) {
        return Err(Outcome::WriteFailed);
    }
    let wp = window_placement(ShowState::Maximized, rect);
    if !current_input_desktop() {
        return Err(invalid);
    }
    c.verify(&scope).map_err(Outcome::Skipped)?;
    if events::moving(c) {
        return Err(Outcome::UserMoved);
    }
    if expired() {
        return Err(Outcome::Timeout);
    }
    // SAFETY: synchronous call on a foreign-thread HWND revalidated above.
    // The placement lives through the call. Never force the old foreground back.
    if unsafe { SetWindowPlacement(hwnd, &wp) } == 0 {
        return Err(Outcome::WriteFailed);
    }
    Ok(())
}

fn responsive(hwnd: windows_sys::Win32::Foundation::HWND) -> bool {
    // SAFETY: no data is sent. Only probe the verified external window.
    unsafe {
        SendMessageTimeoutW(
            hwnd,
            WM_NULL,
            0,
            0,
            SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT,
            100,
            std::ptr::null_mut(),
        ) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wl04_background_placement_never_queues_an_activating_show_command() {
        // The foreground regression depends on the combination, not the
        // return value of SetWindowPlacement (both variants report success).
        for state in [ShowState::Normal, ShowState::Maximized] {
            let placement = window_placement(state, RECT::default());
            if placement.flags & WPF_ASYNCWINDOWPLACEMENT != 0 {
                assert_eq!(placement.showCmd, SW_SHOWNOACTIVATE as u32);
            }
        }
    }

    #[test]
    fn wl04_unresponsive_window_is_rejected_before_maximize() {
        use std::ptr::{null, null_mut};
        use std::time::Duration;
        let (tx, rx) = mpsc::channel();
        let (release, hold) = mpsc::channel();
        std::thread::scope(|s| {
            s.spawn(move || {
                // SAFETY: private message-only window on this thread. Intentionally
                // do not pump until the other thread has finished its bounded probe.
                let hwnd = unsafe {
                    CreateWindowExW(
                        0,
                        windows_sys::core::w!("STATIC"),
                        null(),
                        0,
                        0,
                        0,
                        0,
                        0,
                        HWND_MESSAGE,
                        null_mut(),
                        null_mut(),
                        null(),
                    )
                };
                assert!(!hwnd.is_null());
                tx.send(hwnd as usize).unwrap();
                let _ = hold.recv_timeout(Duration::from_secs(3));
                // SAFETY: only the creating thread destroys its own window.
                unsafe {
                    DestroyWindow(hwnd);
                }
            });
            let hwnd = rx.recv().unwrap();
            let started = Instant::now();
            assert!(!responsive(hwnd as _));
            assert!(started.elapsed() < Duration::from_secs(2));
            release.send(()).unwrap();
        });
    }

    #[test]
    fn wl04_maximize_cannot_overlap_a_cancelled_but_still_running_write() {
        let slot = Slot::reserve(usize::MAX).unwrap();
        assert!(Slot::reserve(usize::MAX).is_none());
        drop(slot);
        assert!(Slot::reserve(usize::MAX).is_some());
    }
}
