use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};
use tempfile::Builder;

use super::{DataError, JsonDocument, Result};

pub fn read<T: JsonDocument>(path: &Path) -> Result<T> {
    let bytes = fs::read(path).map_err(|e| DataError::new("read data file", e))?;
    T::decode(&bytes)
}

pub fn write<T: JsonDocument>(path: &Path, value: &T) -> Result<()> {
    write_checked(path, value, || Ok(()))
}

pub(crate) fn write_checked<T: JsonDocument>(
    path: &Path,
    value: &T,
    check: impl Fn() -> Result<()>,
) -> Result<()> {
    check()?;
    let bytes = encode(value)?;
    replace_bytes(path, &bytes, |_| check().map_err(io::Error::other))
}

fn encode<T: JsonDocument>(value: &T) -> Result<Vec<u8>> {
    value.validate()?;
    serde_json::to_vec_pretty(value).map_err(|e| DataError::new("encode data file", e))
}

#[derive(Clone, Copy, Debug)]
enum WriteStage {
    BeforeFlush,
    BeforeReplace,
}

fn replace_bytes(
    path: &Path,
    bytes: &[u8],
    mut checkpoint: impl FnMut(WriteStage) -> io::Result<()>,
) -> Result<()> {
    let directory = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(directory).map_err(|e| DataError::new("create data directory", e))?;
    let mut temporary = Builder::new()
        .prefix(".velo-")
        .suffix(".tmp")
        .tempfile_in(directory)
        .map_err(|e| DataError::new("create temporary file", e))?;
    temporary
        .write_all(bytes)
        .map_err(|e| DataError::new("write temporary file", e))?;
    checkpoint(WriteStage::BeforeFlush).map_err(|e| DataError::new("flush temporary file", e))?;
    temporary
        .as_file()
        .sync_all()
        .map_err(|e| DataError::new("flush temporary file", e))?;
    // Close before Win32 replacement; TempPath removes failed temporary writes.
    let temporary = temporary.into_temp_path();
    checkpoint(WriteStage::BeforeReplace).map_err(|e| DataError::new("replace data file", e))?;
    crate::atomic_file::move_file(&temporary, path, true)
        .map_err(|e| DataError::new("replace data file", e))
}

pub(crate) fn preserve_bytes(directory: &Path, prefix: &str, bytes: &[u8]) -> Result<PathBuf> {
    let directory = std::path::absolute(directory)
        .map_err(|e| DataError::new("resolve backup directory", e))?;
    fs::create_dir_all(&directory).map_err(|e| DataError::new("create backup directory", e))?;
    let mut temporary = Builder::new()
        .prefix(".config-")
        .suffix(".tmp")
        .tempfile_in(&directory)
        .map_err(|e| DataError::new("create backup", e))?;
    temporary
        .write_all(bytes)
        .map_err(|e| DataError::new("write backup", e))?;
    temporary
        .as_file()
        .sync_all()
        .map_err(|e| DataError::new("flush backup", e))?;
    let timestamp: DateTime<Utc> = std::time::SystemTime::now().into();
    let suffix = temporary
        .path()
        .file_stem()
        .and_then(|s| s.to_str())
        .and_then(|s| s.strip_prefix(".config-"))
        .ok_or_else(|| DataError::new("name backup", "invalid temporary file name"))?
        .to_owned();
    let destination = directory.join(format!(
        "{prefix}-{}-{suffix}.json",
        timestamp.format("%Y%m%d-%H%M%S")
    ));
    // Never replace an existing backup, even when several are made in one second.
    let temporary = temporary.into_temp_path();
    crate::atomic_file::move_file(&temporary, &destination, false)
        .map_err(|e| DataError::new("commit backup", e))?;
    Ok(destination)
}

/// Call under the service commit lock, after DataStore has migrated any legacy
/// library. Keep disk bytes even when a newer group format disabled the editor.
pub fn backup_settings(data: &Path) -> Result<PathBuf> {
    create_settings_backup(data).map_err(|e| DataError::new("backup settings", e))
}

fn create_settings_backup(data: &Path) -> io::Result<PathBuf> {
    use super::data::{CONFIG_FILE, LIBRARY_FILE};
    use super::launch_groups::GROUPS_FILE;
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

    fn ordinary(path: &Path) -> io::Result<fs::Metadata> {
        let metadata = fs::symlink_metadata(path)?;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(io::Error::other("unexpected backup reparse point"));
        }
        Ok(metadata)
    }

    let backups = std::path::absolute(data.join("backups"))?;
    fs::create_dir_all(&backups)?;
    if !ordinary(&backups)?.is_dir() {
        return Err(io::Error::other("invalid backup directory"));
    }
    let pending = Builder::new().prefix(".pending-").tempdir_in(&backups)?;
    // Only config is created at startup. Never copy history, caches,
    // telemetry state or user files found alongside these documents.
    for name in [CONFIG_FILE, LIBRARY_FILE, GROUPS_FILE] {
        let source = data.join(name);
        match ordinary(&source) {
            Ok(metadata) if metadata.is_file() => {}
            Ok(_) => return Err(io::Error::other("invalid backup source")),
            Err(e) if name != CONFIG_FILE && e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        }
        let mut input = fs::File::open(source)?;
        let mut output = fs::File::create_new(pending.path().join(name))?;
        let expected = input.metadata()?.len();
        if io::copy(&mut input, &mut output)? != expected {
            return Err(io::Error::other("backup source changed during copy"));
        }
        output.sync_all()?;
    }
    let timestamp: DateTime<Utc> = std::time::SystemTime::now().into();
    let suffix = pending
        .path()
        .file_name()
        .and_then(|s| s.to_str())
        .and_then(|s| s.strip_prefix(".pending-"))
        .ok_or_else(|| io::Error::other("invalid temporary directory name"))?;
    let destination = backups.join(format!(
        "velo-{}-{suffix}",
        timestamp.format("%Y%m%d-%H%M%S")
    ));
    crate::atomic_file::move_file(pending.path(), &destination, false)?;
    Ok(destination)
}

