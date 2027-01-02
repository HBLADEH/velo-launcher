//! A one-shot elevated Velo process receives only the confirmed group members.

mod pipe;
pub(super) mod session;
pub use session::layout_child_exit_code;

use std::ffi::{OsStr, OsString};
use std::io;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::{Component, Path, PathBuf, Prefix};
use std::process::Command;

use windows_sys::Win32::Foundation::{ERROR_CANCELLED, HWND, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows_sys::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    ShellExecuteExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

use super::{interaction, processes, shell};
use crate::core::launch_groups::{MAX_MEMBERS, generic_host};

const CHILD_FLAG: &str = "--velo-elevated-group-v1";
const FIELDS_PER_TARGET: usize = 4;
const MAX_COMMAND_LINE: usize = 32_767;
const RESULT_TAG: u32 = 0x5610_0000;
const RESULT_BITS: u32 = (1 << MAX_MEMBERS) - 1;
const _: () = assert!(RESULT_TAG & RESULT_BITS == 0);
const SPACE: u16 = b' ' as u16;
const QUOTE: u16 = b'"' as u16;
const BACKSLASH: u16 = b'\\' as u16;

#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Target {
    pub path: PathBuf,
    pub arguments: String,
    pub directory: PathBuf,
    pub identity: processes::FileIdentity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    InvalidRequest,
    Cancelled,
    Shell,
    Broker,
}

/// The caller keeps its Shell STA and owner window alive until the child exits.
pub(crate) fn run(
    _apartment: &shell::Apartment,
    owner: isize,
    targets: &[Target],
    calls: &std::sync::atomic::AtomicUsize,
) -> Result<u32, Failure> {
    let executable = std::env::current_exe().map_err(|_| Failure::Shell)?;
    let path = shell_path(&executable);
    let parameters = parameter_line(targets, path.len())?;
    let child = runas(&executable, &path, &parameters, owner, calls)?;
    let mut status = 0;
    // SAFETY: child owns the handle and status lives through both calls.
    if unsafe {
        WaitForSingleObject(child.as_raw_handle(), INFINITE) != WAIT_OBJECT_0
            || GetExitCodeProcess(child.as_raw_handle(), &mut status) == 0
    } {
        return Err(Failure::Broker);
    }
    decode_status(status, targets.len())
}

fn runas(
    executable: &Path,
    path: &[u16],
    parameters: &[u16],
    owner: isize,
    calls: &std::sync::atomic::AtomicUsize,
) -> Result<OwnedHandle, Failure> {
    let verb = shell::wide("runas").map_err(|_| Failure::Shell)?;
    let directory = executable.parent().ok_or(Failure::Shell)?;
    let directory = shell_path(directory);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI | SEE_MASK_NOCLOSEPROCESS,
        hwnd: owner as HWND,
        lpVerb: verb.as_ptr(),
        lpFile: path.as_ptr(),
        lpParameters: parameters.as_ptr(),
        lpDirectory: directory.as_ptr(),
        nShow: SW_HIDE,
        ..Default::default()
    };
    calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    // SAFETY: the COM apartment is live. The caller retains the owner HWND,
    // and all NUL-terminated parameter buffers live through this Shell call.
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        return Err(match io::Error::last_os_error().raw_os_error() {
            Some(code) if code == ERROR_CANCELLED as i32 => Failure::Cancelled,
            _ => Failure::Shell,
        });
    }
    if info.hProcess.is_null() || info.hProcess == INVALID_HANDLE_VALUE {
        return Err(Failure::Broker);
    }
    // SAFETY: NOCLOSEPROCESS transfers the returned process handle to the caller.
    Ok(unsafe { OwnedHandle::from_raw_handle(info.hProcess) })
}

fn decode_status(status: u32, count: usize) -> Result<u32, Failure> {
    let accepted = status & RESULT_BITS;
    if status & !RESULT_BITS == RESULT_TAG && accepted < (1u32 << count) {
        Ok(accepted)
    } else {
        Err(Failure::Broker)
    }
}

fn shell_path(path: &Path) -> Vec<u16> {
    let mut wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    // Shell does not accept the extended spelling of some ordinary paths.
    // Keep the original spelling for long paths or significant trailing dots/spaces.
    if let Some(Component::Prefix(prefix)) = path.components().next() {
        let skip = match prefix.kind() {
            Prefix::VerbatimDisk(_) => 4,
            Prefix::VerbatimUNC(_, _) => 6, // Keep a leading pair of backslashes.
            _ => return wide,
        };
        if wide.len() - skip <= 260
            && !path.components().any(|part| {
                matches!(
                    part.as_os_str().encode_wide().last(),
                    Some(unit) if unit == b'.' as u16 || unit == SPACE
                )
            })
        {
            wide.drain(..skip);
            if matches!(prefix.kind(), Prefix::VerbatimUNC(_, _)) {
                wide[0..2].fill(BACKSLASH);
            }
        }
    }
    wide
}

