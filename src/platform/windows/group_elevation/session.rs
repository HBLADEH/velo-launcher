//! A single authenticated connection per approved plan. The public command
//! line carries a commitment, never the token, paths or application arguments.
use super::super::group_layout::{
    Cancellation,
    batch::broker::{Broker, Plan, Reply, Step},
};
use super::{
    Failure, interaction,
    pipe::{self, Channel, Pipe, Result},
    processes, runas, shell, shell_path,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::sync::{atomic::AtomicUsize, mpsc};
use std::time::{Duration, Instant};
use windows_sys::Win32::{
    Foundation::WAIT_OBJECT_0, Security::Cryptography::ProcessPrng, System::Threading::*,
};

const FLAG: &str = "--velo-layout-session-v1";
const VERSION: u8 = 1;
const HANDSHAKE: Duration = Duration::from_secs(5);
const TOTAL: Duration = Duration::from_secs(45);
const RPC: Duration = Duration::from_secs(15);

#[cfg(test)]
pub(in crate::platform::windows) mod tests;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Process {
    pid: u32,
    born: u64,
}

impl Process {
    fn current() -> Result<Self> {
        // SAFETY: the pseudo handle lives for the current process.
        let born =
            processes::checked_born(unsafe { GetCurrentProcess() }).map_err(|_| Failure::Broker)?;
        Ok(Self {
            pid: std::process::id(),
            born,
        })
    }

    fn verify(self, handle: &OwnedHandle) -> Result<()> {
        let raw = handle.as_raw_handle();
        // SAFETY: the process object remains pinned for the entire session.
        if unsafe { GetProcessId(raw) } != self.pid
            || processes::checked_born(raw).ok() != Some(self.born)
        {
            return Err(Failure::Broker);
        }
        let process = processes::AppProcess::open(self.pid).map_err(|_| Failure::Broker)?;
        let scope = processes::ProcessScope::current().ok_or(Failure::Broker)?;
        let exe = std::env::current_exe().map_err(|_| Failure::Broker)?;
        if process.born() != Some(self.born)
            || scope.level(self.pid, &process).ok().flatten().is_none()
            || process.image_identity().map_err(|_| Failure::Broker)?
                != processes::file_identity(&exe).map_err(|_| Failure::Broker)?
        {
            return Err(Failure::Broker);
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Auth {
    version: u8,
    run_id: u64,
    token: [u8; 32],
    parent: Process,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Opening {
    auth: Auth,
    plan: Plan,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame<T> {
    auth: Auth,
    child: Process,
    number: u8,
    body: T,
}

fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>> {
    serde_json::to_vec(value).map_err(|_| Failure::InvalidRequest)
}

fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    serde_json::from_slice(bytes).map_err(|_| Failure::InvalidRequest)
}

impl Auth {
    fn new(run_id: u64) -> Result<Self> {
        let mut token = [0; 32];
        // Use the Windows 10+ process RNG without loading bcrypt.dll on every launcher start.
        // SAFETY: token is exclusively writable for its full length during this call.
        if unsafe { ProcessPrng(token.as_mut_ptr(), token.len()) } == 0 {
            return Err(Failure::Broker);
        }
        Ok(Self {
            version: VERSION,
            run_id,
            token,
            parent: Process::current()?,
        })
    }

    fn frame<T>(&self, child: Process, number: u8, body: T) -> Frame<T> {
        Frame {
            auth: self.clone(),
            child,
            number,
            body,
        }
    }

    fn accept<T: DeserializeOwned>(&self, child: Process, number: u8, bytes: &[u8]) -> Result<T> {
        let message: Frame<T> = decode(bytes)?;
        if message.auth != *self || message.child != child || message.number != number {
            return Err(Failure::InvalidRequest);
        }
        Ok(message.body)
    }
}

struct Ticket {
    parent: Process,
    run_id: u64,
    digest: String,
}

impl Ticket {
    fn name(&self) -> Result<Vec<u16>> {
        shell::wide(&format!(r"\\.\pipe\Velo.layout.{}", self.digest))
            .map_err(|_| Failure::InvalidRequest)
    }
    fn args(&self) -> String {
        format!(
            "{FLAG} {} {} {} {}",
            self.parent.pid, self.parent.born, self.run_id, self.digest
        )
    }
    fn parse(mut args: impl Iterator<Item = OsString>) -> Option<Self> {
        let parent = Process {
            pid: args.next()?.to_str()?.parse().ok()?,
            born: args.next()?.to_str()?.parse().ok()?,
        };
        let run_id = args.next()?.to_str()?.parse().ok()?;
        let digest = args.next()?.into_string().ok()?;
        (args.next().is_none()
            && digest.len() == 64
            && digest.bytes().all(|c| c.is_ascii_hexdigit()))
        .then_some(Self {
            parent,
            run_id,
            digest,
        })
    }
    fn open(&self, bytes: &[u8]) -> Result<Opening> {
        if format!("{:x}", Sha256::digest(bytes)) != self.digest {
            return Err(Failure::InvalidRequest);
        }
        let opening: Opening = decode(bytes)?;
        if opening.auth.version != VERSION
            || opening.auth.parent != self.parent
            || opening.auth.run_id != self.run_id
        {
            return Err(Failure::InvalidRequest);
        }
        Ok(opening)
    }
}

pub(in crate::platform::windows) struct Client {
    pipe: Pipe,
    child: OwnedHandle,
    peer: Process,
    auth: Auth,
    number: u8,
    deadline: Instant,
}

impl Drop for Client {
    fn drop(&mut self) {
        self.pipe.disconnect();
        // SAFETY: keep the process object alive for a bounded orderly shutdown.
        if unsafe { WaitForSingleObject(self.child.as_raw_handle(), 2000) } != WAIT_OBJECT_0 {
            crate::diagnostic!("event=layout_session_close_timeout");
        }
    }
}

impl Client {
    pub fn start(
        _sta: &shell::Apartment,
        owner: isize,
        calls: &AtomicUsize,
        run_id: u64,
        plan: Plan,
        cancel: &Cancellation,
    ) -> Result<Self> {
        Self::connect(run_id, plan, cancel, |ticket| {
            let exe = std::env::current_exe().map_err(|_| Failure::Shell)?;
            let parameters = shell::wide(&ticket.args()).map_err(|_| Failure::InvalidRequest)?;
            runas(&exe, &shell_path(&exe), &parameters, owner, calls)
        })
    }

    fn connect(
        run_id: u64,
        plan: Plan,
        cancel: &Cancellation,
        spawn: impl FnOnce(&Ticket) -> Result<OwnedHandle>,
    ) -> Result<Self> {
        let auth = Auth::new(run_id)?;
        let bytes = encode(&Opening {
            auth: auth.clone(),
            plan,
        })?;
        let ticket = Ticket {
            parent: auth.parent,
            run_id,
            digest: format!("{:x}", Sha256::digest(&bytes)),
        };
        let pipe = Pipe::server(&ticket.name()?)?;
        if cancel.flag.load(std::sync::atomic::Ordering::Acquire) {
            return Err(Failure::Cancelled);
        }
        let child = spawn(&ticket)?;
        // Consent is synchronous and may take arbitrarily long. Only now start the clocks.
        let start = Instant::now();
        // SAFETY: Shell returned this owned process handle, not a PID supplied by a client.
        let peer = Process {
            pid: unsafe { GetProcessId(child.as_raw_handle()) },
            born: processes::checked_born(child.as_raw_handle()).map_err(|_| Failure::Broker)?,
        };
        let client = Self {
            pipe,
            child,
            peer,
            auth,
            number: 0,
            deadline: start + TOTAL,
        };
        let io = client.channel(cancel, HANDSHAKE);
        io.connect()?;
        client.pipe.verify_peer(true, peer.pid)?;
        peer.verify(&client.child)?;
        io.write(&bytes)?;
        let reply: Reply = client.auth.accept(peer, 0, &io.read()?)?;
        if !matches!(reply, Reply::Ready) {
            return Err(Failure::Broker);
        }
        Ok(client)
    }

    fn channel<'a>(&'a self, cancel: &'a Cancellation, timeout: Duration) -> Channel<'a> {
        Channel {
            pipe: &self.pipe,
            peer: &self.child,
            interrupt: &cancel.event,
            until: self.deadline.min(Instant::now() + timeout),
        }
    }

    pub fn send(&mut self, step: Step, cancel: &Cancellation) -> Result<()> {
        self.number = self.number.checked_add(1).ok_or(Failure::InvalidRequest)?;
        self.channel(cancel, HANDSHAKE)
            .write(&encode(&self.auth.frame(self.peer, self.number, step))?)
    }

    pub fn receive(&self, cancel: &Cancellation) -> Result<Reply> {
        // A malformed acknowledgement is just as uncertain as a lost pipe.
        self.channel(cancel, RPC)
            .read()
            .and_then(|bytes| self.auth.accept(self.peer, self.number, &bytes))
            .map_err(|_| Failure::Broker)
    }
}

pub fn layout_child_exit_code(mut args: impl Iterator<Item = OsString>) -> Option<i32> {
    args.next()?;
    if args.next()? != FLAG {
        return None;
    }
    if !interaction::elevated() {
        return Some(2);
    }
    let Some(ticket) = Ticket::parse(args) else {
        return Some(3);
    };
    Some(if serve(ticket).is_ok() { 0 } else { 4 })
}

fn serve(ticket: Ticket) -> Result<()> {
    // SAFETY: non-inheritable process handle, checked against the original creation time.
    let parent = pipe::owned(unsafe {
        OpenProcess(
            PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
            0,
            ticket.parent.pid,
        )
    })?;
    ticket.parent.verify(&parent)?;
    let pipe = Pipe::client(&ticket.name()?)?;
    pipe.verify_peer(false, ticket.parent.pid)?;
    let child = Process::current()?;
    let cancel = Cancellation::new().map_err(|_| Failure::Broker)?;
    let done = pipe::event()?;
    let start = Instant::now();
    let mut reader = Channel {
        pipe: &pipe,
        peer: &parent,
        interrupt: &done,
        until: start + HANDSHAKE,
    };
    let Opening { auth, plan } = ticket.open(&reader.read()?)?;
    reader.until = start + TOTAL;
    // Keep an overlapped read pending even during window waits. A broken pipe
    // cancels the worker, and a signalled parent never waits for a Shell/STA join.
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::scope(|scope| {
        let (reader_ref, cancel_ref, done_ref) = (&reader, &cancel, &done);
        let auth_ref = &auth;
        let worker = scope.spawn(move || {
            let result = handle(plan, auth_ref, child, cancel_ref, reader_ref, &rx);
            // SAFETY: the reader owns this event through the scoped join.
            unsafe {
                SetEvent(done_ref.as_raw_handle());
            }
            result
        });
        // At most three valid commands. Keep the fourth read pending for
        // disconnect while the last reply is being prepared.
        for n in 1..=4 {
            let Ok(bytes) = reader.read() else { break };
            let Ok(step) = auth.accept::<Step>(child, n, &bytes) else {
                break;
            };
            if tx.try_send(step).is_err() {
                break;
            }
        }
        // SAFETY: this is the dedicated one-shot child, with the parent pinned.
        if unsafe { WaitForSingleObject(parent.as_raw_handle(), 0) } == WAIT_OBJECT_0
            || Instant::now() >= reader.until
        {
            std::process::exit(5);
        }
        cancel.cancel().map_err(|_| Failure::Broker)?;
        drop(tx);
        // Continue monitoring the parent during a concurrent disconnect.
        // SAFETY: both handles outlive this scope. The worker signals done on return.
        let handles = [parent.as_raw_handle(), done.as_raw_handle()];
        if unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, 1500) } != WAIT_OBJECT_0 + 1 {
            std::process::exit(5);
        }
        worker.join().map_err(|_| Failure::Broker)?
    })
}

fn handle(
    plan: Plan,
    auth: &Auth,
    child: Process,
    cancel: &Cancellation,
    io: &Channel,
    rx: &mpsc::Receiver<Step>,
) -> Result<()> {
    let sta = shell::Apartment::new().map_err(|_| Failure::Broker)?;
    let mut broker = Broker::new(plan, &sta)?;
    let send = |n, body| {
        Channel {
            until: io.until.min(Instant::now() + HANDSHAKE),
            ..*io
        }
        .write(&encode(&auth.frame(child, n, body))?)
    };
    send(0, Reply::Ready)?;
    for (n, step) in rx.iter().enumerate() {
        let reply = broker.apply(step, &sta, cancel)?;
        send(n as u8 + 1, reply)?;
    }
    Ok(())
}