// Group upgrades preserve the exact source, including formatting and fields
// normalized away on read. Missing and an existing empty document are distinct.
enum Source {
    Untracked,
    Missing,
    Present([u8; 32]),
}

impl Source {
    fn verified_bytes(&self, path: &Path) -> io::Result<Option<Vec<u8>>> {
        match self {
            Self::Untracked => return Ok(None),
            Self::Missing if !path.try_exists()? => return Ok(None),
            Self::Missing => {}
            Self::Present(expected) => {
                let bytes = fs::read(path)?;
                if Sha256::digest(&bytes).as_slice() == expected {
                    return Ok(Some(bytes));
                }
            }
        }
        Err(io::Error::other("source changed since load"))
    }
}

/// Writers serialize the whole read/modify/flush/publish operation. Readers only
/// hold a short lock to acquire the last committed Arc; disk I/O never blocks them.
pub struct Store<T> {
    path: PathBuf,
    commit: Mutex<Source>,
    snapshot: RwLock<Arc<T>>,
}

impl<T: JsonDocument> Store<T> {
    pub(crate) fn from_loaded(path: PathBuf, value: T) -> Self {
        Self {
            path,
            commit: Mutex::new(Source::Untracked),
            snapshot: RwLock::new(Arc::new(value)),
        }
    }

    pub(super) fn tracking_source(mut self, bytes: Option<&[u8]>) -> Self {
        self.commit = Mutex::new(match bytes {
            Some(bytes) => Source::Present(Sha256::digest(bytes).into()),
            None => Source::Missing,
        });
        self
    }

    pub fn snapshot(&self) -> Result<Arc<T>> {
        self.snapshot
            .read()
            .map(|value| Arc::clone(&value))
            .map_err(|_| DataError::new("read committed snapshot", "snapshot lock poisoned"))
    }

    pub fn update(&self, change: impl FnOnce(&T) -> Result<T>) -> Result<Arc<T>> {
        let mut source = self
            .commit
            .lock()
            .map_err(|_| DataError::new("commit data", "commit lock poisoned"))?;
        let current = self.snapshot()?;
        let next = change(&current)?;
        let bytes = encode(&next)?;
        let original = source
            .verified_bytes(&self.path)
            .map_err(|e| DataError::new("check data source", e))?;
        next.before_commit(&self.path, &current, original.as_deref())?;
        drop(original);
        replace_bytes(&self.path, &bytes, |stage| match stage {
            WriteStage::BeforeFlush => Ok(()),
            WriteStage::BeforeReplace => source.verified_bytes(&self.path).map(drop),
        })?;
        if !matches!(*source, Source::Untracked) {
            *source = Source::Present(Sha256::digest(&bytes).into());
        }
        let next = Arc::new(next);
        *self
            .snapshot
            .write()
            .map_err(|_| DataError::new("publish data", "snapshot lock poisoned"))? =
            Arc::clone(&next);
        Ok(next)
    }

    pub fn backup(&self, directory: &Path) -> Result<PathBuf> {
        let _commit = self
            .commit
            .lock()
            .map_err(|_| DataError::new("backup data", "commit lock poisoned"))?;
        let bytes = fs::read(&self.path).map_err(|e| DataError::new("read backup source", e))?;
        preserve_bytes(directory, "config", &bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::config::Config;
    use std::process::Command;

    #[test]
    fn write_failures_before_flush_and_replacement_preserve_the_previous_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        write(&path, &Config::default()).unwrap();
        let previous = fs::read(&path).unwrap();
        for fail_at_flush in [true, false] {
            let error = replace_bytes(&path, b"new bytes", |stage| {
                if fail_at_flush == matches!(stage, WriteStage::BeforeFlush) {
                    Err(io::Error::other("injected storage failure"))
                } else {
                    Ok(())
                }
            });
            assert!(error.is_err());
            assert_eq!(fs::read(&path).unwrap(), previous);
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        }
    }

    #[test]
    fn interrupted_writer_child() {
        let Some(path) = std::env::var_os("VELO_RS08_INTERRUPTED_WRITE") else {
            return;
        };
        let _ = replace_bytes(Path::new(&path), b"incomplete new document", |stage| {
            if matches!(stage, WriteStage::BeforeReplace) {
                // Exit without destructors after the new file was flushed.
                std::process::exit(73);
            }
            Ok(())
        });
        panic!("child did not reach the replacement boundary");
    }

    #[test]
    fn process_interruption_after_flush_does_not_truncate_old_json() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        write(&path, &Config::default()).unwrap();
        let previous = fs::read(&path).unwrap();
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "core::storage::tests::interrupted_writer_child"])
            .env("VELO_RS08_INTERRUPTED_WRITE", &path)
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(73));
        assert_eq!(fs::read(&path).unwrap(), previous);
        assert_eq!(read::<Config>(&path).unwrap(), Config::default());
        // Orphan temporary files are ignored; a later normal commit still works.
        write(&path, &Config::default()).unwrap();
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}
