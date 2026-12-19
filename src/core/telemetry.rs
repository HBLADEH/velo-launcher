//! Local calendar deduplication. Only Pulse is serialized for the network.
use std::ffi::OsStr;
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::Path;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use super::{DataError, JsonDocument, Result, storage};
use crate::platform::windows::{http::pulse, instance::Identity, preferences};

const STATE_FILE: &str = "telemetry-state.json";

// A failed request may already have reached the server. Limit attempts in
// memory, independently of the successful reports persisted across restarts.
pub(super) struct Schedule {
    not_before: Instant,
    attempted: Option<NaiveDate>,
    worker: Option<JoinHandle<()>>,
}

impl Schedule {
    pub(super) fn new(started: Instant) -> Self {
        Self {
            not_before: started + Duration::from_secs(60),
            attempted: None,
            worker: None,
        }
    }

    pub(super) fn poll(
        &mut self,
        now: Instant,
        today: NaiveDate,
        enabled: impl FnOnce() -> bool,
        report: impl FnOnce() + Send + 'static,
    ) {
        if now < self.not_before
            || self.attempted.is_some_and(|day| today <= day)
            || self
                .worker
                .as_ref()
                .is_some_and(|worker| !worker.is_finished())
            || !enabled()
        {
            return;
        }
        // Check only the current date after sleep. Keep at most one handle.
        if let Ok(worker) = std::thread::Builder::new()
            .name("velo-pulse".into())
            .spawn(report)
        {
            self.attempted = Some(today);
            self.worker = Some(worker);
        }
    }

    pub(super) fn take_worker(&mut self) -> Option<JoinHandle<()>> {
        self.worker.take()
    }
}

pub fn endpoint() -> String {
    pulse::endpoint()
}

fn override_name(dnt: Option<&OsStr>, disable: Option<&OsStr>) -> Option<&'static str> {
    if dnt.is_some_and(|value| !value.is_empty() && value != "0") {
        Some("DO_NOT_TRACK")
    } else if disable == Some(OsStr::new("1")) {
        Some("VELO_NO_TELEMETRY")
    } else {
        None
    }
}

pub fn environment_override() -> Option<&'static str> {
    override_name(
        std::env::var_os("DO_NOT_TRACK").as_deref(),
        std::env::var_os("VELO_NO_TELEMETRY").as_deref(),
    )
}

fn distribution(identity: Option<&Identity>) -> &'static str {
    match identity {
        Some(i) if i.is_scoop() => "scoop",
        Some(i) if i.is_portable() => "portable",
        Some(i) if !i.is_preview() => "installer",
        _ => "other",
    }
}

pub(super) fn isolated(directory: &Path, identity: Option<&Identity>) -> bool {
    cfg!(any(debug_assertions, test, not(feature = "product")))
        || isolated_directory(directory, identity)
}

fn isolated_directory(directory: &Path, identity: Option<&Identity>) -> bool {
    identity.is_none_or(|i| i.is_preview() || i.data_dir != directory)
        || directory
            .iter()
            .any(|part| part.eq_ignore_ascii_case(".dev-data"))
}

#[derive(Clone, Copy, Default)]
pub(super) struct Settings {
    pub enabled: bool,
    pub everything: bool,
    pub groups: bool,
    pub workbench: bool,
}

impl Settings {
    fn allowed(self, isolated: bool, disabled_by: Option<&str>) -> bool {
        self.enabled && !isolated && disabled_by.is_none()
    }
}

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    last_daily_ping: Option<String>,
    last_weekly_ping: Option<String>,
    last_monthly_ping: Option<String>,
    has_sent_first_ping: bool,
}

impl JsonDocument for State {
    fn normalize(_: &mut serde_json::Value) -> Result<()> {
        Ok(())
    }

    fn validate(&self) -> Result<()> {
        if self == &Self::default()
            || self
                .last_daily_ping
                .as_deref()
                .and_then(|day| day.parse::<NaiveDate>().ok())
                .is_some_and(|day| self == &Self::sent(day))
        {
            Ok(())
        } else {
            Err(DataError::new(
                "validate local pulse state",
                "inconsistent dates",
            ))
        }
    }
}

