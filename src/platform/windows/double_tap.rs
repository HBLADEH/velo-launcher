//! Opt-in double-tap Ctrl/Alt detection. Hooks are installed only while a mode
//! is enabled. Events are observed and always passed through to Windows.

mod ime;

use std::cell::RefCell;
use std::io;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_MENU};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EVENT_SYSTEM_DESKTOPSWITCH, LLMHF_INJECTED, MSLLHOOKSTRUCT, WM_MOUSEHWHEEL, WM_MOUSEWHEEL,
};

use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    VK_LCONTROL, VK_LMENU, VK_RCONTROL, VK_RMENU,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, HHOOK, KBDLLHOOKSTRUCT, LLKHF_EXTENDED, LLKHF_INJECTED, MSG,
    PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx,
    WH_KEYBOARD_LL, WH_MOUSE_LL, WM_APP, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MBUTTONDOWN, WM_MBUTTONUP, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
    WM_XBUTTONDOWN, WM_XBUTTONUP,
};

const STOP: u32 = WM_APP + 12;
const CHECK: u32 = WM_APP + 13;
const PROBE_BUDGET: Duration = Duration::from_millis(300);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Ctrl,
    Alt,
}

impl Mode {
    pub fn parse(value: &str) -> Result<Option<Self>, String> {
        match value {
            "off" | "" => Ok(None),
            "ctrl" => Ok(Some(Self::Ctrl)),
            "alt" => Ok(Some(Self::Alt)),
            _ => Err("双击呼出模式无效".into()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct PhysicalKey {
    vk: u32,
    scan: u32,
    extended: bool,
}

#[derive(Clone, Copy, Debug)]
enum Phase {
    Idle,
    FirstDown { key: PhysicalKey, at: u32 },
    Waiting { key: PhysicalKey, at: u32 },
    SecondDown { key: PhysicalKey, at: u32 },
}

#[derive(Debug)]
struct Detector {
    mode: Mode,
    phase: Phase,
    held: [bool; 2],
}

impl Detector {
    fn new(mode: Mode) -> Self {
        Self {
            mode,
            phase: Phase::Idle,
            held: [false; 2],
        }
    }
    fn reset(&mut self) {
        self.phase = Phase::Idle;
    }
    fn target(&self, vk: u32) -> bool {
        match self.mode {
            Mode::Ctrl => vk == u32::from(VK_LCONTROL) || vk == u32::from(VK_RCONTROL),
            Mode::Alt => vk == u32::from(VK_LMENU) || vk == u32::from(VK_RMENU),
        }
    }
    fn key(&mut self, down: bool, key: PhysicalKey, at: u32, interference: bool) -> bool {
        if !self.target(key.vk) {
            self.reset();
            return false;
        }
        // Cancelling a sequence does not release a held modifier. Reject all
        // repeats, even after a mouse event or another key reset the phase.
        let side = usize::from(key.vk == u32::from(VK_RCONTROL) || key.vk == u32::from(VK_RMENU));
        let held = std::mem::replace(&mut self.held[side], down);
        if interference || self.held[1 - side] || (held && down) {
            self.reset();
            return false;
        }
        self.phase = match (self.phase, down) {
            (Phase::Idle, true) => Phase::FirstDown { key, at },
            (Phase::FirstDown { key: k, at: t }, false) if k == key && at.wrapping_sub(t) < 250 => {
                Phase::Waiting { key, at }
            }
            (Phase::Waiting { at: t, .. }, true) if at.wrapping_sub(t) > 300 => {
                Phase::FirstDown { key, at }
            }
            (Phase::Waiting { key: k, .. }, true) if k == key => Phase::SecondDown { key, at },
            (Phase::SecondDown { key: k, at: t }, false)
                if k == key && at.wrapping_sub(t) < 250 =>
            {
                self.reset();
                return true;
            }
            _ => Phase::Idle,
        };
        false
    }
}

// The low bits select the committed mode. A new epoch invalidates queued UI callbacks.
#[derive(Clone, Default)]
struct Epoch(Arc<AtomicU64>);
impl Epoch {
    fn read(&self) -> u64 {
        self.0.load(Ordering::Acquire)
    }
    fn publish(&self, mode: Option<Mode>) {
        let bits = match mode {
            None => 0,
            Some(Mode::Ctrl) => 1,
            Some(Mode::Alt) => 2,
        };
        let _ = self.0.try_update(Ordering::AcqRel, Ordering::Acquire, |v| {
            Some((v & !3).wrapping_add(4) | bits)
        });
    }
    fn invalidate(&self) {
        self.0.fetch_add(4, Ordering::AcqRel);
    }
}
struct Ticket(Epoch, u64);
impl Ticket {
    fn current(&self) -> bool {
        self.0.read() == self.1
    }
}

pub struct Event {
    ticket: Ticket,
    target: ime::Target,
    released: Instant,
}

impl Event {
    pub fn current(&self, disable_fullscreen: bool) -> bool {
        self.ticket.current()
            && self.released.elapsed() <= PROBE_BUDGET
            && self.target.current(disable_fullscreen)
    }
}

struct Listener {
    epoch: Epoch,
    seen: u64,
    detector: Detector,
    pending: Option<(Ticket, Instant)>,
    dispatched: bool,
}

impl Listener {
    // A later input event must not let a delayed UIA reply steal focus.
    fn cancel_dispatch(&mut self) {
        if std::mem::take(&mut self.dispatched) {
            self.pending = None;
            self.epoch.invalidate();
        }
    }
}
thread_local! {static LISTENER: RefCell<Option<Listener>>=const{RefCell::new(None)};}

fn with_listener(f: impl FnOnce(&mut Listener)) {
    LISTENER.with(|slot| {
        if let Ok(mut slot) = slot.try_borrow_mut()
            && let Some(listener) = slot.as_mut()
        {
            f(listener);
        }
    });
}

// WH_KEYBOARD_LL runs before Windows updates async state. A down key here
// means repeat or overlap, including buttons held before registration.
fn other_key_candidate(vk: i32, event_vk: u32) -> bool {
    vk != i32::from(VK_CONTROL) && vk != i32::from(VK_MENU) && vk as u32 != event_vk
}
fn any_key_held(event_vk: u32) -> bool {
    (1..=254).any(|vk| {
        if !other_key_candidate(vk, event_vk) {
            return false;
        }
        // SAFETY: GetAsyncKeyState takes a virtual key code and retains nothing.
        // Low-level hooks run before this event updates async state. Exclude the
        // key represented by this callback, since its state is not reliable yet.
        (unsafe { GetAsyncKeyState(vk) }) < 0
    })
}
unsafe extern "system" fn keyboard_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == 0 && lparam != 0 {
        // SAFETY: HC_ACTION supplies a keyboard record valid during this callback.
        let raw = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        let down = matches!(wparam as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        if down || matches!(wparam as u32, WM_KEYUP | WM_SYSKEYUP) {
            with_listener(|l| {
                l.cancel_dispatch();
                let epoch = l.epoch.read();
                if l.seen != epoch {
                    l.seen = epoch;
                    l.detector = Detector::new(if epoch & 3 == 1 {
                        Mode::Ctrl
                    } else {
                        Mode::Alt
                    });
                }
                if epoch & 3 == 0 {
                    return;
                }
                let key = PhysicalKey {
                    vk: raw.vkCode,
                    scan: raw.scanCode,
                    extended: raw.flags & LLKHF_EXTENDED != 0,
                };
                let interference = raw.flags & LLKHF_INJECTED != 0
                    || (down && l.detector.target(key.vk) && any_key_held(key.vk));
                if l.detector.key(down, key, raw.time, interference) {
                    // SAFETY: defer work until the hook has returned to its message loop.
                    if unsafe { PostThreadMessageW(GetCurrentThreadId(), CHECK, 0, 0) } != 0 {
                        l.pending = Some((Ticket(l.epoch.clone(), epoch), Instant::now()));
                        l.dispatched = true;
                    }
                }
            });
        }
    }
    // SAFETY: forward the original hook arguments without consuming input.
    unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
}
unsafe extern "system" fn mouse_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == 0 && lparam != 0 {
        // SAFETY: HC_ACTION supplies a mouse record valid during this callback.
        let raw = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
        if raw.flags & LLMHF_INJECTED != 0
            || matches!(
                wparam as u32,
                WM_MOUSEWHEEL
                    | WM_MOUSEHWHEEL
                    | WM_LBUTTONDOWN
                    | WM_LBUTTONUP
                    | WM_RBUTTONDOWN
                    | WM_RBUTTONUP
                    | WM_MBUTTONDOWN
                    | WM_MBUTTONUP
                    | WM_XBUTTONDOWN
                    | WM_XBUTTONUP
            )
        {
            with_listener(|l| {
                l.cancel_dispatch();
                l.detector.reset();
            });
        }
    }
    // SAFETY: forward the original hook arguments without consuming input.
    unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
}
unsafe extern "system" fn desktop_switch(
    _: HWINEVENTHOOK,
    _: u32,
    _: windows_sys::Win32::Foundation::HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    with_listener(|l| l.epoch.invalidate());
}

struct HookRef(HHOOK);
impl Drop for HookRef {
    fn drop(&mut self) {
        // SAFETY: unique handle dropped on the registering thread.
        unsafe { UnhookWindowsHookEx(self.0) };
    }
}
struct Worker {
    id: u32,
    thread: Option<JoinHandle<()>>,
}

fn check_input(probe: &mut Option<JoinHandle<()>>, callback: &Arc<dyn Fn(Event) + Send + Sync>) {
    let mut pending = None;
    with_listener(|l| pending = l.pending.take());
    let Some((ticket, released)) = pending else {
        return;
    };
    if !ticket.current() || released.elapsed() > PROBE_BUDGET {
        return;
    }
    let Some(target) = ime::Target::capture() else {
        return;
    };
    let event = Event {
        ticket,
        target,
        released,
    };
    if !target.needs_probe() {
        callback(event);
        return;
    }
    // A single transient MTA worker keeps external providers off the hook
    // and Slint threads. Drop further requests if a provider stalls.
    if probe.as_ref().is_some_and(|thread| !thread.is_finished()) {
        return;
    }
    let notify = callback.clone();
    match thread::Builder::new()
        .name("velo-ime-check".into())
        .spawn(move || {
            if event.ticket.current() && target.idle() && event.ticket.current() {
                notify(event);
            }
        }) {
        Ok(thread) => *probe = Some(thread),
        Err(_) => crate::diagnostic!("event=double_tap_probe_unavailable"),
    }
}

impl Worker {
    fn start(epoch: Epoch, callback: Arc<dyn Fn(Event) + Send + Sync>) -> io::Result<Self> {
        let (ready, result) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name("velo-double-tap".into())
            .spawn(move || {
                let mut message = MSG::default();
                let mut probe = None;
                // SAFETY: the queue, callbacks and RAII hook handles live on this
                // thread until the message loop exits. All callbacks are static.
                unsafe {
                    PeekMessageW(&mut message, null_mut(), 0, 0, PM_NOREMOVE);
                    let module = GetModuleHandleW(null_mut());
                    let keyboard =
                        SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook), module, 0);
                    if keyboard.is_null() {
                        let _ = ready.send(Err(io::Error::last_os_error()));
                        return;
                    }
                    let _keyboard = HookRef(keyboard);
                    let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), module, 0);
                    if mouse.is_null() {
                        let _ = ready.send(Err(io::Error::last_os_error()));
                        return;
                    }
                    let _mouse = HookRef(mouse);
                    let desktop = SetWinEventHook(
                        EVENT_SYSTEM_DESKTOPSWITCH,
                        EVENT_SYSTEM_DESKTOPSWITCH,
                        null_mut(),
                        Some(desktop_switch),
                        0,
                        0,
                        0,
                    );
                    if desktop.is_null() {
                        let _ = ready.send(Err(io::Error::last_os_error()));
                        return;
                    }
                    LISTENER.with(|s| {
                        s.replace(Some(Listener {
                            epoch,
                            seen: 0,
                            detector: Detector::new(Mode::Ctrl),
                            pending: None,
                            dispatched: false,
                        }))
                    });
                    if ready.send(Ok(GetCurrentThreadId())).is_ok() {
                        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
                            if message.message == STOP {
                                break;
                            } else if message.message == CHECK {
                                check_input(&mut probe, &callback);
                            }
                        }
                    }
                    UnhookWinEvent(desktop);
                    LISTENER.with(|s| s.replace(None));
                }
                if let Some(thread) = probe {
                    let _ = thread.join();
                }
            })?;
        let id = match result.recv() {
            Ok(Ok(id)) => id,
            Ok(Err(error)) => {
                let _ = thread.join();
                return Err(error);
            }
            Err(_) => {
                let _ = thread.join();
                return Err(io::Error::other(
                    "double-tap hook worker stopped before setup",
                ));
            }
        };
        Ok(Self {
            id,
            thread: Some(thread),
        })
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            // SAFETY: readiness guarantees a message queue on this thread.
            while !thread.is_finished() && unsafe { PostThreadMessageW(self.id, STOP, 0, 0) } == 0 {
                thread::yield_now();
            }
            let _ = thread.join();
        }
    }
}
struct Manager {
    worker: Option<Worker>,
    epoch: Epoch,
    current: Option<Mode>,
    pending: Option<Option<Mode>>,
    callback: Arc<dyn Fn(Event) + Send + Sync>,
}
#[derive(Clone)]
pub struct Client {
    manager: Arc<Mutex<Manager>>,
}
impl Client {
    pub fn new(callback: impl Fn(Event) + Send + Sync + 'static) -> Self {
        Self {
            manager: Arc::new(Mutex::new(Manager {
                worker: None,
                epoch: Epoch::default(),
                current: None,
                pending: None,
                callback: Arc::new(callback),
            })),
        }
    }
    pub fn prepare(&self, mode: Option<Mode>) -> Result<(), String> {
        let mut m = self
            .manager
            .lock()
            .map_err(|_| "双击监听状态不可用".to_string())?;
        if m.pending.is_some() {
            return Err("双击监听设置正在保存，请稍候".into());
        }
        if mode.is_some() && m.worker.is_none() {
            m.worker = Some(
                Worker::start(m.epoch.clone(), m.callback.clone()).map_err(|e| e.to_string())?,
            );
        }
        m.pending = Some(mode);
        Ok(())
    }
    pub fn finish(&self, commit: bool) -> Result<(), String> {
        let mut m = self
            .manager
            .lock()
            .map_err(|_| "双击监听状态不可用".to_string())?;
        if let Some(mode) = m.pending.take()
            && commit
            && mode != m.current
        {
            m.epoch.publish(mode);
            m.current = mode;
        }
        if m.current.is_none() {
            m.worker.take();
        }
        Ok(())
    }
    #[cfg(test)]
    pub fn listening(&self) -> bool {
        self.manager.lock().unwrap().worker.is_some()
    }
}
impl Drop for Manager {
    fn drop(&mut self) {
        self.epoch.publish(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key(vk: u16) -> PhysicalKey {
        PhysicalKey {
            vk: vk.into(),
            scan: 1,
            extended: false,
        }
    }
    const MODES: [(Mode, u16, u16); 2] = [
        (Mode::Ctrl, VK_LCONTROL, VK_RCONTROL),
        (Mode::Alt, VK_LMENU, VK_RMENU),
    ];
    #[test]
    fn async_state_scan_excludes_the_current_hook_event() {
        assert!(!other_key_candidate(
            i32::from(VK_LCONTROL),
            u32::from(VK_LCONTROL)
        ));
        assert!(!other_key_candidate(
            i32::from(VK_RMENU),
            u32::from(VK_RMENU)
        ));
        assert!(!other_key_candidate(
            i32::from(VK_CONTROL),
            u32::from(VK_LCONTROL)
        ));
        assert!(!other_key_candidate(
            i32::from(VK_MENU),
            u32::from(VK_LMENU)
        ));
        assert!(other_key_candidate(
            i32::from(VK_RCONTROL),
            u32::from(VK_LCONTROL)
        ));
        assert!(other_key_candidate(0x41, u32::from(VK_LCONTROL)));
    }
    #[test]
    fn boundaries_and_triple_tap() {
        for (mode, left, right) in MODES {
            for k in [key(left), key(right)] {
                for (a, gap, b, expected) in [
                    (249, 300, 249, true),
                    (250, 300, 249, false),
                    (249, 300, 250, false),
                    (249, 301, 249, false),
                ] {
                    let mut d = Detector::new(mode);
                    assert!(!d.key(true, k, 0, false));
                    assert!(!d.key(false, k, a, false));
                    assert!(!d.key(true, k, a + gap, false));
                    assert_eq!(d.key(false, k, a + gap + b, false), expected);
                    if expected {
                        assert!(!d.key(true, k, 800, false));
                        assert!(!d.key(false, k, 810, false));
                    }
                }
            }
        }
    }
    #[test]
    fn repeated_down_cannot_restart_a_cancelled_tap_until_release() {
        for (mode, left, right) in MODES {
            for k in [key(left), key(right)] {
                let mut d = Detector::new(mode);
                assert!(!d.key(true, k, 0, false));
                assert!(!d.key(true, k, 500, false));
                d.reset(); // A mouse event during the long press.
                assert!(!d.key(true, k, 550, false));
                assert!(!d.key(false, k, 560, false));
                assert!(!d.key(true, k, 600, false));
                assert!(!d.key(false, k, 610, false));
                assert!(!d.key(true, k, 650, false));
                assert!(d.key(false, k, 660, false));
            }
        }
    }
    #[test]
    fn expired_tap_allows_a_new_pair_on_the_other_side() {
        for (mode, left, right) in MODES {
            let mut d = Detector::new(mode);
            assert!(!d.key(true, key(left), 0, false));
            assert!(!d.key(false, key(left), 10, false));
            assert!(!d.key(true, key(right), 311, false));
            assert!(!d.key(false, key(right), 321, false));
            assert!(!d.key(true, key(right), 350, false));
            assert!(d.key(false, key(right), 360, false));
        }
    }
    #[test]
    fn interference_cancels() {
        for (mode, left, right) in MODES {
            let k = key(left);
            for case in 0..6 {
                let mut d = Detector::new(mode);
                assert!(!d.key(true, k, 0, false));
                if case == 0 {
                    assert!(!d.key(true, k, 5, false));
                }
                assert!(!d.key(false, k, 10, false));
                match case {
                    1 => d.reset(), // mouse button or wheel
                    2 => {
                        assert!(!d.key(true, key(32), 12, false));
                        assert!(!d.key(false, key(32), 13, false));
                    }
                    _ => {}
                }
                let second = if case == 3 { key(right) } else { k };
                assert!(!d.key(true, second, 20, case == 4));
                assert!(!d.key(false, second, 30, case == 5));
            }
        }
    }
    #[test]
    fn reservation_rollback_and_disable_release_the_worker() {
        let client = Client::new(|_| {});
        assert!(!client.listening());
        client.prepare(Some(Mode::Ctrl)).unwrap();
        let epoch = client.manager.lock().unwrap().epoch.clone();
        assert_eq!(epoch.read() & 3, 0);
        client.finish(true).unwrap();
        let old = Ticket(epoch.clone(), epoch.read());
        client.prepare(Some(Mode::Alt)).unwrap();
        assert!(old.current());
        client.finish(false).unwrap();
        assert!(old.current());
        client.prepare(Some(Mode::Alt)).unwrap();
        client.finish(true).unwrap();
        assert!(!old.current());
        assert!(client.listening());
        client.prepare(None).unwrap();
        client.finish(true).unwrap();
        assert!(!client.listening());
    }
    #[test]
    fn new_input_cancels_pending_or_in_flight_ime_checks() {
        for (mode, _, _) in MODES {
            let epoch = Epoch::default();
            epoch.publish(Some(mode));
            let ticket = || Ticket(epoch.clone(), epoch.read());
            let mut listener = Listener {
                epoch: epoch.clone(),
                seen: epoch.read(),
                detector: Detector::new(mode),
                pending: Some((ticket(), Instant::now())),
                dispatched: true,
            };
            let in_flight = ticket();
            listener.cancel_dispatch();
            assert!(listener.pending.is_none());
            assert!(!in_flight.current());
            let next = ticket();
            listener.cancel_dispatch();
            assert!(next.current());
        }
    }
    #[test]
    fn stale_signals_are_discarded() {
        let epoch = Epoch::default();
        epoch.publish(Some(Mode::Ctrl));
        let event = Ticket(epoch.clone(), epoch.read());
        assert!(event.current());
        epoch.invalidate();
        assert!(!event.current());
        let event = Ticket(epoch.clone(), epoch.read());
        epoch.publish(None);
        epoch.publish(Some(Mode::Ctrl));
        assert!(!event.current());
    }
}
