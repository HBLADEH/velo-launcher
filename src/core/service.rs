//! Bounded workers: discovery, Shell actions/writes, visible icons and updates.
//! Notifications are coalesced before crossing into the application's UI loop.

mod layout;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Condvar, Mutex, OnceLock, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};

use super::catalog::Catalog;
use super::config::Config;
use super::data::{ApplicationLibrary, DataStore, History, IndexCache, IndexLoad, MAX_HOME_PINS};
use super::group_layout::{LayoutMode, layout_eligibility};
use super::group_run::{Report, Retry, State as MemberState};
use super::icons::{self, Pixels};
use super::indexer::{self, Generation, Ticket};
use super::launch::Action;
use super::launch_groups::{self, Collection, DraftTicket, Group};
use super::model::AppItem;
use super::normalize::normalize;
use super::search_aliases::SearchAliases;
use super::storage;
use super::system_tools::{Prompt as SystemPrompt, needs_confirmation};
use super::workspace::{
    actions as workspace_action,
    config::{KEY as WORKSPACE_KEY, WorkspaceConfig},
};
use super::{DataError, JsonDocument, Result, library, telemetry, update};
use crate::platform::windows::group_layout::{self as windows_layout, batch};
use crate::platform::windows::{
    everything::{self, Worker as FileSearchWorker},
    group_launch, hotkey, http, icons as native_icons,
    instance::Identity,
    launch, preferences, shell, system_tools, updater,
    window_switch::{self, Outcome, SwitchTicket},
    workspace::Foreground,
    workspace_actions,
};
pub use layout::LayoutRequestError;

pub fn now() -> DateTime<Utc> {
    std::time::SystemTime::now().into()
}

pub struct Snapshot {
    pub catalog: Arc<Catalog>,
    pub config: Arc<Config>,
    pub history: Arc<History>,
    pub cache: Arc<IndexCache>,
    pub library: Arc<ApplicationLibrary>,
    pub groups: Arc<Collection>,
    pub groups_available: bool,
    pub enabled_workspace: Option<Arc<WorkspaceConfig>>,
}

pub struct LoadedIcon {
    pub key: String,
    pub pixels: Pixels,
}

pub struct IconTarget {
    key: String,
    item: Arc<AppItem>,
    size: u32,
}

impl IconTarget {
    pub fn new(item: Arc<AppItem>, size: u32) -> Self {
        let size = size.clamp(1, icons::SIZE);
        let key = format!("{}@{size}", item.icon_url);
        Self { key, item, size }
    }

    pub fn key(&self) -> &str {
        &self.key
    }
}

pub enum Event {
    MenuAvailability {
        ticket: u64,
        directory: bool,
        admin: bool,
    },
    GroupDetection {
        ticket: DraftTicket,
        result: Result<String>,
    },
    GroupSaved {
        request_id: u64,
        result: Result<GroupSave>,
    },
    GroupRun(Box<Report>),
    GroupCaptured {
        run_id: u64,
        result: std::result::Result<windows_layout::Capture, windows_layout::CaptureError>,
    },
    Snapshot(Arc<Snapshot>),
    Status {
        scanning: bool,
        notice: &'static str,
    },
    Icons {
        ticket: Ticket,
        items: Vec<LoadedIcon>,
    },
    SystemPrompt(SystemPrompt),
    GroupElevationPrompt {
        run_id: u64,
        name: String,
        members: Vec<String>,
    },
    Launched {
        id: String,
        intent: LaunchIntent,
        result: LaunchOutcome,
        history_saved: bool,
    },
    Managed {
        kind: &'static str,
        result: Result<String>,
    },
    Update(Box<UpdateState>),
    TelemetryPreview(Option<telemetry::Preview>),
    TelemetrySent,
    FileSearch {
        generation: u64,
        query: String,
        offset: u32,
        result: std::result::Result<(Vec<super::file_search::FileHit>, usize), everything::Error>,
    },
    FileOpened {
        generation: u64,
        locate: bool,
        result: std::result::Result<(), launch::Failure>,
    },
    DirectProbed {
        ticket: Ticket,
        target: DirectTarget,
        result: std::result::Result<(), launch::Failure>,
    },
    DirectOpened {
        ticket: Ticket,
        result: std::result::Result<(), launch::Failure>,
    },
    FileUtility {
        kind: &'static str,
        success: bool,
    },
    WorkspaceFinished {
        action: workspace_action::WorkspaceAction,
        result: std::result::Result<workspace_action::Success, workspace_action::Failure>,
    },
    WorkspaceUserActionFinished {
        kind: &'static str,
        ticket: i32,
        result: std::result::Result<workspace_action::Success, workspace_action::Failure>,
    },
}

#[derive(Clone, Default)]
pub struct UpdateState {
    pub busy: bool,
    pub progress: Option<InstallProgress>,
    pub message: String,
    pub info: Arc<update::Info>,
    pub scheduled: bool,
}

#[derive(Clone, Copy)]
pub enum InstallProgress {
    Preparing,
    Download(update::DownloadProgress),
    PreparingInstaller,
}

#[derive(Debug)]
pub enum GroupSave {
    // Each successful replacement owns a new collection, even for an edit
    // whose contents happen to be identical to the previous snapshot.
    Published(Arc<Collection>),
    RefreshFailed,
}

pub enum Manage {
    DeleteGroup(String, Arc<Collection>),
    Save(Box<Config>),
    SaveWorkspace(Box<WorkspaceConfig>),
    Pin(String, bool),
    MovePin {
        id: String,
        target: String,
    },
    DismissFrequent(String),
    SetFolderPinned(PathBuf, bool),
    SetAliases {
        id: String,
        text: String,
        release: Vec<StaleAlias>,
    },
    Import(Vec<PathBuf>),
    Delete(String),
    Backup,
    OpenBackups(isize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StaleAlias {
    pub alias: String,
    pub id: String,
}

#[derive(Debug)]
pub enum AliasSaveError {
    TargetMissing,
    GroupsUnavailable,
    Occupied { alias: String, name: String },
    Stale(Vec<StaleAlias>),
    RefreshFailed,
}

impl std::fmt::Display for AliasSaveError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TargetMissing => formatter.write_str("项目已失效，请重新选择应用。"),
            Self::GroupsUnavailable => formatter
                .write_str("启动组合无法读取。可以清空已有别名，请先恢复组合文件再添加别名。"),
            Self::Occupied { alias, name } => {
                write!(formatter, "「{alias}」已用于「{name}」，请换一个别名。")
            }
            Self::Stale(_) => formatter.write_str("这些别名仍绑定到当前找不到的项目。"),
            Self::RefreshFailed => formatter.write_str("别名已保存，列表刷新失败。请稍后重试。"),
        }
    }
}

impl std::error::Error for AliasSaveError {}
enum Work {
    TelemetryPreview,
    MenuAvailability(u64, Arc<AppItem>),
    GroupDetection(DraftTicket, PathBuf),
    SaveGroup {
        base: Arc<Collection>,
        request_id: u64,
        group: Group,
    },
    Group {
        id: String,
        retry: Option<Retry>,
        owner: isize,
        run_id: u64,
    },
    Launch(LaunchRequest, bool),
    Workspace(WorkspaceRequest),
    FileOpen {
        path: String,
        generation: u64,
        locate: bool,
        owner: isize,
    },
    DirectOpen {
        target: DirectTarget,
        ticket: Ticket,
        owner: isize,
    },
    DirectProbe {
        target: DirectTarget,
        ticket: Ticket,
    },
    FileUtility {
        kind: &'static str,
        executable: String,
    },
    Manage(Manage),
}

#[derive(Clone, Debug)]
pub enum DirectTarget {
    Url(String),
    Folder(String),
}

impl DirectTarget {
    fn available(&self, probe: impl FnOnce(&str) -> bool) -> bool {
        match self {
            Self::Url(_) => true,
            Self::Folder(path) => probe(path),
        }
    }

    pub(super) fn dispatch(
        &self,
        ticket: &Ticket,
        probe: impl FnOnce(&str) -> bool,
        open: impl FnOnce(&Self) -> std::result::Result<(), launch::Failure>,
    ) -> std::result::Result<(), launch::Failure> {
        // A slow directory check can outlive the query that requested it.
        if !ticket.current() || !self.available(probe) || !ticket.current() {
            return Err(launch::Failure::Unavailable);
        }
        open(self)
    }
}
#[derive(Clone)]
pub struct Options {
    pub hotkey: hotkey::Client,
    pub double_tap: crate::platform::windows::double_tap::Client,
    pub startup: Option<preferences::Startup>,
    pub identity: Identity,
}

struct IconRequest {
    ticket: Ticket,
    items: Vec<IconTarget>,
}
struct IconMailbox {
    request: Mutex<Option<IconRequest>>,
    wake: Condvar,
}

struct Shared {
    groups: OnceLock<storage::Store<Collection>>,
    group_run_id: AtomicU64,
    group_cancelled: AtomicBool,
    action_busy: AtomicBool,
    group_busy: AtomicU64,
    group_layout_worker: Mutex<Option<JoinHandle<()>>>,
    layout_cancel: Mutex<Option<Arc<windows_layout::Cancellation>>>,
    group_answer: Mutex<Option<(u64, SyncSender<bool>)>>,
    pending_groups: batch::Pending,
    directory: PathBuf,
    store: OnceLock<Arc<DataStore>>,
    snapshot: RwLock<Option<Arc<Snapshot>>>,
    // Writers serialize index/history/library acceptance. Readers only clone
    // the immutable Arc and never wait for disk operations on this mutex.
    commit: Mutex<()>,
    refresh: Generation,
    icon_generation: Generation,
    stopping: AtomicBool,
    system_answer: Mutex<Option<SyncSender<bool>>>,
    events: Mutex<(bool, VecDeque<Event>)>,
    notify: Box<dyn Fn() + Send + Sync>,
    icon_mailbox: IconMailbox,
    tools: RwLock<Vec<AppItem>>,
    options: Option<Options>,
}

impl Shared {
    fn identity(&self) -> Option<&Identity> {
        self.options.as_ref().map(|options| &options.identity)
    }

    fn telemetry_settings(&self) -> Option<telemetry::Settings> {
        let snapshot = self.snapshot().ok()??;
        Some(telemetry::Settings {
            enabled: snapshot.config.telemetry_enabled,
            everything: snapshot.config.everything.enabled,
            groups: !snapshot.groups.groups.is_empty(),
            workbench: snapshot.enabled_workspace.is_some(),
        })
    }

    fn telemetry_enabled(&self) -> bool {
        !self.stopping.load(Ordering::Acquire)
            && self
                .store
                .get()
                .and_then(|store| store.config.snapshot().ok())
                .is_some_and(|config| config.telemetry_enabled)
    }

    fn event(&self, event: Event) {
        if self.stopping.load(Ordering::Acquire) {
            return;
        }
        let scheduled = {
            let Ok(mut queue) = self.events.lock() else {
                return;
            };
            // Do not let an old worker coalesce away a newer receipt.
            let ticket = match &event {
                Event::GroupRun(r) => Some(r.run_id),
                Event::GroupCaptured { run_id, .. }
                | Event::GroupElevationPrompt { run_id, .. } => Some(*run_id),
                _ => None,
            };
            if let Some(id) = ticket {
                let active = self.group_busy.load(Ordering::Acquire);
                if active != id {
                    return;
                }
                if queue
                    .1
                    .iter()
                    .any(|old| matches!(old, Event::GroupRun(r) if r.run_id==id && r.done))
                {
                    return;
                }
            }
            // A single launch can be active. Other event types replace their
            // previous pending value, bounding this mailbox by the event types.
            queue
                .1
                .retain(|old| std::mem::discriminant(old) != std::mem::discriminant(&event));
            queue.1.push_back(event);
            !std::mem::replace(&mut queue.0, true)
        };
        if scheduled {
            (self.notify)();
        }
    }
    fn confirm_system_action(
        &self,
        prompt: SystemPrompt,
    ) -> std::result::Result<bool, launch::Failure> {
        self.confirm_launch(Event::SystemPrompt(prompt))
    }
    fn confirm_launch(&self, event: Event) -> std::result::Result<bool, launch::Failure> {
        let (answer, response) = sync_channel(1);
        {
            let mut pending = self
                .system_answer
                .lock()
                .map_err(|_| launch::Failure::Shell)?;
            if self.stopping.load(Ordering::Acquire) {
                return Err(launch::Failure::Cancelled);
            }
            *pending = Some(answer);
        }
        self.event(event);
        let accepted = response.recv().map_err(|_| launch::Failure::Cancelled)?;
        if self.stopping.load(Ordering::Acquire) {
            return Err(launch::Failure::Cancelled);
        }
        Ok(accepted)
    }
    fn status(&self, scanning: bool, notice: &'static str) {
        self.event(Event::Status { scanning, notice });
    }
    fn snapshot(&self) -> Result<Option<Arc<Snapshot>>> {
        self.snapshot
            .read()
            .map(|s| s.clone())
            .map_err(|_| DataError::new("read application snapshot", "poisoned lock"))
    }
    fn publish(&self, cache: Arc<IndexCache>) -> Result<()> {
        let store = self
            .store
            .get()
            .ok_or_else(|| DataError::new("publish catalog", "data not ready"))?;
        let config = store.config.snapshot()?;
        let history = store.history.snapshot()?;
        let original_library = store.library.snapshot()?;
        let mut library = original_library.as_ref().clone();
        for item in library
            .applications
            .iter_mut()
            .flatten()
            .chain(library.pinned.iter_mut().flatten())
        {
            item.icon_url = icons::signature(item);
        }
        let items = indexer::visible(
            cache.apps.as_deref().unwrap_or_default(),
            config.filter_noise,
        );
        let groups = self
            .groups
            .get()
            .map(|store| store.snapshot())
            .transpose()?
            .unwrap_or_else(|| Arc::new(Collection::default()));
        let snapshot = Arc::new(Snapshot {
            groups_available: self.groups.get().is_some(),
            enabled_workspace: WorkspaceConfig::read_enabled(&config).map(Arc::new),
            catalog: Arc::new(Catalog::with_groups(
                items,
                &library,
                &self
                    .tools
                    .read()
                    .map_err(|_| DataError::new("read system tools", "poisoned lock"))?,
                &groups,
            )),
            groups,
            config,
            history,
            cache,
            library: original_library,
        });
        *self
            .snapshot
            .write()
            .map_err(|_| DataError::new("publish catalog", "poisoned lock"))? =
            Some(snapshot.clone());
        self.event(Event::Snapshot(snapshot));
        Ok(())
    }
}

pub enum LaunchIntent {
    LaunchNormally,
    PreferExisting(Arc<SwitchTicket>),
    ActivateOnly {
        ticket: Arc<SwitchTicket>,
        run_id: u64,
        group_id: String,
    },
}

impl LaunchIntent {
    pub fn ticket(&self) -> Option<&Arc<SwitchTicket>> {
        match self {
            Self::LaunchNormally => None,
            Self::PreferExisting(ticket) | Self::ActivateOnly { ticket, .. } => Some(ticket),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaunchOutcome {
    Submitted,
    Switched,
    NeedsChoice(Outcome),
    Cancelled,
    Failed(launch::Failure),
}

impl LaunchOutcome {
    pub fn succeeded(self) -> bool {
        matches!(self, Self::Switched | Self::Submitted)
    }
}

impl Snapshot {
    pub fn switch_member(&self, group_id: &str, app_id: &str) -> Option<launch_groups::Member> {
        let plan = self.groups.expand(self.groups.find(group_id)?).ok()?;
        self.switch_target(&plan, app_id).cloned()
    }

    pub fn switch_target<'a>(
        &self,
        plan: &'a [launch_groups::Leaf],
        app_id: &str,
    ) -> Option<&'a launch_groups::Member> {
        let member = plan
            .iter()
            .map(|leaf| &leaf.member)
            .find(|m| m.is_app() && m.app_id == app_id)?;
        window_switch::supported(self.catalog.group_candidate(app_id)?, Some(member))
            .then_some(member)
    }
}

/// The serial worker keeps only the last completed plan. A deleted and recreated
/// group must not inherit an old authorization, even with identical contents.
struct ReportTargets {
    report: Report,
    base: std::sync::Weak<Collection>,
    plan: Vec<launch_groups::Leaf>,
    items: Vec<Option<Arc<AppItem>>>,
}

impl ReportTargets {
    fn accepts(&self, run_id: u64, group_id: &str, ticket: &SwitchTicket) -> bool {
        self.report.run_id == run_id
            && self.report.group_id == group_id
            && self
                .report
                .entries
                .iter()
                .zip(&self.items)
                .any(|(entry, item)| {
                    entry.state == MemberState::AlreadyRunning
                        && item.as_ref().is_some_and(|item| ticket.matches(item))
                })
    }

