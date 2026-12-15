//! One explicit request on the existing launch STA. No Shell fallback, timers or hooks.
use std::collections::BTreeMap;
use std::path::{Component, Path, Prefix};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::processes::{self, AppProcess, FileIdentity, SwitchScope};
use super::workspace::{Foreground, current_input_desktop};
use super::{group_launch, shell};
use crate::core::launch_groups::{Detection, Member, generic_host, supports_admin_launch};
use crate::core::model::AppItem;

const BUDGET: Duration = Duration::from_millis(300);
const STEP: Duration = Duration::from_millis(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Candidate {
    window: Foreground,
    born: u64,
    image: FileIdentity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Probe {
    Absent,
    Single(Candidate),
    Multiple,
    RunningWithoutWindow,
    Unknown,
    Changed,
}

#[derive(Default)]
struct Processes {
    births: BTreeMap<u32, u64>,
    outside_scope: bool,
    incomplete: bool,
}

impl Processes {
    fn record(&mut self, pid: u32, in_scope: Option<bool>, born: Option<u64>) {
        match (in_scope, born) {
            (Some(true), Some(born)) if pid != std::process::id() => {
                self.births.insert(pid, born);
            }
            (Some(false), _) => self.outside_scope = true,
            _ => self.incomplete = true,
        }
    }
}

// A windowless child contributes no ambiguity. An unreadable matching process
// could own another window, so even one known window isn't conclusive then.
fn classify(
    image: FileIdentity,
    processes: &Processes,
    windows: &[(Foreground, Option<bool>)],
) -> Probe {
    if processes.incomplete {
        return Probe::Unknown;
    }
    if processes.births.is_empty() {
        return if processes.outside_scope {
            Probe::Unknown
        } else {
            Probe::Absent
        };
    }
    let mut result = Probe::RunningWithoutWindow;
    for &(window, eligible) in windows {
        let Some(&born) = processes.births.get(&window.process()) else {
            continue;
        };
        match eligible {
            None => return Probe::Unknown,
            Some(false) => continue,
            Some(true) => {}
        }
        let candidate = Candidate {
            window,
            born,
            image,
        };
        result = match result {
            Probe::RunningWithoutWindow => Probe::Single(candidate),
            Probe::Single(first) if first == candidate => result,
            _ => Probe::Multiple,
        };
    }
    result
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Unsupported,
    Absent,
    Multiple,
    RunningWithoutWindow,
    Unknown,
    Changed,
    Cancelled,
    Denied,
    TimedOut,
    Switched,
}

#[derive(Debug)]
pub struct Report {
    pub outcome: Outcome,
    pub restore: Option<bool>,
    pub activation: Option<bool>,
    pub sampling: Duration,
    pub elapsed: Duration,
}

trait Desktop {
    fn elapsed(&self) -> Duration;
    fn cancelled(&self) -> bool;
    fn sample(&mut self) -> Probe;
    fn foreground(&self) -> Option<Foreground>;
    fn minimized_if_valid(&self, target: Candidate) -> Option<bool>;
    fn restore(&mut self, target: Foreground) -> Option<bool>;
    fn activate(&mut self, target: Foreground) -> Option<bool>;
    fn wait(&mut self, duration: Duration);
}

fn run(desktop: &mut impl Desktop, launcher: Foreground) -> Report {
    let mut report = Report {
        outcome: Outcome::Unknown,
        restore: None,
        activation: None,
        sampling: Duration::ZERO,
        elapsed: Duration::ZERO,
    };
    report.outcome = attempt(desktop, launcher, &mut report);
    report.elapsed = desktop.elapsed();
    report
}

fn attempt(d: &mut impl Desktop, launcher: Foreground, report: &mut Report) -> Outcome {
    let ready = |d: &dyn Desktop| !d.cancelled() && d.foreground() == Some(launcher);
    if !ready(d) {
        return Outcome::Cancelled;
    }
    let first = d.sample();
    report.sampling = d.elapsed();
    if !ready(d) {
        return Outcome::Cancelled;
    }
    if matches!(first, Probe::Single(_) | Probe::Absent) {
        // Re-read the shortcut and the entire candidate set, including any
        // newly opened second window. Never downgrade a race to "absent".
        let second = d.sample();
        report.sampling = d.elapsed();
        if !ready(d) {
            return Outcome::Cancelled;
        }
        if second != first {
            return Outcome::Changed;
        }
    }
    let target = match first {
        Probe::Single(candidate) => candidate,
        Probe::Absent => return Outcome::Absent,
        Probe::Multiple => return Outcome::Multiple,
        Probe::RunningWithoutWindow => return Outcome::RunningWithoutWindow,
        Probe::Unknown => return Outcome::Unknown,
        Probe::Changed => return Outcome::Changed,
    };

    // This limits retries, not the duration of a synchronous Win32 call.
    let deadline = report.sampling + BUDGET;
    for _ in 0..=32 {
        if d.cancelled() {
            return Outcome::Cancelled;
        }
        let iconic = d.minimized_if_valid(target);
        if d.cancelled() {
            return Outcome::Cancelled;
        }
        if d.elapsed() >= deadline {
            return Outcome::TimedOut;
        }
        let Some(iconic) = iconic else {
            return Outcome::Changed;
        };
        let foreground = d.foreground();
        if foreground == Some(target.window) {
            if !iconic {
                return Outcome::Switched;
            }
        } else if foreground.is_none() && (report.restore.is_some() || report.activation.is_some())
        {
            // Windows can briefly report no foreground during an asynchronous
            // transfer. Wait only for confirmation, never treat this as consent.
        } else if foreground != Some(launcher) {
            return Outcome::Cancelled;
        } else if iconic && report.restore.is_none() && report.activation.is_none() {
            report.restore = d.restore(target.window);
            if report.restore.is_none() {
                return Outcome::Cancelled;
            }
            if report.restore == Some(false) {
                return Outcome::Denied;
            }
        } else if !iconic && report.activation.is_none() {
            report.activation = d.activate(target.window);
            if report.activation.is_none() {
                return Outcome::Cancelled;
            }
            continue;
        } else if report.activation == Some(false) {
            return Outcome::Denied;
        }
        d.wait(STEP.min(deadline.saturating_sub(d.elapsed())));
    }
    Outcome::TimedOut
}

/// Cheap eligibility check. Never resolves a shortcut or looks at the desktop.
pub fn supported(item: &AppItem, member: Option<&Member>) -> bool {
    supports_admin_launch(item)
        && item.arguments.is_empty()
        && member.is_none_or(|m| {
            m.app_id == item.id && !m.launch_as_admin && m.running_rule.kind == Detection::Auto
        })
        && drive(Path::new(&item.path)).is_some()
        && drive(Path::new(if item.exec_path.is_empty() {
            &item.path
        } else {
            &item.exec_path
        }))
        .is_some()
}

fn drive(path: &Path) -> Option<u8> {
    let Component::Prefix(prefix) = path.components().next()? else {
        return None;
    };
    match prefix.kind() {
        Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) if path.is_absolute() => Some(letter),
        _ => None,
    }
}

fn local(path: &Path) -> bool {
    let Some(letter) = drive(path) else {
        return false;
    };
    let root = [letter as u16, b':' as u16, b'\\' as u16, 0];
    // SAFETY: NUL-terminated drive root. Accept removable, fixed and RAM drives.
    matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3 | 6)
}

