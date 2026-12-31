//! Crash-safe file replacement helpers.
//!
//! Configuration, snapshots, exports and metadata are written through a
//! sibling temporary file followed by an atomic rename. A crash or a full disk
//! can therefore leave the previous file intact instead of truncating it.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn temp_path(path: &Path) -> io::Result<PathBuf> {
    let Some(file_name) = path.file_name() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "target path has no file name",
        ));
    };
    let mut name = OsString::from(".");
    name.push(file_name);
    name.push(format!(
        ".{}.{}.tmp",
        std::process::id(),
        TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    Ok(path.with_file_name(name))
}

/// Replaces `path` with `bytes` atomically.
///
/// The parent directory is created when missing. On any failure the temporary
/// file is removed and the original destination is left untouched.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let temporary = temp_path(path)?;
    let written = fs::write(&temporary, bytes).and_then(|()| replace_file(&temporary, path));
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

/// Renames `temporary` over `destination`.
///
/// Windows rejects replacing a destination that carries the read-only
/// attribute; older installs or backup tools can leave the config that way.
/// Clear the flag and retry once; if the retry still fails the flag is
/// restored so the destination is left as it was found.
#[cfg(target_os = "windows")]
// Windows-only code path. The lint's Unix warning (world-writable mode bits) does
// not apply here: this clears FILE_ATTRIBUTE_READONLY so the rename can replace
// a read-only config, and the flag is restored if the retry still fails.
#[allow(clippy::permissions_set_readonly_false)]
fn replace_file(temporary: &Path, destination: &Path) -> io::Result<()> {
    match fs::rename(temporary, destination) {
        Ok(()) => Ok(()),
        Err(first_error) => {
            let Ok(metadata) = fs::metadata(destination) else {
                return Err(first_error);
            };
            let mut permissions = metadata.permissions();
            if !permissions.readonly() {
                return Err(first_error);
            }
            permissions.set_readonly(false);
            if fs::set_permissions(destination, permissions).is_err() {
                return Err(first_error);
            }
            match fs::rename(temporary, destination) {
                Ok(()) => Ok(()),
                Err(retry_error) => {
                    // The read-only flag was not the blocker (for example an
                    // ACL denial or a sharing violation). Leave the original
                    // file in the state it was found.
                    if let Ok(metadata) = fs::metadata(destination) {
                        let mut original = metadata.permissions();
                        original.set_readonly(true);
                        let _ = fs::set_permissions(destination, original);
                    }
                    Err(retry_error)
                }
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn replace_file(temporary: &Path, destination: &Path) -> io::Result<()> {
    fs::rename(temporary, destination)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let directory = std::env::temp_dir().join(format!(
            "device-viewer-fs-{name}-{}-{}",
            std::process::id(),
            TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&directory).expect("create scratch directory");
        directory
    }

    #[test]
    fn atomic_write_creates_and_replaces_without_temp_files() {
        let directory = scratch("replace");
        let path = directory.join("nested").join("data.txt");
        write_atomic(&path, b"first").expect("create file");
        assert_eq!(fs::read(&path).expect("read file"), b"first");
        write_atomic(&path, b"second").expect("replace file");
        assert_eq!(fs::read(&path).expect("read file"), b"second");
        let leftovers: Vec<_> = fs::read_dir(path.parent().expect("parent"))
            .expect("list directory")
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "temporary files must be cleaned up");
        fs::remove_dir_all(&directory).expect("remove scratch directory");
    }

    #[test]
    fn failed_atomic_write_removes_the_temporary_file() {
        let directory = scratch("failure");
        let target = directory.join("is-a-directory");
        fs::create_dir(&target).expect("create target directory");
        assert!(write_atomic(&target, b"payload").is_err());
        let leftovers: Vec<_> = fs::read_dir(&directory)
            .expect("list directory")
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "temporary file survived a failed write"
        );
        assert!(target.is_dir(), "original destination must be untouched");
        fs::remove_dir_all(&directory).expect("remove scratch directory");
    }

    #[test]
    fn atomic_write_replaces_read_only_destination() {
        let directory = scratch("readonly");
        let path = directory.join("config.json");
        write_atomic(&path, b"old").expect("create file");
        let mut permissions = fs::metadata(&path).expect("metadata").permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions).expect("mark read-only");
        assert!(
            fs::metadata(&path)
                .expect("metadata")
                .permissions()
                .readonly()
        );

        write_atomic(&path, b"new").expect("replace read-only destination");
        assert_eq!(fs::read(&path).expect("read file"), b"new");
        assert!(
            !fs::metadata(&path)
                .expect("metadata")
                .permissions()
                .readonly(),
            "replacement must be writable again"
        );
        let leftovers: Vec<_> = fs::read_dir(&directory)
            .expect("list directory")
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "temporary files must be cleaned up");
        fs::remove_dir_all(&directory).expect("remove scratch directory");
    }
}