    fn current(&self, snapshot: &Snapshot) -> bool {
        self.base.ptr_eq(&Arc::downgrade(&snapshot.groups))
            && self.plan.iter().zip(&self.items).all(|(leaf, old)| {
                if !leaf.member.is_app() {
                    return true;
                }
                let id = &leaf.member.app_id;
                match (old, snapshot.catalog.group_candidate(id)) {
                    (Some(a), Some(b)) => {
                        a.path == b.path
                            && a.exec_path == b.exec_path
                            && a.arguments == b.arguments
                            && a.working_directory == b.working_directory
                    }
                    (None, None) => true,
                    _ => false,
                }
            })
    }
}

fn selected_plan(
    snapshot: &Snapshot,
    id: &str,
    retry: Option<&Retry>,
    last: Option<&ReportTargets>,
) -> Option<Vec<launch_groups::Leaf>> {
    // Published collections are already validated. Traverse members only.
    let mut plan = snapshot.groups.expand(snapshot.groups.find(id)?).ok()?;
    if let Some(retry) = retry {
        let last = last?;
        if !last.report.accepts(id, retry) || !last.current(snapshot) {
            return None;
        }
        plan.retain(|leaf| retry.only.contains(&leaf.entry_id()));
        if plan.len() != retry.only.len() || !plan.iter().all(|leaf| last.plan.contains(leaf)) {
            return None;
        }
    }
    Some(plan)
}

struct LaunchRequest {
    intent: LaunchIntent,
    id: String,
    query: String,
    action: Action,
    owner: isize,
}

struct WorkspaceRequest {
    action: workspace_action::WorkspaceAction,
    target: Option<(Foreground, workspace_actions::Application)>,
    owner: isize,
}

pub struct WorkspaceUserRequest {
    pub action: super::workspace::user_actions::UserAction,
    pub target: Option<(
        Foreground,
        workspace_actions::Application,
        Option<Foreground>,
    )>,
    pub owner: isize,
    pub epoch: Arc<std::sync::atomic::AtomicU64>,
    pub generation: u64,
    pub ticket: i32,
}

struct WorkspaceWorker {
    ticket: i32,
    thread: JoinHandle<()>,
}

pub struct Runtime {
    shared: Arc<Shared>,
    refresh: Option<SyncSender<()>>,
    actions: Option<SyncSender<Work>>,
    updates: Option<SyncSender<Option<updater::ProgressView>>>,
    file_search: Option<FileSearchWorker>,
    file_search_enabled: bool,
    update_busy: Arc<AtomicBool>,
    workers: Vec<JoinHandle<()>>,
    telemetry: Option<telemetry::Schedule>,
    workspace_user_worker: Mutex<Option<WorkspaceWorker>>,
}

impl Runtime {
    /// The caller holds the instance/data-directory guard. Returns immediately;
    /// cached data is loaded and the first scan runs entirely in the background.
    pub fn start(directory: &Path, notify: impl Fn() + Send + Sync + 'static) -> Result<Self> {
        Self::start_with_options(directory, None, notify)
    }
    pub fn start_with_options(
        directory: &Path,
        options: Option<Options>,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self> {
        let shared = Arc::new(Shared {
            groups: OnceLock::new(),
            group_run_id: AtomicU64::new(0),
            group_cancelled: AtomicBool::new(false),
            action_busy: AtomicBool::new(false),
            group_busy: AtomicU64::new(0),
            group_layout_worker: Mutex::default(),
            layout_cancel: Mutex::default(),
            group_answer: Mutex::default(),
            pending_groups: Default::default(),
            directory: directory.into(),
            store: OnceLock::new(),
            snapshot: RwLock::new(None),
            commit: Mutex::new(()),
            refresh: Generation::default(),
            icon_generation: Generation::default(),
            stopping: AtomicBool::new(false),
            system_answer: Mutex::new(None),
            events: Mutex::new((false, VecDeque::new())),
            notify: Box::new(notify),
            icon_mailbox: IconMailbox {
                request: Mutex::new(None),
                wake: Condvar::new(),
            },
            tools: RwLock::new(Vec::new()),
            options,
        });
        let (refresh, requests) = sync_channel(1);
        let (actions, launches) = sync_channel::<Work>(1);
        let mut runtime = Self {
            shared: shared.clone(),
            refresh: Some(refresh),
            actions: Some(actions),
            updates: None,
            file_search: None,
            file_search_enabled: false,
            update_busy: Arc::new(AtomicBool::new(false)),
            workers: Vec::new(),
            telemetry: (!telemetry::isolated(directory, shared.identity())
                && telemetry::environment_override().is_none())
            .then(|| telemetry::Schedule::new(Instant::now())),
            workspace_user_worker: Mutex::default(),
        };
        let scan_state = shared.clone();
        runtime.workers.push(
            std::thread::Builder::new()
                .name("velo-discovery".into())
                .spawn(move || {
                    let mut initialized = false;
                    loop {
                        if scan_state.stopping.load(Ordering::Acquire) {
                            break;
                        }
                        if !initialized {
                            match initialize(&scan_state) {
                                Ok(()) => initialized = true,
                                Err(error) => scan_state.status(
                                    false,
                                    if error.operation == "preserve pre-migration user data" {
                                        "接管前数据备份未通过，尚未打开用户数据；请检查磁盘空间、备份权限和目录链接后重试"
                                    } else {
                                        "读取应用数据失败，原文件已保留；请检查数据目录后刷新"
                                    },
                                ),
                            }
                        }
                        if initialized {
                            refresh_index(&scan_state);
                        }
                        let minutes = scan_state
                            .store
                            .get()
                            .and_then(|s| s.config.snapshot().ok())
                            .map_or(30, |c| c.refresh_minutes);
                        match requests.recv_timeout(Duration::from_secs(minutes as u64 * 60)) {
                            Ok(()) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                        }
                    }
                })
                .map_err(|e| DataError::new("start discovery worker", e))?,
        );
        let action_state = shared.clone();
        let refresh_after_action = runtime.refresh.clone();
        runtime.workers.push(
            std::thread::Builder::new()
                .name("velo-shell-actions".into())
                .spawn(move || {
                    let mut last_report = None;
                    while let Ok(request) = launches.recv() {
                        if action_state.stopping.load(Ordering::Acquire) {
                            break;
                        }
                        match request {
                            Work::TelemetryPreview => {
                                let preview =
                                    action_state.telemetry_settings().and_then(|settings| {
                                        telemetry::preview(
                                            &action_state.directory,
                                            action_state.identity(),
                                            settings,
                                        )
                                    });
                                action_state.event(Event::TelemetryPreview(preview));
                            }
                            Work::MenuAvailability(ticket, item) => {
                                let (directory, admin) = super::launch::menu_availability(&item);
                                action_state.event(Event::MenuAvailability {
                                    ticket,
                                    directory,
                                    admin,
                                });
                            }
                            Work::GroupDetection(ticket, path) => {
                                let result = (|| -> Result<String> {
                                    let path_text = path.to_string_lossy();
                                    if !path.is_absolute()
                                        || !indexer::extension(&path_text, "exe")
                                        || !std::fs::metadata(&path)
                                            .is_ok_and(|metadata| metadata.is_file())
                                    {
                                        return Err(DataError::new(
                                            "check group detection",
                                            "readable executable required",
                                        ));
                                    }
                                    Ok(path_text.into_owned())
                                })();
                                action_state.event(Event::GroupDetection { ticket, result });
                            }
                            Work::SaveGroup {
                                request_id,
                                group,
                                base,
                            } => {
                                let result =
                                    save_group_with_publish(&action_state, group, &base, |cache| {
                                        action_state.publish(cache)
                                    });
                                action_state.event(Event::GroupSaved { request_id, result });
                            }
                            Work::Group {
                                id,
                                retry,
                                owner,
                                run_id,
                            } => {
                                last_report = run_group(
                                    &action_state,
                                    &id,
                                    retry.as_ref(),
                                    last_report.as_ref(),
                                    owner,
                                    run_id,
                                );
                            }
                            Work::Launch(request, interactive) => {
                                let result = run_action(
                                    &action_state,
                                    &request,
                                    interactive,
                                    last_report.as_ref(),
                                );
                                action_state.event(Event::Launched {
                                    id: request.id,
                                    intent: request.intent,
                                    result: result.0,
                                    history_saved: result.1,
                                });
                            }
                            Work::Workspace(request) => {
                                let action = request.action;
                                let result = run_workspace(&action_state, request);
                                action_state.event(Event::WorkspaceFinished { action, result });
                            }
                            Work::FileOpen {
                                path,
                                generation,
                                locate,
                                owner,
                            } => {
                                let result = shell::Apartment::new()
                                    .map_err(|_| launch::Failure::Shell)
                                    .and_then(|_apartment| {
                                        launch::open_native(&path, owner, locate)
                                    });
                                action_state.event(Event::FileOpened {
                                    generation,
                                    locate,
                                    result,
                                });
                            }
                            Work::DirectOpen {
                                target,
                                ticket,
                                owner,
                            } => {
                                let result = shell::Apartment::new()
                                    .map_err(|_| launch::Failure::Shell)
                                    .and_then(|_apartment| {
                                        target.dispatch(
                                            &ticket,
                                            launch::ordinary_directory,
                                            |target| match target {
                                                DirectTarget::Url(url) => {
                                                    launch::shell_open_url(url, None)
                                                }
                                                DirectTarget::Folder(path) => {
                                                    launch::shell_open_path(path, owner, None)
                                                }
                                            },
                                        )
                                    });
                                action_state.event(Event::DirectOpened { ticket, result });
                            }
                            Work::DirectProbe { target, ticket } => {
                                let result = (ticket.current()
                                    && target.available(launch::ordinary_directory))
                                .then_some(())
                                .ok_or(launch::Failure::Unavailable);
                                action_state.event(Event::DirectProbed {
                                    ticket,
                                    target,
                                    result,
                                });
                            }
                            Work::FileUtility { kind, executable } => {
                                let success = shell::Apartment::new().is_ok_and(|_apartment| {
                                    if kind == "start" {
                                        everything::launch(&executable).is_ok()
                                    } else {
                                        launch::open_url("https://www.voidtools.com/downloads/")
                                            .is_ok()
                                    }
                                });
                                action_state.event(Event::FileUtility { kind, success });
                            }
                            Work::Manage(request) => {
                                let kind = match request {
                                    Manage::DeleteGroup(..) => "group_delete",
                                    Manage::Save(_) => "settings",
                                    Manage::SaveWorkspace(_) => "workspace",
                                    Manage::Import(_) => "import",
                                    Manage::Delete(_) => "delete",
                                    Manage::Pin(ref id, _) if id.starts_with("group:") => {
                                        "group_pin"
                                    }
                                    Manage::Pin(..) | Manage::SetFolderPinned(..) => "pin",
                                    Manage::MovePin { .. } => "reorder_pin",
                                    Manage::SetAliases { .. } => "search_aliases",
                                    Manage::DismissFrequent(_) => "dismiss_frequent",
                                    Manage::Backup => "backup",
                                    Manage::OpenBackups(_) => "open_backups",
                                };
                                let result = manage(&action_state, request);
                                if kind == "settings"
                                    && result.is_ok()
                                    && let Some(sender) = &refresh_after_action
                                {
                                    let _ = sender.try_send(());
                                }
                                action_state.event(Event::Managed { kind, result });
                            }
                        }
                    }
                })
                .map_err(|e| DataError::new("start Shell worker", e))?,
        );
        runtime.workers.push(
            std::thread::Builder::new()
                .name("velo-visible-icons".into())
                .spawn(move || icon_worker(&shared))
                .map_err(|e| DataError::new("start icon worker", e))?,
        );
        if runtime
            .shared
            .options
            .as_ref()
            .is_some_and(|options| !options.identity.is_scoop())
        {
            let (updates, update_requests) = sync_channel(1);
            let update_state = runtime.shared.clone();
            let busy = runtime.update_busy.clone();
            runtime.workers.push(
                std::thread::Builder::new()
                    .name("velo-updates".into())
                    .spawn(move || update_worker(&update_state, update_requests, &busy))
                    .map_err(|e| DataError::new("start update worker", e))?,
            );
            runtime.updates = Some(updates);
        }
        Ok(runtime)
    }

    pub fn refresh(&self) {
        self.shared.refresh.advance();
        if let Some(sender) = &self.refresh {
            let _ = sender.try_send(());
        }
    }
    pub fn configure_file_search(&mut self, enabled: bool) {
        self.file_search_enabled = enabled;
        if !enabled {
            if let Some(worker) = &self.file_search {
                worker.request_stop();
            }
            if self
                .file_search
                .as_ref()
                .is_some_and(FileSearchWorker::is_finished)
            {
                self.file_search.take();
            }
        }
    }
    pub fn cancel_file_search(&self) {
        if let Some(worker) = &self.file_search {
            worker.cancel();
        }
    }
    pub fn file_search(&mut self, query: String, generation: u64, offset: u32) -> bool {
        if !self.file_search_enabled
            || query.is_empty()
            || self.shared.stopping.load(Ordering::Acquire)
        {
            return false;
        }
        if self
            .file_search
            .as_ref()
            .is_some_and(|worker| worker.is_finished())
        {
            self.file_search.take();
        }
        if self
            .file_search
            .as_ref()
            .is_some_and(|worker| !worker.accepting())
        {
            return false;
        }
        if self.file_search.is_none() {
            let shared = self.shared.clone();
            self.file_search =
                match FileSearchWorker::start(move |generation, query, offset, result| {
                    shared.event(Event::FileSearch {
                        generation,
                        query,
                        offset,
                        result,
                    });
                }) {
                    Ok(worker) => Some(worker),
                    Err(_) => return false,
                };
        }
        self.file_search
            .as_ref()
            .is_some_and(|worker| worker.query(query, offset, generation))
    }
    pub fn open_file(&self, path: String, generation: u64, locate: bool, owner: isize) -> bool {
        self.group_work(Work::FileOpen {
            path,
            generation,
            locate,
            owner,
        })
    }
    pub fn open_direct(&self, target: DirectTarget, ticket: Ticket, owner: isize) -> bool {
        self.group_work(Work::DirectOpen {
            target,
            ticket,
            owner,
        })
    }
    pub fn probe_direct(&self, target: DirectTarget, ticket: Ticket) -> bool {
        self.group_work(Work::DirectProbe { target, ticket })
    }
    pub fn file_utility(&self, start: bool, executable: String) -> bool {
        self.group_work(Work::FileUtility {
            kind: if start { "start" } else { "site" },
            executable,
        })
    }
    pub fn drain(&self) -> Vec<Event> {
        let Ok(mut events) = self.shared.events.lock() else {
            return Vec::new();
        };
        events.0 = false;
        let drained: Vec<_> = events.1.drain(..).collect();
        drop(events);
        if let Some(ticket) = drained.iter().rev().find_map(|event| match event {
            Event::WorkspaceUserActionFinished { ticket, .. } => Some(*ticket),
            _ => None,
        }) {
            self.reap_workspace_action(ticket);
        }
        if drained.iter().any(|event| {
            matches!(
                event,
                Event::Launched { .. }
                    | Event::Managed { .. }
                    | Event::GroupDetection { .. }
                    | Event::GroupSaved { .. }
                    | Event::FileOpened { .. }
                    | Event::DirectProbed { .. }
                    | Event::DirectOpened { .. }
                    | Event::FileUtility { .. }
                    | Event::WorkspaceFinished { .. }
            )
        }) {
            self.shared.action_busy.store(false, Ordering::Release);
        }
        for event in &drained {
            let run_id = match event {
                Event::GroupRun(report) if report.done => report.run_id,
                Event::GroupCaptured { run_id, .. } => *run_id,
                _ => continue,
            };
            self.shared.finish_group(run_id);
        }
        drained
    }
    pub fn launch(&self, id: String, query: String, action: Action, owner: isize) -> bool {
        self.queue_launch(
            id,
            query,
            action,
            owner,
            false,
            LaunchIntent::LaunchNormally,
        )
    }
    pub fn launch_interactive(
        &self,
        id: String,
        query: String,
        action: Action,
        owner: isize,
        intent: LaunchIntent,
    ) -> bool {
        self.queue_launch(id, query, action, owner, true, intent)
    }
    fn queue_launch(
        &self,
        id: String,
        query: String,
        action: Action,
        owner: isize,
        interactive: bool,
        intent: LaunchIntent,
    ) -> bool {
        self.group_work(Work::Launch(
            LaunchRequest {
                intent,
                id,
                query,
                action,
                owner,
            },
            interactive,
        ))
    }
    pub fn answer_system_prompt(&self, accepted: bool) {
        if let Ok(mut pending) = self.shared.system_answer.lock()
            && let Some(answer) = pending.take()
        {
            let _ = answer.try_send(accepted);
        }
    }
    fn group_work(&self, work: Work) -> bool {
        if self.shared.stopping.load(Ordering::Acquire)
            || self.update_busy.load(Ordering::Acquire)
            || self.shared.action_busy.swap(true, Ordering::AcqRel)
        {
            return false;
        }
        if self
            .actions
            .as_ref()
            .is_some_and(|sender| sender.try_send(work).is_ok())
        {
            return true;
        }
        self.shared.action_busy.store(false, Ordering::Release);
        false
    }
    pub fn group_detection(&self, ticket: DraftTicket, path: PathBuf) -> bool {
        self.group_work(Work::GroupDetection(ticket, path))
    }
    pub fn check_menu_availability(&self, ticket: u64, item: Arc<AppItem>) {
        // This optional probe shares the bounded queue without claiming the
        // action slot, so "Open" can still be submitted while it is running.
        if !self.shared.stopping.load(Ordering::Acquire)
            && let Some(sender) = &self.actions
        {
            let _ = sender.try_send(Work::MenuAvailability(ticket, item));
        }
    }
    pub fn workspace(
        &self,
        action: workspace_action::WorkspaceAction,
        target: Option<(Foreground, workspace_actions::Application)>,
        owner: isize,
    ) -> bool {
        self.group_work(Work::Workspace(WorkspaceRequest {
            action,
            target,
            owner,
        }))
    }

    pub fn workspace_user(&mut self, request: WorkspaceUserRequest) -> bool {
        let slot = self
            .workspace_user_worker
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.shared.stopping.load(Ordering::Acquire)
            || self.update_busy.load(Ordering::Acquire)
            || slot
                .as_ref()
                .is_some_and(|worker| !worker.thread.is_finished())
        {
            return false;
        }
        if let Some(worker) = slot.take() {
            let _ = worker.thread.join();
        }
        // A long batch or shortcut sequence cannot block the Launcher action
        // queue. Permit one in-flight action and release the thread on completion.
        let shared = self.shared.clone();
        let ticket = request.ticket;
        *slot = std::thread::Builder::new()
            .name("velo-workspace-action".into())
            .spawn(move || {
                let WorkspaceUserRequest {
                    action,
                    target,
                    owner,
                    epoch,
                    generation,
                    ..
                } = request;
                let kind = action.action.kind();
                let result = workspace_actions::execute_user(&action, target, owner, || {
                    shared.stopping.load(Ordering::Acquire)
                        || epoch.load(Ordering::Acquire) != generation
                });
                drop(action);
                drop(epoch);
                shared.event(Event::WorkspaceUserActionFinished {
                    kind,
                    ticket,
                    result,
                });
            })
            .ok()
            .map(|thread| WorkspaceWorker { ticket, thread });
        slot.is_some()
    }

    fn reap_workspace_action(&self, ticket: i32) {
        let mut slot = self
            .workspace_user_worker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // The action has already released its request and target. Drop the
        // handle without joining the worker while it finishes its notification.
        // An older completion can be queued when the next action starts.
        if slot.as_ref().is_some_and(|worker| worker.ticket == ticket) {
            slot.take();
        }
    }
    pub fn launch_group(&self, id: String, retry: Option<Retry>, owner: isize) -> Option<u64> {
        let run_id = self.begin_group()?;
        if self.group_work(Work::Group {
            id,
            retry,
            owner,
            run_id,
        }) {
            Some(run_id)
        } else {
            self.shared.finish_group(run_id);
            None
        }
    }
    pub fn cancel_group(&self) {
        self.shared.group_cancelled.store(true, Ordering::Release);
        if let Some(cancel) = self
            .shared
            .layout_cancel
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            && cancel.cancel().is_err()
        {
            crate::diagnostic!("event=group_cancel_signal_failed");
        }
        self.answer_group_prompt(self.shared.group_busy.load(Ordering::Acquire), false);
    }
    pub fn is_pinned(&self, id: &str) -> bool {
        self.shared
            .snapshot()
            .ok()
            .flatten()
            .is_some_and(|snapshot| snapshot.library.has_pin(id) || snapshot.groups.is_pinned(id))
    }

    pub fn group_snapshot(&self) -> Option<Arc<Collection>> {
        self.shared.groups.get()?.snapshot().ok()
    }
    pub fn save_group(&self, request_id: u64, group: Group, base: Arc<Collection>) -> bool {
        self.group_work(Work::SaveGroup {
            request_id,
            group,
            base,
        })
    }

    pub fn manage(&self, request: Manage) -> bool {
        self.group_work(Work::Manage(request))
    }
    pub fn telemetry_isolated(&self) -> bool {
        telemetry::isolated(&self.shared.directory, self.shared.identity())
    }

    pub fn request_telemetry_preview(&self) -> bool {
        self.actions
            .as_ref()
            .is_some_and(|sender| sender.try_send(Work::TelemetryPreview).is_ok())
    }

    pub fn telemetry_scheduled(&self) -> bool {
        self.telemetry.is_some()
    }

    // Only the clock and in-memory eligibility checks run on the UI thread.
    pub fn check_telemetry(&mut self) {
        let Some(schedule) = &mut self.telemetry else {
            return;
        };
        let Some(today) = preferences::local_date() else {
            return;
        };
        let shared = self.shared.clone();
        schedule.poll(
            Instant::now(),
            today,
            || self.shared.telemetry_enabled(),
            move || {
                if let Some(settings) = shared.telemetry_settings()
                    && telemetry::report(
                        &shared.directory,
                        today,
                        shared.identity(),
                        settings,
                        || shared.telemetry_enabled(),
                    )
                    .is_some()
                {
                    shared.event(Event::TelemetrySent);
                }
            },
        );
    }

    /// An install request carries the current window settings. None only checks releases.
    pub fn update(&self, install: Option<updater::ProgressView>) -> bool {
        let Some(sender) = &self.updates else {
            return false;
        };
        if self.shared.stopping.load(Ordering::Acquire)
            || self.shared.group_busy.load(Ordering::Acquire) != 0
            || self.shared.action_busy.load(Ordering::Acquire)
            || self.update_busy.swap(true, Ordering::AcqRel)
        {
            return false;
        }
        if sender.try_send(install).is_ok() {
            return true;
        }
        self.update_busy.store(false, Ordering::Release);
        false
    }
    pub fn icons(&self, items: Vec<IconTarget>) {
        self.cancel_icons();
        if items.is_empty() {
            return;
        }
        let ticket = self.shared.icon_generation.ticket();
        if let Ok(mut request) = self.shared.icon_mailbox.request.lock() {
            *request = Some(IconRequest {
                ticket,
                items: items.into_iter().take(96).collect(),
            });
            self.shared.icon_mailbox.wake.notify_one();
        }
    }
    pub fn cancel_icons(&self) {
        self.shared.icon_generation.advance();
        if let Ok(mut request) = self.shared.icon_mailbox.request.lock() {
            *request = None;
        }
    }
    pub fn stop(&mut self) {
        self.shared.stopping.store(true, Ordering::Release);
        self.cancel_group();
        if let Some(worker) = self
            .workspace_user_worker
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            let _ = worker.thread.join();
        }
        // Dropping the reply wakes a launch even if its prompt never reached the UI.
        if let Ok(mut pending) = self.shared.system_answer.lock() {
            pending.take();
        }
        self.shared.refresh.advance();
        self.cancel_icons();
        self.shared.icon_mailbox.wake.notify_all();
        self.refresh.take();
        self.actions.take();
        self.updates.take();
        self.file_search.take();
        let pulse = self
            .telemetry
            .take()
            .and_then(|mut schedule| schedule.take_worker());
        for worker in self.workers.drain(..).chain(pulse) {
            if worker.join().is_err() {
                crate::diagnostic!("event=worker_shutdown_error");
            }
        }
        if let Some(worker) = self
            .shared
            .group_layout_worker
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            && worker.join().is_err()
        {
            crate::diagnostic!("event=group_layout_shutdown_error");
        }
    }
}
impl Drop for Runtime {
    fn drop(&mut self) {
        self.stop();
    }
}

struct HotkeyReservation<'a>(&'a hotkey::Client, bool);
impl Drop for HotkeyReservation<'_> {
    fn drop(&mut self) {
        if !self.1 && self.0.finish(false).is_err() {
            crate::diagnostic!("event=hotkey_reservation_cleanup_failed");
        }
    }
}

