//! Bounded, complete result snapshots survive notification coalescing.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    NotRequested,
    Queued,
    Checking,
    Submitted,
    AlreadyRunning,
    Pending,
    NeedsReview,
    NeedsConfiguration,
    Failed,
    Cancelled,
}

impl State {
    pub fn retryable(self) -> bool {
        matches!(
            self,
            Self::NeedsReview
                | Self::NeedsConfiguration
                | Self::Pending
                | Self::Failed
                | Self::Cancelled
        )
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::NotRequested => "未请求启动",
            Self::Queued => "等待启动",
            Self::Checking => "正在检查",
            Self::Submitted => "已发送启动请求",
            Self::AlreadyRunning => "已运行，已跳过",
            Self::Pending => "已请求，等待程序出现",
            Self::NeedsReview => "需要确认",
            Self::NeedsConfiguration => "需要修改配置",
            Self::Failed => "启动失败",
            Self::Cancelled => "已取消",
        }
    }
}

/// Report identity never includes the directory or URL in the UI model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EntryId {
    App(String),
    Folder(String),
    Url(String),
}
impl EntryId {
    pub fn app_id(&self) -> Option<&str> {
        if let Self::App(id) = self {
            Some(id)
        } else {
            None
        }
    }
    pub fn label(&self) -> &'static str {
        match self {
            Self::App(_) => "应用",
            Self::Folder(_) => "目录",
            Self::Url(_) => "网页",
        }
    }
    pub fn token(&self) -> String {
        match self {
            Self::App(id) => format!("app:{id}"),
            Self::Folder(id) => format!("folder:{id}"),
            Self::Url(id) => format!("url:{id}"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Retry {
    pub run_id: u64,
    pub only: Vec<EntryId>,
    pub force: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Skip {
    ElevationSkipped,
    SessionLost,
    EntryUnavailable,
    MainProgramRequired,
    GenericHost,
    PackagedApp,
    NotRunning,
    RunningWithoutWindow,
    Minimized,
    MultipleCandidates,
    ConflictingClaims,
    ElevationRequired,
    Unverified,
    BoundsUnavailable,
}

impl Skip {
    pub fn message(self) -> &'static str {
        match self {
            Self::ElevationSkipped => "已跳过管理员授权",
            Self::SessionLost => "管理员会话中断，请核对窗口状态后重试",
            Self::EntryUnavailable => "应用入口已变化或无法读取，请重新选择应用",
            Self::MainProgramRequired => "无法确认运行目标，请先配置运行检测主程序",
            Self::GenericHost => "通用宿主无法识别应用窗口，请指定实际主程序",
            Self::PackagedApp => "暂不支持商店包应用或应用执行别名",
            Self::NotRunning => "应用未运行，请先打开应用",
            Self::RunningWithoutWindow => "进程在后台运行，暂无可见窗口",
            Self::Minimized => "窗口已最小化，请先还原到期望位置再重新记录",
            Self::MultipleCandidates => "找到多个窗口，请只保留一个目标窗口",
            Self::ConflictingClaims => "多个成员对应同一窗口，请检查运行检测主程序",
            Self::ElevationRequired => "目标进程权限较高或访问受限，需要管理员授权",
            Self::Unverified => "无法核验窗口身份，请检查应用后重试",
            Self::BoundsUnavailable => "无法读取窗口位置，请还原窗口后重新记录",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutReason {
    Probe(Skip),
    MonitorFallback,
    PartialRestore,
    ExistingDisabled,
    LaunchUnavailable,
    UserMoved,
    Timeout,
    WriteFailed,
    EnvironmentUnavailable,
    MissingReceipt,
}

impl LayoutReason {
    pub fn message(self) -> &'static str {
        match self {
            Self::Probe(skip) => skip.message(),
            Self::MonitorFallback => "显示器未连接，已移至主屏",
            Self::PartialRestore => "位置、大小或前后顺序未完全恢复",
            Self::ExistingDisabled => "未开启同时调整已打开的窗口",
            Self::LaunchUnavailable => "启动未完成，未调整窗口",
            Self::UserMoved => "用户已移动窗口，已停止调整",
            Self::Timeout => "等待窗口超时，请在应用打开后重试",
            Self::WriteFailed => "无法调整窗口，请检查权限后重试",
            Self::EnvironmentUnavailable => "无法读取桌面或显示器，请重试",
            Self::MissingReceipt => "未收到操作结果，请核对窗口后重试",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutState {
    Waiting,
    Restored,
    Partial(LayoutReason),
    Skipped(LayoutReason),
    Failed(LayoutReason),
    Cancelled,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub layout: Option<LayoutState>,
    pub id: EntryId,
    pub name: String,
    pub state: State,
    pub message: &'static str,
}

/// Shell calls include failures. A single broker call may cover multiple apps.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DispatchCounts {
    pub apps: usize,
    pub folders: usize,
    pub urls: usize,
    pub brokers: usize,
}

#[derive(Clone, Debug)]
pub struct Report {
    pub calls: DispatchCounts,
    pub run_id: u64,
    pub group_id: String,
    pub name: String,
    pub entries: Vec<Entry>,
    pub dispatched: bool,
    pub done: bool,
    pub history_saved: bool,
    pub whole_group: bool,
}

impl Report {
    pub(super) fn history_ids(&self) -> impl Iterator<Item = &str> {
        // Count the group once when a member starts or is already running.
        // A retry or a duplicate request still pending doesn't count again.
        let group = self.whole_group
            && self
                .entries
                .iter()
                .any(|entry| matches!(entry.state, State::Submitted | State::AlreadyRunning));
        self.entries
            .iter()
            .filter(|entry| entry.state == State::Submitted)
            .filter_map(|entry| entry.id.app_id())
            .chain(group.then_some(self.group_id.as_str()))
    }

    pub fn retry_ids(&self) -> Vec<EntryId> {
        self.entries
            .iter()
            .filter(|entry| entry.state.retryable())
            .map(|entry| entry.id.clone())
            .collect()
    }

    pub fn accepts(&self, group_id: &str, retry: &Retry) -> bool {
        self.done
            && self.group_id == group_id
            && self.run_id == retry.run_id
            && !retry.only.is_empty()
            && retry.only.iter().all(|id| {
                self.entries.iter().any(|e| {
                    e.id == *id
                        && e.state.retryable()
                        && retry.force.as_ref().is_none_or(|app| {
                            retry.only.len() == 1
                                && e.state == State::NeedsReview
                                && e.id.app_id() == Some(app)
                        })
                })
            })
    }

    pub fn has_submissions(&self) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.state == State::Submitted)
    }

    pub fn all_already_running(&self) -> bool {
        self.whole_group
            && self.done
            && !self.entries.is_empty()
            && self
                .entries
                .iter()
                .all(|entry| entry.state == State::AlreadyRunning)
    }

    pub fn layout_counts(&self) -> (usize, usize) {
        self.entries
            .iter()
            .filter_map(|entry| entry.layout)
            .fold((0, 0), |(ok, total), state| {
                (ok + usize::from(state == LayoutState::Restored), total + 1)
            })
    }

    pub fn hide_after_restore(&self) -> bool {
        let (ok, total) = self.layout_counts();
        self.all_already_running() && total > 0 && ok == total
    }

    pub fn restore_only(&self) -> bool {
        self.entries
            .first()
            .is_some_and(|e| e.state == State::NotRequested)
    }

    /// Keep the name and per-application details out of the compact timeline header.
    pub fn activity_summary(&self) -> String {
        if self.entries.is_empty() {
            return "组合不可用".into();
        }
        let (ok, total) = self.layout_counts();
        if total > 0 && (self.restore_only() || self.dispatched) {
            let status = if self.done {
                "已恢复"
            } else {
                "正在恢复"
            };
            let failed = self.entries.iter().filter(|e| e.state.retryable()).count();
            return if failed > 0 {
                format!("{failed} 项启动未完成 · 布局{status} {ok}/{total}")
            } else {
                format!("布局{status} {ok}/{total}")
            };
        }
        if !self.done {
            return "正在启动…".into();
        }
        let count = |state| {
            self.entries
                .iter()
                .filter(|entry| entry.state == state)
                .count()
        };
        let unfinished = self.entries.iter().filter(|e| e.state.retryable()).count();
        let sent = count(State::Submitted);
        let running = count(State::AlreadyRunning);
        if unfinished > 0 {
            let reason = if count(State::Failed) == unfinished {
                "失败"
            } else if count(State::Cancelled) == unfinished {
                "已取消"
            } else if count(State::NeedsReview) == unfinished {
                "待确认"
            } else {
                "未完成"
            };
            format!("{unfinished} 项{reason}")
        } else if running == self.entries.len() {
            "全部已在运行".into()
        } else if running > 0 {
            format!("已请求 {sent} 项 · 已在运行 {running} 项")
        } else {
            format!("已发送 {sent} 个请求")
        }
    }

    pub fn summary(&self) -> String {
        let count = |state| {
            self.entries
                .iter()
                .filter(|entry| entry.state == state)
                .count()
        };
        if self.restore_only() {
            return format!("{} · {}", self.name, self.activity_summary());
        }
        let mut text = format!(
            "{} · 已请求 {} · 已运行 {} · 待确认 {} · 失败 {}",
            self.name,
            count(State::Submitted),
            count(State::AlreadyRunning),
            count(State::NeedsReview) + count(State::NeedsConfiguration) + count(State::Pending),
            count(State::Failed)
        );
        let (ok, total) = self.layout_counts();
        if total > 0 {
            text.push_str(&format!(" · 布局已恢复 {ok}/{total}"));
        }
        let cancelled = count(State::Cancelled);
        if cancelled != 0 {
            text.push_str(&format!(" · 已取消 {cancelled}"));
        }
        if !self.done {
            text.push_str(" · 进行中");
        }
        if !self.history_saved {
            text.push_str(" · 历史保存失败，请检查数据目录权限");
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_new_launch_request_counts_as_a_submission() {
        let mut report = Report {
            calls: Default::default(),
            run_id: 1,
            group_id: "group:synthetic".into(),
            name: "Synthetic group".into(),
            entries: [State::AlreadyRunning, State::Pending, State::Failed]
                .into_iter()
                .map(|state| Entry {
                    id: EntryId::App(String::new()),
                    name: String::new(),
                    state,
                    layout: None,
                    message: "",
                })
                .collect(),
            dispatched: true,
            done: true,
            history_saved: true,
            whole_group: true,
        };
        assert!(!report.has_submissions());
        assert_eq!(report.activity_summary(), "2 项未完成");

        report.entries[1].state = State::Submitted;
        assert!(report.has_submissions());
        assert_eq!(report.activity_summary(), "1 项失败");
        report.entries.pop();
        assert_eq!(report.activity_summary(), "已请求 1 项 · 已在运行 1 项");
        report.entries.remove(0);
        assert_eq!(report.activity_summary(), "已发送 1 个请求");
        report.done = false;
        assert_eq!(report.activity_summary(), "正在启动…");
    }

    #[test]
    fn mixed_history_counts_only_submitted_apps_and_one_whole_root() {
        let mut report = Report {
            calls: Default::default(),
            run_id: 7,
            group_id: "group:root".into(),
            name: String::new(),
            entries: [
                EntryId::App("a".into()),
                EntryId::Folder("f".into()),
                EntryId::Url("u".into()),
            ]
            .into_iter()
            .map(|id| Entry {
                id,
                name: String::new(),
                state: State::Submitted,
                layout: None,
                message: "",
            })
            .collect(),
            dispatched: true,
            done: true,
            history_saved: true,
            whole_group: true,
        };
        assert_eq!(
            report.history_ids().collect::<Vec<_>>(),
            ["a", "group:root"]
        );
        report.entries[0].state = State::Failed;
        assert_eq!(report.history_ids().collect::<Vec<_>>(), ["group:root"]);
        report.whole_group = false;
        assert_eq!(report.history_ids().count(), 0);
        report.entries[0].state = State::Submitted;
        assert_eq!(report.history_ids().collect::<Vec<_>>(), ["a"]);
    }

    #[test]
    fn all_running_requires_a_nonempty_completed_whole_group() {
        let mut report = Report {
            calls: Default::default(),
            run_id: 1,
            group_id: "group:synthetic".into(),
            name: "Synthetic group".into(),
            entries: Vec::new(),
            dispatched: true,
            done: true,
            history_saved: true,
            whole_group: true,
        };
        assert!(!report.all_already_running());
        for state in [
            State::Failed,
            State::Cancelled,
            State::Pending,
            State::AlreadyRunning,
        ] {
            report.entries = vec![Entry {
                id: EntryId::App("first".into()),
                name: "First".into(),
                state,
                layout: None,
                message: "",
            }];
            assert_eq!(report.all_already_running(), state == State::AlreadyRunning);
        }
        report.done = false;
        assert!(!report.all_already_running());
        report.done = true;
        report.whole_group = false;
        assert!(!report.all_already_running());
    }
}
