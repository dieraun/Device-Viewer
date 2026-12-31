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
    let written = fs::write(&temporary, bytes).and_then(|()| fs::rename(&temporary, path));
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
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
}