struct DoubleTapReservation<'a>(&'a crate::platform::windows::double_tap::Client, bool);
impl Drop for DoubleTapReservation<'_> {
    fn drop(&mut self) {
        if !self.1 && self.0.finish(false).is_err() {
            crate::diagnostic!("event=double_tap_reservation_cleanup_failed");
        }
    }
}

fn check_group_base(current: &Collection, base: &Collection) -> Result<()> {
    if !std::ptr::eq(current, base) {
        return Err(DataError::new("stale launch group", "collection changed"));
    }
    Ok(())
}

#[cfg(test)]
fn save_group(shared: &Shared, group: Group) -> Result<GroupSave> {
    save_group_with_publish(
        shared,
        group,
        shared.snapshot()?.unwrap().groups.as_ref(),
        |cache| shared.publish(cache),
    )
}

fn save_group_with_publish(
    shared: &Shared,
    group: Group,
    base: &Collection,
    publish: impl Fn(Arc<IndexCache>) -> Result<()>,
) -> Result<GroupSave> {
    let _commit = shared
        .commit
        .lock()
        .map_err(|_| DataError::new("commit launch group", "poisoned lock"))?;
    let snapshot = shared
        .snapshot()?
        .ok_or_else(|| DataError::new("save launch group", "not initialized"))?;
    let groups = shared
        .groups
        .get()
        .ok_or_else(|| DataError::new("save launch group", "groups unavailable"))?;
    let library = shared
        .store
        .get()
        .ok_or_else(|| DataError::new("save launch group", "not initialized"))?
        .library
        .snapshot()?;
    let committed = groups.update(|current| {
        check_group_base(current, base)?;
        let previous = current
            .groups
            .iter()
            .find(|existing| existing.id == group.id);
        if let Ok(aliases) = SearchAliases::read(&library) {
            let existing = previous
                .map(group_terms)
                .into_iter()
                .flatten()
                .collect::<Vec<_>>();
            for term in group_terms(&group).filter(|term| !existing.contains(term)) {
                if let Some(id) = manual_alias_owners(&aliases, &term).next() {
                    let name = snapshot
                        .catalog
                        .item(id)
                        .map_or("当前找不到的应用", |item| &item.name);
                    return Err(DataError::new(
                        "validate launch group against search aliases",
                        AliasSaveError::Occupied {
                            alias: term.clone(),
                            name: name.into(),
                        },
                    ));
                }
            }
        }
        if group.members.iter().any(|member| {
            if !member.is_app() {
                return false;
            }
            if member.launch_as_admin
                && snapshot
                    .catalog
                    .item(&member.app_id)
                    .is_some_and(|app| !launch_groups::supports_admin_launch(app))
            {
                return true;
            }
            !previous.is_some_and(|existing| {
                existing
                    .members
                    .iter()
                    .any(|old| old.app_id == member.app_id)
            }) && snapshot.catalog.group_candidate(&member.app_id).is_none()
        }) {
            return Err(DataError::new(
                "validate launch group member",
                "new member no longer available",
            ));
        }
        current.with_group(group)
    })?;
    match publish(snapshot.cache.clone()) {
        Ok(()) => return Ok(GroupSave::Published(committed)),
        Err(error) => crate::diagnostic!(
            "event=group_save_publish_failed operation={}",
            error.operation
        ),
    }

    // A replacement already reached disk. Check it and try to refresh the list
    // without writing again or granting this request permission to launch.
    let on_disk = storage::read::<Collection>(&shared.directory.join("launch-groups.json"));
    if on_disk.is_ok_and(|value| value == *committed)
        && let Err(error) = publish(snapshot.cache.clone())
    {
        crate::diagnostic!(
            "event=group_save_refresh_failed operation={}",
            error.operation
        );
    }
    Ok(GroupSave::RefreshFailed)
}

fn group_terms(group: &Group) -> impl Iterator<Item = String> {
    std::iter::once(&group.name)
        .chain(&group.aliases)
        .map(|term| normalize(term))
}

fn manual_alias_owners<'a>(
    aliases: &'a SearchAliases,
    normalized: &'a str,
) -> impl Iterator<Item = &'a str> {
    aliases.by_id.iter().filter_map(move |(id, names)| {
        names
            .iter()
            .any(|name| normalize(name) == normalized)
            .then_some(id.as_str())
    })
}

fn set_search_aliases(
    library: &ApplicationLibrary,
    snapshot: &Snapshot,
    id: &str,
    names: Vec<String>,
    release: &[StaleAlias],
) -> Result<ApplicationLibrary> {
    let error = |reason| DataError::new("set search aliases", reason);
    if !snapshot.catalog.alias_eligible(id) {
        return Err(error(AliasSaveError::TargetMissing));
    }
    let mut aliases = SearchAliases::read(library)
        .map_err(|reason| DataError::new("read search aliases", reason))?;
    let previous = aliases.by_id.get(id);
    let mut stale = Vec::new();
    for name in &names {
        let term = normalize(name);
        if previous.is_some_and(|previous| previous.iter().any(|alias| normalize(alias) == term)) {
            continue;
        }
        if !snapshot.groups_available {
            return Err(error(AliasSaveError::GroupsUnavailable));
        }
        if let Some(owner) = snapshot.catalog.reserved_alias_owner(&term) {
            return Err(error(AliasSaveError::Occupied {
                alias: name.clone(),
                name: owner.into(),
            }));
        }
        for other in manual_alias_owners(&aliases, &term).filter(|other| *other != id) {
            if let Some(item) = snapshot
                .catalog
                .item(other)
                .filter(|_| snapshot.catalog.alias_eligible(other))
            {
                return Err(error(AliasSaveError::Occupied {
                    alias: name.clone(),
                    name: item.name.clone(),
                }));
            }
            stale.push(StaleAlias {
                alias: term.clone(),
                id: other.into(),
            });
        }
    }
    if stale.iter().any(|binding| !release.contains(binding)) {
        return Err(error(AliasSaveError::Stale(stale)));
    }
    for binding in stale {
        if let Some(names) = aliases.by_id.get_mut(&binding.id) {
            names.retain(|name| normalize(name) != binding.alias);
            if names.is_empty() {
                aliases.by_id.remove(&binding.id);
            }
        }
    }
    if names.is_empty() {
        aliases.by_id.remove(id);
    } else {
        aliases.by_id.insert(id.to_owned(), names);
    }
    let mut next = library.clone();
    aliases.write(&mut next)?;
    Ok(next)
}

fn manage(shared: &Shared, request: Manage) -> Result<String> {
    let _commit = shared
        .commit
        .lock()
        .map_err(|_| DataError::new("commit application change", "poisoned lock"))?;
    let store = shared
        .store
        .get()
        .ok_or_else(|| DataError::new("commit application change", "not initialized"))?;
    let snapshot = shared
        .snapshot()?
        .ok_or_else(|| DataError::new("commit application change", "not initialized"))?;
    let message = match request {
        Manage::DeleteGroup(id, base) => {
            shared
                .groups
                .get()
                .ok_or_else(|| DataError::new("delete launch group", "groups unavailable"))?
                .update(|current| {
                    check_group_base(current, &base)?;
                    current.without_group(&id)
                })?;
            "启动组合已删除".into()
        }
        Manage::Save(mut config) => {
            config.validate()?;
            let key = hotkey::Key::parse(&config.hotkey)
                .map_err(|e| DataError::new("validate global hotkey", e))?;
            let options = shared
                .options
                .as_ref()
                .ok_or_else(|| DataError::new("save settings", "platform not configured"))?;
            let double_tap = crate::platform::windows::double_tap::Mode::parse(&config.double_tap)
                .map_err(|e| DataError::new("validate double-tap mode", e))?;
            options
                .double_tap
                .prepare(double_tap)
                .map_err(|e| DataError::new("reserve double-tap listener", e))?;
            let mut double_tap_reservation = DoubleTapReservation(&options.double_tap, false);
            options
                .hotkey
                .prepare(key)
                .map_err(|e| DataError::new("reserve global hotkey", e))?;
            let mut reservation = HotkeyReservation(&options.hotkey, false);
            // Saving an enabled entry also refreshes its command after a move
            // and revalidates older entries that Windows could not execute.
            let mut startup = match &options.startup {
                Some(startup)
                    if config.launch_at_startup
                        || config.launch_at_startup != snapshot.config.launch_at_startup =>
                {
                    Some(startup.change(config.launch_at_startup)?)
                }
                Some(_) => None,
                None => {
                    config.launch_at_startup = false;
                    None
                }
            };
            if let Err(error) = store.config.update(|current| {
                if let Some(value) = current.unknown.get(WORKSPACE_KEY) {
                    config.unknown.insert(WORKSPACE_KEY.into(), value.clone());
                } else {
                    config.unknown.remove(WORKSPACE_KEY);
                }
                Ok(*config)
            }) {
                if let Some(startup) = &mut startup {
                    startup.rollback()?;
                }
                return Err(error);
            }
            options
                .hotkey
                .finish(true)
                .map_err(|e| DataError::new("commit global hotkey", e))?;
            reservation.1 = true;
            options
                .double_tap
                .finish(true)
                .map_err(|e| DataError::new("commit double-tap listener", e))?;
            double_tap_reservation.1 = true;
            if let Some(startup) = startup {
                startup.commit();
            }
            // Cancel scans made with the previous settings before releasing
            // the commit lock; none may slip in between save and rescheduling.
            shared.refresh.advance();
            "设置已保存".into()
        }
        Manage::SaveWorkspace(mut layout) => {
            layout.validate()?;
            workspace_actions::review_scripts(&mut layout.dual)?;
            let committed = store.config.snapshot()?;
            let raw_workspace = committed.unknown.get(WORKSPACE_KEY);
            if raw_workspace.is_some() {
                WorkspaceConfig::read(&committed)?;
            }
            if raw_workspace.is_some_and(WorkspaceConfig::needs_layout_backup)
                || layout.has_launch_group_action()
                    && !raw_workspace.is_some_and(WorkspaceConfig::raw_has_launch_group_action)
            {
                store.config.backup(&shared.directory.join("backups"))?;
            }
            let value = super::defaults(&layout)?;
            store.config.update(|current| {
                let mut config = current.clone();
                config.unknown.insert(WORKSPACE_KEY.into(), value);
                Ok(config)
            })?;
            "工作台设置已保存".into()
        }
        Manage::Pin(id, pinned) => {
            if pinned {
                check_home_pin_limit(&snapshot, &id)?;
            }
            if id.starts_with("group:") {
                shared
                    .groups
                    .get()
                    .ok_or_else(|| DataError::new("pin launch group", "groups unavailable"))?
                    .update(|groups| groups.with_pin(&id, pinned))?;
            } else {
                store
                    .library
                    .update(|library| snapshot.catalog.with_pin(library, &id, pinned))?;
            }
            if pinned {
                "已固定到首页"
            } else {
                "已取消固定"
            }
            .into()
        }
        Manage::MovePin { id, target } => {
            let order = snapshot.catalog.pin_order_after_move(&id, &target)?;
            store.library.update(|library| {
                let mut next = library.clone();
                next.pin_order = order;
                Ok(next)
            })?;
            "已保存固定顺序".into()
        }
        Manage::DismissFrequent(id) => {
            if snapshot.catalog.item(&id).is_none() {
                return Err(DataError::new(
                    "dismiss frequent item",
                    "item no longer available",
                ));
            }
            let launch_count = snapshot.history.launch_count(&id);
            store.library.update(|library| {
                let mut next = library.clone();
                next.frequent_dismissals
                    .retain(|id, count| *count == snapshot.history.launch_count(id));
                next.frequent_dismissals.insert(id, launch_count);
                Ok(next)
            })?;
            "已移出常用项目。再次打开后可重新参与排序".into()
        }
        Manage::SetFolderPinned(path, pinned) => {
            let id = library::folder_id(&path)?;
            if pinned {
                let current = store.library.snapshot()?;
                if !current.has_pin(&id) {
                    check_home_pin_limit(&snapshot, &id)?;
                    let folder = library::folder(&path)?;
                    store
                        .library
                        .update(|library| library.with_new_pin(&folder))?;
                }
                "已将文件夹固定到首页"
            } else {
                store
                    .library
                    .update(|library| snapshot.catalog.with_pin(library, &id, false))?;
                "已取消固定文件夹"
            }
            .into()
        }
        Manage::SetAliases { id, text, release } => {
            let names = SearchAliases::parse(&text)
                .map_err(|error| DataError::new("validate search aliases", error))?;
            store
                .library
                .update(|library| set_search_aliases(library, &snapshot, &id, names, &release))?;
            shared.publish(snapshot.cache.clone()).map_err(|error| {
                crate::diagnostic!(
                    "event=alias_save_publish_failed operation={}",
                    error.operation
                );
                DataError::new("publish search aliases", AliasSaveError::RefreshFailed)
            })?;
            return Ok("搜索别名已保存".into());
        }
        Manage::Import(paths) => {
            let apartment = shell::Apartment::new()?;
            let imported = library::import(
                store.library.snapshot()?.as_ref(),
                &paths,
                &mut shell::ShortcutResolver(&apartment),
            )?;
            if imported.added > 0 {
                store.library.update(|_| Ok(imported.library))?;
            }
            format!(
                "已添加 {} 个项目 · {} 个项目无法导入",
                imported.added, imported.rejected
            )
        }
        Manage::Delete(id) => {
            store
                .library
                .update(|library| library::delete(library, &id))?;
            "已移除自定义项目及其固定项，磁盘内容保留".into()
        }
        Manage::Backup => storage::backup_settings(&shared.directory)?
            .to_string_lossy()
            .into_owned(),
        Manage::OpenBackups(owner) => {
            let directory = shared.directory.join("backups");
            std::fs::create_dir_all(&directory)
                .map_err(|e| DataError::new("create backup directory", e))?;
            let path = directory.to_string_lossy().into_owned();
            let item = AppItem {
                path: path.clone(),
                exec_path: path,
                ..AppItem::default()
            };
            launch::execute(&shell::Apartment::new()?, owner, &item, Action::Launch)
                .map_err(|e| DataError::new("open backup directory", format!("{e:?}")))?;
            String::new()
        }
    };
    shared.publish(snapshot.cache.clone())?;
    Ok(message)
}

