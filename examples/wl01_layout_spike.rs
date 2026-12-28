//! WL01 Prototype Spike: Gate 1 (Desktop geometry, DWM visual bounds, MsgWait
//! WinEventHook, Z-Order, real-app read-only inspection) & Gate 2 (Restricted-DACL
//! Named Pipe one-shot broker, parent-death self-exit watchdog, UIPI Z-Order).
//!
//! Run:
//!   cargo run --locked --example wl01_layout_spike -- --all
//!   cargo run --locked --example wl01_layout_spike -- --gate2-uac   (interactive 1x UAC)

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::io;
use std::mem::size_of;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use windows_sys::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
    DISPLAYCONFIG_TARGET_DEVICE_NAME, DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes,
    QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use windows_sys::Win32::Foundation::{
    ERROR_CANCELLED, ERROR_INSUFFICIENT_BUFFER, ERROR_IO_PENDING, ERROR_NO_MORE_FILES,
    ERROR_PIPE_CONNECTED, FILETIME, GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE, HWND,
    INVALID_HANDLE_VALUE, LPARAM, LocalFree, RECT, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, IsValidSid,
    SECURITY_ATTRIBUTES, TOKEN_ELEVATION, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TOKEN_USER,
    TokenElevation, TokenIntegrityLevel, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_ID_INFO, FILE_READ_ATTRIBUTES,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FileIdInfo, FlushFileBuffers,
    GetFileInformationByHandleEx, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
};
use windows_sys::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows_sys::Win32::System::Com::CoCreateGuid;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId,
    GetNamedPipeServerProcessId, PIPE_READMODE_MESSAGE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_MESSAGE, PIPE_WAIT, WaitNamedPipeW,
};
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, GetCurrentProcessId, GetExitCodeProcess, GetProcessTimes,
    OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    PROCESS_TERMINATE, QueryFullProcessImageNameW, SetEvent, TerminateProcess,
    WaitForMultipleObjects, WaitForSingleObject,
};
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, GetDpiForWindow,
    MDT_EFFECTIVE_DPI, SetProcessDpiAwarenessContext,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows_sys::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    ShellExecuteExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZESTART, EnumWindows, GA_ROOT,
    GW_OWNER, GWL_EXSTYLE, GetAncestor, GetForegroundWindow, GetWindow, GetWindowLongPtrW,
    GetWindowPlacement, GetWindowRect, GetWindowThreadProcessId, HWND_TOP, IsIconic, IsWindow,
    IsWindowVisible, IsZoomed, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE,
    PeekMessageW, QS_ALLINPUT, SW_HIDE, SW_SHOWMAXIMIZED, SW_SHOWNOACTIVATE, SW_SHOWNORMAL,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPlacement, SetWindowPos,
    ShowWindowAsync, WINDOWPLACEMENT, WINEVENT_OUTOFCONTEXT, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST,
};

const BROKER_FLAG: &str = "--wl01-broker";
const DUMMY_PARENT_FLAG: &str = "--wl01-dummy-parent";
const MONITORINFOF_PRIMARY: u32 = 1;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn from_wide_nul(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct RectPx {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl RectPx {
    fn from_win32(r: RECT) -> Self {
        Self {
            x: r.left,
            y: r.top,
            w: r.right - r.left,
            h: r.bottom - r.top,
        }
    }

    fn to_win32(self) -> RECT {
        RECT {
            left: self.x,
            top: self.y,
            right: self.x + self.w,
            bottom: self.y + self.h,
        }
    }

    fn max_edge_diff(self, other: Self) -> i32 {
        (self.x - other.x)
            .abs()
            .max((self.y - other.y).abs())
            .max(((self.x + self.w) - (other.x + other.w)).abs())
            .max(((self.y + self.h) - (other.y + other.h)).abs())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct FrameInset {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct FileId {
    volume: u64,
    index_hex: [u8; 16],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct MonitorInfo {
    monitor_key: String,
    gdi_device: String,
    friendly_name: String,
    has_device_path: bool,
    primary: bool,
    monitor_px: RectPx,
    work_px: RectPx,
    dpi: u32,
}

fn sha256_prefix(input: &str) -> String {
    let digest = Sha256::digest(input.as_bytes());
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

fn query_display_paths() -> BTreeMap<String, (String, String)> {
    let mut map = BTreeMap::new();
    let (mut path_count, mut mode_count) = (0u32, 0u32);
    if unsafe {
        GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count)
    } != 0
    {
        return map;
    }
    let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
    let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
    if unsafe {
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            null_mut(),
        )
    } != 0
    {
        return map;
    }
    for path in &paths[..path_count as usize] {
        let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
        source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
        source.header.size = size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
        source.header.adapterId = path.sourceInfo.adapterId;
        source.header.id = path.sourceInfo.id;
        if unsafe { DisplayConfigGetDeviceInfo(&raw mut source.header) } != 0 {
            continue;
        }
        let gdi_name = from_wide_nul(&source.viewGdiDeviceName);

        let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
        target.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
        target.header.size = size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
        target.header.adapterId = path.targetInfo.adapterId;
        target.header.id = path.targetInfo.id;
        if unsafe { DisplayConfigGetDeviceInfo(&raw mut target.header) } != 0 {
            continue;
        }
        let device_path = from_wide_nul(&target.monitorDevicePath);
        let friendly = from_wide_nul(&target.monitorFriendlyDeviceName);
        if !gdi_name.is_empty() {
            map.insert(gdi_name, (device_path, friendly));
        }
    }
    map
}

fn collect_monitors() -> Vec<MonitorInfo> {
    struct Collector {
        paths: BTreeMap<String, (String, String)>,
        monitors: Vec<MonitorInfo>,
    }

    unsafe extern "system" fn enum_cb(
        monitor: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        data: LPARAM,
    ) -> i32 {
        let ctx = unsafe { &mut *(data as *mut Collector) };
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if unsafe { GetMonitorInfoW(monitor, (&raw mut info.monitorInfo).cast()) } == 0 {
            return 1;
        }
        let gdi_device = from_wide_nul(&info.szDevice);
        let (mut dx, mut dy) = (96u32, 96u32);
        let dpi = if unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) } >= 0
        {
            dx.max(96)
        } else {
            96
        };
        let (device_path, friendly_name) = ctx
            .paths
            .get(&gdi_device)
            .cloned()
            .unwrap_or_else(|| (String::new(), String::new()));
        let has_device_path = !device_path.is_empty();
        let raw_key = if has_device_path {
            sha256_prefix(&device_path)
        } else {
            format!("gdi:{}", sha256_prefix(&gdi_device))
        };
        ctx.monitors.push(MonitorInfo {
            monitor_key: raw_key,
            gdi_device,
            friendly_name,
            has_device_path,
            primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            monitor_px: RectPx::from_win32(info.monitorInfo.rcMonitor),
            work_px: RectPx::from_win32(info.monitorInfo.rcWork),
            dpi,
        });
        1
    }

    let mut ctx = Collector {
        paths: query_display_paths(),
        monitors: Vec::new(),
    };
    unsafe {
        EnumDisplayMonitors(null_mut(), null(), Some(enum_cb), (&raw mut ctx) as LPARAM);
    }
    // Disambiguate identical device hashes deterministically by topology coordinates.
    ctx.monitors
        .sort_by_key(|m| (m.monitor_px.x, m.monitor_px.y, m.gdi_device.clone()));
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for m in &ctx.monitors {
        *counts.entry(m.monitor_key.clone()).or_default() += 1;
    }
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for m in &mut ctx.monitors {
        if counts.get(&m.monitor_key).copied().unwrap_or(0) > 1 {
            let ordinal = seen.entry(m.monitor_key.clone()).or_default();
            *ordinal += 1;
            m.monitor_key = format!("{}#{}", m.monitor_key, *ordinal);
        }
    }
    ctx.monitors
}

fn primary_work_offset(monitors: &[MonitorInfo]) -> (i32, i32) {
    monitors.iter().find(|m| m.primary).map_or((0, 0), |m| {
        (m.work_px.x - m.monitor_px.x, m.work_px.y - m.monitor_px.y)
    })
}

fn match_monitor<'a>(
    saved_key: &str,
    saved_primary: bool,
    saved_work: RectPx,
    saved_dpi: u32,
    current: &'a [MonitorInfo],
    claimed_keys: &BTreeSet<String>,
) -> Option<(&'a MonitorInfo, &'static str)> {
    if let Some(m) = current.iter().find(|m| m.monitor_key == saved_key) {
        return Some((m, "exact_key"));
    }
    let spec_matches: Vec<_> = current
        .iter()
        .filter(|m| {
            !claimed_keys.contains(&m.monitor_key)
                && m.primary == saved_primary
                && m.work_px.w == saved_work.w
                && m.work_px.h == saved_work.h
                && m.dpi == saved_dpi
        })
        .collect();
    if spec_matches.len() == 1 {
        return Some((spec_matches[0], "secondary_spec_fallback"));
    }
    current
        .iter()
        .find(|m| m.primary)
        .map(|m| (m, "primary_fallback"))
}

fn to_relative_bp(rect: RectPx, work: RectPx) -> [i64; 4] {
    let scale = |num: i32, den: i32| -> i64 {
        let d = i64::from(den.max(1));
        let n = i64::from(num) * 10_000;
        if n >= 0 {
            (n + d / 2) / d
        } else {
            (n - d / 2) / d
        }
    };
    [
        scale(rect.x - work.x, work.w),
        scale(rect.y - work.y, work.h),
        scale(rect.w, work.w),
        scale(rect.h, work.h),
    ]
}

fn map_visual_rect(
    saved_normal: RectPx,
    saved_rel_bp: [i64; 4],
    saved_work: RectPx,
    saved_dpi: u32,
    target_work: RectPx,
    target_dpi: u32,
    clamp_into_work: bool,
) -> RectPx {
    let raw = if saved_work.w == target_work.w
        && saved_work.h == target_work.h
        && saved_dpi == target_dpi
    {
        RectPx {
            x: target_work.x + (saved_normal.x - saved_work.x),
            y: target_work.y + (saved_normal.y - saved_work.y),
            w: saved_normal.w,
            h: saved_normal.h,
        }
    } else {
        let unscale = |bp: i64, size: i32| -> i32 {
            let num = bp * i64::from(size.max(1));
            let rounded = if num >= 0 {
                (num + 5_000) / 10_000
            } else {
                (num - 5_000) / 10_000
            };
            rounded.clamp(i64::from(i32::MIN / 2), i64::from(i32::MAX / 2)) as i32
        };
        RectPx {
            x: target_work.x + unscale(saved_rel_bp[0], target_work.w),
            y: target_work.y + unscale(saved_rel_bp[1], target_work.h),
            w: unscale(saved_rel_bp[2], target_work.w).max(1),
            h: unscale(saved_rel_bp[3], target_work.h).max(1),
        }
    };
    if !clamp_into_work {
        return raw;
    }
    let w = raw.w.clamp(1, target_work.w.max(1));
    let h = raw.h.clamp(1, target_work.h.max(1));
    let x = raw
        .x
        .clamp(target_work.x, target_work.x + target_work.w - w);
    let y = raw
        .y
        .clamp(target_work.y, target_work.y + target_work.h - h);
    RectPx { x, y, w, h }
}

fn open_handle(raw: HANDLE) -> io::Result<OwnedHandle> {
    if raw.is_null() || raw == INVALID_HANDLE_VALUE {
        Err(io::Error::last_os_error())
    } else {
        Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
    }
}

fn file_identity(path: &Path) -> io::Result<FileId> {
    let w = wide(&path.to_string_lossy());
    let handle = open_handle(unsafe {
        CreateFileW(
            w.as_ptr(),
            FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            null_mut(),
        )
    })?;
    let mut info = FILE_ID_INFO::default();
    if unsafe {
        GetFileInformationByHandleEx(
            handle.as_raw_handle(),
            FileIdInfo,
            (&raw mut info).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(FileId {
        volume: info.VolumeSerialNumber,
        index_hex: info.FileId.Identifier,
    })
}

fn process_born(handle: HANDLE) -> Option<u64> {
    let mut code = 0u32;
    let [mut creation, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
    let ok = unsafe {
        GetExitCodeProcess(handle, &mut code) != 0
            && code == 259
            && GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) != 0
    };
    ok.then(|| (u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime))
}

fn process_image_path(handle: HANDLE) -> io::Result<PathBuf> {
    let mut buf = vec![0u16; 32768];
    let mut len = buf.len() as u32;
    if unsafe { QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(PathBuf::from(OsString::from_wide(&buf[..len as usize])))
}

fn process_aumid(handle: HANDLE) -> Option<String> {
    let mut len = 0u32;
    if unsafe { GetApplicationUserModelId(handle, &mut len, null_mut()) }
        == ERROR_INSUFFICIENT_BUFFER
        && (2..=1024).contains(&len)
    {
        let mut buf = vec![0u16; len as usize];
        if unsafe { GetApplicationUserModelId(handle, &mut len, buf.as_mut_ptr()) } == 0 {
            return Some(from_wide_nul(&buf));
        }
    }
    None
}

fn process_session(pid: u32) -> io::Result<u32> {
    let mut id = 0u32;
    if unsafe { ProcessIdToSessionId(pid, &mut id) } == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(id)
    }
}

fn process_user_sid_string(handle: HANDLE) -> io::Result<String> {
    let mut token = null_mut();
    if unsafe { OpenProcessToken(handle, TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let token = open_handle(token)?;
    let mut len = 0u32;
    unsafe { GetTokenInformation(token.as_raw_handle(), TokenUser, null_mut(), 0, &mut len) };
    if !(size_of::<TOKEN_USER>() as u32..=4096).contains(&len) {
        return Err(io::Error::last_os_error());
    }
    let mut buf = vec![0usize; (len as usize).div_ceil(size_of::<usize>())];
    if unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            buf.as_mut_ptr().cast(),
            len,
            &mut len,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let info = unsafe { &*buf.as_ptr().cast::<TOKEN_USER>() };
    let mut sid_str = null_mut();
    if unsafe { ConvertSidToStringSidW(info.User.Sid, &mut sid_str) } == 0 || sid_str.is_null() {
        return Err(io::Error::last_os_error());
    }
    let text = unsafe {
        let len = (0..).take_while(|&i| *sid_str.add(i) != 0).count();
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(sid_str, len));
        LocalFree(sid_str.cast());
        s
    };
    Ok(text)
}

fn process_integrity(handle: HANDLE) -> Option<u32> {
    let mut token = null_mut();
    if unsafe { OpenProcessToken(handle, TOKEN_QUERY, &mut token) } == 0 {
        return None;
    }
    let token = open_handle(token).ok()?;
    let mut len = 0u32;
    unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenIntegrityLevel,
            null_mut(),
            0,
            &mut len,
        );
    }
    if !(size_of::<TOKEN_MANDATORY_LABEL>() as u32..=4096).contains(&len) {
        return None;
    }
    let mut buf = vec![0usize; (len as usize).div_ceil(size_of::<usize>())];
    unsafe {
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenIntegrityLevel,
            buf.as_mut_ptr().cast(),
            len,
            &mut len,
        ) == 0
        {
            return None;
        }
        let label = &*buf.as_ptr().cast::<TOKEN_MANDATORY_LABEL>();
        let sid = label.Label.Sid;
        if sid.is_null() || IsValidSid(sid) == 0 {
            return None;
        }
        let count = *GetSidSubAuthorityCount(sid);
        (count != 0).then(|| *GetSidSubAuthority(sid, u32::from(count) - 1))
    }
}

fn is_current_elevated() -> bool {
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let token = match open_handle(token) {
            Ok(h) => h,
            Err(_) => return false,
        };
        let mut info = TOKEN_ELEVATION::default();
        let mut len = 0u32;
        GetTokenInformation(
            token.as_raw_handle(),
            TokenElevation,
            (&raw mut info).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        ) != 0
            && info.TokenIsElevated != 0
    }
}

fn query_window_rects(hwnd: HWND) -> Option<(RectPx, RectPx, FrameInset)> {
    let mut wr = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut wr) } == 0 {
        return None;
    }
    let mut er = wr;
    let hr = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            (&raw mut er).cast(),
            size_of::<RECT>() as u32,
        )
    };
    if hr < 0 {
        er = wr;
    }
    let inset = FrameInset {
        left: er.left - wr.left,
        top: er.top - wr.top,
        right: wr.right - er.right,
        bottom: wr.bottom - er.bottom,
    };
    Some((RectPx::from_win32(wr), RectPx::from_win32(er), inset))
}

