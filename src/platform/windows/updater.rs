use super::preferences::Root;
use super::{instance::Identity, preferences};
use crate::core::{DataError, Result, update};
use std::io::{self, Read, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, CreateEventW, EVENT_MODIFY_STATE, OpenEventW,
    SYNCHRONIZATION_SYNCHRONIZE, SetEvent, WaitForSingleObject,
};

#[derive(Clone, Copy)]
pub struct ProgressView {
    pub owner: isize,
    pub dark: bool,
    pub reduce_motion: bool,
}

/// One auto-reset event per update. The launcher consumes the first signal
/// before it starts the script. Only then can the progress window wait for
/// the second signal from the restarted launcher.
pub struct FrameSignal(OwnedHandle);

impl FrameSignal {
    fn name(id: &str) -> io::Result<Vec<u16>> {
        if !id.starts_with("velo-update-")
            || id.len() > 64
            || !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        {
            return Err(io::Error::other("invalid update session"));
        }
        Ok(super::instance::wide(&format!(r"Local\Velo.Frame.{id}")))
    }

    fn create(id: &str) -> io::Result<Self> {
        let name = Self::name(id)?;
        // SAFETY: the name is NUL-terminated and the new handle is owned here.
        unsafe {
            let handle = CreateEventW(std::ptr::null(), 0, 0, name.as_ptr());
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let exists = GetLastError() == ERROR_ALREADY_EXISTS;
            let event = Self(OwnedHandle::from_raw_handle(handle));
            if exists {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            Ok(event)
        }
    }

    pub fn open(id: &str) -> io::Result<Self> {
        let name = Self::name(id)?;
        // SAFETY: the name lives through the call, OpenEvent returns an owned handle.
        unsafe {
            let handle = OpenEventW(
                EVENT_MODIFY_STATE | SYNCHRONIZATION_SYNCHRONIZE,
                0,
                name.as_ptr(),
            );
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(OwnedHandle::from_raw_handle(handle)))
        }
    }

    pub fn notify(&self) {
        // SAFETY: the event remains open while borrowed.
        unsafe {
            SetEvent(self.0.as_raw_handle());
        }
    }

    pub fn wait(&self, millis: u32) -> io::Result<bool> {
        // SAFETY: the event remains open while borrowed.
        match unsafe { WaitForSingleObject(self.0.as_raw_handle(), millis) } {
            WAIT_OBJECT_0 => Ok(true),
            WAIT_TIMEOUT => Ok(false),
            _ => Err(io::Error::last_os_error()),
        }
    }
}

pub fn writable(directory: &Path) -> bool {
    tempfile::Builder::new()
        .prefix(".velo-writable-")
        .tempfile_in(directory)
        .is_ok()
}
pub fn target(portable: bool) -> Result<PathBuf> {
    if !portable && !cfg!(feature = "product") {
        for root in [Root::Machine, Root::User] {
            if let Some(uninstaller) = preferences::string(
                root,
                r"Software\Microsoft\Windows\CurrentVersion\Uninstall\HBLADEHVeloSlint",
                "UninstallString",
            ) && let Some(directory) = Path::new(uninstaller.trim().trim_matches('"')).parent()
            {
                let executable = directory.join("velo-slint.exe");
                if executable.is_file() {
                    return Ok(executable);
                }
            }
        }
    }
    // Product updates always operate on the running copy, even when another
    // installation owns the legacy machine registration.
    std::env::current_exe().map_err(|e| DataError::new("find update target", e))
}

pub fn take_install_failure(directory: &Path) -> Result<Option<String>> {
    let target = std::env::current_exe().map_err(|e| DataError::new("find update target", e))?;
    take_failure_file(&directory.join(update::install_failure_file(&target)))
}

fn take_failure_file(path: &Path) -> Result<Option<String>> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(DataError::new("open update result", error)),
    };
    let mut status = String::new();
    file.take(128)
        .read_to_string(&mut status)
        .map_err(|e| DataError::new("read update result", e))?;
    std::fs::remove_file(path).map_err(|e| DataError::new("consume update result", e))?;
    Ok(update::install_failure_message(&status))
}

