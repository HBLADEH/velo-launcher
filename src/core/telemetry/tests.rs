use super::*;
use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::thread;
use std::time::{Duration, Instant};

fn day(date: &str) -> NaiveDate {
    date.parse().unwrap()
}

#[test]
fn resident_checks_roll_over_once_and_skip_sleep_days_and_restarts() {
    let root = tempfile::tempdir().unwrap();
    let started = Instant::now();
    let mut schedule = Schedule::new(started);
    let (tx, rx) = std::sync::mpsc::channel();
    let check = |schedule: &mut Schedule, seconds, date: &str, enabled, response| {
        let today = day(date);
        let dir = root.path().to_owned();
        let tx = tx.clone();
        schedule.poll(
            started + Duration::from_secs(seconds),
            today,
            || enabled,
            move || {
                let settings = Settings {
                    enabled,
                    ..Settings::default()
                };
                send_if_due(&dir, today, settings, None, |body| {
                    let json: Value = serde_json::from_slice(&body).unwrap();
                    tx.send((today, json["period"].clone())).unwrap();
                    response
                });
            },
        );
        if let Some(worker) = schedule.take_worker() {
            worker.join().unwrap();
        }
        rx.try_recv().ok()
    };
    let ok = Some(204);
    let sunday = "2023-12-31";
    let monday = "2024-01-01";
    assert_eq!(check(&mut schedule, 59, sunday, true, ok), None);
    assert_eq!(check(&mut schedule, 61, sunday, false, ok), None);
    assert_eq!(
        check(&mut schedule, 122, sunday, true, ok),
        Some((day(sunday), json!({"d":1,"w":1,"m":1,"n":1})))
    );
    assert_eq!(check(&mut schedule, 183, sunday, true, ok), None);
    assert_eq!(
        check(&mut schedule, 244, monday, true, ok),
        Some((day(monday), json!({"d":1,"w":1,"m":1,"n":0})))
    );
    assert_eq!(check(&mut schedule, 305, sunday, true, ok), None);
    assert_eq!(check(&mut schedule, 366, monday, true, ok), None);
    // Wake on Thursday without recording anything for Tuesday or Wednesday.
    let wake = "2024-01-04";
    assert_eq!(
        check(&mut schedule, 260000, wake, true, ok),
        Some((day(wake), json!({"d":1,"w":0,"m":0,"n":0})))
    );
    let mut restarted = Schedule::new(started + Duration::from_secs(260000));
    assert_eq!(check(&mut restarted, 260061, wake, true, ok), None);
    assert_eq!(
        check(&mut restarted, 346000, "2024-01-05", true, None),
        Some((day("2024-01-05"), json!({"d":1,"w":0,"m":0,"n":0})))
    );
    assert_eq!(check(&mut restarted, 346061, "2024-01-05", true, ok), None);
    assert_eq!(State::load(root.path()).unwrap(), State::sent(day(wake)));
    assert_eq!(
        check(&mut restarted, 432000, "2024-01-06", true, ok),
        Some((day("2024-01-06"), json!({"d":1,"w":0,"m":0,"n":0})))
    );
}

#[test]
fn midnight_never_overlaps_an_in_flight_report_or_consumes_the_next_day() {
    let started = Instant::now();
    let mut schedule = Schedule::new(started);
    let (release, wait) = std::sync::mpsc::channel();
    let tick = started + Duration::from_secs(61);
    schedule.poll(
        tick,
        day("2026-12-18"),
        || true,
        move || wait.recv().unwrap(),
    );
    let tomorrow = day("2026-12-19");
    schedule.poll(tick, tomorrow, || true, || panic!("overlap"));
    assert_eq!(schedule.attempted, Some(day("2026-12-18")));
    release.send(()).unwrap();
    schedule.take_worker().unwrap().join().unwrap();
    schedule.poll(tick, tomorrow, || true, || {});
    schedule.take_worker().unwrap().join().unwrap();
    assert_eq!(schedule.attempted, Some(tomorrow));
}

