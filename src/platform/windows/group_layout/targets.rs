use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::Storage::FileSystem::{FindClose, FindFirstFileW, WIN32_FIND_DATAW};

use super::super::{group_launch, processes, shell};
use super::{FileIdentity, Skip};
use crate::core::launch_groups::{Detection, Member, generic_host};
use crate::core::model::AppItem;

pub(super) struct Target {
    pub image: FileIdentity,
    pub name: String,
}

fn packaged(path: &str) -> bool {
    const APPS_FOLDER: &str = "shell:AppsFolder";
    if path
        .get(..APPS_FOLDER.len())
        .is_some_and(|s| s.eq_ignore_ascii_case(APPS_FOLDER))
    {
        return true;
    }
    let path = Path::new(path);
    if !path.is_absolute()
        || !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    {
        return false;
    }
    // Inspect the link itself. Opening an AppExecLink as a normal file may fail.
    const IO_REPARSE_TAG_APPEXECLINK: u32 = 0x8000_001b;
    let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut info = WIN32_FIND_DATAW::default();
    // SAFETY: terminated search path and writable output; close only a successful search.
    unsafe {
        let handle = FindFirstFileW(wide.as_ptr(), &mut info);
        if handle == INVALID_HANDLE_VALUE {
            return false;
        }
        FindClose(handle);
    }
    info.dwReserved0 == IO_REPARSE_TAG_APPEXECLINK
}

fn host(path: &str) -> bool {
    generic_host(path)
        || Path::new(path)
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(processes::shell_host)
}

fn program(member: &Member, item: &AppItem) -> Result<PathBuf, Skip> {
    if !member.is_app()
        || item.id != member.app_id
        || item.id.is_empty()
        || item.path.contains('\0')
        || item.exec_path.contains('\0')
        || member.running_rule.path.contains('\0')
    {
        return Err(Skip::EntryUnavailable);
    }
    if packaged(&item.path)
        || (!item.exec_path.is_empty() && item.exec_path != item.path && packaged(&item.exec_path))
    {
        return Err(Skip::PackagedApp);
    }
    let path = match member.running_rule.kind {
        Detection::Executable => {
            if packaged(&member.running_rule.path) {
                return Err(Skip::PackagedApp);
            }
            &member.running_rule.path
        }
        Detection::Auto if item.exec_path.is_empty() => &item.path,
        Detection::Auto => &item.exec_path,
    };
    if host(path) {
        return Err(Skip::GenericHost);
    }
    member
        .running_program(item)
        .ok_or(Skip::MainProgramRequired)
}

pub(super) fn resolve(
    member: &Member,
    item: &AppItem,
    apartment: &shell::Apartment,
) -> Result<Target, Skip> {
    let path = program(member, item)?;
    group_launch::checked_entry(item, apartment).map_err(|_| Skip::EntryUnavailable)?;
    let path = path.canonicalize().map_err(|_| Skip::EntryUnavailable)?;
    if host(&path.to_string_lossy()) {
        return Err(Skip::GenericHost);
    }
    if !path.is_file()
        || !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    {
        return Err(Skip::MainProgramRequired);
    }
    Ok(Target {
        image: processes::file_identity(&path).map_err(|_| Skip::EntryUnavailable)?,
        name: path
            .file_name()
            .ok_or(Skip::EntryUnavailable)?
            .to_string_lossy()
            .to_lowercase(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detection_uses_the_configured_main_image_without_relaxing_auto() {
        let mut member = Member {
            app_id: "app".into(),
            ..Default::default()
        };
        let mut item = AppItem {
            id: "app".into(),
            path: r"C:\fixture\entry.lnk".into(),
            exec_path: r"C:\fixture\bootstrap.exe".into(),
            arguments: "--profile".into(),
            ..Default::default()
        };
        assert_eq!(program(&member, &item), Err(Skip::MainProgramRequired));
        member.running_rule.kind = Detection::Executable;
        member.running_rule.path = r"C:\fixture\main.exe".into();
        assert_eq!(
            program(&member, &item),
            Ok(PathBuf::from(&member.running_rule.path))
        );
        member.running_rule.path = r"C:\fixture\CmD.exe".into();
        assert_eq!(program(&member, &item), Err(Skip::GenericHost));
        item.path = r"shell:AppsFolder\fixture!app".into();
        assert_eq!(program(&member, &item), Err(Skip::PackagedApp));
    }
}