fn checked_image(
    item: &AppItem,
    apartment: &shell::Apartment,
) -> Result<(std::path::PathBuf, FileIdentity), Probe> {
    if !local(Path::new(&item.path)) {
        return Err(Probe::Unknown);
    }
    let resolved = group_launch::checked_entry(item, apartment).map_err(|_| Probe::Changed)?;
    if !supported(&resolved, None) || !local(Path::new(&resolved.exec_path)) {
        return Err(Probe::Changed);
    }
    let path = Path::new(&resolved.exec_path)
        .canonicalize()
        .map_err(|_| Probe::Changed)?;
    if !local(&path)
        || generic_host(&path.to_string_lossy())
        || !path.is_file()
        || !crate::core::indexer::extension(&path.to_string_lossy(), "exe")
    {
        return Err(Probe::Changed);
    }
    let image = processes::file_identity(&path).map_err(|_| Probe::Unknown)?;
    Ok((path, image))
}

/// One allocation per queued switch. Its Arc identity never carries over
/// to another presentation, even when the same result is chosen again.
pub struct SwitchTicket {
    pub item: Arc<AppItem>,
    cancelled: AtomicBool,
    expected: OnceLock<Foreground>,
    blurred: AtomicBool,
}

impl SwitchTicket {
    pub fn new(item: Arc<AppItem>) -> Arc<Self> {
        Arc::new(Self {
            item,
            cancelled: AtomicBool::new(false),
            expected: OnceLock::new(),
            blurred: AtomicBool::new(false),
        })
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    // Focused(false) may precede the new foreground HWND. Once blurred,
    // forbid further requests and let the worker verify an in-flight transfer.
    pub fn awaiting_transfer(&self, owner: isize) -> bool {
        self.blurred.store(true, Ordering::Release);
        self.expected.get().is_some_and(|target| {
            Foreground::current()
                .is_none_or(|window| window == *target || window.hwnd() as isize == owner)
        })
    }

    pub(crate) fn can_submit(&self, owner: isize) -> bool {
        current_input_desktop()
            && Foreground::current().is_some_and(|window| window.hwnd() as isize == owner)
            && !self.cancelled()
    }

    pub fn matches(&self, item: &AppItem) -> bool {
        self.item.id == item.id
            && self.item.path == item.path
            && self.item.exec_path == item.exec_path
            && self.item.arguments == item.arguments
    }
}

struct Native<'a> {
    start: Instant,
    item: &'a AppItem,
    apartment: &'a shell::Apartment,
    scope: SwitchScope,
    ticket: &'a SwitchTicket,
    stopping: &'a AtomicBool,
    image: Option<FileIdentity>,
    launcher: Foreground,
}