#[test]
fn local_days_iso_years_and_months_are_independent_and_idempotent() {
    let mut state = State::default();
    for (date, week, w, m, n) in [
        ("2020-12-30", "2020-W53", 1, 1, 1),
        ("2020-12-31", "2020-W53", 0, 0, 0),
        ("2021-01-01", "2020-W53", 0, 1, 0),
        ("2021-01-04", "2021-W01", 1, 0, 0),
        ("2021-02-01", "2021-W05", 1, 1, 0),
        ("2024-12-29", "2024-W52", 1, 1, 0),
        ("2024-12-30", "2025-W01", 1, 0, 0),
        ("2025-01-01", "2025-W01", 0, 1, 0),
    ] {
        let (period, next) = state.due(day(date)).unwrap();
        assert_eq!(period, Period { d: 1, w, m, n }, "{date}");
        assert_eq!(next.last_weekly_ping.as_deref(), Some(week));
        assert_eq!(next.last_monthly_ping.as_deref(), Some(&date[..7]));
        assert!(next.due(day(date)).is_none());
        assert!(next.due(day(date).pred_opt().unwrap()).is_none());
        state = next;
    }
}

#[test]
fn environment_and_user_choices_each_veto_network_access() {
    let settings = Settings {
        enabled: true,
        ..Default::default()
    };
    for (dnt, disable, expected) in [
        (None, None, true),
        (Some(""), Some("0"), true),
        (Some("0"), None, true),
        (Some("1"), None, false),
        (Some("yes"), Some("0"), false),
        (Some("0"), Some("1"), false),
        (None, Some("1"), false),
    ] {
        let reason = override_name(dnt.map(OsStr::new), disable.map(OsStr::new));
        assert_eq!(settings.allowed(false, reason), expected);
    }
    assert!(!Settings::default().allowed(false, None));
    assert!(!settings.allowed(true, None));
    let root = tempfile::tempdir().unwrap();
    let identity =
        Identity::resolve(Some("isolated".into()), Some(root.path().to_owned())).unwrap();
    assert!(isolated(root.path(), Some(&identity)));
    assert!(isolated_directory(&identity.data_dir, Some(&identity)));
    assert!(isolated_directory(root.path(), None));
    assert!(
        send_if_due(
            root.path(),
            day("2026-05-01"),
            Settings::default(),
            None,
            |_| panic!("disabled configuration")
        )
        .is_none()
    );
    assert!(
        report(
            root.path(),
            day("2026-05-01"),
            Some(&identity),
            settings,
            || panic!("must not send")
        )
        .is_none()
    );
    assert!(!root.path().join(STATE_FILE).exists());
}

#[test]
fn preview_has_exactly_the_wire_fields_and_does_not_commit() {
    let dir = tempfile::tempdir().unwrap();
    let settings = Settings {
        enabled: true,
        everything: true,
        groups: true,
        workbench: true,
    };
    let shown = preview(dir.path(), None, settings).unwrap();
    assert!(!shown.sent_today);
    let expected = json!({
        "v": env!("CARGO_PKG_VERSION"),
        "os": os_name(preferences::windows_build()),
        "renderer": if cfg!(feature="renderer-software") { "software" } else { "femtovg" },
        "dist": "other",
        "flags": ["everything", "groups", "workbench"],
        "period": { "d": 1, "w": 1, "m": 1, "n": 1 }
    });
    assert_eq!(
        serde_json::from_str::<Value>(&shown.json).unwrap(),
        expected
    );
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    let today = preferences::local_date().unwrap();
    send_if_due(dir.path(), today, settings, None, |bytes| {
        assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), expected);
        Some(200)
    })
    .unwrap();
    let shown = preview(dir.path(), None, Settings::default()).unwrap();
    assert!(shown.sent_today);
    let data: Value = serde_json::from_str(&shown.json).unwrap();
    assert_eq!(data["flags"], json!([]));
    assert_eq!(data["period"]["n"], 0);
    assert_eq!(os_name(0), "other");
    assert_eq!(os_name(9600), "other");
    assert_eq!(os_name(10240), "win10");
    assert_eq!(os_name(21999), "win10");
    assert_eq!(os_name(22000), "win11");
}