fn move_visual_rect(hwnd: HWND, target_visual: RectPx) -> io::Result<(bool, bool)> {
    let (_, _, inset) = query_window_rects(hwnd)
        .ok_or_else(|| io::Error::other("cannot query window rects before move"))?;
    let outer = RectPx {
        x: target_visual.x - inset.left,
        y: target_visual.y - inset.top,
        w: target_visual.w + inset.left + inset.right,
        h: target_visual.h + inset.top + inset.bottom,
    };
    let dpi_before = unsafe { GetDpiForWindow(hwnd) };
    if unsafe {
        SetWindowPos(
            hwnd,
            null_mut(),
            outer.x,
            outer.y,
            outer.w,
            outer.h,
            SWP_NOACTIVATE | SWP_NOZORDER,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let dpi_after = unsafe { GetDpiForWindow(hwnd) };
    let mut dpi_compensated = false;
    if dpi_after != dpi_before
        && let Some((_, _, new_inset)) = query_window_rects(hwnd)
    {
        let compensated = RectPx {
            x: target_visual.x - new_inset.left,
            y: target_visual.y - new_inset.top,
            w: target_visual.w + new_inset.left + new_inset.right,
            h: target_visual.h + new_inset.top + new_inset.bottom,
        };
        let _ = unsafe {
            SetWindowPos(
                hwnd,
                null_mut(),
                compensated.x,
                compensated.y,
                compensated.w,
                compensated.h,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )
        };
        dpi_compensated = true;
    }
    Ok((true, dpi_compensated))
}

fn eligible_top_level(hwnd: HWND, allow_minimized: bool) -> bool {
    unsafe {
        if IsWindow(hwnd) == 0
            || IsWindowVisible(hwnd) == 0
            || IsWindowEnabled(hwnd) == 0
            || GetAncestor(hwnd, GA_ROOT) != hwnd
            || !GetWindow(hwnd, GW_OWNER).is_null()
        {
            return false;
        }
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if ex & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) != 0 {
            return false;
        }
        if !allow_minimized && IsIconic(hwnd) != 0 {
            return false;
        }
        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED as u32,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        ) < 0
            || cloaked != 0
        {
            return false;
        }
        true
    }
}

fn enum_windows_z_order() -> Vec<(HWND, u32)> {
    unsafe extern "system" fn cb(hwnd: HWND, data: LPARAM) -> i32 {
        let list = unsafe { &mut *(data as *mut Vec<(HWND, u32)>) };
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid != 0 {
            list.push((hwnd, pid));
        }
        1
    }
    let mut list = Vec::new();
    unsafe {
        EnumWindows(Some(cb), (&raw mut list) as LPARAM);
    }
    list
}

fn find_windows_for_file(target_file: FileId, allow_minimized: bool) -> Vec<HWND> {
    let all = enum_windows_z_order();
    let mut matching_pids = BTreeSet::new();
    let mut seen_pids = BTreeSet::new();
    for &(_, pid) in &all {
        if !seen_pids.insert(pid) {
            continue;
        }
        if let Ok(proc_h) =
            open_handle(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) })
            && let Ok(path) = process_image_path(proc_h.as_raw_handle())
            && let Ok(fid) = file_identity(&path)
            && fid == target_file
        {
            matching_pids.insert(pid);
        }
    }
    all.into_iter()
        .filter(|&(hwnd, pid)| {
            matching_pids.contains(&pid) && eligible_top_level(hwnd, allow_minimized)
        })
        .map(|(hwnd, _)| hwnd)
        .collect()
}

fn spawn_helper_copy(
    base_helper: &Path,
    dir: &Path,
    name: &str,
    extra_args: &[&str],
) -> io::Result<SpawnedHelper> {
    let exe = dir.join(format!("{name}.exe"));
    std::fs::copy(base_helper, &exe)?;
    let fid = file_identity(&exe)?;
    let ready = dir.join(format!("{name}.ready.json"));
    let stop = dir.join(format!("{name}.stop"));
    let mut cmd = Command::new(&exe);
    cmd.args([
        "--tag",
        name,
        "--ready-file",
        &ready.to_string_lossy(),
        "--stop-file",
        &stop.to_string_lossy(),
    ])
    .args(extra_args);
    let child = cmd.spawn()?;
    Ok(SpawnedHelper {
        exe,
        fid,
        ready,
        stop,
        child,
    })
}

struct SpawnedHelper {
    exe: PathBuf,
    fid: FileId,
    ready: PathBuf,
    stop: PathBuf,
    child: std::process::Child,
}