fn parameter_line(targets: &[Target], executable_units: usize) -> Result<Vec<u16>, Failure> {
    if !(1..=MAX_MEMBERS).contains(&targets.len()) || !targets.iter().all(valid_target) {
        return Err(Failure::InvalidRequest);
    }
    let mut line: Vec<_> = CHILD_FLAG.encode_utf16().collect();
    for target in targets {
        let identity = encode_identity(target.identity);
        for argument in [
            target.path.as_os_str(),
            OsStr::new(&target.arguments),
            target.directory.as_os_str(),
            OsStr::new(&identity),
        ] {
            line.push(SPACE);
            append_quoted(&mut line, argument);
        }
        // Include the broker executable, its enclosing quotes, the separating
        // space and the single final NUL in the full CreateProcess command line.
        if executable_units + line.len() + 3 > MAX_COMMAND_LINE {
            return Err(Failure::InvalidRequest);
        }
    }
    line.push(0);
    Ok(line)
}

fn append_quoted(line: &mut Vec<u16>, argument: &OsStr) {
    line.push(QUOTE);
    let mut slashes = 0;
    for unit in argument.encode_wide() {
        if unit == BACKSLASH {
            slashes += 1;
            continue;
        }
        let escapes = if unit == QUOTE {
            slashes * 2 + 1
        } else {
            slashes
        };
        line.extend(std::iter::repeat_n(BACKSLASH, escapes));
        line.push(unit);
        slashes = 0;
    }
    line.extend(std::iter::repeat_n(BACKSLASH, slashes * 2));
    line.push(QUOTE);
}

pub(super) fn filesystem_path(path: &Path) -> bool {
    path.is_absolute()
        && matches!(
            path.components().next(),
            Some(Component::Prefix(prefix)) if matches!(
                prefix.kind(),
                Prefix::Disk(_) | Prefix::VerbatimDisk(_) | Prefix::UNC(..) | Prefix::VerbatimUNC(..)
            )
        )
        && path.components().all(|part| match part {
            Component::ParentDir | Component::CurDir => false,
            Component::Normal(name) => !name.encode_wide().any(|unit| unit == b':' as u16),
            _ => true,
        })
        && !path.as_os_str().encode_wide().any(|unit| unit == 0)
}

pub(super) fn valid_target(target: &Target) -> bool {
    filesystem_path(&target.path)
        && !generic_host(&target.path.to_string_lossy())
        && target
            .path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        && filesystem_path(&target.directory)
        && !target.arguments.contains('\0')
}

fn encode_identity(identity: processes::FileIdentity) -> String {
    format!(
        "{:016x}{:032x}",
        identity.volume,
        u128::from_be_bytes(identity.index)
    )
}

fn decode_identity(identity: &OsStr) -> Option<processes::FileIdentity> {
    let text = identity.to_str()?;
    if text.len() != 48 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let (volume, index) = text.split_at(16);
    Some(processes::FileIdentity {
        volume: u64::from_str_radix(volume, 16).ok()?,
        index: u128::from_str_radix(index, 16).ok()?.to_be_bytes(),
    })
}

fn parse_targets(arguments: impl Iterator<Item = OsString>) -> Option<Vec<Target>> {
    let maximum = MAX_MEMBERS * FIELDS_PER_TARGET;
    let arguments: Vec<_> = arguments.take(maximum + 1).collect();
    let (members, remainder) = arguments.as_chunks::<FIELDS_PER_TARGET>();
    if !(1..=MAX_MEMBERS).contains(&members.len()) || !remainder.is_empty() {
        return None;
    }
    members
        .iter()
        .map(|[path, arguments, directory, identity]| {
            let target = Target {
                path: PathBuf::from(path),
                arguments: arguments.to_str()?.to_owned(),
                directory: PathBuf::from(directory),
                identity: decode_identity(identity)?,
            };
            valid_target(&target).then_some(target)
        })
        .collect()
}

pub(super) fn unchanged_path(path: &Path, file: bool) -> bool {
    std::fs::canonicalize(path).is_ok_and(|canonical| canonical == path)
        && std::fs::metadata(path).is_ok_and(|metadata| {
            if file {
                metadata.is_file()
            } else {
                metadata.is_dir()
            }
        })
}

pub(super) fn spawn_target(target: &Target) -> Option<std::process::Child> {
    if !unchanged_path(&target.path, true)
        || !unchanged_path(&target.directory, false)
        || !processes::file_identity(&target.path).is_ok_and(|actual| actual == target.identity)
    {
        return None;
    }
    let mut command = Command::new(&target.path);
    command.current_dir(&target.directory);
    if !target.arguments.is_empty() {
        command.raw_arg(&target.arguments);
    }
    // Dropping the process handle does not wait on the application.
    command.spawn().ok()
}