/// Worker only. Each presentation owns a fresh cancellation flag. Set it on
/// hide, replacement or shutdown and never reset it for a later request.
pub fn switch(
    apartment: &shell::Apartment,
    owner: isize,
    item: &AppItem,
    member: Option<&Member>,
    ticket: &SwitchTicket,
    stopping: &AtomicBool,
) -> Report {
    let start = Instant::now();
    let stopped = |outcome| Report {
        outcome,
        restore: None,
        activation: None,
        sampling: Duration::ZERO,
        elapsed: start.elapsed(),
    };
    if !supported(item, member) {
        return stopped(Outcome::Unsupported);
    }
    let Some(launcher) = Foreground::identify(owner as HWND) else {
        return stopped(Outcome::Cancelled);
    };
    // SAFETY: only reads the calling thread ID. Never block the launcher's UI.
    if launcher.process() != std::process::id()
        || launcher.thread() == unsafe { GetCurrentThreadId() }
        || ticket.cancelled()
        || stopping.load(Ordering::Acquire)
    {
        return stopped(Outcome::Cancelled);
    }
    let Some(scope) = SwitchScope::current() else {
        return stopped(Outcome::Unknown);
    };
    run(
        &mut Native {
            start,
            item,
            apartment,
            scope,
            ticket,
            stopping,
            image: None,
            launcher,
        },
        launcher,
    )
}

impl Native<'_> {
    fn can_dispatch(&self) -> bool {
        // SAFETY: launcher is a borrowed HWND owned by this process.
        !self.cancelled()
            && !self.ticket.blurred.load(Ordering::Acquire)
            && unsafe { IsWindowVisible(self.launcher.hwnd()) != 0 }
            && self.foreground() == Some(self.launcher)
    }

    fn collect(&self, path: &Path, image: FileIdentity) -> std::io::Result<Processes> {
        let mut matched = Processes::default();
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
        processes::visit_processes(|pid, raw| {
            if self.ticket.cancelled() || self.stopping.load(Ordering::Acquire) {
                return Err(std::io::ErrorKind::Interrupted.into());
            }
            // Names only scope access failures. Hard links may have different names.
            let Ok((process, actual)) = AppProcess::open(pid).and_then(|process| {
                let actual = process.image_identity()?;
                Ok((process, actual))
            }) else {
                matched.incomplete |= String::from_utf16_lossy(raw).to_lowercase() == name;
                return Ok(());
            };
            if actual == image {
                matched.record(pid, self.scope.matches(pid, &process), process.born());
            }
            Ok(())
        })?;
        Ok(matched)
    }
}