impl SpawnedHelper {
    fn wait_ready(&self, timeout: Duration) -> io::Result<serde_json::Value> {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if let Ok(bytes) = std::fs::read(&self.ready)
                && let Ok(val) = serde_json::from_slice(&bytes)
            {
                return Ok(val);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            format!("helper {} not ready", self.exe.display()),
        ))
    }

    fn stop_and_wait(mut self) {
        let _ = std::fs::write(&self.stop, b"stop");
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// ---------- Gate 1 tests ----------

fn run_pure_geometry_checks() -> serde_json::Value {
    // 1. Mixed DPI 100% (1920x1040) -> 150% (2560x1368) without double DPI scaling.
    let w100 = RectPx {
        x: 0,
        y: 0,
        w: 1920,
        h: 1040,
    };
    let w150 = RectPx {
        x: 1920,
        y: 0,
        w: 2560,
        h: 1368,
    };
    let saved = RectPx {
        x: 0,
        y: 0,
        w: 1152,
        h: 1040,
    }; // 60% width
    let rel = to_relative_bp(saved, w100);
    let mapped_150 = map_visual_rect(saved, rel, w100, 96, w150, 144, true);
    let expected_w = (2560 * 6000 + 5000) / 10000; // 1536
    let mixed_dpi_ok = mapped_150.x == 1920 && mapped_150.w == expected_w && mapped_150.h == 1368;

    // 2. Negative monitor + top/left taskbar offset roundtrip.
    let left_neg = RectPx {
        x: -1920,
        y: 48,
        w: 1920,
        h: 1032,
    };
    let saved_neg = RectPx {
        x: -1800,
        y: 100,
        w: 900,
        h: 700,
    };
    let rel_neg = to_relative_bp(saved_neg, left_neg);
    let restored_neg = map_visual_rect(saved_neg, rel_neg, left_neg, 96, left_neg, 96, false);
    let negative_ok = restored_neg == saved_neg;

    // 3. Dock swap secondary fallback: changed monitor_key, same (primary, w, h, dpi).
    let current = vec![
        MonitorInfo {
            monitor_key: "primary-hash".into(),
            gdi_device: r"\\.\DISPLAY1".into(),
            friendly_name: "Primary".into(),
            has_device_path: true,
            primary: true,
            monitor_px: RectPx {
                x: 0,
                y: 0,
                w: 1920,
                h: 1080,
            },
            work_px: w100,
            dpi: 96,
        },
        MonitorInfo {
            monitor_key: "dock-new-port-hash".into(),
            gdi_device: r"\\.\DISPLAY2".into(),
            friendly_name: "Secondary".into(),
            has_device_path: true,
            primary: false,
            monitor_px: RectPx {
                x: 1920,
                y: 0,
                w: 2560,
                h: 1440,
            },
            work_px: w150,
            dpi: 144,
        },
    ];
    let claimed = BTreeSet::new();
    let dock_res = match_monitor("dock-old-port-hash", false, w150, 144, &current, &claimed);
    let dock_fallback_ok = matches!(dock_res, Some((m, "secondary_spec_fallback")) if m.monitor_key == "dock-new-port-hash");

    // 4. Unplugged secondary -> primary fallback with visual clamp.
    let unplugged_res = match_monitor(
        "dock-old-port-hash",
        false,
        w150,
        144,
        &current[..1],
        &claimed,
    );
    let unplug_ok = matches!(unplugged_res, Some((m, "primary_fallback")) if m.primary);

    serde_json::json!({
        "passed": mixed_dpi_ok && negative_ok && dock_fallback_ok && unplug_ok,
        "mixed_dpi_no_double_scale": { "ok": mixed_dpi_ok, "mapped": mapped_150, "expected_w": expected_w },
        "negative_coords_roundtrip": { "ok": negative_ok, "restored": restored_neg },
        "dock_secondary_spec_fallback": { "ok": dock_fallback_ok },
        "unplugged_primary_fallback": { "ok": unplug_ok },
    })
}

fn run_g1_dwm_and_10x_drift(
    helper_exe: &Path,
    dir: &Path,
    work: RectPx,
) -> io::Result<serde_json::Value> {
    let left_target = RectPx {
        x: work.x + 40,
        y: work.y + 40,
        w: (work.w - 80) / 2,
        h: work.h - 120,
    };
    let right_target = RectPx {
        x: left_target.x + left_target.w,
        y: left_target.y,
        w: (work.w - 80) - left_target.w,
        h: left_target.h,
    };
    let app_l = spawn_helper_copy(helper_exe, dir, "g1_left", &["--rect", "120,120,500,400"])?;
    let app_r = spawn_helper_copy(helper_exe, dir, "g1_right", &["--rect", "240,180,500,400"])?;
    let _ = app_l.wait_ready(Duration::from_secs(5))?;
    let _ = app_r.wait_ready(Duration::from_secs(5))?;
    std::thread::sleep(Duration::from_millis(120));

    let hwnd_l = find_windows_for_file(app_l.fid, false)[0];
    let hwnd_r = find_windows_for_file(app_r.fid, false)[0];

    // Place visually flush first, then measure DWM inset and run 10 scramble+restore cycles.
    move_visual_rect(hwnd_l, left_target)?;
    move_visual_rect(hwnd_r, right_target)?;
    std::thread::sleep(Duration::from_millis(80));
    let (wr_l, er_l, inset_l) = query_window_rects(hwnd_l).unwrap();
    let (wr_r, er_r, inset_r) = query_window_rects(hwnd_r).unwrap();
    let saved_l = er_l;
    let saved_r = er_r;

    let mut max_edge_err = 0i32;
    let mut max_gap_px = 0i32;
    for cycle in 0..10 {
        // Scramble both windows.
        move_visual_rect(
            hwnd_l,
            RectPx {
                x: work.x + 150 + (cycle * 11),
                y: work.y + 110 + (cycle * 7),
                w: 520,
                h: 360,
            },
        )?;
        move_visual_rect(
            hwnd_r,
            RectPx {
                x: work.x + 280 + (cycle * 9),
                y: work.y + 150 + (cycle * 5),
                w: 540,
                h: 380,
            },
        )?;
        // Restore to saved visual rects.
        move_visual_rect(hwnd_l, saved_l)?;
        move_visual_rect(hwnd_r, saved_r)?;
        std::thread::sleep(Duration::from_millis(40));
        let (_, cur_l, _) = query_window_rects(hwnd_l).unwrap();
        let (_, cur_r, _) = query_window_rects(hwnd_r).unwrap();
        max_edge_err = max_edge_err
            .max(cur_l.max_edge_diff(saved_l))
            .max(cur_r.max_edge_diff(saved_r));
        let gap = (cur_r.x - (cur_l.x + cur_l.w)).abs();
        max_gap_px = max_gap_px.max(gap);
    }

    let final_l = query_window_rects(hwnd_l).unwrap().1;
    let final_r = query_window_rects(hwnd_r).unwrap().1;
    let naive_outer_gap = (wr_l.x + wr_l.w) - wr_r.x; // overlap of invisible shadows when visually flush

    app_l.stop_and_wait();
    app_r.stop_and_wait();

    Ok(serde_json::json!({
        "passed": max_edge_err <= 2 && max_gap_px == 0,
        "measured_frame_inset_left": inset_l,
        "measured_frame_inset_right": inset_r,
        "naive_outer_rect_overlap_when_flush_px": naive_outer_gap,
        "cycles": 10,
        "max_edge_error_px": max_edge_err,
        "max_visual_gap_px": max_gap_px,
        "saved_left_visual": saved_l,
        "final_left_visual": final_l,
        "saved_right_visual": saved_r,
        "final_right_visual": final_r,
    }))
}

fn run_g1_maximized_and_placement_compare(
    helper_exe: &Path,
    dir: &Path,
    monitors: &[MonitorInfo],
) -> io::Result<serde_json::Value> {
    let work = monitors.iter().find(|m| m.primary).unwrap().work_px;
    let (ox, oy) = primary_work_offset(monitors);
    let desired_normal = RectPx {
        x: work.x + 120,
        y: work.y + 90,
        w: 760,
        h: 500,
    };

    // Helper A: test SetWindowPlacement atomic normal->maximized and minimized->maximized.
    let app_a = spawn_helper_copy(helper_exe, dir, "g1_max_wp", &["--rect", "300,220,520,380"])?;
    let _ = app_a.wait_ready(Duration::from_secs(5))?;
    std::thread::sleep(Duration::from_millis(80));
    let hwnd_a = find_windows_for_file(app_a.fid, true)[0];
    let (_, _, inset_a) = query_window_rects(hwnd_a).unwrap();
    let fg_before_a = unsafe { GetForegroundWindow() } as isize;
    let t0 = Instant::now();
    // WINDOWPLACEMENT.rcNormalPosition uses outer-frame workspace coordinates,
    // so expand desired visual normal rect by frame_inset before writing.
    let wp_rect = RectPx {
        x: desired_normal.x - inset_a.left - ox,
        y: desired_normal.y - inset_a.top - oy,
        w: desired_normal.w + inset_a.left + inset_a.right,
        h: desired_normal.h + inset_a.top + inset_a.bottom,
    };
    let mut wp = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        flags: 0,
        showCmd: SW_SHOWMAXIMIZED as u32,
        rcNormalPosition: wp_rect.to_win32(),
        ..Default::default()
    };
    let wp_ok = unsafe { SetWindowPlacement(hwnd_a, &wp) } != 0;
    std::thread::sleep(Duration::from_millis(120));
    let wp_elapsed_ms = t0.elapsed().as_millis();
    let fg_after_a = unsafe { GetForegroundWindow() } as isize;
    let zoomed_a = unsafe { IsZoomed(hwnd_a) } != 0;
    let mut read_wp = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    unsafe { GetWindowPlacement(hwnd_a, &mut read_wp) };
    let read_normal_visual = RectPx {
        x: read_wp.rcNormalPosition.left + ox + inset_a.left,
        y: read_wp.rcNormalPosition.top + oy + inset_a.top,
        w: (read_wp.rcNormalPosition.right - read_wp.rcNormalPosition.left)
            - inset_a.left
            - inset_a.right,
        h: (read_wp.rcNormalPosition.bottom - read_wp.rcNormalPosition.top)
            - inset_a.top
            - inset_a.bottom,
    };
    let wp_normal_err = read_normal_visual.max_edge_diff(desired_normal);

    // Helper B: test Minimized -> Normal restore via SetWindowPlacement(SW_SHOWNOACTIVATE).
    let app_b = spawn_helper_copy(
        helper_exe,
        dir,
        "g1_min_restore",
        &["--rect", "160,140,620,420", "--minimized"],
    )?;
    let _ = app_b.wait_ready(Duration::from_secs(5))?;
    std::thread::sleep(Duration::from_millis(100));
    let hwnd_b = find_windows_for_file(app_b.fid, true)[0];
    let was_iconic = unsafe { IsIconic(hwnd_b) } != 0;
    let fg_before_b = unsafe { GetForegroundWindow() } as isize;
    let wp_b = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        showCmd: SW_SHOWNOACTIVATE as u32,
        rcNormalPosition: wp_rect.to_win32(),
        ..Default::default()
    };
    let min_restore_wp_ok = unsafe { SetWindowPlacement(hwnd_b, &wp_b) } != 0;
    std::thread::sleep(Duration::from_millis(120));
    let still_iconic_after_noact = unsafe { IsIconic(hwnd_b) } != 0;
    let fg_after_b = unsafe { GetForegroundWindow() } as isize;
    // Also test two-step SetWindowPos + ShowWindowAsync(SW_SHOWMAXIMIZED) on hwnd_b.
    let t1 = Instant::now();
    let _ = move_visual_rect(hwnd_b, desired_normal);
    let _ = unsafe { ShowWindowAsync(hwnd_b, SW_SHOWMAXIMIZED) };
    std::thread::sleep(Duration::from_millis(120));
    let twostep_elapsed_ms = t1.elapsed().as_millis();
    let twostep_zoomed = unsafe { IsZoomed(hwnd_b) } != 0;
    let fg_after_twostep = unsafe { GetForegroundWindow() } as isize;

    // Restore hwnd_a back to normal and verify its visual frame lands on desired_normal (0px drift).
    wp.showCmd = SW_SHOWNORMAL as u32;
    let _ = unsafe { SetWindowPlacement(hwnd_a, &wp) };
    std::thread::sleep(Duration::from_millis(80));
    let unmax_rect = query_window_rects(hwnd_a).map(|(w, e, _)| (w, e));
    let unmax_visual_err = unmax_rect.map_or(999, |(_, vis)| vis.max_edge_diff(desired_normal));

    app_a.stop_and_wait();
    app_b.stop_and_wait();

    Ok(serde_json::json!({
        "passed": wp_ok && zoomed_a && wp_normal_err == 0 && unmax_visual_err <= 2 && was_iconic && min_restore_wp_ok && !still_iconic_after_noact && twostep_zoomed,
        "primary_work_offset": [ox, oy],
        "strategy_set_window_placement": {
            "ok": wp_ok,
            "zoomed": zoomed_a,
            "normal_rect_error_px": wp_normal_err,
            "unmaximized_visual_error_px": unmax_visual_err,
            "stole_foreground": fg_after_a != fg_before_a,
            "elapsed_ms": wp_elapsed_ms,
            "after_unmaximize": unmax_rect,
        },
        "minimized_restore_noactivate": {
            "was_iconic": was_iconic,
            "ok": min_restore_wp_ok,
            "restored_visible": !still_iconic_after_noact,
            "stole_foreground": fg_after_b != fg_before_b,
        },
        "strategy_swp_plus_show_async": {
            "zoomed": twostep_zoomed,
            "stole_foreground": fg_after_twostep != fg_after_b,
            "elapsed_ms": twostep_elapsed_ms,
        }
    }))
}