/// Intercept the private broker command before loading the normal Velo instance.
pub fn child_exit_code(mut arguments: impl Iterator<Item = OsString>) -> Option<i32> {
    arguments.next()?;
    if arguments.next()? != CHILD_FLAG {
        return None;
    }
    if !interaction::elevated() {
        return Some(2);
    }
    let Some(targets) = parse_targets(arguments) else {
        return Some(3);
    };
    let mut status = RESULT_TAG;
    for (index, target) in targets.iter().enumerate() {
        if spawn_target(target).is_some() {
            status |= 1 << index;
        }
    }
    Some(status as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::UI::Shell::CommandLineToArgvW;

    fn target() -> Target {
        Target {
            path: PathBuf::from(r"\\?\UNC\server\share\应用 甲.exe"),
            arguments: String::new(),
            directory: PathBuf::from(r"\\?\UNC\server\share\目录\"),
            identity: processes::FileIdentity {
                volume: 0x123,
                index: [0xf3; 16],
            },
        }
    }

    fn windows_arguments(line: &[u16]) -> Vec<OsString> {
        let mut count = 0;
        // SAFETY: tests pass a NUL-terminated command line with an executable name.
        let parsed = unsafe { CommandLineToArgvW(line.as_ptr(), &mut count) };
        assert!(!parsed.is_null());
        // SAFETY: Windows returns count pointers to NUL-terminated strings in
        // one allocation. Copy every string before freeing that allocation.
        unsafe {
            let result = std::slice::from_raw_parts(parsed, count as usize)
                .iter()
                .map(|&value| {
                    let len = (0..).take_while(|&index| *value.add(index) != 0).count();
                    OsString::from_wide(std::slice::from_raw_parts(value, len))
                })
                .collect();
            LocalFree(parsed.cast());
            result
        }
    }

    #[test]
    fn command_line_round_trips_quotes_slashes_empty_args_and_unc_paths() {
        let first = Target {
            arguments: r#"--profile="测试 A" --dir "C:\with spaces\\" \"literal\""#.to_owned(),
            ..target()
        };
        let expected = vec![first, target()];
        let mut line: Vec<_> = "\"C:\\path with spaces\\Velo.exe\" "
            .encode_utf16()
            .collect();
        let executable_units = line.len() - 2;
        line.extend(parameter_line(&expected, executable_units).unwrap());
        let arguments = windows_arguments(&line);
        assert_eq!(arguments[1], CHILD_FLAG);
        assert_eq!(parse_targets(arguments.into_iter().skip(2)), Some(expected));
    }

    #[test]
    fn bounds_apply_to_full_utf16_line_count_and_result_bits() {
        let mut member = target();
        let executable_units = 20;
        let initial_length = parameter_line(std::slice::from_ref(&member), executable_units)
            .unwrap()
            .len();
        member.arguments = "x".repeat(MAX_COMMAND_LINE - initial_length - executable_units - 2);
        let limit = parameter_line(std::slice::from_ref(&member), executable_units).unwrap();
        assert_eq!(limit.len() + executable_units + 2, MAX_COMMAND_LINE);
        member.arguments.push('x');
        assert_eq!(
            parameter_line(&[member], executable_units),
            Err(Failure::InvalidRequest)
        );
        let oversized: Vec<_> = (0..=MAX_MEMBERS).map(|_| target()).collect();
        assert_eq!(
            parameter_line(&oversized, executable_units),
            Err(Failure::InvalidRequest)
        );
        assert_eq!(decode_status(RESULT_TAG | 2, 2), Ok(2));
        assert_eq!(decode_status(RESULT_TAG | 4, 2), Err(Failure::Broker));
        assert_eq!(decode_status(3, 2), Err(Failure::Broker));
    }

    #[test]
    fn rejects_relative_executables_devices_alternate_streams_and_malformed_identity() {
        for path in [
            r".\setup.exe",
            r"C:setup.exe",
            r"\\.\pipe\setup.exe",
            r"\\?\C:\app.dat:setup.exe",
            r"C:\scripts\setup.cmd",
        ] {
            assert!(!valid_target(&Target {
                path: PathBuf::from(path),
                ..target()
            }));
        }
        assert!(decode_identity(OsStr::new(&"界".repeat(16))).is_none());
        assert!(parse_targets(std::iter::once(OsString::from("unexpected"))).is_none());
    }

    #[test]
    fn shell_converts_short_extended_unc_paths_without_losing_share_prefix() {
        let path = shell_path(Path::new(r"\\?\UNC\server\share\Velo.exe"));
        assert_eq!(
            OsString::from_wide(&path[..path.len() - 1]),
            r"\\server\share\Velo.exe"
        );
        let long = format!(r"\\?\UNC\server\share\{}\Velo.exe", "a".repeat(248));
        let path = shell_path(Path::new(&long));
        assert_eq!(
            OsString::from_wide(&path[..path.len() - 1]),
            OsStr::new(&long)
        );
    }
}