pub fn prepare(
    directory: &Path,
    target: &Path,
    source: &Path,
    portable: bool,
    hash: &str,
    identity: &Identity,
) -> Result<PathBuf> {
    let arguments = if identity.migration_id().is_some() {
        Vec::new()
    } else {
        vec![
            format!("--instance-id={}", identity.id),
            format!("--data-dir=\"{}\"", identity.data_dir.display()),
        ]
    };
    let script = update::script(
        target,
        source,
        portable,
        hash,
        std::process::id(),
        &arguments,
    );
    let mut file = tempfile::Builder::new()
        .prefix("velo-update-")
        .rand_bytes(20)
        .suffix(".ps1")
        .tempfile_in(directory)
        .map_err(|e| DataError::new("create update script", e))?;
    file.write_all(b"\xef\xbb\xbf")
        .and_then(|_| file.write_all(script.as_bytes()))
        .and_then(|_| file.as_file().sync_all())
        .map_err(|e| DataError::new("write update script", e))?;
    file.into_temp_path()
        .keep()
        .map_err(|e| DataError::new("keep update script", e))
}
fn script_command(path: &Path) -> Result<Command> {
    let root = preferences::windows_directory()?;
    let mut command = Command::new(root.join("System32/WindowsPowerShell/v1.0/powershell.exe"));
    command
        .env_remove("PSModulePath")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-File",
        ])
        // PowerShell 5.1 rejects a verbatim \\?\ script path in its
        // AuthorizationManager even when execution policy permits the file.
        .arg(powershell_path(path))
        .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    Ok(command)
}

pub fn schedule(path: &Path) -> Result<()> {
    script_command(path)?
        .spawn()
        .map_err(|e| DataError::new("start update script", e))?;
    Ok(())
}

pub fn schedule_with_progress(
    script: &Path,
    running: &Path,
    view: ProgressView,
    release: &str,
    stopping: &AtomicBool,
) -> Result<Child> {
    let mut command = script_command(script)?;
    let error = |e| DataError::new("start update window", e);
    let id = script
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let frame = FrameSignal::create(id).map_err(error)?;
    // The installer needs exclusive access to the original EXE. Run only
    // the display mode of a separate copy, never the normal launcher.
    let path = script.with_extension("exe");
    let mut copy = std::fs::File::create_new(&path).map_err(error)?;
    let result = (|| {
        let mut source = std::fs::File::open(running).map_err(error)?;
        io::copy(&mut source, &mut copy).map_err(error)?;
        drop(copy);
        update::check_cancel(stopping)?;
        // On Windows, passing ChildStdin to another Command can relay data
        // through this process. The script waits for us to exit before writing,
        // so give the two children the ends of a single pipe directly.
        let (status_reader, status_writer) = io::pipe().map_err(error)?;
        let mut window = Command::new(&path)
            .args([
                "--update-progress",
                id,
                &view.owner.to_string(),
                &view.dark.to_string(),
                &view.reduce_motion.to_string(),
                release,
            ])
            .stdin(status_reader)
            .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP)
            .spawn()
            .map_err(error)?;
        let launch = (|| {
            let deadline = Instant::now() + Duration::from_secs(15);
            while !frame.wait(50).map_err(error)? {
                update::check_cancel(stopping)?;
                if window.try_wait().map_err(error)?.is_some() || Instant::now() >= deadline {
                    return Err(error(io::Error::other("progress window unavailable")));
                }
            }
            update::check_cancel(stopping)?;
            // The script inherits the write end. The UI can only receive status
            // tokens, never executable paths, installer arguments or commands.
            command
                .arg("-ProgressPid")
                .arg(window.id().to_string())
                .stdout(status_writer)
                .spawn()
                .map_err(|e| DataError::new("start update script", e))?;
            Ok(())
        })();
        if launch.is_err() {
            let _ = window.kill();
            let _ = window.wait();
        }
        launch.map(|()| window)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&path);
    }
    // After handoff the script removes this copy once the window exits.
    result
}