// Exercise the same WinHTTP request and callbacks, with no configurable
// destination in the application and no external DNS or system proxy in tests.
fn local_post(body: Vec<u8>, response: Option<u32>) -> Option<u32> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    let expected = body.clone();
    let client = thread::spawn(move || pulse::post_loopback(port, body));
    let (mut stream, _) = loop {
        match listener.accept() {
            Ok(pair) => break pair,
            Err(e) if e.kind() == ErrorKind::WouldBlock && !client.is_finished() => {
                thread::sleep(Duration::from_millis(5));
            }
            Err(e) => panic!("loopback POST did not connect: {e}"),
        }
    };
    stream.set_nonblocking(false).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(6)))
        .unwrap();
    let mut reader = BufReader::new(&stream);
    let mut headers = String::new();
    while !headers.ends_with("\r\n\r\n") {
        assert_ne!(reader.read_line(&mut headers).unwrap(), 0);
    }
    assert!(headers.starts_with("POST /v1/pulse HTTP/1.1\r\n"));
    let headers = headers.to_ascii_lowercase();
    assert!(headers.contains("content-type: application/json\r\n"));
    assert!(!headers.contains("cookie:") && !headers.contains("authorization:"));
    let mut received = vec![0; expected.len()];
    reader.read_exact(&mut received).unwrap();
    assert_eq!(received, expected);
    if let Some(status) = response {
        write!(stream, "HTTP/1.1 {status} Test\r\nLocation: /redirect\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
    }
    let result = client.join().unwrap();
    assert_eq!(result, response);
    assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
    result
}

#[test]
fn failed_posts_preserve_bytes_and_204_atomically_replaces_state_only_once() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let path = dir.join(STATE_FILE);
    let today = day("2025-01-01");
    let settings = Settings {
        enabled: true,
        ..Default::default()
    };
    assert!(send_if_due(dir, today, settings, None, |_| None).is_none());
    assert!(!path.exists());
    storage::write(&path, &State::sent(day("2024-12-31"))).unwrap();
    let old = fs::read(&path).unwrap();
    for status in [503, 307, 400, 204] {
        let result = send_if_due(dir, today, settings, None, |body| {
            assert_eq!(
                serde_json::from_slice::<Value>(&body).unwrap()["period"],
                json!({"d":1,"w":0,"m":1,"n":0})
            );
            local_post(body, Some(status))
        });
        assert_eq!(result.is_some(), status == 204);
        if status != 204 {
            assert_eq!(fs::read(&path).unwrap(), old);
        }
    }
    assert_eq!(State::load(dir).unwrap(), State::sent(today));
    assert!(send_if_due(dir, today, settings, None, |_| panic!("duplicate")).is_none());
    assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
    fs::write(&path, b"{broken").unwrap();
    assert!(send_if_due(dir, today, settings, None, |_| panic!("unreadable state")).is_none());
    assert_eq!(fs::read(&path).unwrap(), b"{broken");
}

#[test]
fn stalled_response_is_cancelled_at_the_single_four_second_deadline() {
    let dir = tempfile::tempdir().unwrap();
    let start = Instant::now();
    let result = send_if_due(
        dir.path(),
        day("2026-05-01"),
        Settings {
            enabled: true,
            ..Default::default()
        },
        None,
        |body| local_post(body, None),
    );
    assert!(result.is_none());
    assert!((3.8..5.0).contains(&start.elapsed().as_secs_f64()));
    assert!(!dir.path().join(STATE_FILE).exists());
}