impl Desktop for Native<'_> {
    fn elapsed(&self) -> Duration {
        self.start.elapsed()
    }

    fn cancelled(&self) -> bool {
        self.ticket.cancelled() || self.stopping.load(Ordering::Acquire) || !current_input_desktop()
    }

    fn foreground(&self) -> Option<Foreground> {
        Foreground::current()
    }

    fn sample(&mut self) -> Probe {
        let (path, image) = match checked_image(self.item, self.apartment) {
            Ok(pair) => pair,
            Err(probe) => return probe,
        };
        if self.image.replace(image).is_some_and(|old| old != image) {
            return Probe::Changed;
        }
        let Ok(processes) = self.collect(&path, image) else {
            return Probe::Unknown;
        };
        let mut snapshot = Windows {
            processes: &processes,
            windows: Vec::new(),
            cancelled: &self.ticket.cancelled,
        };
        if !processes.births.is_empty() && !processes.incomplete {
            // SAFETY: EnumWindows invokes the callback synchronously on this thread.
            if unsafe { EnumWindows(Some(visit_window), (&raw mut snapshot) as LPARAM) } == 0 {
                return Probe::Unknown;
            }
        }
        let probe = classify(image, &processes, &snapshot.windows);
        // A slow process scan must not allow a retargeted link to slip through.
        if matches!(probe, Probe::Single(_) | Probe::Absent)
            && !checked_image(self.item, self.apartment).is_ok_and(|(_, current)| current == image)
        {
            return Probe::Changed;
        }
        probe
    }

    fn minimized_if_valid(&self, target: Candidate) -> Option<bool> {
        let window = target.window;
        let pid = window.process();
        let process = AppProcess::open(pid).ok()?;
        if process.born()? != target.born
            || !self.scope.matches(pid, &process)?
            || process.image_identity().ok()? != target.image
            || !eligible(window)?
            || !window.exists()
        {
            return None;
        }
        // SAFETY: borrowed HWND, just checked against PID and thread.
        Some(unsafe { IsIconic(window.hwnd()) } != 0)
    }

    fn restore(&mut self, target: Foreground) -> Option<bool> {
        // Publish before the API call: Focused(false) can arrive before it returns.
        self.ticket.expected.get_or_init(|| target);
        // SAFETY: recheck at dispatch so a normal or maximized window is never restored.
        unsafe {
            (target.exists() && self.can_dispatch() && IsIconic(target.hwnd()) != 0)
                .then(|| ShowWindowAsync(target.hwnd(), SW_RESTORE) != 0)
        }
    }

    fn activate(&mut self, target: Foreground) -> Option<bool> {
        self.ticket.expected.get_or_init(|| target);
        // SAFETY: borrowed target, verified immediately before the one request.
        (target.exists() && self.can_dispatch())
            .then(|| unsafe { SetForegroundWindow(target.hwnd()) != 0 })
    }

    fn wait(&mut self, duration: Duration) {
        std::thread::sleep(duration)
    }
}

struct Windows<'a> {
    processes: &'a Processes,
    windows: Vec<(Foreground, Option<bool>)>,
    cancelled: &'a AtomicBool,
}

unsafe extern "system" fn visit_window(hwnd: HWND, data: LPARAM) -> i32 {
    // SAFETY: data points to the caller's exclusive stack snapshot for this enumeration.
    let snapshot = unsafe { &mut *(data as *mut Windows<'_>) };
    if snapshot.cancelled.load(Ordering::Acquire) {
        return 0;
    }
    if let Some(window) = Foreground::identify(hwnd)
        && snapshot.processes.births.contains_key(&window.process())
    {
        snapshot.windows.push((window, eligible(window)));
    }
    1
}

fn eligible(window: Foreground) -> Option<bool> {
    let hwnd = window.hwnd();
    // SAFETY: these queries borrow the HWND. The DWORD output is live and
    // correctly sized. A failed DWM query is not evidence of visibility.
    unsafe {
        if !window.external_application()
            || IsWindowVisible(hwnd) == 0
            || IsWindowEnabled(hwnd) == 0
            || GetAncestor(hwnd, GA_ROOT) != hwnd
            || !GetWindow(hwnd, GW_OWNER).is_null()
            || GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE)
                != 0
        {
            return Some(false);
        }
        let mut cloaked = 0u32;
        let status = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED as u32,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        );
        if !window.exists() {
            return None;
        }
        visible_on_desktop(status, cloaked)
    }
}

fn visible_on_desktop(status: i32, cloaked: u32) -> Option<bool> {
    (status >= 0).then_some(cloaked == 0)
}

#[cfg(test)]
mod tests;
