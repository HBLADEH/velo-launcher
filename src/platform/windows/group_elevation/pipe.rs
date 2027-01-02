//! One local duplex connection. Each overlapped operation owns its event until
//! completion, including the completion of an unsuccessful cancellation.
use super::{Failure, processes, shell};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::time::Instant;
use windows_sys::Win32::{
    Foundation::{
        ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE,
        INVALID_HANDLE_VALUE, LocalFree, WAIT_OBJECT_0,
    },
    Security::{Authorization::*, SECURITY_ATTRIBUTES},
    Storage::FileSystem::*,
    System::{IO::*, Pipes::*, Threading::*},
};

pub(super) type Result<T> = std::result::Result<T, Failure>;
const MAX_FRAME: usize = 512 * 1024;

pub(super) fn owned(handle: HANDLE) -> Result<OwnedHandle> {
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return Err(Failure::Broker);
    }
    // SAFETY: callers transfer a newly opened kernel handle, never a pseudo handle.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

pub(super) fn event() -> Result<OwnedHandle> {
    // SAFETY: private, non-inheritable manual reset event.
    owned(unsafe { CreateEventW(null(), 1, 0, null()) })
}

pub(super) struct Pipe(OwnedHandle);

impl Pipe {
    pub fn server(name: &[u16]) -> Result<Self> {
        // SAFETY: the pseudo handle is borrowed only for the token query.
        let mut sid =
            processes::user(unsafe { GetCurrentProcess() }).map_err(|_| Failure::Broker)?;
        let mut text = null_mut();
        // SAFETY: user() copied the exact SID from TokenUser. Windows allocates
        // the terminated string and security descriptor, both freed locally.
        unsafe {
            if ConvertSidToStringSidW(sid.as_mut_ptr().cast(), &mut text) == 0 {
                return Err(Failure::Broker);
            }
            let len = (0..).take_while(|&n| *text.add(n) != 0).count();
            let sid = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
            LocalFree(text.cast());
            let acl = shell::wide(&format!("D:P(A;;GA;;;{sid})")).map_err(|_| Failure::Broker)?;
            let mut descriptor = null_mut();
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                acl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            ) == 0
            {
                return Err(Failure::Broker);
            }
            let attrs = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor,
                bInheritHandle: 0,
            };
            let raw = CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
                PIPE_TYPE_BYTE | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                65536,
                65536,
                5000,
                &attrs,
            );
            LocalFree(descriptor);
            owned(raw).map(Self)
        }
    }

    pub fn client(name: &[u16]) -> Result<Self> {
        // SAFETY: the generated local name is terminated. Disallow impersonation
        // of the privileged client by the lower-integrity server.
        owned(unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                null_mut(),
            )
        })
        .map(Self)
    }

    pub fn verify_peer(&self, server: bool, expected: u32) -> Result<()> {
        let mut pid = 0;
        // SAFETY: live connected pipe and a writable PID slot.
        let ok = unsafe {
            if server {
                GetNamedPipeClientProcessId(self.0.as_raw_handle(), &mut pid)
            } else {
                GetNamedPipeServerProcessId(self.0.as_raw_handle(), &mut pid)
            }
        };
        if ok == 0 || pid != expected {
            return Err(Failure::Broker);
        }
        Ok(())
    }

    pub fn disconnect(&self) {
        // SAFETY: called only by the server owner, including failed connections.
        unsafe {
            DisconnectNamedPipe(self.0.as_raw_handle());
        }
    }
}

pub(super) struct Channel<'a> {
    pub pipe: &'a Pipe,
    pub peer: &'a OwnedHandle,
    pub interrupt: &'a OwnedHandle,
    pub until: Instant,
}

enum Operation<'a> {
    Connect,
    Read(&'a mut [u8]),
    Write(&'a [u8]),
}

impl Channel<'_> {
    fn transfer(&self, op: Operation<'_>) -> Result<usize> {
        let event = event()?;
        let mut ov = OVERLAPPED {
            hEvent: event.as_raw_handle(),
            ..Default::default()
        };
        let pipe = self.pipe.0.as_raw_handle();
        let handles = [
            self.peer.as_raw_handle(),
            self.interrupt.as_raw_handle(),
            ov.hEvent,
        ];
        let mut bytes = 0;
        let ms = self
            .until
            .saturating_duration_since(Instant::now())
            .as_millis();
        // SAFETY: all three handles, OVERLAPPED and the borrowed buffer stay
        // live through GetOverlappedResult. Never abandon an outstanding IRP.
        unsafe {
            if ms == 0
                || WaitForMultipleObjects(2, handles.as_ptr(), 0, 0)
                    != windows_sys::Win32::Foundation::WAIT_TIMEOUT
            {
                return Err(Failure::Broker);
            }
            let connect = matches!(op, Operation::Connect);
            let started = match op {
                Operation::Connect => ConnectNamedPipe(pipe, &mut ov),
                Operation::Read(buf) => ReadFile(
                    pipe,
                    buf.as_mut_ptr(),
                    buf.len() as u32,
                    null_mut(),
                    &mut ov,
                ),
                Operation::Write(buf) => {
                    WriteFile(pipe, buf.as_ptr(), buf.len() as u32, null_mut(), &mut ov)
                }
            };
            if started == 0 {
                match GetLastError() {
                    ERROR_PIPE_CONNECTED if connect => return Ok(0),
                    ERROR_IO_PENDING => (),
                    _ => return Err(Failure::Broker),
                }
                if WaitForMultipleObjects(3, handles.as_ptr(), 0, ms.min(60000) as u32)
                    != WAIT_OBJECT_0 + 2
                {
                    CancelIoEx(pipe, &ov);
                    GetOverlappedResult(pipe, &ov, &mut bytes, 1);
                    return Err(Failure::Broker);
                }
            }
            if GetOverlappedResult(pipe, &ov, &mut bytes, 1) == 0 || (!connect && bytes == 0) {
                return Err(Failure::Broker);
            }
        }
        Ok(bytes as usize)
    }

    pub fn connect(&self) -> Result<()> {
        self.transfer(Operation::Connect).map(drop)
    }

    fn read_exact(&self, mut buf: &mut [u8]) -> Result<()> {
        while !buf.is_empty() {
            let n = self.transfer(Operation::Read(buf))?;
            buf = &mut buf[n..];
        }
        Ok(())
    }

    pub fn read(&self) -> Result<Vec<u8>> {
        let mut len = [0; 4];
        self.read_exact(&mut len)?;
        let len = u32::from_le_bytes(len) as usize;
        if !(1..=MAX_FRAME).contains(&len) {
            return Err(Failure::InvalidRequest);
        }
        let mut body = vec![0; len];
        self.read_exact(&mut body)?;
        Ok(body)
    }

    pub fn write(&self, bytes: &[u8]) -> Result<()> {
        if !(1..=MAX_FRAME).contains(&bytes.len()) {
            return Err(Failure::InvalidRequest);
        }
        for mut buf in [&(bytes.len() as u32).to_le_bytes()[..], bytes] {
            while !buf.is_empty() {
                let n = self.transfer(Operation::Write(buf))?;
                buf = &buf[n..];
            }
        }
        Ok(())
    }
}