fn run_g1_zorder_partitions(helper_exe: &Path, dir: &Path) -> io::Result<serde_json::Value> {
    let z0 = spawn_helper_copy(helper_exe, dir, "g1_z0", &["--rect", "140,120,460,320"])?;
    let z1 = spawn_helper_copy(helper_exe, dir, "g1_z1", &["--rect", "200,160,460,320"])?;
    let z2 = spawn_helper_copy(helper_exe, dir, "g1_z2", &["--rect", "260,200,460,320"])?;
    let bystander = spawn_helper_copy(
        helper_exe,
        dir,
        "g1_bystander",
        &["--rect", "320,240,460,320"],
    )?;
    let top = spawn_helper_copy(
        helper_exe,
        dir,
        "g1_topmost",
        &["--rect", "380,280,360,240", "--topmost"],
    )?;
    for h in [&z0, &z1, &z2, &bystander, &top] {
        let _ = h.wait_ready(Duration::from_secs(5))?;
    }
    std::thread::sleep(Duration::from_millis(120));

    let h0 = find_windows_for_file(z0.fid, false)[0];
    let h1 = find_windows_for_file(z1.fid, false)[0];
    let h2 = find_windows_for_file(z2.fid, false)[0];
    let hb = find_windows_for_file(bystander.fid, false)[0];
    let ht = find_windows_for_file(top.fid, false)[0];
    let fg_before = unsafe { GetForegroundWindow() } as isize;

    // Intentionally scramble order: put z2 on top, then z1, then z0.
    let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;
    unsafe {
        SetWindowPos(h2, HWND_TOP, 0, 0, 0, 0, flags);
        SetWindowPos(h1, h2, 0, 0, 0, 0, flags);
        SetWindowPos(h0, h1, 0, 0, 0, 0, flags);
    }

    // Apply layout Z-Order for normal partition [h0, h1, h2] ONLY (never touch hb or ht).
    unsafe {
        SetWindowPos(h0, HWND_TOP, 0, 0, 0, 0, flags);
        SetWindowPos(h1, h0, 0, 0, 0, 0, flags);
        SetWindowPos(h2, h1, 0, 0, 0, 0, flags);
    }
    std::thread::sleep(Duration::from_millis(60));

    let fg_after = unsafe { GetForegroundWindow() } as isize;
    let z_list: Vec<HWND> = enum_windows_z_order().into_iter().map(|(h, _)| h).collect();
    let pos = |h: HWND| z_list.iter().position(|&x| x == h);
    let (p0, p1, p2, pb, pt) = (pos(h0), pos(h1), pos(h2), pos(hb), pos(ht));
    let is_topmost =
        |h: HWND| (unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST) != 0;

    let order_ok = matches!((p0, p1, p2), (Some(a), Some(b), Some(c)) if a < b && b < c);
    let topmost_preserved =
        is_topmost(ht) && !is_topmost(h0) && !is_topmost(h1) && !is_topmost(h2) && !is_topmost(hb);
    let top_ahead_of_normal = matches!((pt, p0), (Some(t), Some(a)) if t < a);

    for h in [z0, z1, z2, bystander, top] {
        h.stop_and_wait();
    }

    Ok(serde_json::json!({
        "passed": order_ok && topmost_preserved && top_ahead_of_normal && fg_after == fg_before,
        "z_positions": { "topmost": pt, "z0": p0, "z1": p1, "z2": p2, "bystander": pb },
        "order_ok": order_ok,
        "topmost_partition_preserved": topmost_preserved && top_ahead_of_normal,
        "stole_foreground": fg_after != fg_before,
    }))
}

