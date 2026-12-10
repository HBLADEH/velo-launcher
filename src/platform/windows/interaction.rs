//! Owned native interactions run on one temporary STA thread at a time. The
//! Slint thread stays responsive while Windows owns the file picker.

use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{CloseHandle, GlobalFree, HWND};
use windows_sys::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
};
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_sys::Win32::UI::Controls::Dialogs::*;

pub const BROWSE: i32 = 1;
pub const CLEAR: i32 = 2;
pub const BACK: i32 = 3;
pub const BROWSE_EXECUTABLE: i32 = 5;
pub const BROWSE_FOLDER: i32 = 9;
pub const BROWSE_BATCH: i32 = 10;
pub const FILE_PIN_FOLDER: i32 = 4;
pub const FILE_UNPIN_FOLDER: i32 = 5;

pub fn new_group_id() -> Option<String> {
    let mut id = windows_sys::core::GUID::from_u128(0);
    // SAFETY: id is a live writable GUID; CoCreateGuid needs no COM apartment.
    if unsafe { windows_sys::Win32::System::Com::CoCreateGuid(&mut id) } < 0 {
        return None;
    }
    Some(format!(
        "group:{:08x}{:04x}{:04x}{}",
        id.data1,
        id.data2,
        id.data3,
        id.data4
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    ))
}

#[derive(Default)]
pub struct Completion {
    pub action: i32,
    pub paths: Vec<PathBuf>,
    pub error: String,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub fn elevated() -> bool {
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut length = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut elevation as *mut _ as _,
            std::mem::size_of_val(&elevation) as u32,
            &mut length,
        ) != 0;
        CloseHandle(token);
        ok && elevation.TokenIsElevated != 0
    }
}

pub fn run(owner: isize, request: i32) -> Completion {
    if request == BROWSE_FOLDER {
        return match super::shell::pick_folder(owner) {
            Ok(Some(path)) => Completion {
                action: BROWSE_FOLDER,
                paths: vec![path],
                ..Default::default()
            },
            Ok(None) => Completion::default(),
            Err(_) => Completion {
                error: "无法打开文件夹选择器，请重试。".into(),
                ..Default::default()
            },
        };
    }
    // SAFETY: owner is the live Slint HWND. The caller prevents hide/quit and
    // concurrent interactions until the completion returns to its UI thread.
    unsafe {
        let initialized = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) >= 0;
        let owner = owner as HWND;
        let result = match request {
            BROWSE | BROWSE_EXECUTABLE | BROWSE_BATCH => browse(owner, request),
            _ => Completion::default(),
        };
        if initialized {
            CoUninitialize();
        }
        result
    }
}

unsafe fn browse(owner: HWND, request: i32) -> Completion {
    let mut buffer = vec![0u16; 65536];
    let title = wide(match request {
        BROWSE_EXECUTABLE => "Velo · 选择实际运行的主程序",
        BROWSE_BATCH => "Velo · 选择本地批处理脚本",
        _ => "Velo · 选择应用文件",
    });
    let filter = wide(match request {
        BROWSE_EXECUTABLE => "应用程序 (*.exe)\0*.exe\0",
        BROWSE_BATCH => "批处理脚本 (*.bat;*.cmd)\0*.bat;*.cmd\0",
        _ => "应用与快捷方式 (*.exe;*.lnk;*.url)\0*.exe;*.lnk;*.url\0所有文件 (*.*)\0*.*\0",
    });
    let mut options = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrTitle: title.as_ptr(),
        lpstrFilter: filter.as_ptr(),
        nFilterIndex: 1,
        lpstrFile: buffer.as_mut_ptr(),
        nMaxFile: buffer.len() as u32,
        Flags: OFN_EXPLORER
            | if request == BROWSE {
                OFN_ALLOWMULTISELECT
            } else {
                0
            }
            | OFN_FILEMUSTEXIST
            | OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR
            | OFN_NODEREFERENCELINKS,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut options) } != 0 {
        match parse_selection(&buffer) {
            Ok(paths) => Completion {
                action: BROWSE,
                paths,
                ..Default::default()
            },
            Err(error) => Completion {
                error: error.into(),
                ..Default::default()
            },
        }
    } else {
        let error = unsafe { CommDlgExtendedError() };
        Completion {
            error: if error == 0 {
                String::new()
            } else {
                format!("文件选择失败（{error:#x}），请减少选择数量后重试。")
            },
            ..Default::default()
        }
    }
}

