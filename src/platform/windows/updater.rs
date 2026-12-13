use super::preferences::Root;
use super::{instance::Identity, preferences};
use crate::core::{DataError, Result, update};
use std::io::{self, Read, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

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
pub fn schedule(path: &Path) -> Result<()> {
    let root = preferences::windows_directory()?;
    Command::new(root.join("System32/WindowsPowerShell/v1.0/powershell.exe"))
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
        .creation_flags(0x08000000 | 0x00000200)
        .spawn()
        .map_err(|e| DataError::new("start update script", e))?;
    Ok(())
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
