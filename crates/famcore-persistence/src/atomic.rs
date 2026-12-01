//! Crash-safe atomic replacement and last-known-good backups.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{Error, io};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn backup_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map_or_else(|| "save".into(), |name| name.to_string_lossy().into_owned());
    path.with_file_name(format!("{name}.bak"))
}

/// Replaces `path` atomically: unique temp file in the same directory, write, sync, rename.
pub(crate) fn atomic_write(path: &Path, data: &[u8]) -> Result<(), Error> {
    let parent = path
        .parent()
        .ok_or_else(|| Error::Format(format!("path {} has no parent directory", path.display())))?;
    fs::create_dir_all(parent).map_err(|err| io(parent, &err))?;

    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp = parent.join(format!(
        ".{}.tmp-{}-{counter}",
        path.file_name()
            .map_or_else(|| "save".into(), |name| name.to_string_lossy().into_owned()),
        std::process::id()
    ));

    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .map_err(|err| io(&temp, &err))?;
        file.write_all(data).map_err(|err| io(&temp, &err))?;
        file.sync_all().map_err(|err| io(&temp, &err))?;
        drop(file);
        fs::rename(&temp, path).map_err(|err| io(path, &err))?;
        // Persist the directory entry where the platform supports it. Failure here is not fatal
        // for the data, but it is reported so callers do not claim durability they did not get.
        if let Ok(dir) = fs::File::open(parent) {
            dir.sync_all().map_err(|err| io(parent, &err))?;
        }
        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// Preserves an existing valid file as `<name>.bak` before replacement.
///
/// Returns whether a backup was written. A backup failure is returned to the caller so it can
/// refuse to overwrite the last good file.
pub(crate) fn backup_existing(path: &Path, limit: usize) -> Result<bool, Error> {
    let Some(data) = read_optional_bounded(path, limit)? else {
        return Ok(false);
    };
    atomic_write(&backup_path(path), &data)?;
    Ok(true)
}

/// Reads a file, returning `None` when it does not exist.
///
/// The size is checked before the read so a corrupt/oversized file cannot allocate past the
/// format's bound; the post-read check covers a file that grows between metadata and read.
pub(crate) fn read_optional_bounded(path: &Path, limit: usize) -> Result<Option<Vec<u8>>, Error> {
    let limit_u64 = u64::try_from(limit).unwrap_or(u64::MAX);
    match fs::metadata(path) {
        Ok(metadata) => {
            if metadata.len() > limit_u64 {
                return Err(Error::TooLarge {
                    what: "persistence file",
                    size: usize::try_from(metadata.len()).unwrap_or(usize::MAX),
                    limit,
                });
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(io(path, &err)),
    }
    let data = fs::read(path).map_err(|err| io(path, &err))?;
    if data.len() > limit {
        return Err(Error::TooLarge {
            what: "persistence file",
            size: data.len(),
            limit,
        });
    }
    Ok(Some(data))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "famcore-persistence-{name}-{}-{}",
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn atomic_write_replaces_content_and_cleans_temp_files() {
        let dir = temp_dir("atomic");
        let path = dir.join("save.bin");
        atomic_write(&path, b"first").expect("write");
        atomic_write(&path, b"second").expect("replace");
        assert_eq!(fs::read(&path).expect("read"), b"second");
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .expect("dir")
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty(), "temporary files must be cleaned up");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn backup_preserves_the_previous_file() {
        let dir = temp_dir("backup");
        let path = dir.join("save.bin");
        atomic_write(&path, b"good").expect("write");
        assert!(backup_existing(&path, 1024).expect("backup"));
        atomic_write(&path, b"new").expect("replace");
        assert_eq!(fs::read(&path).expect("read"), b"new");
        assert_eq!(fs::read(dir.join("save.bin.bak")).expect("backup"), b"good");
        let _ = fs::remove_dir_all(dir);
    }
}