fn check_home_pin_limit(snapshot: &Snapshot, id: &str) -> Result<()> {
    if snapshot.library.has_pin(id) || snapshot.groups.is_pinned(id) {
        return Ok(());
    }
    let applications = snapshot.library.pinned.as_ref().map_or(0, Vec::len);
    if applications + snapshot.groups.pinned_ids().count() >= MAX_HOME_PINS {
        return Err(DataError::new("add home pin", "200 pin limit"));
    }
    Ok(())
}

fn update_worker(
    shared: &Shared,
    requests: std::sync::mpsc::Receiver<Option<updater::ProgressView>>,
    busy: &AtomicBool,
) {
    let portable_distribution = shared
        .options
        .as_ref()
        .is_some_and(|options| options.identity.is_portable());
    let mut client = if portable_distribution {
        update::Client::for_portable(http::Http)
    } else {
        update::Client::for_build(http::Http)
    };
    let mut state = UpdateState::default();
    let startup_failure = match updater::take_install_failure(&shared.directory.join("updates")) {
        Ok(message) => message,
        Err(error) => {
            crate::diagnostic!("event=update_result_failed operation={}", error.operation);
            None
        }
    };
    if let Some(message) = &startup_failure {
        state.message.clone_from(message);
        shared.event(Event::Update(Box::new(state.clone())));
    }
    let mut first = true;
    loop {
        let (view, automatic) = if first {
            first = false;
            match requests.recv_timeout(Duration::from_secs(12)) {
                Ok(install) => (install, false),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if !shared
                        .store
                        .get()
                        .and_then(|s| s.config.snapshot().ok())
                        .is_some_and(|c| c.auto_check_updates)
                    {
                        continue;
                    }
                    if busy.swap(true, Ordering::AcqRel) {
                        continue;
                    }
                    (None, true)
                }
                Err(_) => return,
            }
        } else {
            match requests.recv() {
                Ok(install) => (install, false),
                Err(_) => return,
            }
        };
        if shared.stopping.load(Ordering::Acquire) {
            return;
        }
        let install = view.is_some();
        state.busy = true;
        state.progress = (install && !portable_distribution).then_some(InstallProgress::Preparing);
        state.scheduled = false;
        state.message = if install && portable_distribution {
            "正在打开发布页…"
        } else if install {
            "正在连接更新服务器…"
        } else {
            "正在检查更新…"
        }
        .into();
        shared.event(Event::Update(Box::new(state.clone())));
        let result = (|| -> Result<()> {
            if install && portable_distribution {
                state.message = match state.info.manual_update.as_deref() {
                    Some(url) if launch::open_url(url).is_ok() => {
                        "请下载免安装 ZIP，退出 Velo 后更新程序，保留 data 文件夹"
                    }
                    Some(_) => "无法打开浏览器，请前往 GitHub 的 Velo 发布页下载免安装 ZIP",
                    None => "请先检查是否有免安装版更新",
                }
                .into();
                return Ok(());
            }
            let info = Arc::new(client.check(update::CURRENT, &shared.stopping)?);
            state.info = info.clone();
            let Some(view) = view else {
                state.message = if state.info.release.is_none() {
                    "当前已是最新版本".into()
                } else if let Some(release) = state
                    .info
                    .release
                    .as_ref()
                    .filter(|_| portable_distribution)
                {
                    format!("发现新版本 {}，请从发布页下载免安装 ZIP", release.tag_name)
                } else if state.info.portable.is_none() && state.info.installer.is_none() {
                    "发布页尚未提供 Rust 版本更新包".into()
                } else {
                    format!(
                        "发现新版本 {}",
                        state
                            .info
                            .release
                            .as_ref()
                            .map_or("", |r| r.tag_name.as_str())
                    )
                };
                return Ok(());
            };
            let release = info
                .release
                .as_ref()
                .ok_or_else(|| DataError::new("install update", "no newer version"))?;
            let current =
                std::env::current_exe().map_err(|e| DataError::new("find update executable", e))?;
            let installed_product = shared
                .options
                .as_ref()
                .is_some_and(|options| options.identity.migration_id().is_some());
            let portable = !installed_product && current.parent().is_some_and(updater::writable);
            let (source, hash) = client.download(
                &info,
                &shared.directory.join("updates"),
                portable,
                &shared.stopping,
                &mut |progress| {
                    state.progress = Some(InstallProgress::Download(progress));
                    state.message = match progress {
                        update::DownloadProgress::Transfer { .. } => "正在下载更新…",
                        update::DownloadProgress::Verifying => "正在校验下载文件…",
                    }
                    .into();
                    shared.event(Event::Update(Box::new(state.clone())));
                },
            )?;
            update::check_cancel(&shared.stopping)?;
            state.progress = Some(InstallProgress::PreparingInstaller);
            state.message = "正在备份配置并准备安装…".into();
            shared.event(Event::Update(Box::new(state.clone())));
            let script = prepare_update(shared, &source, portable, &hash)?;
            update::check_cancel(&shared.stopping)?;
            updater::schedule_with_progress(
                &script,
                &current,
                view,
                &release.tag_name,
                &shared.stopping,
            )?;
            state.scheduled = true;
            Ok(())
        })();
        if let Err(error) = result {
            let reason = match error.operation {
                "start update window" => "无法显示更新窗口，已停止安装",
                "start update script" => "无法启动更新脚本，已停止安装",
                "verify update SHA-256" => "更新文件校验失败，已丢弃下载内容",
                "require update checksum" | "find update checksum" => {
                    "更新缺少有效的 SHA-256 校验记录，已停止安装"
                }
                "require matching Rust update artifact" => "发布页未提供适用的 Rust 更新包",
                "backup settings" | "backup before update" => "更新前配置备份失败，已停止安装",
                _ => "更新未完成",
            };
            state.message = if matches!(
                error.operation,
                "start update window" | "start update script"
            ) {
                format!("{reason}。请重试，或手动运行官方安装包。")
            } else {
                format!("{reason}；请检查网络、代理和目录权限后重试")
            };
            crate::diagnostic!("event=update_failed operation={}", error.operation);
        }
        if automatic && let Some(message) = &startup_failure {
            state.message.clone_from(message);
        }
        if state.scheduled {
            // The launcher must exit before the script can replace it.
            // Never accept a second install while the UI is winding down.
            shared.event(Event::Update(Box::new(state)));
            return;
        }
        state.busy = false;
        state.progress = None;
        busy.store(false, Ordering::Release);
        shared.event(Event::Update(Box::new(state.clone())));
    }
}

fn prepare_update(shared: &Shared, source: &Path, portable: bool, hash: &str) -> Result<PathBuf> {
    let _commit = shared
        .commit
        .lock()
        .map_err(|_| DataError::new("backup before update", "poisoned lock"))?;
    shared
        .store
        .get()
        .ok_or_else(|| DataError::new("backup before update", "not initialized"))?;
    storage::backup_settings(&shared.directory)?;
    let identity = &shared
        .options
        .as_ref()
        .ok_or_else(|| DataError::new("prepare update", "missing identity"))?
        .identity;
    let target = updater::target(portable)?;
    updater::prepare(
        &shared.directory.join("updates"),
        &target,
        source,
        portable,
        hash,
        identity,
    )
}

fn initialize(shared: &Shared) -> Result<()> {
    if let Some(id) = shared
        .options
        .as_ref()
        .and_then(|o| o.identity.migration_id())
    {
        super::migration::preserve(&shared.directory, id)?;
    }
    let mut store = DataStore::open(&shared.directory)?;
    match launch_groups::open(&shared.directory) {
        Ok(groups) => {
            let _ = shared.groups.set(groups);
        }
        Err(error) => crate::diagnostic!(
            "event=launch_groups_unavailable operation={}",
            error.operation
        ),
    }
    let notice = if matches!(store.index, IndexLoad::RebuildRequired(_)) {
        let original = std::fs::read(shared.directory.join("index.json"))
            .map_err(|e| DataError::new("preserve unusable index", e))?;
        storage::preserve_bytes(&shared.directory, "index.json.unusable", &original)?;
        "索引缓存无效，正在后台重建；原文件已保留"
    } else {
        ""
    };
    // The snapshot owns the index. Keeping a second copy in the long-lived
    // store would retain the startup file and app tables across every refresh.
    let cache = match std::mem::replace(&mut store.index, IndexLoad::Missing) {
        IndexLoad::Ready(cache) => cache,
        _ => IndexCache {
            version: 1,
            ..IndexCache::default()
        },
    };
    shared
        .store
        .set(Arc::new(store))
        .map_err(|_| DataError::new("initialize catalog", "already initialized"))?;
    *shared
        .tools
        .write()
        .map_err(|_| DataError::new("publish system tools", "poisoned lock"))? =
        system_tools::discover()?;
    shared.publish(Arc::new(cache))?;
    shared.status(true, notice);
    Ok(())
}

fn refresh_index(shared: &Shared) {
    let ticket = shared.refresh.ticket();
    shared.status(true, "正在刷新应用索引…");
    let outcome = (|| -> Result<usize> {
        let previous = shared
            .snapshot()?
            .ok_or_else(|| DataError::new("refresh index", "not initialized"))?;
        let apartment = shell::Apartment::new()?;
        let tools = system_tools::discover()?;
        let roots = shell::roots(&previous.config)?;
        let (mut next, mut stats) = indexer::scan(
            &roots,
            &previous.cache,
            &mut shell::ShortcutResolver(&apartment),
            &ticket,
        )?;
        let packaged = match shell::packaged_apps(&apartment, &ticket) {
            Ok(items) => items,
            Err(_) => {
                ticket.check()?;
                stats.warnings += 1;
                previous
                    .cache
                    .apps
                    .iter()
                    .flatten()
                    .filter(|item| item.source == "Windows Apps")
                    .cloned()
                    .collect()
            }
        };
        let apps = next.apps.get_or_insert_default();
        apps.extend(packaged);
        *apps = indexer::deduplicate(std::mem::take(apps));
        icons::assign(apps, &ticket)?;
        ticket.check()?;
        *shared
            .tools
            .write()
            .map_err(|_| DataError::new("publish system tools", "poisoned lock"))? = tools;
        if !commit_index(shared, next, &previous.cache, &ticket)? {
            stats.warnings += 1;
        }
        Ok(stats.warnings)
    })();
    if !ticket.current() {
        return;
    }
    match outcome {
        Ok(0) => shared.status(false, ""),
        Ok(_) => shared.status(
            false,
            "部分目录或图标无法读取，已保留可复用条目；可稍后刷新重试",
        ),
        Err(_) => shared.status(
            false,
            "应用索引刷新失败，继续使用上次结果；请检查目录权限后重试",
        ),
    }
}

fn commit_index(
    shared: &Shared,
    next: IndexCache,
    previous: &IndexCache,
    ticket: &Ticket,
) -> Result<bool> {
    let _commit = shared
        .commit
        .lock()
        .map_err(|_| DataError::new("commit index", "poisoned lock"))?;
    ticket.check()?;
    // Preserve the old published state if the durable replacement fails. Check
    // cancellation again after serialization, flushing, and before replacement.
    storage::write_checked(&shared.directory.join("index.json"), &next, || {
        ticket.check()
    })?;
    ticket.check()?;
    let library = shared
        .store
        .get()
        .ok_or_else(|| DataError::new("commit index", "not initialized"))?
        .library
        .snapshot()?;
    let mut retained = next
        .apps
        .iter()
        .flatten()
        .chain(previous.apps.iter().flatten())
        .chain(library.applications.iter().flatten())
        .chain(library.pinned.iter().flatten())
        .map(|item| item.icon_url.clone())
        .collect::<Vec<_>>();
    shared.publish(Arc::new(next))?;
    if let Some(snapshot) = shared.snapshot()? {
        retained.extend(
            snapshot
                .catalog
                .applications()
                .map(|item| item.icon_url.clone()),
        );
    }
    retained.extend(
        shared
            .tools
            .read()
            .map_err(|_| DataError::new("read system tools", "poisoned lock"))?
            .iter()
            .map(|item| item.icon_url.clone()),
    );
    Ok(!ticket.current() || icons::prune(&shared.directory, retained.into_iter()).is_ok())
}

fn run_group(
    shared: &Arc<Shared>,
    id: &str,
    retry: Option<&Retry>,
    last: Option<&ReportTargets>,
    owner: isize,
    run_id: u64,
) -> Option<ReportTargets> {
    let whole_group = retry.is_none();
    let snapshot = shared.snapshot().ok().flatten();
    let Some((snapshot, plan, automatic)) = snapshot.and_then(|s| {
        let raw = s.groups.find(id)?;
        let automatic = whole_group && layout_eligibility(raw, LayoutMode::FullLaunch).is_ok();
        selected_plan(&s, id, retry, last).map(|plan| (s, plan, automatic))
    }) else {
        shared.action_busy.store(false, Ordering::Release);
        shared.event(Event::GroupRun(Box::new(Report {
            calls: Default::default(),
            run_id,
            group_id: id.into(),
            name: if whole_group {
                "启动组合不可用"
            } else {
                "记录已失效，请重新运行组合"
            }
            .into(),
            entries: Vec::new(),
            dispatched: true,
            done: true,
            history_saved: true,
            whole_group,
        })));
        return None;
    };
    let group = Group {
        id: id.into(),
        name: snapshot.groups.find(id)?.name.clone(),
        members: plan.iter().map(|leaf| leaf.member.clone()).collect(),
        ..Group::default()
    };
    let items: Vec<_> = group
        .members
        .iter()
        .map(|m| snapshot.catalog.group_candidate(&m.app_id).cloned())
        .collect();
    let raw = snapshot.groups.find(id)?;
    let dispatched = automatic.then(|| layout::dispatch(shared, raw, &snapshot, owner, run_id));
    let (mut report, next) = match dispatched {
        Some(Ok((report, next))) => (report, Some(next)),
        // Freeze failed before any submission. Never replay a dispatched batch.
        failed => {
            let mut report = group_launch::run(
                group_launch::Request {
                    calls: Default::default(),
                    group,
                    ids: plan.iter().map(launch_groups::Leaf::entry_id).collect(),
                    items: items.iter().map(|item| item.as_deref().cloned()).collect(),
                    run_id,
                    owner,
                    force: retry.and_then(|r| r.force.clone()),
                    whole_group,
                },
                &shared.pending_groups.0,
                &shared.stopping,
                &shared.group_cancelled,
                |report| shared.event(Event::GroupRun(Box::new(report))),
                |name, members| shared.confirm_group(run_id, name, members),
            );
            if let Some(Err(err)) = failed {
                layout::mark_waiting(&mut report, raw);
                layout::complete(&mut report, Err(err));
            }
            (report, None)
        }
    };
    report.history_saved = record_group_history(shared, &report);
    shared.action_busy.store(false, Ordering::Release);
    if let Some(next) = next {
        layout::restore_after_dispatch(shared, raw, &mut report, next);
    } else {
        shared.event(Event::GroupRun(Box::new(report.clone())));
    }
    Some(ReportTargets {
        report,
        base: Arc::downgrade(&snapshot.groups),
        plan,
        items,
    })
}