fn run_g1_splash_multi_and_fixed(helper_exe: &Path, dir: &Path) -> io::Result<serde_json::Value> {
    // 1. Splash -> Main stability sampling (150ms x 3).
    let t_start = Instant::now();
    let splash = spawn_helper_copy(
        helper_exe,
        dir,
        "g1_splash",
        &["--splash-ms", "450", "--rect", "180,140,600,400"],
    )?;
    let mut stable_count = 0u32;
    let mut last_hwnd: Option<HWND> = None;
    let mut last_rect: Option<RectPx> = None;
    let mut splash_ignored_during_wait = true;
    let mut detected_hwnd = None;
    let deadline = Instant::now() + Duration::from_secs(6);
    while Instant::now() < deadline {
        let wins = find_windows_for_file(splash.fid, false);
        if t_start.elapsed() < Duration::from_millis(350) && !wins.is_empty() {
            splash_ignored_during_wait = false;
        }
        if wins.len() == 1 {
            let h = wins[0];
            let r = query_window_rects(h).map(|(_, e, _)| e);
            if Some(h) == last_hwnd && r == last_rect && r.is_some() {
                stable_count += 1;
                if stable_count >= 3 {
                    detected_hwnd = Some(h);
                    break;
                }
            } else {
                last_hwnd = Some(h);
                last_rect = r;
                stable_count = 1;
            }
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    let splash_ready_ms = t_start.elapsed().as_millis();
    let splash_target = RectPx {
        x: 240,
        y: 160,
        w: 660,
        h: 440,
    };
    let splash_moved_ok = if let Some(h) = detected_hwnd {
        let _ = move_visual_rect(h, splash_target);
        std::thread::sleep(Duration::from_millis(50));
        query_window_rects(h).is_some_and(|(_, e, _)| e.max_edge_diff(splash_target) <= 2)
    } else {
        false
    };
    splash.stop_and_wait();

    // 2. Multi-window ambiguity rejection (2 windows -> 0 writes).
    let multi = spawn_helper_copy(
        helper_exe,
        dir,
        "g1_multi",
        &["--multi", "2", "--rect", "160,140,420,300"],
    )?;
    let _ = multi.wait_ready(Duration::from_secs(5))?;
    std::thread::sleep(Duration::from_millis(100));
    let multi_candidates = find_windows_for_file(multi.fid, false);
    let multi_rejected = multi_candidates.len() == 2;
    multi.stop_and_wait();

    // 3. Fixed-size window partial restore detection.
    let fixed = spawn_helper_copy(
        helper_exe,
        dir,
        "g1_fixed",
        &["--rect", "150,150,420,300", "--fixed-size", "420,300"],
    )?;
    let _ = fixed.wait_ready(Duration::from_secs(5))?;
    std::thread::sleep(Duration::from_millis(80));
    let fixed_hwnd = find_windows_for_file(fixed.fid, false)[0];
    let wanted = RectPx {
        x: 320,
        y: 210,
        w: 720,
        h: 520,
    };
    let _ = move_visual_rect(fixed_hwnd, wanted);
    std::thread::sleep(Duration::from_millis(60));
    let (_, actual_fixed, _) = query_window_rects(fixed_hwnd).unwrap();
    let pos_matched =
        (actual_fixed.x - wanted.x).abs() <= 2 && (actual_fixed.y - wanted.y).abs() <= 2;
    let size_clamped_detected = actual_fixed.w < wanted.w - 50 && actual_fixed.h < wanted.h - 50;
    fixed.stop_and_wait();

    Ok(serde_json::json!({
        "passed": splash_ignored_during_wait && splash_moved_ok && multi_rejected && pos_matched && size_clamped_detected,
        "splash_and_stability": {
            "splash_toolwindow_ignored": splash_ignored_during_wait,
            "stable_3x150ms_detected_ms": splash_ready_ms,
            "restored_within_2px": splash_moved_ok,
        },
        "multi_window_ambiguity": {
            "candidate_count": multi_candidates.len(),
            "skipped_with_zero_writes": multi_rejected,
        },
        "fixed_size_partial_restore": {
            "position_moved": pos_matched,
            "size_constraint_detected": size_clamped_detected,
            "wanted": wanted,
            "actual_visual": actual_fixed,
        }
    }))
}

static HOOK_TARGET_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
static HOOK_DRAG_DETECTED: AtomicBool = AtomicBool::new(false);
static HOOK_EVENT_COUNT: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" fn win_event_cb(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _event_thread: u32,
    _event_time: u32,
) {
    if event == EVENT_SYSTEM_MOVESIZESTART
        && hwnd as isize == HOOK_TARGET_HWND.load(Ordering::Acquire)
    {
        HOOK_EVENT_COUNT.fetch_add(1, Ordering::Relaxed);
        HOOK_DRAG_DETECTED.store(true, Ordering::Release);
    }
}

fn run_g1_msgwait_hook_and_cancel(helper_exe: &Path, dir: &Path) -> io::Result<serde_json::Value> {
    let drag_app = spawn_helper_copy(
        helper_exe,
        dir,
        "g1_drag",
        &["--rect", "220,160,500,360", "--simulate-drag-ms", "220"],
    )?;
    let _ = drag_app.wait_ready(Duration::from_secs(5))?;
    std::thread::sleep(Duration::from_millis(60));
    let hwnd = find_windows_for_file(drag_app.fid, false)[0];

    HOOK_TARGET_HWND.store(hwnd as isize, Ordering::Release);
    HOOK_DRAG_DETECTED.store(false, Ordering::Release);
    HOOK_EVENT_COUNT.store(0, Ordering::Release);

    let cancel_event = open_handle(unsafe { CreateEventW(null(), 1, 0, null()) })?;
    let cancel_raw = cancel_event.as_raw_handle() as isize;

    // 1. Run MsgWaitForMultipleObjectsEx message pump on a worker thread to receive EVENT_SYSTEM_MOVESIZESTART.
    let drag_worker = std::thread::spawn(move || -> (bool, u128) {
        let hook = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_MOVESIZESTART,
                EVENT_SYSTEM_MOVESIZEEND,
                null_mut(),
                Some(win_event_cb),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        if hook.is_null() {
            return (false, 0);
        }
        let start = Instant::now();
        let deadline = start + Duration::from_secs(3);
        let handles = [cancel_raw as HANDLE];
        while Instant::now() < deadline && !HOOK_DRAG_DETECTED.load(Ordering::Acquire) {
            let res = unsafe {
                MsgWaitForMultipleObjectsEx(
                    1,
                    handles.as_ptr(),
                    150,
                    QS_ALLINPUT,
                    MWMO_INPUTAVAILABLE,
                )
            };
            if res == WAIT_OBJECT_0 {
                break;
            }
            let mut msg = MSG::default();
            while unsafe { PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) } != 0 {
                unsafe { DispatchMessageW(&msg) };
            }
        }
        let elapsed = start.elapsed().as_millis();
        unsafe { UnhookWinEvent(hook) };
        (HOOK_DRAG_DETECTED.load(Ordering::Acquire), elapsed)
    });

    let (drag_detected, drag_latency_ms) = drag_worker.join().unwrap_or((false, 0));
    drag_app.stop_and_wait();

    // 2. Measure instant cancel wakeup latency via MsgWaitForMultipleObjectsEx (vs 150ms sleep).
    let cancel_event_2 = open_handle(unsafe { CreateEventW(null(), 1, 0, null()) })?;
    let cancel_raw_2 = cancel_event_2.as_raw_handle() as isize;
    let ready_flag = std::sync::Arc::new(AtomicBool::new(false));
    let ready_clone = ready_flag.clone();
    let cancel_worker = std::thread::spawn(move || -> Instant {
        let handles = [cancel_raw_2 as HANDLE];
        ready_clone.store(true, Ordering::Release);
        let _ = unsafe {
            MsgWaitForMultipleObjectsEx(1, handles.as_ptr(), 150, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
        };
        Instant::now()
    });
    while !ready_flag.load(Ordering::Acquire) {
        std::thread::sleep(Duration::from_millis(1));
    }
    std::thread::sleep(Duration::from_millis(20));
    let t_cancel = Instant::now();
    unsafe { SetEvent(cancel_event_2.as_raw_handle()) };
    let t_woke = cancel_worker.join().unwrap();
    let cancel_wakeup_us = t_woke.saturating_duration_since(t_cancel).as_micros();

    Ok(serde_json::json!({
        "passed": drag_detected && cancel_wakeup_us < 20_000,
        "drag_event_received": drag_detected,
        "drag_event_count": HOOK_EVENT_COUNT.load(Ordering::Relaxed),
        "drag_detect_ms": drag_latency_ms,
        "cancel_wakeup_us": cancel_wakeup_us,
    }))
}

fn inspect_real_flagship_apps() -> serde_json::Value {
    let mut candidates = vec![
        (
            "vscode",
            PathBuf::from(r"F:\software\Microsoft VS Code\Code.exe"),
        ),
        (
            "msedge",
            PathBuf::from(r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"),
        ),
        (
            "chrome",
            PathBuf::from(r"C:\Program Files\Google\Chrome\Application\chrome.exe"),
        ),
    ];
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        candidates.push((
            "windows_terminal_alias",
            PathBuf::from(local_app_data).join(r"Microsoft\WindowsApps\wt.exe"),
        ));
    }

    // Collect live processes once (read-only).
    #[derive(Clone)]
    struct ProcRow {
        pid: u32,
        exe_name: String,
        in_windows_apps: bool,
        file_id: Option<FileId>,
        aumid: Option<String>,
        integrity: Option<u32>,
    }
    let mut procs = Vec::new();
    if let Ok(snap) = open_handle(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) {
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = unsafe { Process32FirstW(snap.as_raw_handle(), &mut entry) } != 0;
        while ok {
            let pid = entry.th32ProcessID;
            let exe_name = from_wide_nul(&entry.szExeFile);
            if pid != 0
                && [
                    "code.exe",
                    "msedge.exe",
                    "chrome.exe",
                    "windowsterminal.exe",
                    "wt.exe",
                ]
                .iter()
                .any(|n| exe_name.eq_ignore_ascii_case(n))
            {
                let (in_windows_apps, file_id, aumid, integrity) = match open_handle(unsafe {
                    OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid)
                }) {
                    Ok(h) => {
                        let p = process_image_path(h.as_raw_handle()).ok();
                        let winapps = p.as_deref().is_some_and(|pp| {
                            pp.to_string_lossy()
                                .to_lowercase()
                                .contains("\\windowsapps\\")
                        });
                        let fid = p.as_deref().and_then(|pp| file_identity(pp).ok());
                        let au = process_aumid(h.as_raw_handle());
                        let il = process_integrity(h.as_raw_handle());
                        (winapps, fid, au, il)
                    }
                    Err(_) => (false, None, None, None),
                };
                procs.push(ProcRow {
                    pid,
                    exe_name,
                    in_windows_apps,
                    file_id,
                    aumid,
                    integrity,
                });
            }
            ok = unsafe { Process32NextW(snap.as_raw_handle(), &mut entry) } != 0;
        }
        let _ = unsafe { GetLastError() } == ERROR_NO_MORE_FILES;
    }

    let all_windows = enum_windows_z_order();
    let mut results = Vec::new();
    for (label, path) in candidates {
        let meta = std::fs::symlink_metadata(&path).ok();
        let exists = meta.is_some();
        let is_reparse = meta.as_ref().is_some_and(|m| {
            use std::os::windows::fs::MetadataExt;
            m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
        });
        let disk_fid = if exists {
            file_identity(&path).ok()
        } else {
            None
        };
        let canonical = std::fs::canonicalize(&path).ok();

        let matched_by_fid: Vec<&ProcRow> = procs
            .iter()
            .filter(|p| disk_fid.is_some() && p.file_id == disk_fid)
            .collect();
        let matched_by_name: Vec<&ProcRow> = procs
            .iter()
            .filter(|p| {
                (label == "windows_terminal_alias"
                    && p.exe_name.eq_ignore_ascii_case("WindowsTerminal.exe"))
                    || path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| p.exe_name.eq_ignore_ascii_case(n))
            })
            .collect();

        let pid_set: BTreeSet<u32> = matched_by_name.iter().map(|p| p.pid).collect();
        let visible_windows: Vec<_> = all_windows
            .iter()
            .filter(|&&(h, pid)| pid_set.contains(&pid) && eligible_top_level(h, false))
            .map(|&(h, pid)| {
                let rects = query_window_rects(h);
                serde_json::json!({
                    "pid": pid,
                    "dpi": unsafe { GetDpiForWindow(h) },
                    "maximized": unsafe { IsZoomed(h) } != 0,
                    "frame_inset": rects.map(|(_, _, inset)| inset),
                })
            })
            .collect();
        let aumids: BTreeSet<String> = matched_by_name
            .iter()
            .filter_map(|p| p.aumid.clone())
            .collect();
        let integrities: BTreeSet<String> = matched_by_name
            .iter()
            .filter_map(|p| p.integrity.map(|v| format!("0x{v:04x}")))
            .collect();

        results.push(serde_json::json!({
            "app": label,
            "exists": exists,
            "is_reparse_point": is_reparse,
            "canonicalize_ok": canonical.is_some(),
            "disk_file_id_available": disk_fid.is_some(),
            "running_proc_count_by_file_id": matched_by_fid.len(),
            "running_proc_count_by_name": matched_by_name.len(),
            "running_in_windows_apps": matched_by_name.iter().any(|p| p.in_windows_apps),
            "visible_top_level_windows": visible_windows.len(),
            "running_without_window": !matched_by_name.is_empty() && visible_windows.is_empty(),
            "aumids": aumids,
            "integrity_levels": integrities,
            "window_samples": visible_windows,
        }));
    }

    serde_json::json!({
        "read_only": true,
        "apps": results,
    })
}

// ---------- Gate 2 Named Pipe Broker & Watchdog ----------

