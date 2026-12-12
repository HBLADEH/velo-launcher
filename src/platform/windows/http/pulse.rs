use super::{Handle, wide};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::time::{Duration, Instant};
use windows_sys::Win32::Networking::WinHttp::*;

const TIMEOUT: Duration = Duration::from_secs(4);
const HOST: &str = "velo-telemetry.pjboy.org";
const PATH: &str = "/v1/pulse";

pub(crate) fn endpoint() -> String {
    format!("https://{HOST}{PATH}")
}

pub(crate) fn post(body: Vec<u8>) -> Option<u32> {
    if cfg!(any(test, debug_assertions, not(feature = "product"))) {
        return None;
    }
    send(HOST, INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_FLAG_SECURE, body)
}

#[cfg(test)]
pub(crate) fn post_loopback(port: u16, body: Vec<u8>) -> Option<u32> {
    send("127.0.0.1", port, 0, body)
}

struct Pending {
    events: SyncSender<u32>,
    body: Vec<u8>,
}

unsafe extern "system" fn notify(
    _: *mut c_void,
    context: usize,
    status: u32,
    _: *mut c_void,
    _: u32,
) {
    let pending = context as *mut Pending;
    if pending.is_null() {
        return;
    }
    // SAFETY: only the request has this context. HANDLE_CLOSING is its last
    // notification, including after cancellation or an immediate send error.
    if status == WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING {
        drop(unsafe { Box::from_raw(pending) });
    } else {
        let _ = unsafe { &*pending }.events.try_send(status);
    }
}

fn send(host: &str, port: u16, flags: u32, body: Vec<u8>) -> Option<u32> {
    let deadline = Instant::now() + TIMEOUT;
    let timeout = TIMEOUT.as_millis() as i32;
    let (events, receiver) = sync_channel(2);
    let completed = |expected| {
        receiver
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .ok()
            == Some(expected)
            && Instant::now() < deadline
    };
    // SAFETY: WinHTTP copies the terminated strings and options. The handle
    // owns the POST bytes until its final callback, even if our wait expires.
    unsafe {
        let session = Handle::new(WinHttpOpen(
            null(),
            WINHTTP_ACCESS_TYPE_NO_PROXY,
            null(),
            null(),
            WINHTTP_FLAG_ASYNC,
        ))
        .ok()?;
        let attempts = 1u32;
        if WinHttpSetTimeouts(session.0, timeout, timeout, timeout, timeout) == 0
            || WinHttpSetOption(
                session.0,
                WINHTTP_OPTION_CONNECT_RETRIES,
                (&attempts as *const u32).cast(),
                4,
            ) == 0
        {
            return None;
        }
        let connection =
            Handle::new(WinHttpConnect(session.0, wide(host).as_ptr(), port, 0)).ok()?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            wide("POST").as_ptr(),
            wide(PATH).as_ptr(),
            null(),
            null(),
            null(),
            flags,
        ))
        .ok()?;
        let disabled =
            WINHTTP_DISABLE_AUTHENTICATION | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_REDIRECTS;
        if WinHttpSetOption(
            request.0,
            WINHTTP_OPTION_DISABLE_FEATURE,
            (&disabled as *const u32).cast(),
            4,
        ) == 0
            || WinHttpSetStatusCallback(
                request.0,
                Some(notify),
                WINHTTP_CALLBACK_FLAG_SENDREQUEST_COMPLETE
                    | WINHTTP_CALLBACK_FLAG_HEADERS_AVAILABLE
                    | WINHTTP_CALLBACK_FLAG_REQUEST_ERROR
                    | WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING,
                0,
            )
            .is_some()
        {
            return None;
        }
        let pending = Box::into_raw(Box::new(Pending { events, body }));
        if WinHttpSetOption(
            request.0,
            WINHTTP_OPTION_CONTEXT_VALUE,
            (&pending as *const *mut Pending).cast(),
            size_of::<usize>() as u32,
        ) == 0
        {
            drop(Box::from_raw(pending));
            return None;
        }
        let body = &(*pending).body;
        // Per-stage timeouts alone would stack. Both async completions share
        // one deadline. Dropping the request cancels any outstanding operation.
        if Instant::now() >= deadline
            || WinHttpSendRequest(
                request.0,
                wide("Content-Type: application/json\r\n").as_ptr(),
                u32::MAX,
                body.as_ptr().cast(),
                body.len() as u32,
                body.len() as u32,
                pending as usize,
            ) == 0
            || !completed(WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE)
            || WinHttpReceiveResponse(request.0, null_mut()) == 0
            || !completed(WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE)
        {
            return None;
        }
        let status = request.status().ok()?;
        (Instant::now() < deadline).then_some(status)
    }
}
