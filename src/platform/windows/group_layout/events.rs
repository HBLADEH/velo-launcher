use std::cell::RefCell;
use std::collections::BTreeSet;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use windows_sys::Win32::Foundation::{HWND, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent};
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::{Candidate, RestoreError};

/// One manual-reset event per job. The flag also interrupts process/window enumeration.
pub struct Cancellation {
    pub(in crate::platform::windows) event: OwnedHandle,
    pub(in crate::platform::windows) flag: AtomicBool,
}

impl Cancellation {
    pub fn new() -> io::Result<Self> {
        // SAFETY: unnamed, non-inheritable event. Transfer its sole handle on success.
        let raw = unsafe { CreateEventW(null(), 1, 0, null()) };
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            event: unsafe { OwnedHandle::from_raw_handle(raw) },
            flag: AtomicBool::new(false),
        })
    }

    pub fn cancel(&self) -> io::Result<()> {
        self.flag.store(true, Ordering::Release);
        // SAFETY: self keeps the event open through SetEvent.
        if unsafe { SetEvent(self.event.as_raw_handle()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub(super) fn check(&self) -> Result<(), RestoreError> {
        if self.flag.load(Ordering::Acquire) {
            Err(RestoreError::Cancelled)
        } else {
            Ok(())
        }
    }
}

// Out-of-context callbacks run on the registering thread. Keep even an END
// without a START: the drag may have started before the job installed its hook.
thread_local! {
    static DRAGGED: RefCell<BTreeSet<usize>> = const { RefCell::new(BTreeSet::new()) };
}

unsafe extern "system" fn moved(
    _: HWINEVENTHOOK,
    _: u32,
    hwnd: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    if !hwnd.is_null() {
        DRAGGED.with_borrow_mut(|set| set.insert(hwnd as usize));
    }
}

pub(super) fn moving(c: Candidate) -> bool {
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the thread id is borrowed, output is a correctly sized stack value.
    (unsafe { GetGUIThreadInfo(c.window.thread(), &mut info) != 0 })
        && info.flags & GUI_INMOVESIZE != 0
        && info.hwndMoveSize == c.window.hwnd()
}

pub(super) struct Pump<'a> {
    hook: HWINEVENTHOOK,
    pub cancel: &'a Cancellation,
}

impl Drop for Pump<'_> {
    fn drop(&mut self) {
        // SAFETY: non-Send guard unhooks on the registering thread before clearing TLS.
        unsafe {
            UnhookWinEvent(self.hook);
        }
        DRAGGED.with_borrow_mut(BTreeSet::clear);
    }
}

impl<'a> Pump<'a> {
    pub fn install(cancel: &'a Cancellation) -> Result<Self, RestoreError> {
        cancel.check()?;
        // SAFETY: callback has static lifetime, only accesses thread-local state.
        let hook = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_MOVESIZESTART,
                EVENT_SYSTEM_MOVESIZEEND,
                null_mut(),
                Some(moved),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        if hook.is_null() {
            return Err(RestoreError::HookUnavailable);
        }
        Ok(Self { hook, cancel })
    }

    pub fn dragged(&self, c: Candidate) -> bool {
        moving(c) || DRAGGED.with_borrow(|set| set.contains(&c.key().handle))
    }

    pub fn drain(&self) -> Result<(), RestoreError> {
        self.cancel.drain()
    }

    pub fn wait(&self, deadline: Instant) -> Result<(), RestoreError> {
        self.cancel.wait(deadline)
    }
}

// The dispatch STA also needs an interruptible wait, before any drag hook exists.
impl Cancellation {
    fn drain(&self) -> Result<(), RestoreError> {
        let mut msg = MSG::default();
        loop {
            self.check()?;
            // SAFETY: dispatch only messages removed from this worker's own queue.
            unsafe {
                if PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) == 0 {
                    return self.check();
                }
                if msg.message == WM_QUIT {
                    PostQuitMessage(msg.wParam as i32);
                    return Err(RestoreError::Cancelled);
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    pub(super) fn wait(&self, deadline: Instant) -> Result<(), RestoreError> {
        loop {
            self.drain()?;
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(());
            }
            let timeout = remaining
                .as_nanos()
                .div_ceil(1_000_000)
                .min(u128::from(u32::MAX - 1)) as u32;
            // SAFETY: this guard borrows the single live event throughout the bounded wait.
            let result = unsafe {
                MsgWaitForMultipleObjectsEx(
                    1,
                    &self.event.as_raw_handle(),
                    timeout,
                    QS_ALLINPUT,
                    MWMO_INPUTAVAILABLE,
                )
            };
            match result {
                WAIT_OBJECT_0 => return Err(RestoreError::Cancelled),
                WAIT_TIMEOUT | 1 => (),
                _ => return Err(RestoreError::WaitFailed),
            }
        }
    }
}