#[derive(Serialize, Deserialize, Debug)]
struct BrokerRequest {
    version: u32,
    run_id: u64,
    token: String,
    op: BrokerOp,
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum BrokerOp {
    Ping,
    SpawnWindow {
        exe: String,
        tag: String,
        rect: [i32; 4],
        ready_file: String,
        stop_file: String,
    },
    MoveAllowedWindow {
        hwnd: isize,
        visual: RectPx,
    },
    SetCrossZOrder {
        front_hwnd: isize,
        back_hwnd: isize,
    },
    Shutdown,
}

#[derive(Serialize, Deserialize, Debug)]
struct BrokerResponse {
    ok: bool,
    elevated: bool,
    integrity_hex: String,
    detail: String,
    #[serde(default)]
    pid: Option<u32>,
    #[serde(default)]
    hwnd: Option<isize>,
    #[serde(default)]
    last_error: Option<u32>,
}

fn random_token_hex() -> String {
    let mut out = String::with_capacity(64);
    for _ in 0..2 {
        let mut guid = windows_sys::core::GUID::from_u128(0);
        unsafe {
            let _ = CoCreateGuid(&mut guid);
        }
        out.push_str(&format!(
            "{:08x}{:04x}{:04x}",
            guid.data1, guid.data2, guid.data3
        ));
        for b in guid.data4 {
            out.push_str(&format!("{b:02x}"));
        }
    }
    out
}

fn create_restricted_pipe(pipe_name: &str) -> io::Result<OwnedHandle> {
    let sid = process_user_sid_string(unsafe { GetCurrentProcess() })?;
    // Allow ONLY current user full access; reject everyone else and remote clients.
    let sddl = wide(&format!("D:(A;;GA;;;{sid})"));
    let mut sd = null_mut();
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let sa = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd,
        bInheritHandle: 0,
    };
    let name_w = wide(pipe_name);
    let raw = unsafe {
        CreateNamedPipeW(
            name_w.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            16 * 1024,
            16 * 1024,
            5_000,
            &sa,
        )
    };
    unsafe { LocalFree(sd) };
    open_handle(raw)
}

fn pipe_connect_with_timeout(pipe: HANDLE, timeout_ms: u32) -> io::Result<()> {
    let event = open_handle(unsafe { CreateEventW(null(), 1, 0, null()) })?;
    let mut ov = OVERLAPPED {
        hEvent: event.as_raw_handle(),
        ..Default::default()
    };
    let ok = unsafe { ConnectNamedPipe(pipe, &mut ov) };
    if ok != 0 {
        return Ok(());
    }
    let err = unsafe { GetLastError() };
    if err == ERROR_PIPE_CONNECTED {
        return Ok(());
    }
    if err != ERROR_IO_PENDING {
        return Err(io::Error::from_raw_os_error(err as i32));
    }
    let wait = unsafe { WaitForSingleObject(event.as_raw_handle(), timeout_ms) };
    if wait != WAIT_OBJECT_0 {
        unsafe { CancelIoEx(pipe, &ov) };
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "pipe connect timeout",
        ));
    }
    let mut transferred = 0u32;
    if unsafe { GetOverlappedResult(pipe, &ov, &mut transferred, 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn pipe_write_msg(pipe: HANDLE, payload: &[u8], timeout_ms: u32) -> io::Result<()> {
    let event = open_handle(unsafe { CreateEventW(null(), 1, 0, null()) })?;
    let mut ov = OVERLAPPED {
        hEvent: event.as_raw_handle(),
        ..Default::default()
    };
    let mut written = 0u32;
    let ok = unsafe {
        WriteFile(
            pipe,
            payload.as_ptr(),
            payload.len() as u32,
            &mut written,
            &mut ov,
        )
    };
    if ok == 0 {
        let err = unsafe { GetLastError() };
        if err != ERROR_IO_PENDING {
            return Err(io::Error::from_raw_os_error(err as i32));
        }
        if unsafe { WaitForSingleObject(event.as_raw_handle(), timeout_ms) } != WAIT_OBJECT_0 {
            unsafe { CancelIoEx(pipe, &ov) };
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "pipe write timeout",
            ));
        }
        if unsafe { GetOverlappedResult(pipe, &ov, &mut written, 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    unsafe { FlushFileBuffers(pipe) };
    Ok(())
}

fn pipe_read_msg(
    pipe: HANDLE,
    parent_watch: Option<HANDLE>,
    timeout_ms: u32,
) -> io::Result<Option<Vec<u8>>> {
    let event = open_handle(unsafe { CreateEventW(null(), 1, 0, null()) })?;
    let mut ov = OVERLAPPED {
        hEvent: event.as_raw_handle(),
        ..Default::default()
    };
    let mut buf = vec![0u8; 16 * 1024];
    let mut read = 0u32;
    let ok = unsafe { ReadFile(pipe, buf.as_mut_ptr(), buf.len() as u32, &mut read, &mut ov) };
    if ok == 0 {
        let err = unsafe { GetLastError() };
        if err != ERROR_IO_PENDING {
            return Err(io::Error::from_raw_os_error(err as i32));
        }
        let mut handles = vec![event.as_raw_handle()];
        if let Some(p) = parent_watch {
            handles.push(p);
        }
        let wait = unsafe {
            WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, timeout_ms)
        };
        if wait == WAIT_OBJECT_0 + 1 {
            unsafe { CancelIoEx(pipe, &ov) };
            return Ok(None); // Parent died -> immediate self-exit!
        }
        if wait != WAIT_OBJECT_0 {
            unsafe { CancelIoEx(pipe, &ov) };
            return Err(io::Error::new(
                if wait == WAIT_TIMEOUT {
                    io::ErrorKind::TimedOut
                } else {
                    io::ErrorKind::Other
                },
                "pipe read timeout",
            ));
        }
        if unsafe { GetOverlappedResult(pipe, &ov, &mut read, 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    buf.truncate(read as usize);
    Ok(Some(buf))
}

fn send_broker_rpc(pipe: HANDLE, req: &BrokerRequest) -> io::Result<BrokerResponse> {
    let bytes = serde_json::to_vec(req).map_err(io::Error::other)?;
    pipe_write_msg(pipe, &bytes, 3_000)?;
    let reply = pipe_read_msg(pipe, None, 5_000)?
        .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "empty reply"))?;
    serde_json::from_slice(&reply).map_err(io::Error::other)
}

fn run_broker_child(args: &[String]) -> i32 {
    // Args: pipe_name run_id token parent_pid parent_born allowed_normal_hwnd [exit_marker]
    if args.len() < 6 {
        return 10;
    }
    let pipe_name = &args[0];
    let run_id: u64 = match args[1].parse() {
        Ok(v) => v,
        Err(_) => return 11,
    };
    let expected_token = &args[2];
    let parent_pid: u32 = match args[3].parse() {
        Ok(v) => v,
        Err(_) => return 12,
    };
    let parent_born: u64 = match args[4].parse() {
        Ok(v) => v,
        Err(_) => return 13,
    };
    let allowed_normal_hwnd: isize = args[5].parse().unwrap_or(0);
    let exit_marker = args.get(6).map(PathBuf::from);

    let parent_handle = match open_handle(unsafe {
        OpenProcess(
            PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
            0,
            parent_pid,
        )
    }) {
        Ok(h) => h,
        Err(_) => return 14,
    };
    if process_born(parent_handle.as_raw_handle()) != Some(parent_born) {
        return 15;
    }
    let my_session = match process_session(unsafe { GetCurrentProcessId() }) {
        Ok(s) => s,
        Err(_) => return 16,
    };
    if process_session(parent_pid).ok() != Some(my_session) {
        return 17;
    }
    let my_sid = match process_user_sid_string(unsafe { GetCurrentProcess() }) {
        Ok(s) => s,
        Err(_) => return 18,
    };
    if process_user_sid_string(parent_handle.as_raw_handle()).ok() != Some(my_sid) {
        return 19;
    }

    let name_w = wide(pipe_name);
    let _ = unsafe { WaitNamedPipeW(name_w.as_ptr(), 3_000) };
    let pipe = match open_handle(unsafe {
        CreateFileW(
            name_w.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            0,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_OVERLAPPED,
            null_mut(),
        )
    }) {
        Ok(h) => h,
        Err(_) => return 20,
    };

    // Bidirectional server identity verification.
    let mut server_pid = 0u32;
    if unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut server_pid) } == 0
        || server_pid != parent_pid
    {
        return 21;
    }

    let elevated = is_current_elevated();
    let integrity_hex = process_integrity(unsafe { GetCurrentProcess() })
        .map_or_else(|| "unknown".into(), |v| format!("0x{v:04x}"));
    let mut allowlisted_hwnds: BTreeSet<isize> = BTreeSet::new();
    if allowed_normal_hwnd != 0 {
        allowlisted_hwnds.insert(allowed_normal_hwnd);
    }

    let session_deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < session_deadline {
        let remaining_ms = session_deadline
            .saturating_duration_since(Instant::now())
            .as_millis()
            .min(5_000) as u32;
        let msg = match pipe_read_msg(
            pipe.as_raw_handle(),
            Some(parent_handle.as_raw_handle()),
            remaining_ms,
        ) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => {
                // Parent process died -> self-exit immediately.
                if let Some(marker) = &exit_marker {
                    let _ = std::fs::write(marker, b"parent_exited");
                }
                return 0;
            }
            Err(_) => break,
        };
        let req: BrokerRequest = match serde_json::from_slice(&msg) {
            Ok(r) => r,
            Err(_) => break,
        };
        let resp = if req.version != 1 || req.run_id != run_id || req.token != *expected_token {
            BrokerResponse {
                ok: false,
                elevated,
                integrity_hex: integrity_hex.clone(),
                detail: "auth_rejected".into(),
                pid: None,
                hwnd: None,
                last_error: None,
            }
        } else {
            match req.op {
                BrokerOp::Ping => BrokerResponse {
                    ok: true,
                    elevated,
                    integrity_hex: integrity_hex.clone(),
                    detail: "pong".into(),
                    pid: Some(std::process::id()),
                    hwnd: None,
                    last_error: None,
                },
                BrokerOp::SpawnWindow {
                    exe,
                    tag,
                    rect,
                    ready_file,
                    stop_file,
                } => {
                    let rect_arg = format!("{},{},{},{}", rect[0], rect[1], rect[2], rect[3]);
                    match Command::new(&exe)
                        .args([
                            "--tag",
                            &tag,
                            "--rect",
                            &rect_arg,
                            "--ready-file",
                            &ready_file,
                            "--stop-file",
                            &stop_file,
                        ])
                        .spawn()
                    {
                        Ok(child) => {
                            let pid = child.id();
                            let deadline = Instant::now() + Duration::from_secs(5);
                            let mut found_hwnd = None;
                            while Instant::now() < deadline {
                                if let Ok(bytes) = std::fs::read(&ready_file)
                                    && let Ok(v) =
                                        serde_json::from_slice::<serde_json::Value>(&bytes)
                                    && let Some(h) = v["windows"][0]["hwnd"].as_i64()
                                {
                                    found_hwnd = Some(h as isize);
                                    allowlisted_hwnds.insert(h as isize);
                                    break;
                                }
                                std::thread::sleep(Duration::from_millis(25));
                            }
                            BrokerResponse {
                                ok: found_hwnd.is_some(),
                                elevated,
                                integrity_hex: integrity_hex.clone(),
                                detail: if found_hwnd.is_some() {
                                    "spawned".into()
                                } else {
                                    "spawn_timeout".into()
                                },
                                pid: Some(pid),
                                hwnd: found_hwnd,
                                last_error: None,
                            }
                        }
                        Err(e) => BrokerResponse {
                            ok: false,
                            elevated,
                            integrity_hex: integrity_hex.clone(),
                            detail: format!("spawn_failed:{e}"),
                            pid: None,
                            hwnd: None,
                            last_error: None,
                        },
                    }
                }
                BrokerOp::MoveAllowedWindow { hwnd, visual } => {
                    if !allowlisted_hwnds.contains(&hwnd) {
                        BrokerResponse {
                            ok: false,
                            elevated,
                            integrity_hex: integrity_hex.clone(),
                            detail: "hwnd_not_allowlisted".into(),
                            pid: None,
                            hwnd: Some(hwnd),
                            last_error: None,
                        }
                    } else {
                        match move_visual_rect(hwnd as HWND, visual) {
                            Ok(_) => BrokerResponse {
                                ok: true,
                                elevated,
                                integrity_hex: integrity_hex.clone(),
                                detail: "moved".into(),
                                pid: None,
                                hwnd: Some(hwnd),
                                last_error: None,
                            },
                            Err(e) => BrokerResponse {
                                ok: false,
                                elevated,
                                integrity_hex: integrity_hex.clone(),
                                detail: format!("move_failed:{e}"),
                                pid: None,
                                hwnd: Some(hwnd),
                                last_error: e.raw_os_error().map(|c| c as u32),
                            },
                        }
                    }
                }
                BrokerOp::SetCrossZOrder {
                    front_hwnd,
                    back_hwnd,
                } => {
                    if !allowlisted_hwnds.contains(&front_hwnd)
                        || !allowlisted_hwnds.contains(&back_hwnd)
                    {
                        BrokerResponse {
                            ok: false,
                            elevated,
                            integrity_hex: integrity_hex.clone(),
                            detail: "hwnd_not_allowlisted".into(),
                            pid: None,
                            hwnd: None,
                            last_error: None,
                        }
                    } else {
                        let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;
                        let ok1 = unsafe {
                            SetWindowPos(front_hwnd as HWND, HWND_TOP, 0, 0, 0, 0, flags) != 0
                        };
                        let ok2 = unsafe {
                            SetWindowPos(back_hwnd as HWND, front_hwnd as HWND, 0, 0, 0, 0, flags)
                                != 0
                        };
                        let err = if ok1 && ok2 {
                            None
                        } else {
                            Some(unsafe { GetLastError() })
                        };
                        BrokerResponse {
                            ok: ok1 && ok2,
                            elevated,
                            integrity_hex: integrity_hex.clone(),
                            detail: format!("swp_front={ok1} swp_back={ok2}"),
                            pid: None,
                            hwnd: None,
                            last_error: err,
                        }
                    }
                }
                BrokerOp::Shutdown => {
                    let reply = BrokerResponse {
                        ok: true,
                        elevated,
                        integrity_hex: integrity_hex.clone(),
                        detail: "bye".into(),
                        pid: None,
                        hwnd: None,
                        last_error: None,
                    };
                    let _ = pipe_write_msg(
                        pipe.as_raw_handle(),
                        &serde_json::to_vec(&reply).unwrap_or_default(),
                        2_000,
                    );
                    return 0;
                }
            }
        };
        if pipe_write_msg(
            pipe.as_raw_handle(),
            &serde_json::to_vec(&resp).unwrap_or_default(),
            2_000,
        )
        .is_err()
        {
            break;
        }
    }
    0
}