fn record_group_history(shared: &Shared, report: &Report) -> bool {
    let mut ids = report.history_ids().peekable();
    ids.peek().is_none()
        || (|| -> Result<()> {
            let _commit = shared
                .commit
                .lock()
                .map_err(|_| DataError::new("record group history", "poisoned lock"))?;
            let store = shared
                .store
                .get()
                .ok_or_else(|| DataError::new("record group history", "not initialized"))?;
            store
                .history
                .update(|current| current.record_batch(ids, "", now().fixed_offset()))?;
            if let Some(snapshot) = shared.snapshot()? {
                shared.publish(snapshot.cache.clone())?;
            }
            Ok(())
        })()
        .is_ok()
}

fn run_action(
    shared: &Shared,
    request: &LaunchRequest,
    interactive: bool,
    last_report: Option<&ReportTargets>,
) -> (LaunchOutcome, bool) {
    let result = (|| {
        let snapshot = shared
            .snapshot()
            .ok()
            .flatten()
            .ok_or(launch::Failure::Unavailable)?;
        let item = snapshot
            .catalog
            .item(&request.id)
            .ok_or(launch::Failure::Unavailable)?;
        let apartment = shell::Apartment::new().map_err(|_| launch::Failure::Shell)?;
        let mut member = None;
        if let Some(ticket) = request.intent.ticket() {
            if !interactive || request.action != Action::Launch || !ticket.matches(item) {
                return Ok(LaunchOutcome::NeedsChoice(Outcome::Changed));
            }
            match &request.intent {
                LaunchIntent::ActivateOnly {
                    run_id, group_id, ..
                } => {
                    if !last_report.is_some_and(|report| {
                        report.current(&snapshot) && report.accepts(*run_id, group_id, ticket)
                    }) {
                        return Ok(LaunchOutcome::Cancelled);
                    }
                    member = Some(
                        snapshot
                            .switch_member(group_id, &request.id)
                            .ok_or(launch::Failure::Unavailable)?,
                    );
                }
                LaunchIntent::PreferExisting(_) if !snapshot.config.prefer_existing_window => {
                    return Ok(LaunchOutcome::Cancelled);
                }
                _ => {}
            }
        }
        Ok(dispatch_launch(
            &request.intent,
            |ticket| {
                window_switch::switch(
                    &apartment,
                    request.owner,
                    item,
                    member.as_ref(),
                    ticket,
                    &shared.stopping,
                )
                .outcome
            },
            || {
                if shared.stopping.load(Ordering::Acquire)
                    || request
                        .intent
                        .ticket()
                        .is_some_and(|ticket| !ticket.can_submit(request.owner))
                {
                    return Err(launch::Failure::Cancelled);
                }
                if interactive && request.action == Action::Launch && needs_confirmation(item) {
                    return system_tools::action(request.owner, item, |prompt| {
                        shared.confirm_system_action(prompt)
                    });
                }
                launch::execute(&apartment, request.owner, item, request.action)
            },
        ))
    })()
    .unwrap_or_else(LaunchOutcome::Failed);
    finish_action(shared, request, result)
}

fn dispatch_launch(
    intent: &LaunchIntent,
    probe: impl FnOnce(&SwitchTicket) -> Outcome,
    submit: impl FnOnce() -> std::result::Result<(), launch::Failure>,
) -> LaunchOutcome {
    if let Some(ticket) = intent.ticket() {
        if ticket.cancelled() {
            return LaunchOutcome::Cancelled;
        }
        let outcome = probe(ticket);
        if ticket.cancelled() || outcome == Outcome::Cancelled {
            return LaunchOutcome::Cancelled;
        }
        match outcome {
            Outcome::Switched => return LaunchOutcome::Switched,
            Outcome::Absent if matches!(intent, LaunchIntent::PreferExisting(_)) => {}
            other => return LaunchOutcome::NeedsChoice(other),
        }
    }
    match submit() {
        Ok(()) => LaunchOutcome::Submitted,
        Err(launch::Failure::Cancelled) => LaunchOutcome::Cancelled,
        Err(error) => LaunchOutcome::Failed(error),
    }
}

fn run_workspace(
    shared: &Shared,
    request: WorkspaceRequest,
) -> std::result::Result<workspace_action::Success, workspace_action::Failure> {
    use workspace_action::{Failure, Success};
    if request.action.template().is_some() {
        let (original, application) = request.target.ok_or(Failure::TargetChanged)?;
        return workspace_actions::shortcut(request.action, original, application);
    }
    if let Some(id) = request.action.system_id() {
        let snapshot = shared
            .snapshot()
            .ok()
            .flatten()
            .ok_or(Failure::Unavailable)?;
        let item = snapshot.catalog.item(id).ok_or(Failure::Unavailable)?;
        let apartment = shell::Apartment::new().map_err(|_| Failure::Shell)?;
        launch::execute(&apartment, request.owner, item, Action::Launch)
            .map_err(|_| Failure::Shell)?;
        return Ok(Success::Opened);
    }
    workspace_actions::open(request.action, request.owner)
}

fn finish_action(
    shared: &Shared,
    request: &LaunchRequest,
    result: LaunchOutcome,
) -> (LaunchOutcome, bool) {
    if !result.succeeded()
        || request.action == Action::OpenDirectory
        || matches!(request.intent, LaunchIntent::ActivateOnly { .. })
    {
        return (result, true);
    }
    let saved = (|| -> Result<()> {
        let _commit = shared
            .commit
            .lock()
            .map_err(|_| DataError::new("record launch", "poisoned lock"))?;
        let store = shared
            .store
            .get()
            .ok_or_else(|| DataError::new("record launch", "not initialized"))?;
        store
            .history
            .record_success(&request.id, &request.query, now().fixed_offset())?;
        if let Some(snapshot) = shared.snapshot()? {
            shared.publish(snapshot.cache.clone())?;
        }
        Ok(())
    })()
    .is_ok();
    (result, saved)
}