fn parse_selection(buffer: &[u16]) -> Result<Vec<PathBuf>, &'static str> {
    let end = buffer
        .windows(2)
        .position(|pair| pair == [0, 0])
        .ok_or("文件选择结果不完整。")?;
    let parts: Vec<_> = buffer[..end + 1]
        .split(|&unit| unit == 0)
        .filter(|part| !part.is_empty())
        .map(|part| PathBuf::from(std::ffi::OsString::from_wide(part)))
        .collect();
    let Some(first) = parts.first() else {
        return Ok(Vec::new());
    };
    if !first.is_absolute() {
        return Err("请选择完整文件路径。");
    }
    if parts.len() == 1 {
        return Ok(parts);
    }
    parts[1..]
        .iter()
        .map(|name| {
            if name.file_name() != Some(name.as_os_str()) {
                Err("文件选择结果包含无效文件名。")
            } else {
                Ok(first.join(name))
            }
        })
        .collect()
}

pub fn copy_text(owner: isize, text: &str) -> bool {
    let mut value: Vec<u16> = text.encode_utf16().collect();
    value.push(0);
    let bytes = value.len().saturating_mul(std::mem::size_of::<u16>());
    let memory = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes) };
    // EmptyClipboard with a NULL owner prevents SetClipboardData succeeding.
    if memory.is_null() || unsafe { OpenClipboard(owner as HWND) } == 0 {
        if !memory.is_null() {
            unsafe { GlobalFree(memory) };
        }
        return false;
    }
    let locked = unsafe { GlobalLock(memory) };
    if locked.is_null() {
        unsafe {
            CloseClipboard();
            GlobalFree(memory);
        }
        return false;
    }
    // SAFETY: GlobalLock returned the bytes reserved by GlobalAlloc. The OS
    // takes ownership only after SetClipboardData succeeds.
    unsafe {
        std::ptr::copy_nonoverlapping(value.as_ptr().cast::<u8>(), locked.cast::<u8>(), bytes);
        GlobalUnlock(memory);
    }
    let success =
        unsafe { EmptyClipboard() } != 0 && !unsafe { SetClipboardData(13, memory) }.is_null();
    if success {
        unsafe {
            CloseClipboard();
        }
    } else {
        unsafe {
            CloseClipboard();
            GlobalFree(memory);
        }
    }
    success
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picker_keeps_unicode_spaces_and_shortcut_names_for_multi_and_single_selection() {
        let multi = wide("D:\\中文 目录\0程序 一.EXE\0应用.lnk\0");
        assert_eq!(
            parse_selection(&multi).unwrap(),
            vec![
                PathBuf::from("D:\\中文 目录\\程序 一.EXE"),
                PathBuf::from("D:\\中文 目录\\应用.lnk")
            ]
        );
        assert_eq!(
            parse_selection(&wide("D:\\中文 目录\\应用.lnk\0")).unwrap(),
            vec![PathBuf::from("D:\\中文 目录\\应用.lnk")]
        );
        assert!(parse_selection(&wide("relative.exe\0")).is_err());
        assert!(parse_selection(&wide("D:\\目录\0..\\escape.exe\0")).is_err());
        assert!(parse_selection(&[65, 0]).is_err());
        assert!(parse_selection(&[0, 0]).unwrap().is_empty());
    }
}