fn run_dummy_parent(args: &[String]) -> i32 {
    // Spawns broker child connected to its restricted pipe, writes broker_pid to info file, then sleeps waiting to be killed.
    if args.len() < 2 {
        return 30;
    }
    let info_file = PathBuf::from(&args[0]);
    let exit_marker = &args[1];
    let my_pid = unsafe { GetCurrentProcessId() };
    let my_born = match process_born(unsafe { GetCurrentProcess() }) {
        Some(b) => b,
        None => return 31,
    };
    let run_id = 999u64;
    let token = random_token_hex();
    let pipe_name = format!(r"\\.\pipe\velo-wl01-watchdog-{my_pid}-{}", &token[..8]);
    let pipe = match create_restricted_pipe(&pipe_name) {
        Ok(p) => p,
        Err(_) => return 32,
    };
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(_) => return 33,
    };
    let child = match Command::new(&exe)
        .args([
            BROKER_FLAG,
            &pipe_name,
            &run_id.to_string(),
            &token,
            &my_pid.to_string(),
            &my_born.to_string(),
            "0",
            exit_marker,
        ])
        .spawn()
    {
        Ok(c) => c,
        Err(_) => return 34,
    };
    if pipe_connect_with_timeout(pipe.as_raw_handle(), 4_000).is_err() {
        return 35;
    }
    let _ = std::fs::write(&info_file, format!("{}", child.id()));
    std::thread::sleep(Duration::from_secs(15));
    0
}

fn run_g2_local_pipe_and_watchdog(dir: &Path) -> io::Result<serde_json::Value> {
    let self_exe = std::env::current_exe()?;
    let my_pid = unsafe { GetCurrentProcessId() };
    let my_born = process_born(unsafe { GetCurrentProcess() })
        .ok_or_else(|| io::Error::other("cannot read own birth time"))?;
    let run_id = 42u64;
    let token = random_token_hex();
    let pipe_name = format!(r"\\.\pipe\velo-wl01-local-{my_pid}-{}", &token[..8]);
    let pipe = create_restricted_pipe(&pipe_name)?;

    let mut child = Command::new(&self_exe)
        .args([
            BROKER_FLAG,
            &pipe_name,
            &run_id.to_string(),
            &token,
            &my_pid.to_string(),
            &my_born.to_string(),
            "0",
        ])
        .spawn()?;
    let child_pid = child.id();
    let t0 = Instant::now();
    pipe_connect_with_timeout(pipe.as_raw_handle(), 4_000)?;
    let handshake_ms = t0.elapsed().as_millis();

    // Server verifies client PID + session + SID.
    let mut client_pid = 0u32;
    let client_pid_ok =
        unsafe { GetNamedPipeClientProcessId(pipe.as_raw_handle(), &mut client_pid) } != 0
            && client_pid == child_pid;

    let t_ping = Instant::now();
    let ping = send_broker_rpc(
        pipe.as_raw_handle(),
        &BrokerRequest {
            version: 1,
            run_id,
            token: token.clone(),
            op: BrokerOp::Ping,
        },
    )?;
    let ping_us = t_ping.elapsed().as_micros();

    // Bad token must be rejected.
    let bad_token = send_broker_rpc(
        pipe.as_raw_handle(),
        &BrokerRequest {
            version: 1,
            run_id,
            token: "0".repeat(64),
            op: BrokerOp::Ping,
        },
    )?;

    // Unapproved arbitrary HWND must be rejected.
    let bad_hwnd = send_broker_rpc(
        pipe.as_raw_handle(),
        &BrokerRequest {
            version: 1,
            run_id,
            token: token.clone(),
            op: BrokerOp::MoveAllowedWindow {
                hwnd: 0x12345,
                visual: RectPx {
                    x: 0,
                    y: 0,
                    w: 100,
                    h: 100,
                },
            },
        },
    )?;

    let bye = send_broker_rpc(
        pipe.as_raw_handle(),
        &BrokerRequest {
            version: 1,
            run_id,
            token: token.clone(),
            op: BrokerOp::Shutdown,
        },
    )?;
    unsafe { DisconnectNamedPipe(pipe.as_raw_handle()) };
    let _ = child.wait();

    // Parent hard-kill self-destruct watchdog test.
    let info_file = dir.join("watchdog_broker.pid");
    let exit_marker = dir.join("watchdog_broker.exited");
    let mut dummy_parent = Command::new(&self_exe)
        .args([
            DUMMY_PARENT_FLAG,
            &info_file.to_string_lossy(),
            &exit_marker.to_string_lossy(),
        ])
        .spawn()?;
    let wait_info_deadline = Instant::now() + Duration::from_secs(5);
    let mut watchdog_broker_pid = None;
    while Instant::now() < wait_info_deadline {
        if let Ok(text) = std::fs::read_to_string(&info_file)
            && let Ok(pid) = text.trim().parse::<u32>()
        {
            watchdog_broker_pid = Some(pid);
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let broker_pid = watchdog_broker_pid
        .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "dummy parent broker not ready"))?;
    let broker_handle = open_handle(unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, broker_pid) })?;
    let parent_kill_handle =
        open_handle(unsafe { OpenProcess(PROCESS_TERMINATE, 0, dummy_parent.id()) })?;
    let t_kill = Instant::now();
    unsafe { TerminateProcess(parent_kill_handle.as_raw_handle(), 99) };
    let _ = dummy_parent.wait();
    let self_exit_ok =
        unsafe { WaitForSingleObject(broker_handle.as_raw_handle(), 2_000) } == WAIT_OBJECT_0;
    let self_exit_ms = t_kill.elapsed().as_millis();
    let marker_written = exit_marker.is_file();

    let passed = client_pid_ok
        && ping.ok
        && !bad_token.ok
        && bad_token.detail == "auth_rejected"
        && !bad_hwnd.ok
        && bad_hwnd.detail == "hwnd_not_allowlisted"
        && bye.ok
        && self_exit_ok
        && self_exit_ms < 500;

    Ok(serde_json::json!({
        "passed": passed,
        "restricted_dacl_handshake_ms": handshake_ms,
        "client_pid_verified": client_pid_ok,
        "ping_ok": ping.ok,
        "ping_roundtrip_us": ping_us,
        "bad_token_rejected": !bad_token.ok && bad_token.detail == "auth_rejected",
        "arbitrary_hwnd_rejected": !bad_hwnd.ok && bad_hwnd.detail == "hwnd_not_allowlisted",
        "parent_hard_kill_self_exit": {
            "exited_on_parent_death": self_exit_ok,
            "self_exit_ms": self_exit_ms,
            "marker_written": marker_written,
        }
    }))
}

