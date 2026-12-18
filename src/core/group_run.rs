//! Bounded, complete result snapshots survive notification coalescing.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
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

#[derive(Clone, Debug)]
pub struct Entry {
    pub app_id: String,
    pub name: String,
    pub state: State,
    pub message: &'static str,
}

#[derive(Clone, Debug)]
pub struct Report {
    pub run_id: u64,
    pub group_id: String,
    pub name: String,
    pub entries: Vec<Entry>,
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
            .map(|entry| entry.app_id.as_str())
            .chain(group.then_some(self.group_id.as_str()))
    }

    pub fn retry_ids(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter(|entry| entry.state.retryable())
            .map(|entry| entry.app_id.clone())
            .collect()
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

    /// Keep the name and per-application details out of the compact timeline header.
    pub fn activity_summary(&self) -> String {
        if self.entries.is_empty() {
            return "组合不可用".into();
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
        let mut text = format!(
            "{} · 已请求 {} · 已运行 {} · 待确认 {} · 失败 {}",
            self.name,
            count(State::Submitted),
            count(State::AlreadyRunning),
            count(State::NeedsReview) + count(State::NeedsConfiguration) + count(State::Pending),
            count(State::Failed)
        );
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
            run_id: 1,
            group_id: "group:synthetic".into(),
            name: "Synthetic group".into(),
            entries: [State::AlreadyRunning, State::Pending, State::Failed]
                .into_iter()
                .map(|state| Entry {
                    app_id: String::new(),
                    name: String::new(),
                    state,
                    message: "",
                })
                .collect(),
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
    fn all_running_requires_a_nonempty_completed_whole_group() {
        let mut report = Report {
            run_id: 1,
            group_id: "group:synthetic".into(),
            name: "Synthetic group".into(),
            entries: Vec::new(),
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
                app_id: "first".into(),
                name: "First".into(),
                state,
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