fn powershell_path(path: &Path) -> PathBuf {
    let units: Vec<_> = path.as_os_str().encode_wide().collect();
    let disk_prefix: Vec<_> = r"\\?\".encode_utf16().collect();
    let unc_prefix: Vec<_> = r"\\?\UNC\".encode_utf16().collect();
    let normalized = if units.starts_with(&unc_prefix) {
        r"\\"
            .encode_utf16()
            .chain(units[unc_prefix.len()..].iter().copied())
            .collect()
    } else if units.starts_with(&disk_prefix)
        && units.get(5) == Some(&(b':' as u16))
        && units.get(6) == Some(&(b'\\' as u16))
    {
        units[disk_prefix.len()..].to_vec()
    } else {
        units
    };
    std::ffi::OsString::from_wide(&normalized).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_signal_is_scoped_to_one_update_and_resets_between_windows() {
        let id = format!("velo-update-{}", std::process::id());
        let parent = FrameSignal::create(&id).unwrap();
        assert!(FrameSignal::create(&id).is_err());
        assert!(FrameSignal::open(r"velo-update-..\other").is_err());
        let progress = FrameSignal::open(&id).unwrap();
        assert!(!parent.wait(0).unwrap());
        progress.notify();
        assert!(parent.wait(0).unwrap());
        drop(parent);
        assert!(!progress.wait(0).unwrap());
        FrameSignal::open(&id).unwrap().notify();
        assert!(progress.wait(0).unwrap());
        drop(progress);
        assert!(FrameSignal::open(&id).is_err());
    }

    #[test]
    fn failed_window_start_never_schedules_an_invisible_install() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir
            .path()
            .join(format!("velo-update-{}-fail.ps1", std::process::id()));
        std::fs::write(&script, "# must not launch").unwrap();
        let missing = dir.path().join("missing.exe");
        let result = schedule_with_progress(
            &script,
            &missing,
            ProgressView {
                owner: 0,
                dark: false,
                reduce_motion: false,
            },
            "v1.0.0",
            &AtomicBool::new(false),
        );
        assert_eq!(result.unwrap_err().operation, "start update window");
        assert!(!script.with_extension("exe").exists());
    }

    #[test]
    fn reads_the_failure_for_the_current_copy_once() {
        let directory = tempfile::tempdir().unwrap();
        let target = std::env::current_exe().unwrap();
        let failure = directory.path().join(update::install_failure_file(&target));
        let other = directory
            .path()
            .join(update::install_failure_file(Path::new("other.exe")));
        std::fs::write(&failure, "installer-exit:35\r\n").unwrap();
        std::fs::write(&other, "installer-exit:36\r\n").unwrap();

        let message = take_install_failure(directory.path()).unwrap().unwrap();
        assert!(message.contains("安装器错误 35") && message.contains("所有权"));
        assert!(take_install_failure(directory.path()).unwrap().is_none());
        assert!(other.exists());
    }

    #[cfg(feature = "product")]
    #[test]
    fn system_update_targets_the_running_executable() {
        assert_eq!(target(false).unwrap(), std::env::current_exe().unwrap());
    }

    #[test]
    fn powershell_entrypoint_uses_shell_compatible_disk_and_unc_paths() {
        assert_eq!(
            powershell_path(Path::new(r"\\?\D:\中文 空格\update.ps1")),
            Path::new(r"D:\中文 空格\update.ps1")
        );
        assert_eq!(
            powershell_path(Path::new(r"\\?\UNC\server\share\update.ps1")),
            Path::new(r"\\server\share\update.ps1")
        );
        for path in [
            r"D:\中文 空格\update.ps1",
            r"relative.ps1",
            r"\\?\Volume{example}\update.ps1",
        ] {
            assert_eq!(powershell_path(Path::new(path)), Path::new(path));
        }
    }
}