fn icon_worker(shared: &Shared) {
    let apartment = match shell::Apartment::new() {
        Ok(apartment) => apartment,
        Err(_) => {
            shared.status(false, "图标服务不可用，已显示文字图标；请重启后重试");
            return;
        }
    };
    loop {
        let request = {
            let Ok(mut request) = shared.icon_mailbox.request.lock() else {
                return;
            };
            while request.is_none() && !shared.stopping.load(Ordering::Acquire) {
                request = match shared.icon_mailbox.wake.wait(request) {
                    Ok(request) => request,
                    Err(_) => return,
                };
            }
            if shared.stopping.load(Ordering::Acquire) {
                return;
            }
            request.take()
        };
        let Some(request) = request else {
            continue;
        };
        let mut items = Vec::new();
        for target in request.items {
            if !request.ticket.current() {
                break;
            }
            if let Ok(pixels) =
                icons::load(&shared.directory, &target.item, &request.ticket, |item| {
                    native_icons::extract(&apartment, item)
                })
                .and_then(|pixels| pixels.resample(target.size))
            {
                items.push(LoadedIcon {
                    key: target.key,
                    pixels,
                });
            }
        }
        if request.ticket.current() {
            shared.event(Event::Icons {
                ticket: request.ticket,
                items,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::group_run::State;
    use std::fs;
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;

    #[test]
    fn direct_open_checks_cancellation_before_and_after_probing() {
        let generation = Generation::default();
        let ticket = generation.ticket();
        let folder = DirectTarget::Folder(r"D:\Example".into());
        assert!(
            folder
                .dispatch(
                    &ticket,
                    |_| {
                        generation.advance();
                        true
                    },
                    |_| panic!("obsolete request reached Shell")
                )
                .is_err()
        );
        assert!(
            folder
                .dispatch(&ticket, |_| panic!("obsolete request probed"), |_| panic!())
                .is_err()
        );
        let url = DirectTarget::Url("https://example.org/".into());
        assert!(
            url.dispatch(&ticket, |_| panic!(), |_| panic!("obsolete URL opened"))
                .is_err()
        );
    }

    fn shared(directory: &Path) -> Shared {
        Shared {
            groups: OnceLock::new(),
            group_run_id: AtomicU64::new(0),
            group_cancelled: AtomicBool::new(false),
            action_busy: AtomicBool::new(false),
            group_busy: AtomicU64::new(0),
            group_layout_worker: Mutex::default(),
            layout_cancel: Mutex::default(),
            group_answer: Mutex::default(),
            pending_groups: Default::default(),
            directory: directory.into(),
            store: OnceLock::new(),
            snapshot: RwLock::new(None),
            commit: Mutex::new(()),
            refresh: Generation::default(),
            icon_generation: Generation::default(),
            stopping: AtomicBool::new(false),
            system_answer: Mutex::new(None),
            events: Mutex::new((false, VecDeque::new())),
            notify: Box::new(|| {}),
            icon_mailbox: IconMailbox {
                request: Mutex::new(None),
                wake: Condvar::new(),
            },
            tools: RwLock::new(Vec::new()),
            options: None,
        }
    }
    fn cache(id: &str) -> IndexCache {
        IndexCache {
            version: 1,
            apps: Some(vec![AppItem {
                id: id.into(),
                name: id.into(),
                source: "Desktop".into(),
                ..AppItem::default()
            }]),
            ..IndexCache::default()
        }
    }

    fn group_app(id: &str) -> AppItem {
        AppItem {
            id: id.into(),
            name: id.into(),
            path: format!(r"C:\synthetic\{id}.exe"),
            source: "Desktop".into(),
            ..AppItem::default()
        }
    }

    #[test]
    fn search_aliases_commit_by_id_and_reject_group_conflicts_in_both_directions() {
        let directory = tempfile::tempdir().unwrap();
        let shared = shared(directory.path());
        initialize(&shared).unwrap();
        let applications = [group_app("first"), group_app("second")];
        let members = applications
            .iter()
            .map(|app| launch_groups::Member::from_app(app).unwrap())
            .collect();
        let initial_cache = Arc::new(IndexCache {
            version: 1,
            apps: Some(applications.into()),
            ..IndexCache::default()
        });
        shared.publish(initial_cache.clone()).unwrap();
        let group = Group {
            id: "group:test-alias".into(),
            name: "团队".into(),
            aliases: vec!["team".into()],
            members,
            ..Group::default()
        };
        save_group(&shared, group.clone()).unwrap();
        let set = |id: &str, text: &str, release: Vec<StaleAlias>| {
            manage(
                &shared,
                Manage::SetAliases {
                    id: id.into(),
                    text: text.into(),
                    release,
                },
            )
        };
        for occupied in ["团队", "TEAM", "second", "first"] {
            assert!(set("first", occupied, vec![]).is_err(), "{occupied}");
        }
        set("first", "DY", vec![]).unwrap();
        assert!(set("second", "dy", vec![]).is_err());
        for conflicting in [
            Group {
                name: "dy".into(),
                ..group.clone()
            },
            Group {
                aliases: vec!["DY".into()],
                ..group
            },
        ] {
            assert_eq!(
                save_group(&shared, conflicting).unwrap_err().operation,
                "validate launch group against search aliases"
            );
        }
        let before = shared.snapshot().unwrap().unwrap();
        assert!(Arc::ptr_eq(&before.cache, &initial_cache));
        assert!(before.history.scores("dy", now()).unwrap().is_empty());
        let path = directory.path().join("application-library.json");
        let bytes = fs::read(&path).unwrap();
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&path)
            .unwrap();
        assert!(set("first", "updated", vec![]).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert!(Arc::ptr_eq(&shared.snapshot().unwrap().unwrap(), &before));
        drop(lock);
        shared.publish(Arc::new(cache("second"))).unwrap();
        let error = set("second", "dy", vec![]).unwrap_err();
        let Some(AliasSaveError::Stale(release)) = std::error::Error::source(&error)
            .and_then(|source| source.downcast_ref::<AliasSaveError>())
        else {
            panic!("expected explicit stale binding confirmation");
        };
        assert_eq!(fs::read(&path).unwrap(), bytes);
        set("second", "dy", release.clone()).unwrap();
        let committed = SearchAliases::read(&storage::read(&path).unwrap()).unwrap();
        assert_eq!(
            committed.by_id,
            [("second".into(), vec!["dy".into()])].into()
        );
        set("second", "", vec![]).unwrap();
        assert!(
            SearchAliases::read(&storage::read(&path).unwrap())
                .unwrap()
                .by_id
                .is_empty()
        );
    }

    #[test]
    fn nested_retry_is_bound_to_the_latest_failed_target_and_unchanged_sources() {
        use launch_groups::{Member, Target};
        let directory = tempfile::tempdir().unwrap();
        let shared = Arc::new(shared(directory.path()));
        initialize(&shared).unwrap();
        let missing = |name: &str| Member {
            display_name: name.into(),
            target: Target::Folder {
                member_id: name.into(),
                path: directory.path().join(name).to_string_lossy().into_owned(),
            },
            ..Member::default()
        };
        let child = Group {
            id: "group:child".into(),
            name: "基础".into(),
            members: vec![missing("x"), missing("y")],
            ..Group::default()
        };
        let root = Group {
            id: "group:root".into(),
            name: "开发".into(),
            members: vec![
                Member {
                    target: Target::SubGroup {
                        group_id: child.id.clone(),
                    },
                    ..Member::default()
                },
                missing("z"),
            ],
            ..Group::default()
        };
        save_group(&shared, child.clone()).unwrap();
        let stale = shared.snapshot().unwrap().unwrap();
        save_group(&shared, root.clone()).unwrap();
        assert!(
            save_group_with_publish(&shared, child.clone(), &stale.groups, |_| panic!(
                "stale save published"
            ))
            .is_err()
        );
        let latest = shared.snapshot().unwrap().unwrap();
        let last = run_group(&shared, &root.id, None, None, 0, 41).unwrap();
        assert_eq!(last.report.calls, Default::default());
        assert_eq!(last.report.retry_ids().len(), 3);
        assert_eq!(last.report.history_ids().count(), 0);
        let mut retry = Retry {
            run_id: 41,
            only: vec![last.report.entries[1].id.clone()],
            force: None,
        };
        let select = |snapshot: &Snapshot, r: &Retry| {
            selected_plan(snapshot, &root.id, Some(r), Some(&last))
        };
        let selected = select(&latest, &retry).unwrap();
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].member.display_name, "y");
        retry.run_id = 40;
        assert!(select(&latest, &retry).is_none());
        retry.run_id = 41;
        retry.force = Some("not-an-app".into());
        assert!(select(&latest, &retry).is_none());
        retry.force = None;
        let mut changed = child.clone();
        changed.members[1].target = Target::Folder {
            member_id: "y".into(),
            path: "D:/replacement".into(),
        };
        save_group(&shared, changed).unwrap();
        let edited = shared.snapshot().unwrap().unwrap();
        assert!(select(&edited, &retry).is_none());
        assert!(
            manage(
                &shared,
                Manage::DeleteGroup(root.id.clone(), latest.groups.clone())
            )
            .is_err()
        );
        manage(
            &shared,
            Manage::DeleteGroup(root.id.clone(), edited.groups.clone()),
        )
        .unwrap();
        assert!(select(&shared.snapshot().unwrap().unwrap(), &retry).is_none());
        assert!(run_group(&shared, &root.id, Some(&retry), Some(&last), 0, 42).is_none());
        assert!(
            shared
                .store
                .get()
                .unwrap()
                .history
                .snapshot()
                .unwrap()
                .0
                .is_empty()
        );
    }

    #[test]
    fn nested_switch_and_retry_expire_when_admin_permission_changes() {
        use launch_groups::{Member, Target};
        let directory = tempfile::tempdir().unwrap();
        let shared = Arc::new(shared(directory.path()));
        initialize(&shared).unwrap();
        let items = [group_app("left"), group_app("right")];
        shared
            .publish(Arc::new(IndexCache {
                version: 1,
                apps: Some(items.to_vec()),
                ..IndexCache::default()
            }))
            .unwrap();
        let mut child = Group {
            id: "group:office".into(),
            name: "办公".into(),
            members: items.iter().map(|a| Member::from_app(a).unwrap()).collect(),
            ..Group::default()
        };
        save_group(&shared, child.clone()).unwrap();
        let root = Group {
            id: "group:dev".into(),
            name: "开发".into(),
            members: vec![
                Member {
                    target: Target::SubGroup {
                        group_id: child.id.clone(),
                    },
                    ..Member::default()
                },
                child.members[1].clone(),
            ],
            ..Group::default()
        };
        save_group(&shared, root.clone()).unwrap();
        let snapshot = shared.snapshot().unwrap().unwrap();
        assert!(snapshot.switch_member(&root.id, "left").is_some());
        shared.group_cancelled.store(true, Ordering::Release);
        let last = run_group(&shared, &root.id, None, None, 0, 1).unwrap();
        let retry = Retry {
            run_id: 1,
            only: last.report.retry_ids(),
            force: None,
        };
        assert!(selected_plan(&snapshot, &root.id, Some(&retry), Some(&last)).is_some());
        child.members[0].launch_as_admin = true;
        save_group(&shared, child).unwrap();
        let changed = shared.snapshot().unwrap().unwrap();
        assert!(changed.switch_member(&root.id, "left").is_none());
        assert!(selected_plan(&changed, &root.id, Some(&retry), Some(&last)).is_none());
    }

    #[test]
    fn group_save_distinguishes_rejected_write_from_refresh_failure() {
        let directory = tempfile::tempdir().unwrap();
        let shared = shared(directory.path());
        initialize(&shared).unwrap();
        let applications = [group_app("first"), group_app("second")];
        let members = applications
            .iter()
            .map(|app| launch_groups::Member::from_app(app).unwrap())
            .collect();
        shared
            .publish(Arc::new(IndexCache {
                version: 1,
                apps: Some(applications.into()),
                ..IndexCache::default()
            }))
            .unwrap();
        let mut group = Group {
            id: "group:synthetic".into(),
            name: "组合".into(),
            members,
            ..Group::default()
        };
        let GroupSave::Published(first) = save_group(&shared, group.clone()).unwrap() else {
            panic!("initial group snapshot should publish");
        };
        let GroupSave::Published(second) = save_group(&shared, group.clone()).unwrap() else {
            panic!("unchanged group snapshot should publish again");
        };
        assert_eq!(first, second);
        assert!(!Arc::ptr_eq(&first, &second));
        assert!(Arc::ptr_eq(
            &shared.snapshot().unwrap().unwrap().groups,
            &second
        ));

        let path = directory.path().join("launch-groups.json");
        let before = fs::read(&path).unwrap();
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&path)
            .unwrap();
        group.name = "重命名组合".into();
        assert!(save_group(&shared, group.clone()).is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_ne!(shared.snapshot().unwrap().unwrap().groups.groups[0], group);
        drop(lock);

        let attempts = std::cell::Cell::new(0);
        let result = save_group_with_publish(
            &shared,
            group.clone(),
            shared.snapshot().unwrap().unwrap().groups.as_ref(),
            |cache| {
                attempts.set(attempts.get() + 1);
                if attempts.get() == 1 {
                    Err(DataError::new("publish catalog", "synthetic failure"))
                } else {
                    shared.publish(cache)
                }
            },
        )
        .unwrap();
        assert!(matches!(result, GroupSave::RefreshFailed));
        assert_eq!(attempts.get(), 2);
        assert_eq!(
            storage::read::<Collection>(&path).unwrap().groups,
            [group.clone()]
        );
        assert_eq!(shared.snapshot().unwrap().unwrap().groups.groups, [group]);
    }

    #[test]
    fn telemetry_preview_uses_only_saved_switches_and_keeps_state_out_of_backups() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path();
        let shared = shared(directory);
        let mut config = Config::default();
        config.everything.enabled = true;
        config.everything.executable = r"C:\private\everything.exe".into();
        config
            .unknown
            .insert(WORKSPACE_KEY.into(), serde_json::json!({"enabled":true}));
        config
            .unknown
            .insert("query".into(), serde_json::json!("private text"));
        storage::write(&directory.join("config.json"), &config).unwrap();
        initialize(&shared).unwrap();
        let settings = shared.telemetry_settings().unwrap();
        let shown = telemetry::preview(directory, None, settings).unwrap();
        assert!(!shown.json.contains("private"));
        let data: serde_json::Value = serde_json::from_str(&shown.json).unwrap();
        assert_eq!(
            data["flags"],
            serde_json::json!(["everything", "workbench"])
        );
        let state = directory.join("telemetry-state.json");
        assert!(!state.exists());
        fs::write(&state, b"unrelated state").unwrap();
        let backup = PathBuf::from(manage(&shared, Manage::Backup).unwrap());
        assert_eq!(fs::read_dir(&backup).unwrap().count(), 1);
        assert_eq!(
            fs::read(backup.join("config.json")).unwrap(),
            fs::read(directory.join("config.json")).unwrap()
        );
        assert_eq!(fs::read(state).unwrap(), b"unrelated state");
    }

    #[test]
    fn broken_optional_group_file_does_not_block_the_catalogue_or_change_original_bytes() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("launch-groups.json");
        let original = br#"{"version":200,"future":"preserve"}"#;
        fs::write(&path, original).unwrap();
        let shared = shared(directory.path());
        initialize(&shared).unwrap();
        assert!(shared.snapshot().unwrap().is_some());
        assert!(!shared.snapshot().unwrap().unwrap().groups_available);
        let backup = PathBuf::from(manage(&shared, Manage::Backup).unwrap());
        assert_eq!(
            fs::read(backup.join("launch-groups.json")).unwrap(),
            original
        );
        assert_eq!(fs::read(path).unwrap(), original);
        assert!(
            manage(
                &shared,
                Manage::DeleteGroup("group:missing".into(), Arc::default())
            )
            .is_err()
        );
    }

    #[test]
    fn group_pins_and_frequent_order_survive_restart_and_follow_group_identity() {
        use super::launch_groups::{Group, Member};
        let directory = tempfile::tempdir().unwrap();
        let shared = Arc::new(shared(directory.path()));
        initialize(&shared).unwrap();
        let apartment = shell::Apartment::new().unwrap();
        let running = library::item(
            &std::env::current_exe().unwrap(),
            &mut shell::ShortcutResolver(&apartment),
        )
        .unwrap();
        let missing_path = directory
            .path()
            .join("synthetic-missing.exe")
            .to_string_lossy()
            .into_owned();
        let missing = AppItem {
            id: super::super::model::identity(&missing_path, ""),
            path: missing_path.clone(),
            exec_path: missing_path,
            name: "失效成员".into(),
            ..AppItem::default()
        };
        shared
            .store
            .get()
            .unwrap()
            .library
            .update(|current| {
                let mut library = current.clone();
                library.applications = Some(vec![running.clone(), missing.clone()]);
                Ok(library)
            })
            .unwrap();
        let cache = shared.snapshot().unwrap().unwrap().cache.clone();
        shared.publish(cache.clone()).unwrap();
        let group = Group {
            id: "group:synthetic".into(),
            name: "开黑".into(),
            members: vec![
                Member::from_app(&running).unwrap(),
                Member::from_app(&missing).unwrap(),
            ],
            ..Group::default()
        };
        save_group(&shared, group.clone()).unwrap();
        let snapshot = shared.snapshot().unwrap().unwrap();
        let results = snapshot
            .catalog
            .search("kh", &snapshot.config, &snapshot.history, now())
            .unwrap();
        let group_result = results.iter().find(|result| result.item.id == group.id);
        assert!(group_result.is_some_and(|result| !result.item.pinned));
        let home = snapshot.catalog.home(&snapshot.history, now()).unwrap();
        assert!(home.frequent.iter().all(|item| item.id != group.id));
        assert_eq!(
            launch_groups::open(directory.path())
                .unwrap()
                .snapshot()
                .unwrap()
                .groups[0],
            group
        );
        let store = shared.store.get().unwrap();
        store
            .history
            .record_success(&running.id, "", now().fixed_offset())
            .unwrap();
        shared.publish(cache).unwrap();
        for run_id in 1..=2 {
            shared.group_busy.store(run_id, Ordering::Release);
            let targets = run_group(&shared, &group.id, None, None, 0, run_id).unwrap();
            let ticket = SwitchTicket::new(Arc::new(running.clone()));
            assert!(targets.accepts(run_id, &group.id, &ticket));
            assert!(!targets.accepts(run_id - 1, &group.id, &ticket));
            assert!(!targets.accepts(run_id, "group:other", &ticket));
            assert!(!targets.accepts(
                run_id,
                &group.id,
                &SwitchTicket::new(Arc::new(missing.clone()))
            ));
            let events = shared.events.lock().unwrap();
            let report = events
                .1
                .iter()
                .find_map(|event| match event {
                    Event::GroupRun(report) if report.done => Some(report),
                    _ => None,
                })
                .unwrap();
            assert_eq!(report.entries.len(), 2);
            assert_eq!(report.entries[0].state, State::AlreadyRunning);
            assert_eq!(report.entries[1].state, State::Failed);
            assert!(report.history_saved);
        }
        let history = store.history.snapshot().unwrap();
        assert_eq!(history.0[&group.id].launch_count, 2);
        assert_eq!(history.0[&running.id].launch_count, 1);
        assert!(!history.0.contains_key(&missing.id));
        assert!(
            run_group(
                &shared,
                &group.id,
                Some(&Retry {
                    run_id: 2,
                    only: vec![super::super::group_run::EntryId::App(running.id)],
                    force: None
                }),
                None,
                0,
                3
            )
            .is_none()
        );
        assert_eq!(store.history.snapshot().unwrap(), history);
        let snapshot = shared.snapshot().unwrap().unwrap();
        let home = snapshot.catalog.home(&snapshot.history, now()).unwrap();
        assert_eq!(home.frequent[0].id, group.id);

        let path = directory.path().join("launch-groups.json");
        let original = fs::read(&path).unwrap();
        let locked = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&path)
            .unwrap();
        assert!(manage(&shared, Manage::Pin(group.id.clone(), true)).is_err());
        assert_eq!(fs::read(&path).unwrap(), original);
        assert!(
            !shared
                .snapshot()
                .unwrap()
                .unwrap()
                .groups
                .is_pinned(&group.id)
        );
        drop(locked);
        manage(&shared, Manage::Pin(group.id.clone(), true)).unwrap();
        let renamed = Group {
            name: "周末游戏".into(),
            ..group
        };
        save_group(&shared, renamed.clone()).unwrap();
        let restarted = self::shared(directory.path());
        initialize(&restarted).unwrap();
        let snapshot = restarted.snapshot().unwrap().unwrap();
        let home = snapshot.catalog.home(&snapshot.history, now()).unwrap();
        assert_eq!(home.pinned[0].name, renamed.name);
        assert!(home.frequent.iter().all(|item| item.id != renamed.id));
        let results = snapshot
            .catalog
            .search(&renamed.name, &snapshot.config, &snapshot.history, now())
            .unwrap();
        assert!(results[0].item.pinned);
        assert!(
            snapshot
                .catalog
                .search_applications(&renamed.name, &snapshot.config, &snapshot.history, now())
                .unwrap()
                .iter()
                .all(|result| !result.item.is_launch_group())
        );
        assert!(!snapshot.library.has_pin(&renamed.id));

        manage(&restarted, Manage::Pin(renamed.id.clone(), false)).unwrap();
        let snapshot = restarted.snapshot().unwrap().unwrap();
        let home = snapshot.catalog.home(&snapshot.history, now()).unwrap();
        assert!(home.pinned.is_empty());
        assert_eq!(home.frequent[0].id, renamed.id);
        manage(&restarted, Manage::Pin(renamed.id.clone(), true)).unwrap();
        manage(
            &restarted,
            Manage::DeleteGroup(
                renamed.id.clone(),
                restarted.snapshot().unwrap().unwrap().groups.clone(),
            ),
        )
        .unwrap();
        let snapshot = restarted.snapshot().unwrap().unwrap();
        let home = snapshot.catalog.home(&snapshot.history, now()).unwrap();
        assert!(home.pinned.is_empty());
        assert!(home.frequent.iter().all(|item| item.id != renamed.id));
        assert!(!snapshot.groups.is_pinned(&renamed.id));
        assert_eq!(
            launch_groups::open(directory.path())
                .unwrap()
                .snapshot()
                .unwrap()
                .pinned_ids()
                .count(),
            0
        );
    }

    #[test]
    fn mixed_home_pin_order_survives_restart_and_a_failed_save() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("application-library.json");
        let app = group_app("application");
        storage::write(
            &path,
            &ApplicationLibrary::empty().with_new_pin(&app).unwrap(),
        )
        .unwrap();
        let runtime = shared(directory.path());
        initialize(&runtime).unwrap();
        runtime
            .publish(Arc::new(IndexCache {
                version: 1,
                apps: Some(vec![group_app("another")]),
                ..IndexCache::default()
            }))
            .unwrap();
        let group = Group {
            id: "group:synthetic".into(),
            name: "组合".into(),
            members: ["application", "another"]
                .map(|id| launch_groups::Member {
                    app_id: id.into(),
                    display_name: id.into(),
                    ..Default::default()
                })
                .into(),
            ..Group::default()
        };
        let group_id = group.id.clone();
        save_group(&runtime, group).unwrap();
        manage(&runtime, Manage::Pin(group_id.clone(), true)).unwrap();
        let pin_ids = |runtime: &Shared| {
            let snapshot = runtime.snapshot().unwrap().unwrap();
            snapshot
                .catalog
                .home(&snapshot.history, now())
                .unwrap()
                .pinned
                .iter()
                .map(|item| item.id.clone())
                .collect::<Vec<_>>()
        };
        let move_pin = |id: &str, target: &str| Manage::MovePin {
            id: id.into(),
            target: target.into(),
        };
        assert_eq!(pin_ids(&runtime), [app.id.as_str(), group_id.as_str()]);
        manage(&runtime, move_pin(&group_id, &app.id)).unwrap();

        let folder = directory.path().join("folder");
        fs::create_dir(&folder).unwrap();
        let folder_id = library::folder_id(&folder).unwrap();
        manage(&runtime, Manage::SetFolderPinned(folder, true)).unwrap();
        let before_move = [group_id.as_str(), app.id.as_str(), folder_id.as_str()];
        assert_eq!(pin_ids(&runtime), before_move);
        assert!(manage(&runtime, move_pin(&app.id, "missing")).is_err());

        let before = fs::read(&path).unwrap();
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&path)
            .unwrap();
        assert!(manage(&runtime, move_pin(&group_id, &folder_id)).is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(pin_ids(&runtime), before_move);
        drop(lock);
        manage(&runtime, move_pin(&group_id, &folder_id)).unwrap();

        let reopened = shared(directory.path());
        initialize(&reopened).unwrap();
        assert_eq!(
            pin_ids(&reopened),
            [app.id.as_str(), folder_id.as_str(), group_id.as_str()]
        );
    }

    #[test]
    fn dismissing_a_frequent_item_survives_restart_until_a_successful_launch() {
        let directory = tempfile::tempdir().unwrap();
        let id = "application";
        storage::write(&directory.path().join("index.json"), &cache(id)).unwrap();
        let runtime = shared(directory.path());
        initialize(&runtime).unwrap();
        let instant = now();
        let home = |runtime: &Shared| {
            let snapshot = runtime.snapshot().unwrap().unwrap();
            snapshot.catalog.home(&snapshot.history, instant).unwrap()
        };
        let is_frequent =
            |runtime: &Shared| home(runtime).frequent.iter().any(|item| item.id == id);
        assert!(is_frequent(&runtime));
        manage(&runtime, Manage::DismissFrequent(id.into())).unwrap();
        assert!(!is_frequent(&runtime));

        let reopened = shared(directory.path());
        initialize(&reopened).unwrap();
        assert!(!is_frequent(&reopened));
        let snapshot = reopened.snapshot().unwrap().unwrap();
        assert!(snapshot.history.0.is_empty());
        assert!(
            snapshot
                .catalog
                .search(id, &snapshot.config, &snapshot.history, instant)
                .unwrap()
                .iter()
                .any(|result| result.item.id == id)
        );

        manage(&reopened, Manage::Pin(id.into(), true)).unwrap();
        assert_eq!(home(&reopened).pinned[0].id, id);
        manage(&reopened, Manage::Pin(id.into(), false)).unwrap();
        assert!(!is_frequent(&reopened));

        let store = reopened.store.get().unwrap();
        store
            .history
            .record_success(id, id, instant.fixed_offset())
            .unwrap();
        reopened.publish(snapshot.cache.clone()).unwrap();
        assert!(is_frequent(&reopened));
        let learned = store.history.snapshot().unwrap();
        manage(&reopened, Manage::DismissFrequent(id.into())).unwrap();
        assert!(!is_frequent(&reopened));
        assert_eq!(store.history.snapshot().unwrap(), learned);
    }

    #[test]
    fn startup_keeps_unusable_index_bytes_and_requests_a_rebuild() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("index.json");
        let original = br#"{"version":999,"future":"keep me"}"#;
        fs::write(&path, original).unwrap();
        let shared = shared(directory.path());
        initialize(&shared).unwrap();

        assert_eq!(fs::read(&path).unwrap(), original);
        let backup = fs::read_dir(directory.path())
            .unwrap()
            .flatten()
            .find(|file| {
                file.file_name()
                    .to_string_lossy()
                    .starts_with("index.json.unusable-")
            })
            .unwrap();
        assert_eq!(fs::read(backup.path()).unwrap(), original);
        assert!(shared.snapshot().unwrap().unwrap().cache.apps.is_none());
        assert!(shared.events.lock().unwrap().1.iter().any(|event| {
            matches!(event, Event::Status { scanning: true, notice } if !notice.is_empty())
        }));
    }

    #[test]
    fn stale_cancelled_or_failed_commits_keep_the_published_index_and_do_not_prune() {
        let directory = tempfile::tempdir().unwrap();
        let index_path = directory.path().join("index.json");
        storage::write(&index_path, &cache("old")).unwrap();
        let shared = shared(directory.path());
        initialize(&shared).unwrap();
        let old = shared.snapshot().unwrap().unwrap();
        assert!(old.catalog.item("old").is_some());
        assert!(!matches!(
            shared.store.get().unwrap().index,
            IndexLoad::Ready(_)
        ));
        let startup_cache = Arc::downgrade(&old.cache);
        let disk = fs::read(&index_path).unwrap();
        let icon_dir = directory.path().join("cache/icons");
        fs::create_dir_all(&icon_dir).unwrap();
        let unreferenced = icon_dir.join("0123456789abcdef0123456789abcdef.png");
        fs::write(&unreferenced, b"retain until successful commit").unwrap();
        let stale = shared.refresh.ticket();
        shared.refresh.advance();
        assert!(commit_index(&shared, cache("stale"), &old.cache, &stale).is_err());
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&index_path)
            .unwrap();
        assert!(commit_index(&shared, cache("new"), &old.cache, &shared.refresh.ticket()).is_err());
        assert_eq!(fs::read(&index_path).unwrap(), disk);
        assert!(Arc::ptr_eq(&old, &shared.snapshot().unwrap().unwrap()));
        assert!(unreferenced.exists());
        drop(lock);
        assert!(commit_index(&shared, cache("new"), &old.cache, &shared.refresh.ticket()).unwrap());
        drop(old);
        assert!(startup_cache.upgrade().is_none());
        assert!(
            shared
                .snapshot()
                .unwrap()
                .unwrap()
                .catalog
                .item("new")
                .is_some()
        );
        assert!(!unreferenced.exists());
    }

    #[test]
    fn scan_acceptance_uses_the_latest_library_and_cannot_resurrect_deleted_custom_entries() {
        let directory = tempfile::tempdir().unwrap();
        let shared = shared(directory.path());
        initialize(&shared).unwrap();
        let store = shared.store.get().unwrap();
        store
            .library
            .update(|library| {
                let mut library = library.clone();
                library.applications = cache("custom").apps;
                library.pinned = library.applications.clone();
                Ok(library)
            })
            .unwrap();
        let old = shared.snapshot().unwrap().unwrap().cache.clone();
        shared.publish(old.clone()).unwrap();
        assert!(
            shared
                .snapshot()
                .unwrap()
                .unwrap()
                .catalog
                .item("custom")
                .is_some()
        );
        store
            .library
            .update(|library| {
                let mut library = library.clone();
                library.applications = Some(vec![]);
                library.pinned = Some(vec![]);
                Ok(library)
            })
            .unwrap();
        commit_index(&shared, cache("scan"), &old, &shared.refresh.ticket()).unwrap();
        assert!(
            shared
                .snapshot()
                .unwrap()
                .unwrap()
                .catalog
                .item("custom")
                .is_none()
        );
    }

    #[test]
    fn switch_dispatch_only_submits_for_normal_or_reconfirmed_absence() {
        let ticket = SwitchTicket::new(Arc::new(AppItem::default()));
        let prefer = LaunchIntent::PreferExisting(ticket.clone());
        let manual = LaunchIntent::ActivateOnly {
            ticket: ticket.clone(),
            run_id: 1,
            group_id: "group:test".into(),
        };
        let calls = std::cell::Cell::new(0);
        let submit = || {
            calls.set(calls.get() + 1);
            Ok(())
        };
        assert_eq!(
            dispatch_launch(
                &LaunchIntent::LaunchNormally,
                |_| panic!("normal launch probed windows"),
                submit
            ),
            LaunchOutcome::Submitted
        );
        assert_eq!(
            dispatch_launch(&prefer, |_| Outcome::Absent, submit),
            LaunchOutcome::Submitted
        );
        assert_eq!(
            dispatch_launch(&manual, |_| Outcome::Absent, submit),
            LaunchOutcome::NeedsChoice(Outcome::Absent)
        );
        for intent in [&manual, &prefer] {
            for failed in [
                Outcome::Unknown,
                Outcome::Changed,
                Outcome::Multiple,
                Outcome::Denied,
                Outcome::TimedOut,
                Outcome::RunningWithoutWindow,
                Outcome::Unsupported,
            ] {
                assert_eq!(
                    dispatch_launch(intent, |_| failed, submit),
                    LaunchOutcome::NeedsChoice(failed)
                );
            }
            assert_eq!(
                dispatch_launch(intent, |_| Outcome::Switched, submit),
                LaunchOutcome::Switched
            );
            assert_eq!(
                dispatch_launch(intent, |_| Outcome::Cancelled, submit),
                LaunchOutcome::Cancelled
            );
        }
        assert_eq!(
            dispatch_launch(
                &prefer,
                |ticket| {
                    ticket.cancel();
                    Outcome::Absent
                },
                submit
            ),
            LaunchOutcome::Cancelled
        );
        assert_eq!(
            dispatch_launch(&prefer, |_| panic!("cancelled ticket reused"), submit),
            LaunchOutcome::Cancelled
        );
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn switch_history_learns_once_only_for_ordinary_success() {
        let directory = tempfile::tempdir().unwrap();
        let shared = shared(directory.path());
        initialize(&shared).unwrap();
        let ticket = SwitchTicket::new(Arc::new(AppItem::default()));
        let mut request = LaunchRequest {
            id: "app".into(),
            query: "query".into(),
            owner: 0,
            action: Action::Launch,
            intent: LaunchIntent::PreferExisting(ticket.clone()),
        };
        let store = &shared.store.get().unwrap().history;
        for outcome in [
            LaunchOutcome::Cancelled,
            LaunchOutcome::NeedsChoice(Outcome::Multiple),
            LaunchOutcome::Failed(launch::Failure::Shell),
        ] {
            finish_action(&shared, &request, outcome);
        }
        assert!(store.snapshot().unwrap().0.is_empty());
        assert_eq!(
            finish_action(&shared, &request, LaunchOutcome::Switched),
            (LaunchOutcome::Switched, true)
        );
        let history = store.snapshot().unwrap();
        assert_eq!(history.0["app"].launch_count, 1);
        request.intent = LaunchIntent::ActivateOnly {
            ticket,
            run_id: 1,
            group_id: "group:test".into(),
        };
        finish_action(&shared, &request, LaunchOutcome::Switched);
        assert!(Arc::ptr_eq(&history, &store.snapshot().unwrap()));
    }

    #[test]
    fn failed_or_cancelled_shell_actions_do_not_learn_and_history_write_failure_is_explicit() {
        let directory = tempfile::tempdir().unwrap();
        let shared = shared(directory.path());
        initialize(&shared).unwrap();
        let request = LaunchRequest {
            intent: LaunchIntent::LaunchNormally,
            id: "app".into(),
            query: "  学习 QUERY ".into(),
            action: Action::Launch,
            owner: 0,
        };
        for failure in [
            launch::Failure::Cancelled,
            launch::Failure::MissingTarget,
            launch::Failure::Unavailable,
            launch::Failure::Shell,
        ] {
            assert_eq!(
                finish_action(&shared, &request, LaunchOutcome::Failed(failure)).0,
                LaunchOutcome::Failed(failure)
            );
            assert!(
                shared
                    .store
                    .get()
                    .unwrap()
                    .history
                    .snapshot()
                    .unwrap()
                    .0
                    .is_empty()
            );
        }
        assert_eq!(
            finish_action(&shared, &request, LaunchOutcome::Submitted),
            (LaunchOutcome::Submitted, true)
        );
        let history = shared.store.get().unwrap().history.snapshot().unwrap();
        assert_eq!(history.0["app"].launch_count, 1);
        assert_eq!(
            history.0["app"].query_history.as_ref().unwrap()["学习 query"],
            1
        );
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(directory.path().join("history.json"))
            .unwrap();
        assert_eq!(
            finish_action(&shared, &request, LaunchOutcome::Submitted),
            (LaunchOutcome::Submitted, false)
        );
        assert!(Arc::ptr_eq(
            &history,
            &shared.store.get().unwrap().history.snapshot().unwrap()
        ));
        drop(lock);
    }

    #[test]
    fn settings_conflict_invalid_startup_and_disk_failure_preserve_old_state() {
        let directory = tempfile::tempdir().unwrap();
        let mut shared = shared(directory.path());
        let old = hotkey::Key::parse("Ctrl+Alt+Shift+F20").unwrap();
        let new = hotkey::Key::parse("Ctrl+Alt+Shift+F19").unwrap();
        let occupied = hotkey::Key::parse("Ctrl+Alt+Shift+F18").unwrap();
        let service = hotkey::Service::start(|_| {}).unwrap();
        service.bind(old).unwrap();
        let other = hotkey::Service::start(|_| {}).unwrap();
        other.bind(occupied).unwrap();
        let identity = Identity::resolve(
            Some(format!("rs11-transaction-{}", std::process::id())),
            Some(directory.path().into()),
        )
        .unwrap();
        let startup = preferences::Startup::for_instance(&identity).unwrap();
        shared.options = Some(Options {
            hotkey: service.client(),
            double_tap: crate::platform::windows::double_tap::Client::new(|_| {}),
            startup: Some(startup.clone()),
            identity,
        });
        storage::write(
            &directory.path().join("config.json"),
            &Config {
                hotkey: old.to_string(),
                launch_at_startup: true,
                ..Config::default()
            },
        )
        .unwrap();
        initialize(&shared).unwrap();
        let previous = shared.snapshot().unwrap().unwrap();
        let previous_settings_scan = shared.refresh.ticket();
        let bytes = fs::read(directory.path().join("config.json")).unwrap();
        let mut config = previous.config.as_ref().clone();
        config.double_tap = "ctrl".into();
        config.hotkey = occupied.to_string();
        assert!(manage(&shared, Manage::Save(Box::new(config))).is_err());
        assert!(!shared.options.as_ref().unwrap().double_tap.listening());
        assert!(other.bind(old).is_err());
        // An already-enabled old config still needs validation. Failure must
        // release the proposed hotkey and leave the last commit untouched.
        shared
            .options
            .as_mut()
            .unwrap()
            .startup
            .as_mut()
            .unwrap()
            .command = "x".repeat(261);
        let mut invalid = previous.config.as_ref().clone();
        invalid.hotkey = new.to_string();
        let error = manage(&shared, Manage::Save(Box::new(invalid))).unwrap_err();
        assert_eq!(error.operation, "validate login startup command");
        assert_eq!(
            fs::read(directory.path().join("config.json")).unwrap(),
            bytes
        );
        assert!(Arc::ptr_eq(&previous, &shared.snapshot().unwrap().unwrap()));
        assert!(!shared.options.as_ref().unwrap().double_tap.listening());
        assert!(other.bind(old).is_err());
        other.bind(new).unwrap();
        other.bind(occupied).unwrap();
        shared.options.as_mut().unwrap().startup = Some(startup.clone());
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(directory.path().join("config.json"))
            .unwrap();
        let mut config = previous.config.as_ref().clone();
        config.double_tap = "alt".into();
        config.hotkey = new.to_string();
        config.launch_at_startup = true;
        config.everything.enabled = true;
        assert!(manage(&shared, Manage::Save(Box::new(config.clone()))).is_err());
        assert!(!shared.options.as_ref().unwrap().double_tap.listening());
        assert!(other.bind(old).is_err());
        other.bind(new).unwrap();
        other.bind(occupied).unwrap();
        assert_eq!(
            fs::read(directory.path().join("config.json")).unwrap(),
            bytes
        );
        assert!(Arc::ptr_eq(&previous, &shared.snapshot().unwrap().unwrap()));
        assert!(
            !shared
                .snapshot()
                .unwrap()
                .unwrap()
                .config
                .everything
                .enabled
        );
        assert!(
            preferences::string(
                preferences::Root::User,
                r"Software\Microsoft\Windows\CurrentVersion\Run",
                &startup.name
            )
            .is_none()
        );
        drop(lock);
        assert!(previous_settings_scan.current());
        config.launch_at_startup = false;
        manage(&shared, Manage::Save(Box::new(config.clone()))).unwrap();
        assert!(
            commit_index(
                &shared,
                cache("obsolete-settings-scan"),
                &previous.cache,
                &previous_settings_scan
            )
            .is_err()
        );
        other.bind(old).unwrap();
        assert!(other.bind(new).is_err());
        assert_eq!(
            DataStore::open(directory.path())
                .unwrap()
                .config
                .snapshot()
                .unwrap()
                .as_ref(),
            &config
        );
        let mut stale_launcher_draft = config;
        stale_launcher_draft.max_results = 11;
        let workspace = WorkspaceConfig {
            enabled: true,
            ..Default::default()
        };
        manage(&shared, Manage::SaveWorkspace(Box::new(workspace.clone()))).unwrap();
        manage(&shared, Manage::Save(Box::new(stale_launcher_draft))).unwrap();
        let loaded = DataStore::open(directory.path())
            .unwrap()
            .config
            .snapshot()
            .unwrap();
        assert_eq!(loaded.max_results, 11);
        assert_eq!(WorkspaceConfig::read(&loaded).unwrap(), workspace);
    }

    #[test]
    fn first_dual_save_backs_up_the_radial_document_before_writing() {
        let directory = tempfile::tempdir().unwrap();
        let shared = shared(directory.path());
        initialize(&shared).unwrap();
        let store = shared.store.get().unwrap();
        store
            .config
            .update(|current| {
                let mut config = current.clone();
                config.unknown.insert(
                    WORKSPACE_KEY.into(),
                    serde_json::json!({
                        "enabled": true, "upper": {"count": 4}, "dual_enabled": false
                    }),
                );
                Ok(config)
            })
            .unwrap();
        let settings = directory.path().join("config.json");
        let raw = fs::read(&settings).unwrap();
        let backups = directory.path().join("backups");
        fs::write(&backups, b"block the backup directory").unwrap();
        let mut dual = WorkspaceConfig::read(&store.config.snapshot().unwrap()).unwrap();
        assert!(manage(&shared, Manage::SaveWorkspace(Box::new(dual.clone()))).is_err());
        assert_eq!(fs::read(&settings).unwrap(), raw);
        fs::remove_file(&backups).unwrap();

        manage(&shared, Manage::SaveWorkspace(Box::new(dual.clone()))).unwrap();
        let loaded = DataStore::open(directory.path())
            .unwrap()
            .config
            .snapshot()
            .unwrap();
        assert_eq!(WorkspaceConfig::read(&loaded).unwrap(), dual);
        let backup = fs::read_dir(&backups)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(fs::read(backup).unwrap(), raw);
        dual.enabled = false;
        manage(&shared, Manage::SaveWorkspace(Box::new(dual))).unwrap();
        assert_eq!(fs::read_dir(backups).unwrap().count(), 1);
    }

    #[test]
    fn workspace_action_completion_releases_its_worker_and_request() {
        use crate::core::workspace::user_actions::{Action, UserAction};

        let directory = tempfile::tempdir().unwrap();
        let (notify, ready) = std::sync::mpsc::channel();
        let mut runtime = Runtime::start(directory.path(), move || {
            let _ = notify.send(());
        })
        .unwrap();
        let epoch = Arc::new(AtomicU64::new(1));
        assert!(runtime.workspace_user(WorkspaceUserRequest {
            action: UserAction {
                label: "cancelled".into(),
                description: String::new(),
                icon: String::new(),
                action: Action::InsertText {
                    text: "text".into(),
                },
                unknown: Default::default(),
            },
            target: None,
            owner: 0,
            epoch: epoch.clone(),
            generation: 0,
            ticket: 1,
        }));
        runtime.reap_workspace_action(0);
        assert!(runtime.workspace_user_worker.lock().unwrap().is_some());
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            if runtime.drain().iter().any(|event| {
                matches!(
                    event,
                    Event::WorkspaceUserActionFinished {
                        ticket: 1,
                        result: Err(workspace_action::Failure::Cancelled),
                        ..
                    }
                )
            }) {
                break;
            }
            ready
                .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
                .unwrap();
        }
        assert_eq!(Arc::strong_count(&epoch), 1);
        assert!(runtime.workspace_user_worker.lock().unwrap().is_none());
    }

    #[test]
    fn workspace_save_preserves_launcher_config_and_recovers_after_write_denial() {
        let directory = tempfile::tempdir().unwrap();
        let shared = shared(directory.path());
        initialize(&shared).unwrap();
        let store = shared.store.get().unwrap();
        store
            .config
            .update(|current| {
                let mut config = current.clone();
                config.max_results = 13;
                config.unknown.insert(
                    "future_launcher_field".into(),
                    serde_json::json!({"kept": true}),
                );
                Ok(config)
            })
            .unwrap();
        let mut workspace = WorkspaceConfig {
            enabled: true,
            ..Default::default()
        };
        workspace.dual.global.columns = 4;
        workspace.dual.global.slots[7] = Some("pictures".into());
        workspace
            .unknown
            .insert("future_workspace_field".into(), serde_json::json!(14));
        let path = directory.path().join("config.json");
        let previous = fs::read(&path).unwrap();
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&path)
            .unwrap();
        assert!(manage(&shared, Manage::SaveWorkspace(Box::new(workspace.clone()))).is_err());
        assert_eq!(fs::read(&path).unwrap(), previous);
        assert!(
            shared
                .snapshot()
                .unwrap()
                .unwrap()
                .enabled_workspace
                .is_none()
        );
        drop(lock);
        manage(&shared, Manage::SaveWorkspace(Box::new(workspace.clone()))).unwrap();
        let loaded = DataStore::open(directory.path())
            .unwrap()
            .config
            .snapshot()
            .unwrap();
        assert_eq!(loaded.max_results, 13);
        assert_eq!(
            loaded.unknown["future_launcher_field"],
            serde_json::json!({"kept": true})
        );
        assert_eq!(WorkspaceConfig::read(&loaded).unwrap(), workspace);
        assert_eq!(
            shared
                .snapshot()
                .unwrap()
                .unwrap()
                .enabled_workspace
                .as_deref(),
            Some(&workspace),
        );
        let backup = PathBuf::from(manage(&shared, Manage::Backup).unwrap());
        assert_eq!(
            fs::read(backup.join("config.json")).unwrap(),
            fs::read(path).unwrap()
        );
    }

    #[test]
    fn first_launch_group_workspace_action_backs_up_the_previous_config() {
        use crate::core::workspace::user_actions::{Action as UserActionKind, UserAction};

        let directory = tempfile::tempdir().unwrap();
        let shared = shared(directory.path());
        initialize(&shared).unwrap();
        let path = directory.path().join("config.json");
        let previous = fs::read(&path).unwrap();
        let mut workspace = WorkspaceConfig::default();
        workspace.dual.actions.insert(
            "action:group-test".into(),
            UserAction {
                label: "运行测试组合".into(),
                description: String::new(),
                icon: String::new(),
                action: UserActionKind::RunLaunchGroup {
                    group_id: "group:test".into(),
                },
                unknown: crate::core::UnknownFields::new(),
            },
        );

        manage(&shared, Manage::SaveWorkspace(Box::new(workspace))).unwrap();
        let backups = directory.path().join("backups");
        let backup = fs::read_dir(backups)
            .unwrap()
            .filter_map(std::result::Result::ok)
            .find_map(|entry| {
                let candidate = entry.path();
                (candidate.is_file() && fs::read(&candidate).ok().as_deref() == Some(&previous))
                    .then_some(candidate)
            });
        assert!(
            backup.is_some(),
            "the pre-feature config must be recoverable"
        );
    }

    #[test]
    fn import_pin_delete_failures_restart_and_late_refresh_keep_atomic_library_state() {
        let directory = tempfile::tempdir().unwrap();
        let shared = shared(directory.path());
        initialize(&shared).unwrap();
        let path = directory.path().join("中文 应用.exe");
        fs::write(&path, b"never execute").unwrap();
        manage(
            &shared,
            Manage::Import(vec![
                path.clone(),
                path.clone(),
                directory.path().join("missing.exe"),
            ]),
        )
        .unwrap();
        let snapshot = shared.snapshot().unwrap().unwrap();
        let apps = snapshot.library.applications.as_ref().unwrap();
        assert_eq!(apps.len(), 1);
        assert!(snapshot.library.pinned.is_none());
        let id = apps[0].id.clone();
        manage(&shared, Manage::Pin(id.clone(), true)).unwrap();
        let before = shared.snapshot().unwrap().unwrap();
        let library_path = directory.path().join("application-library.json");
        let bytes = fs::read(&library_path).unwrap();
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&library_path)
            .unwrap();
        assert!(manage(&shared, Manage::Delete(id.clone())).is_err());
        assert_eq!(fs::read(&library_path).unwrap(), bytes);
        assert!(Arc::ptr_eq(&before, &shared.snapshot().unwrap().unwrap()));
        drop(lock);
        manage(&shared, Manage::Delete(id.clone())).unwrap();
        commit_index(
            &shared,
            cache("scan"),
            &before.cache,
            &shared.refresh.ticket(),
        )
        .unwrap();
        assert!(
            shared
                .snapshot()
                .unwrap()
                .unwrap()
                .catalog
                .item(&id)
                .is_none()
        );
        let restarted = DataStore::open(directory.path()).unwrap();
        let library = restarted.library.snapshot().unwrap();
        assert!(library.applications.as_ref().unwrap().is_empty());
        assert!(library.pinned.as_ref().unwrap().is_empty());
        assert!(path.exists());
    }

    #[test]
    fn folder_pins_share_home_and_survive_restart() {
        let directory = tempfile::tempdir().unwrap();
        let runtime = shared(directory.path());
        initialize(&runtime).unwrap();

        let name = "Velo 文件夹.exe";
        let folder = directory.path().join(name);
        fs::create_dir(&folder).unwrap();
        let application = directory.path().join("Velo 应用.exe");
        fs::write(&application, b"never execute").unwrap();
        manage(&runtime, Manage::Import(vec![application.clone()])).unwrap();
        let app_id = runtime
            .snapshot()
            .unwrap()
            .unwrap()
            .library
            .applications
            .as_ref()
            .unwrap()[0]
            .id
            .clone();
        manage(&runtime, Manage::Pin(app_id.clone(), true)).unwrap();
        assert!(manage(&runtime, Manage::SetFolderPinned(application, true)).is_err());
        assert!(manage(&runtime, Manage::SetFolderPinned(PathBuf::from(name), true)).is_err());

        let library_path = directory.path().join("application-library.json");
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&library_path)
            .unwrap();
        let before = runtime.snapshot().unwrap().unwrap();
        assert!(manage(&runtime, Manage::SetFolderPinned(folder.clone(), true)).is_err());
        assert!(Arc::ptr_eq(&before, &runtime.snapshot().unwrap().unwrap()));
        drop(lock);

        manage(&runtime, Manage::SetFolderPinned(folder.clone(), true)).unwrap();
        let alternate = PathBuf::from(format!(
            "{}/./VELO 文件夹.EXE/",
            directory.path().to_string_lossy().replace('\\', "/")
        ));
        let folder_id = library::folder_id(&folder).unwrap();
        assert_eq!(library::folder_id(&alternate).unwrap(), folder_id);
        manage(&runtime, Manage::SetFolderPinned(alternate.clone(), true)).unwrap();

        let restarted = shared(directory.path());
        initialize(&restarted).unwrap();
        let snapshot = restarted.snapshot().unwrap().unwrap();
        let pins = snapshot
            .catalog
            .home(&snapshot.history, now())
            .unwrap()
            .pinned;
        assert_eq!(
            pins.iter().map(|item| item.id.as_str()).collect::<Vec<_>>(),
            [app_id.as_str(), folder_id.as_str()]
        );
        let item = &pins[1];
        assert_eq!(item.name, name);
        assert!(item.is_folder() && item.pinned);
        assert_eq!(snapshot.catalog.len(), 1);
        assert!(!snapshot.library.has_custom_app(&folder_id));
        assert_eq!(
            snapshot
                .catalog
                .search(name, &snapshot.config, &snapshot.history, now())
                .unwrap()[0]
                .item
                .id,
            folder_id
        );
        assert!(
            snapshot
                .catalog
                .search_applications(name, &snapshot.config, &snapshot.history, now())
                .unwrap()
                .iter()
                .all(|result| !result.item.is_folder())
        );
        assert_eq!(super::super::launch::capabilities(item), (false, false));
        let command =
            super::super::launch::command(item, Action::Launch, directory.path(), |path| {
                fs::metadata(path).map(|metadata| metadata.is_dir())
            })
            .unwrap();
        assert_eq!(Path::new(&command.path), folder);
        assert!(command.arguments.is_empty());

        manage(&restarted, Manage::SetFolderPinned(alternate, false)).unwrap();
        assert!(folder.is_dir());
        assert!(
            restarted
                .snapshot()
                .unwrap()
                .unwrap()
                .catalog
                .item(&folder_id)
                .is_none()
        );
        manage(&restarted, Manage::SetFolderPinned(folder.clone(), true)).unwrap();
        fs::remove_dir(&folder).unwrap();
        fs::write(&folder, b"regular file at the former folder path").unwrap();
        let request = LaunchRequest {
            intent: LaunchIntent::LaunchNormally,
            id: folder_id.clone(),
            query: name.into(),
            action: Action::Launch,
            owner: 0,
        };
        assert_eq!(
            run_action(&restarted, &request, false, None),
            (LaunchOutcome::Failed(launch::Failure::MissingTarget), true)
        );
        manage(&restarted, Manage::Pin(folder_id.clone(), false)).unwrap();
        let snapshot = restarted.snapshot().unwrap().unwrap();
        assert!(snapshot.catalog.item(&folder_id).is_none());
        assert!(snapshot.library.has_pin(&app_id));
        assert!(folder.is_file());
    }

    #[test]
    fn imported_folders_remain_searchable_when_unpinned() {
        let directory = tempfile::tempdir().unwrap();
        let runtime = shared(directory.path());
        initialize(&runtime).unwrap();
        let folder = directory.path().join("Velo 自定义目录.lnk");
        let application = directory.path().join("Velo 自定义程序.exe");
        let unsupported = directory.path().join("notes.txt");
        fs::create_dir(&folder).unwrap();
        fs::write(&application, b"never execute").unwrap();
        fs::write(&unsupported, b"unsupported regular file").unwrap();
        assert_eq!(
            manage(
                &runtime,
                Manage::Import(vec![
                    application.clone(),
                    folder.clone(),
                    folder.clone(),
                    unsupported
                ])
            )
            .unwrap(),
            "已添加 2 个项目 · 1 个项目无法导入"
        );
        let id = library::folder_id(&folder).unwrap();
        let imported = runtime.snapshot().unwrap().unwrap();
        assert!(imported.library.has_custom_app(&id));
        assert!(!imported.catalog.item(&id).unwrap().pinned);

        manage(&runtime, Manage::Pin(id.clone(), true)).unwrap();
        manage(&runtime, Manage::SetFolderPinned(folder.clone(), true)).unwrap();
        let pinned = runtime.snapshot().unwrap().unwrap();
        assert_eq!(pinned.library.pinned.as_ref().unwrap().len(), 1);
        assert!(pinned.catalog.item(&id).unwrap().pinned);
        manage(&runtime, Manage::SetFolderPinned(folder.clone(), false)).unwrap();

        let restarted = shared(directory.path());
        initialize(&restarted).unwrap();
        let snapshot = restarted.snapshot().unwrap().unwrap();
        assert!(!snapshot.library.has_pin(&id));
        let results = snapshot
            .catalog
            .search(
                "Velo 自定义目录.lnk",
                &snapshot.config,
                &snapshot.history,
                now(),
            )
            .unwrap();
        assert_eq!(results[0].item.id, id);
        assert!(results[0].item.is_folder());
        manage(&restarted, Manage::Pin(id.clone(), true)).unwrap();
        manage(&restarted, Manage::Delete(id.clone())).unwrap();
        let deleted = restarted.snapshot().unwrap().unwrap();
        assert!(deleted.catalog.item(&id).is_none());
        assert!(!deleted.library.has_pin(&id));
        assert!(folder.is_dir() && application.is_file());
    }

    #[test]
    fn deleting_missing_custom_apps_removes_pins_and_search_results() {
        for keep_pin in [true, false] {
            let directory = tempfile::tempdir().unwrap();
            let shared = shared(directory.path());
            initialize(&shared).unwrap();
            let name = "VeloMissingCustomFixture";
            let path = directory.path().join(format!("{name}.exe"));
            fs::write(&path, b"never execute").unwrap();
            manage(&shared, Manage::Import(vec![path.clone()])).unwrap();
            let snapshot = shared.snapshot().unwrap().unwrap();
            let id = snapshot.library.applications.as_ref().unwrap()[0]
                .id
                .clone();
            manage(&shared, Manage::Pin(id.clone(), true)).unwrap();
            if !keep_pin {
                manage(&shared, Manage::Pin(id.clone(), false)).unwrap();
            }
            fs::remove_file(path).unwrap();
            let request = LaunchRequest {
                intent: LaunchIntent::LaunchNormally,
                id: id.clone(),
                query: name.into(),
                action: Action::Launch,
                owner: 0,
            };
            assert_eq!(
                run_action(&shared, &request, false, None),
                (LaunchOutcome::Failed(launch::Failure::MissingTarget), true)
            );
            let before = shared.snapshot().unwrap().unwrap();
            assert!(before.library.has_custom_app(&id));
            assert_eq!(before.catalog.item(&id).unwrap().pinned, keep_pin);
            assert!(
                before
                    .catalog
                    .search(name, &before.config, &before.history, now())
                    .unwrap()
                    .iter()
                    .any(|result| result.item.id == id)
            );

            manage(&shared, Manage::Delete(id.clone())).unwrap();
            let after = shared.snapshot().unwrap().unwrap();
            assert!(after.catalog.item(&id).is_none());
            assert!(
                after
                    .catalog
                    .search(name, &after.config, &after.history, now())
                    .unwrap()
                    .iter()
                    .all(|result| result.item.id != id)
            );
            let restarted = DataStore::open(directory.path()).unwrap();
            let library = restarted.library.snapshot().unwrap();
            assert!(!library.has_custom_app(&id));
            assert!(library.pinned.as_ref().unwrap().is_empty());
        }
    }

    #[test]
    fn backup_round_trips_group_members_custom_apps_and_pin_order() {
        check_group_backup(None, 1);
    }

    #[test]
    fn backup_round_trips_v3_window_layout_and_extensions() {
        let layout = serde_json::from_value(serde_json::json!({
            "enabled":false, "move_existing":true, "restore_z_order":false, "extra":7,
            "windows":[{"app_id":"a", "monitor_key":"display-a", "primary":true,
                "work_px":[0,0,1920,1040], "dpi":96, "normal_px":[0,0,1152,1040],
                "relative_bp":[0,0,6000,10000], "show":"normal", "z_rank":0, "extra":8}]
        }))
        .unwrap();
        check_group_backup(Some(layout), 3);
    }

    fn check_group_backup(layout: Option<crate::core::group_layout::WindowLayout>, version: u32) {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("原始数据");
        let source = shared(&data);
        initialize(&source).unwrap();
        let apps: Vec<_> = ["a", "b"]
            .into_iter()
            .map(|id| AppItem {
                id: id.into(),
                name: id.into(),
                path: format!(r"C:\apps\{id}.exe"),
                ..AppItem::default()
            })
            .collect();
        let group = Group {
            id: "group:pair".into(),
            name: "工作".into(),
            layout,
            members: apps
                .iter()
                .map(|app| launch_groups::Member::from_app(app).unwrap())
                .collect(),
            ..Group::default()
        };
        let library = ApplicationLibrary {
            applications: Some(apps.clone()),
            pin_order: vec![group.id.clone(), apps[0].id.clone()],
            ..ApplicationLibrary::empty().with_new_pin(&apps[0]).unwrap()
        };
        source
            .store
            .get()
            .unwrap()
            .library
            .update(|_| Ok(library.clone()))
            .unwrap();
        // Saving a group validates new members against the published catalog.
        let cache = source.snapshot().unwrap().unwrap().cache.clone();
        source.publish(cache).unwrap();
        save_group(&source, group.clone()).unwrap();
        manage(&source, Manage::Pin(group.id.clone(), true)).unwrap();
        for file in [
            "history.json",
            "index.json",
            "quick-launch.json",
            "other.json",
        ] {
            fs::write(data.join(file), b"excluded").unwrap();
        }
        let backup = PathBuf::from(manage(&source, Manage::Backup).unwrap());
        let restored = root.path().join("恢复");
        fs::create_dir(&restored).unwrap();
        assert_eq!(fs::read_dir(&backup).unwrap().count(), 3);
        for name in [
            "config.json",
            "application-library.json",
            "launch-groups.json",
        ] {
            assert_eq!(
                fs::read(backup.join(name)).unwrap(),
                fs::read(data.join(name)).unwrap()
            );
            fs::copy(backup.join(name), restored.join(name)).unwrap();
        }
        let reopened = shared(&restored);
        initialize(&reopened).unwrap();
        let snapshot = reopened.snapshot().unwrap().unwrap();
        assert_eq!(*snapshot.library, library);
        assert_eq!(snapshot.groups.version, version);
        assert!(snapshot.groups.is_pinned(&group.id));
        assert_eq!(snapshot.groups.groups, [group]);
    }

    #[test]
    fn backup_preserves_disk_original_and_failure_prevents_any_update_script() {
        let directory = tempfile::tempdir().unwrap();
        let shared = shared(directory.path());
        let bytes = b" { \"version\": 1, \"extra\": [12345678901234567890123456789] }\r\n";
        fs::write(directory.path().join("config.json"), bytes).unwrap();
        initialize(&shared).unwrap();
        let backup = PathBuf::from(manage(&shared, Manage::Backup).unwrap());
        let second = PathBuf::from(manage(&shared, Manage::Backup).unwrap());
        assert_ne!(backup, second);
        assert_eq!(fs::read(backup.join("config.json")).unwrap(), bytes);
        for name in [
            "config.json",
            "application-library.json",
            "launch-groups.json",
        ] {
            let path = directory.path().join(name);
            if !path.exists() {
                fs::write(&path, b"{}").unwrap();
            }
            let _lock = fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(path)
                .unwrap();
            assert!(manage(&shared, Manage::Backup).is_err());
            let error = prepare_update(&shared, Path::new("verified.exe"), true, &"a".repeat(64))
                .unwrap_err();
            assert_eq!(error.operation, "backup settings");
            assert!(!directory.path().join("updates").exists());
            assert_eq!(
                fs::read_dir(directory.path().join("backups"))
                    .unwrap()
                    .count(),
                2
            );
        }
    }
}