fn run_g2_interactive_uac(helper_exe: &Path, dir: &Path) -> io::Result<serde_json::Value> {
    let self_exe = std::env::current_exe()?;
    let my_pid = unsafe { GetCurrentProcessId() };
    let my_born = process_born(unsafe { GetCurrentProcess() })
        .ok_or_else(|| io::Error::other("cannot read own birth time"))?;
    let run_id = 777u64;
    let token = random_token_hex();
    let pipe_name = format!(r"\\.\pipe\velo-wl01-uac-{my_pid}-{}", &token[..8]);
    let pipe = create_restricted_pipe(&pipe_name)?;

    // Spawn an ordinary Medium-integrity window first.
    let normal_app =
        spawn_helper_copy(helper_exe, dir, "g2_normal", &["--rect", "160,140,480,340"])?;
    let _ = normal_app.wait_ready(Duration::from_secs(5))?;
    std::thread::sleep(Duration::from_millis(80));
    let normal_hwnd = find_windows_for_file(normal_app.fid, false)[0];
    let normal_proc = open_handle(unsafe {
        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, normal_app.child.id())
    })?;
    let normal_integrity = process_integrity(normal_proc.as_raw_handle())
        .map_or_else(|| "unknown".into(), |v| format!("0x{v:04x}"));

    // Request ONE UAC via ShellExecuteExW("runas").
    let verb_w = wide("runas");
    let exe_w = wide(&self_exe.to_string_lossy());
    let params = format!(
        "{BROKER_FLAG} \"{pipe_name}\" {run_id} {token} {my_pid} {my_born} {}",
        normal_hwnd as isize
    );
    let params_w = wide(&params);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI | SEE_MASK_NOCLOSEPROCESS,
        lpVerb: verb_w.as_ptr(),
        lpFile: exe_w.as_ptr(),
        lpParameters: params_w.as_ptr(),
        nShow: SW_HIDE,
        ..Default::default()
    };
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        let err = unsafe { GetLastError() };
        normal_app.stop_and_wait();
        return Ok(serde_json::json!({
            "passed": false,
            "uac_cancelled": err == ERROR_CANCELLED,
            "shell_error": err,
        }));
    }
    let broker_proc = open_handle(info.hProcess)?;
    pipe_connect_with_timeout(pipe.as_raw_handle(), 10_000)?;
    let ping = send_broker_rpc(
        pipe.as_raw_handle(),
        &BrokerRequest {
            version: 1,
            run_id,
            token: token.clone(),
            op: BrokerOp::Ping,
        },
    )?;

    // Spawn elevated admin helper via broker.
    let admin_exe = dir.join("g2_admin.exe");
    std::fs::copy(helper_exe, &admin_exe)?;
    let admin_ready = dir.join("g2_admin.ready.json");
    let admin_stop = dir.join("g2_admin.stop");
    let spawn_resp = send_broker_rpc(
        pipe.as_raw_handle(),
        &BrokerRequest {
            version: 1,
            run_id,
            token: token.clone(),
            op: BrokerOp::SpawnWindow {
                exe: admin_exe.to_string_lossy().into(),
                tag: "g2_admin".into(),
                rect: [220, 180, 480, 340],
                ready_file: admin_ready.to_string_lossy().into(),
                stop_file: admin_stop.to_string_lossy().into(),
            },
        },
    )?;
    let admin_hwnd = spawn_resp.hwnd.unwrap_or(0) as HWND;

    // UIPI Test 1: Medium parent attempts SetWindowPos directly on elevated admin window.
    let med_move_admin = move_visual_rect(
        admin_hwnd,
        RectPx {
            x: 300,
            y: 220,
            w: 500,
            h: 360,
        },
    );
    let med_move_admin_err = med_move_admin.err().and_then(|e| e.raw_os_error());

    // UIPI Test 2: Medium parent attempts SetWindowPos(normal_hwnd, admin_hwnd, ...) (insert normal behind admin).
    let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;
    let med_zorder_behind_admin =
        unsafe { SetWindowPos(normal_hwnd, admin_hwnd, 0, 0, 0, 0, flags) } != 0;
    let med_zorder_err = if med_zorder_behind_admin {
        None
    } else {
        Some(unsafe { GetLastError() })
    };

    // UIPI Test 3: Elevated broker moves admin window AND sets interleaved Z-Order (normal in front of admin, then admin in front of normal).
    let admin_move_ok = send_broker_rpc(
        pipe.as_raw_handle(),
        &BrokerRequest {
            version: 1,
            run_id,
            token: token.clone(),
            op: BrokerOp::MoveAllowedWindow {
                hwnd: admin_hwnd as isize,
                visual: RectPx {
                    x: 340,
                    y: 200,
                    w: 520,
                    h: 360,
                },
            },
        },
    )?;
    let z_normal_front = send_broker_rpc(
        pipe.as_raw_handle(),
        &BrokerRequest {
            version: 1,
            run_id,
            token: token.clone(),
            op: BrokerOp::SetCrossZOrder {
                front_hwnd: normal_hwnd as isize,
                back_hwnd: admin_hwnd as isize,
            },
        },
    )?;
    std::thread::sleep(Duration::from_millis(60));
    let z1 = enum_windows_z_order();
    let normal_before_admin = z1.iter().position(|&(h, _)| h == normal_hwnd)
        < z1.iter().position(|&(h, _)| h == admin_hwnd);

    let z_admin_front = send_broker_rpc(
        pipe.as_raw_handle(),
        &BrokerRequest {
            version: 1,
            run_id,
            token: token.clone(),
            op: BrokerOp::SetCrossZOrder {
                front_hwnd: admin_hwnd as isize,
                back_hwnd: normal_hwnd as isize,
            },
        },
    )?;
    std::thread::sleep(Duration::from_millis(60));
    let z2 = enum_windows_z_order();
    let admin_before_normal = z2.iter().position(|&(h, _)| h == admin_hwnd)
        < z2.iter().position(|&(h, _)| h == normal_hwnd);

    let _ = std::fs::write(&admin_stop, b"stop");
    let _ = send_broker_rpc(
        pipe.as_raw_handle(),
        &BrokerRequest {
            version: 1,
            run_id,
            token: token.clone(),
            op: BrokerOp::Shutdown,
        },
    );
    unsafe { DisconnectNamedPipe(pipe.as_raw_handle()) };
    let broker_exited_cleanly =
        unsafe { WaitForSingleObject(broker_proc.as_raw_handle(), 3_000) } == WAIT_OBJECT_0;
    normal_app.stop_and_wait();

    Ok(serde_json::json!({
        "passed": ping.ok
            && ping.elevated
            && normal_integrity == "0x2000"
            && admin_move_ok.ok
            && z_normal_front.ok
            && normal_before_admin
            && z_admin_front.ok
            && admin_before_normal
            && broker_exited_cleanly,
        "broker_elevated": ping.elevated,
        "broker_integrity": ping.integrity_hex,
        "normal_app_integrity": normal_integrity,
        "uipi_medium_move_admin_os_error": med_move_admin_err,
        "uipi_medium_zorder_behind_admin_ok": med_zorder_behind_admin,
        "uipi_medium_zorder_behind_admin_error": med_zorder_err,
        "elevated_broker_move_admin_ok": admin_move_ok.ok,
        "elevated_broker_normal_before_admin": { "rpc_ok": z_normal_front.ok, "verified_z_order": normal_before_admin },
        "elevated_broker_admin_before_normal": { "rpc_ok": z_admin_front.ok, "verified_z_order": admin_before_normal },
        "broker_exited_cleanly": broker_exited_cleanly,
    }))
}

fn locate_helper_exe() -> io::Result<PathBuf> {
    let self_exe = std::env::current_exe()?;
    let candidate = self_exe.with_file_name("wl01_test_window.exe");
    if candidate.is_file() {
        return Ok(candidate);
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        format!(
            "build wl01_test_window first; expected {}",
            candidate.display()
        ),
    ))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some(BROKER_FLAG) {
        std::process::exit(run_broker_child(&args[1..]));
    }
    if args.first().map(String::as_str) == Some(DUMMY_PARENT_FLAG) {
        std::process::exit(run_dummy_parent(&args[1..]));
    }

    let run_uac = args.iter().any(|a| a == "--gate2-uac");
    let output_path = args
        .windows(2)
        .find(|w| w[0] == "--output")
        .map(|w| PathBuf::from(&w[1]));

    let helper_exe = locate_helper_exe()?;
    let temp = tempfile::Builder::new().prefix("velo-wl01-").tempdir()?;
    let monitors = collect_monitors();
    let primary_work = monitors
        .iter()
        .find(|m| m.primary)
        .ok_or("no primary monitor detected")?
        .work_px;

    let report = if run_uac {
        let uac = run_g2_interactive_uac(&helper_exe, temp.path())?;
        serde_json::json!({
            "mode": "gate2_uac",
            "host_elevated": is_current_elevated(),
            "monitors": monitors,
            "gate2_uac": uac,
        })
    } else {
        let pure_geo = run_pure_geometry_checks();
        let g1_dwm = run_g1_dwm_and_10x_drift(&helper_exe, temp.path(), primary_work)?;
        let g1_max = run_g1_maximized_and_placement_compare(&helper_exe, temp.path(), &monitors)?;
        let g1_z = run_g1_zorder_partitions(&helper_exe, temp.path())?;
        let g1_edge = run_g1_splash_multi_and_fixed(&helper_exe, temp.path())?;
        let g1_hook = run_g1_msgwait_hook_and_cancel(&helper_exe, temp.path())?;
        let g1_real = inspect_real_flagship_apps();
        let g2_local = run_g2_local_pipe_and_watchdog(temp.path())?;
        let all_passed = [
            &pure_geo, &g1_dwm, &g1_max, &g1_z, &g1_edge, &g1_hook, &g2_local,
        ]
        .iter()
        .all(|v| v["passed"].as_bool() == Some(true));
        serde_json::json!({
            "mode": "all_automated",
            "all_passed": all_passed,
            "host_elevated": is_current_elevated(),
            "monitors": monitors,
            "gate1_pure_geometry": pure_geo,
            "gate1_dwm_and_10x_drift": g1_dwm,
            "gate1_maximized_and_placement": g1_max,
            "gate1_zorder_partitions": g1_z,
            "gate1_splash_multi_fixed": g1_edge,
            "gate1_msgwait_hook_and_cancel": g1_hook,
            "gate1_real_flagship_readonly": g1_real,
            "gate2_local_pipe_and_watchdog": g2_local,
        })
    };

    let pretty = serde_json::to_string_pretty(&report)?;
    if let Some(path) = output_path {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, &pretty)?;
    }
    println!("{pretty}");
    Ok(())
}