impl State {
    // Missing means first use. Leave unreadable, malformed and future files
    // untouched and skip the request instead of counting another first use.
    fn load(directory: &Path) -> Option<Self> {
        let file = match File::open(directory.join(STATE_FILE)) {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::NotFound => return Some(Self::default()),
            Err(_) => return None,
        };
        let mut bytes = Vec::new();
        file.take(4097).read_to_end(&mut bytes).ok()?;
        if bytes.len() > 4096 {
            return None;
        }
        Self::decode(&bytes).ok()
    }

    fn sent(day: NaiveDate) -> Self {
        Self {
            last_daily_ping: Some(day.to_string()),
            last_weekly_ping: Some(day.format("%G-W%V").to_string()),
            last_monthly_ping: Some(day.format("%Y-%m").to_string()),
            has_sent_first_ping: true,
        }
    }

    fn due(&self, day: NaiveDate) -> Option<(Period, Self)> {
        let next = Self::sent(day);
        // ISO date labels also suppress a duplicate after a clock rollback.
        if self.last_daily_ping >= next.last_daily_ping {
            return None;
        }
        let period = Period {
            d: 1,
            w: u8::from(self.last_weekly_ping != next.last_weekly_ping),
            m: u8::from(self.last_monthly_ping != next.last_monthly_ping),
            n: u8::from(!self.has_sent_first_ping),
        };
        Some((period, next))
    }
}

#[derive(Debug, PartialEq, Serialize)]
struct Period {
    d: u8,
    w: u8,
    m: u8,
    n: u8,
}

#[derive(Serialize)]
struct Pulse {
    v: &'static str,
    os: &'static str,
    renderer: &'static str,
    dist: &'static str,
    flags: Vec<&'static str>,
    period: Period,
}

impl Pulse {
    fn new(settings: Settings, identity: Option<&Identity>, period: Period) -> Self {
        let flags = [
            ("everything", settings.everything),
            ("groups", settings.groups),
            ("workbench", settings.workbench),
        ];
        Self {
            v: env!("CARGO_PKG_VERSION"),
            os: os_name(preferences::windows_build()),
            renderer: if cfg!(feature = "renderer-software") {
                "software"
            } else if cfg!(feature = "renderer-femtovg") {
                "femtovg"
            } else {
                "other"
            },
            dist: distribution(identity),
            flags: flags
                .into_iter()
                .filter_map(|(name, on)| on.then_some(name))
                .collect(),
            period,
        }
    }
}

fn os_name(build: u32) -> &'static str {
    match build {
        22000.. => "win11",
        10240.. => "win10",
        _ => "other",
    }
}

pub struct Preview {
    pub json: String,
    pub sent_today: bool,
}

pub(super) fn preview(
    directory: &Path,
    identity: Option<&Identity>,
    settings: Settings,
) -> Option<Preview> {
    let state = State::load(directory)?;
    let today = preferences::local_date()?;
    let (period, sent_today) = match state.due(today) {
        Some((period, _)) => (period, false),
        None => (state.due(today.succ_opt()?)?.0, true),
    };
    Some(Preview {
        json: serde_json::to_string_pretty(&Pulse::new(settings, identity, period)).ok()?,
        sent_today,
    })
}

pub(super) fn report(
    directory: &Path,
    today: NaiveDate,
    identity: Option<&Identity>,
    settings: Settings,
    still_enabled: impl FnOnce() -> bool,
) -> Option<()> {
    if !settings.allowed(isolated(directory, identity), environment_override()) {
        return None;
    }
    send_if_due(directory, today, settings, identity, |bytes| {
        // A day can change while the worker is starting or reading the state.
        if !still_enabled()
            || environment_override().is_some()
            || preferences::local_date() != Some(today)
        {
            return None;
        }
        pulse::post(bytes)
    })
}

fn send_if_due(
    directory: &Path,
    today: NaiveDate,
    settings: Settings,
    identity: Option<&Identity>,
    post: impl FnOnce(Vec<u8>) -> Option<u32>,
) -> Option<()> {
    if !settings.enabled {
        return None;
    }
    let (period, next) = State::load(directory)?.due(today)?;
    let bytes = serde_json::to_vec(&Pulse::new(settings, identity, period)).ok()?;
    if !(200..300).contains(&post(bytes)?) {
        return None;
    }
    storage::write(&directory.join(STATE_FILE), &next).ok()
}

#[cfg(test)]
mod tests;
