use super::*;
use crate::platform::windows::group_layout::batch::broker::{Image, Kind};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

fn fixture() -> Plan {
    let path = std::env::current_exe().unwrap().canonicalize().unwrap();
    let identity = processes::file_identity(&path).unwrap();
    Plan {
        kind: Kind::Capture,
        images: [(
            "controlled".into(),
            Image {
                path,
                identity,
                restricted: true,
            },
        )]
        .into(),
        layout: None,
        launches: Default::default(),
    }
}

fn helper() -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    let module = module_path!().split_once("::").unwrap().1;
    command.args([
        "--exact",
        &format!("{module}::wl05_process_fixture"),
        "--nocapture",
    ]);
    command
}

fn connect(cancel: &Cancellation) -> Client {
    connect_plan(fixture(), cancel)
}

pub(in crate::platform::windows) fn connect_plan(plan: Plan, cancel: &Cancellation) -> Client {
    Client::connect(42, plan, cancel, |ticket| {
        let child = helper()
            .env("VELO_WL05_TEST", ticket.args())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        Ok(child.into())
    })
    .unwrap()
}

// Re-exec only the test harness. The shipped entry always requires TokenIsElevated.
#[test]
fn wl05_process_fixture() {
    let Ok(role) = std::env::var("VELO_WL05_TEST") else {
        return;
    };
    if role == "parent" {
        let cancel = Cancellation::new().unwrap();
        let client = connect(&cancel);
        println!("broker={}", client.peer.pid);
        std::io::stdout().flush().unwrap();
        // SAFETY: wait on our own test child until the outer harness ends this process.
        unsafe {
            WaitForSingleObject(client.child.as_raw_handle(), 15000);
        }
    } else {
        let ticket = Ticket::parse(role.split_whitespace().skip(1).map(OsString::from)).unwrap();
        std::process::exit(if serve(ticket).is_ok() { 0 } else { 4 });
    }
}

#[test]
fn wl05_killed_parent_reaps_the_waiting_broker() {
    let mut parent = helper()
        .env("VELO_WL05_TEST", "parent")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let pid: u32 = BufReader::new(parent.stdout.take().unwrap())
        .lines()
        .map_while(std::result::Result::ok)
        .find_map(|line| line.split_once("broker=")?.1.trim().parse().ok())
        .expect("fixture handshake");
    // SAFETY: terminate only the exact child process created by this test.
    // The grandchild is opened for synchronization only, never terminated by us.
    unsafe {
        let broker = pipe::owned(OpenProcess(PROCESS_SYNCHRONIZE, 0, pid)).unwrap();
        assert_eq!(
            WaitForSingleObject(broker.as_raw_handle(), 0),
            windows_sys::Win32::Foundation::WAIT_TIMEOUT
        );
        let start = Instant::now();
        assert_ne!(TerminateProcess(parent.as_raw_handle(), 7), 0);
        parent.wait().unwrap();
        assert_eq!(
            WaitForSingleObject(broker.as_raw_handle(), 1500),
            WAIT_OBJECT_0
        );
        println!("WL05 TerminateProcess to broker exit {:?}", start.elapsed());
    }
}

#[test]
fn wl05_rejects_forged_token_run_version_process_replay_and_unbound_commands() {
    let auth = Auth::new(11).unwrap();
    let peer = Process::current().unwrap();
    let frame = encode(&auth.frame(peer, 1, Step::Capture)).unwrap();
    assert!(auth.accept::<Step>(peer, 1, &frame).is_ok());
    for field in 0..5 {
        let mut wrong = auth.clone();
        match field {
            0 => wrong.token[0] ^= 1,
            1 => wrong.version += 1,
            2 => wrong.run_id += 1,
            3 => wrong.parent.pid += 1,
            _ => wrong.parent.born += 1,
        }
        assert!(wrong.accept::<Step>(peer, 1, &frame).is_err());
    }
    let wrong = Process {
        born: peer.born + 1,
        ..peer
    };
    assert!(auth.accept::<Step>(wrong, 1, &frame).is_err());
    assert!(auth.accept::<Step>(peer, 2, &frame).is_err());
    let opening = encode(&Opening {
        auth: auth.clone(),
        plan: fixture(),
    })
    .unwrap();
    let ticket = Ticket {
        parent: peer,
        run_id: 11,
        digest: format!("{:x}", Sha256::digest(&opening)),
    };
    assert!(ticket.open(&opening).is_ok());
    let mut altered = opening;
    altered.push(b' ');
    assert!(ticket.open(&altered).is_err());
    for body in [
        r#"{"Order":{"admin":74565}}"#,
        r#"{"Submit":{"path":"other.exe"}}"#,
        r#"{"Capture":{"hwnd":42}}"#,
    ] {
        assert!(decode::<Step>(body.as_bytes()).is_err());
    }
    // SAFETY: only a limited-query handle for this test's own PID.
    let handle =
        pipe::owned(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, peer.pid) })
            .unwrap();
    assert!(wrong.verify(&handle).is_err());
    assert!(
        layout_child_exit_code(["velo", FLAG, "junk"].into_iter().map(OsString::from))
            .is_some_and(|code| code != 0)
    );
}

#[test]
fn wl05_real_pipe_rejects_bad_credentials_and_disconnects() {
    let cancel = Cancellation::new().unwrap();
    let mut client = connect(&cancel);
    assert!(client.pipe.verify_peer(true, std::process::id()).is_err());
    client.auth.token[17] ^= 1;
    let sent = client.send(Step::Capture, &cancel);
    assert!(sent.and_then(|_| client.receive(&cancel)).is_err());
    drop(client);
    let mut client = connect(&cancel);
    client.pipe.disconnect();
    assert!(client.send(Step::Submit, &cancel).is_err());
}

#[test]
fn wl05_pipe_single_instance_and_cancel_interrupt_pending_io() {
    let ticket = Ticket {
        parent: Process::current().unwrap(),
        run_id: 7,
        digest: format!("{:x}", Sha256::digest(Auth::new(7).unwrap().token)),
    };
    let name = ticket.name().unwrap();
    let _server = Pipe::server(&name).unwrap();
    assert!(Pipe::server(&name).is_err());
    let cancel = Cancellation::new().unwrap();
    let client = connect(&cancel);
    std::thread::scope(|scope| {
        scope.spawn(|| cancel.cancel().unwrap());
        assert!(client.receive(&cancel).is_err());
    });
}

#[test]
fn wl05_capture_cannot_submit_and_wrong_image_fails_before_handshake() {
    let sta = shell::Apartment::new().unwrap();
    let mut bad = fixture();
    bad.images.get_mut("controlled").unwrap().identity.volume ^= 1;
    assert!(Broker::new(bad, &sta).is_err());
    let mut child = Broker::new(fixture(), &sta).unwrap();
    let cancel = Cancellation::new().unwrap();
    assert!(child.apply(Step::Submit, &sta, &cancel).is_err());
    assert!(child.apply(Step::Capture, &sta, &cancel).is_err());
}
