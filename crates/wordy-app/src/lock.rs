//! Keeps two copies of Wordy from writing to the same project. The lock is
//! the system's own, on an empty file in the config folder, so it goes away
//! with the process however that ends; the file itself means nothing.

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use anyhow::Result;
use wordy_sync::util::sha256_hex;

/// How long a copy that is just quitting (an update, say) gets to let go.
const RELEASE_WAIT: Duration = Duration::from_millis(500);

pub type ProjectLock = Arc<File>;

/// Locks this process holds. A closed window can keep its project alive a
/// little longer, which must not read as another copy of Wordy.
static HELD: Mutex<Vec<(PathBuf, Weak<File>)>> = Mutex::new(Vec::new());

#[derive(Debug)]
pub struct InUse;

impl std::fmt::Display for InUse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("it is open in another copy of Wordy; close it there first")
    }
}

impl std::error::Error for InUse {}

/// Lock the project in `dir`, or fail with [`InUse`]. `None` means it could
/// not be locked for some other reason and opens as if there were no locks.
pub fn take(dir: &Path) -> Result<Option<ProjectLock>, InUse> {
    take_in(&config_dir().join("locks"), dir)
}

pub fn config_dir() -> PathBuf {
    if cfg!(test) {
        std::env::temp_dir().join("wordy-tests")
    } else {
        wordy_sync::config::config_dir()
    }
}

fn take_in(locks: &Path, dir: &Path) -> Result<Option<ProjectLock>, InUse> {
    let Ok(dir) = dir.canonicalize() else { return Ok(None) };
    let path = locks.join(format!("{}.lock", sha256_hex(dir.as_os_str().as_encoded_bytes())));
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    held.retain(|(_, lock)| lock.strong_count() > 0);
    if let Some(lock) = held.iter().find(|(p, _)| *p == path).and_then(|(_, l)| l.upgrade()) {
        return Ok(Some(lock));
    }
    match lock_file(&path) {
        Ok(file) => {
            let lock = Arc::new(file);
            held.push((path, Arc::downgrade(&lock)));
            Ok(Some(lock))
        }
        Err(TryLockError::WouldBlock) => Err(InUse),
        Err(TryLockError::Error(e)) => {
            tracing::warn!("no lock for {}: {e}", dir.display());
            Ok(None)
        }
    }
}

fn lock_file(path: &Path) -> Result<File, TryLockError> {
    let open = || {
        std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
        File::options().create(true).truncate(false).write(true).open(path)
    };
    let file = open().map_err(TryLockError::Error)?;
    let begun = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) if begun.elapsed() < RELEASE_WAIT => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(e),
        }
    }
}

/// Whether two paths lead to the same folder.
pub fn same_folder(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

#[cfg(test)]
mod tests {
    use super::{same_folder, take_in, InUse};
    use std::fs::File;

    #[test]
    fn a_project_open_elsewhere_is_refused_until_that_copy_lets_go() {
        let tmp = tempfile::tempdir().unwrap();
        let (locks, dir) = (tmp.path().join("locks"), tmp.path().join("Draft"));
        std::fs::create_dir(&dir).unwrap();

        let ours = take_in(&locks, &dir).unwrap().unwrap();
        let again = take_in(&locks, &dir.join(".")).unwrap().unwrap();
        drop(ours);
        let file = std::fs::read_dir(&locks).unwrap().next().unwrap().unwrap().path();
        // A second handle stands in for a second process.
        let theirs = File::options().write(true).open(&file).unwrap();
        assert!(theirs.try_lock().is_err(), "one of ours is still open");
        drop(again);
        theirs.try_lock().unwrap();

        assert!(matches!(take_in(&locks, &dir), Err(InUse)));
        drop(theirs);
        assert!(file.exists());
        assert!(take_in(&locks, &dir).unwrap().is_some(), "a leftover file is no lock");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "project folder untouched");
    }

    #[test]
    fn a_copy_that_is_quitting_gets_a_moment() {
        let tmp = tempfile::tempdir().unwrap();
        let (locks, dir) = (tmp.path().join("locks"), tmp.path().join("Draft"));
        std::fs::create_dir(&dir).unwrap();
        drop(take_in(&locks, &dir).unwrap());
        let file = std::fs::read_dir(&locks).unwrap().next().unwrap().unwrap().path();
        let theirs = File::options().write(true).open(file).unwrap();
        theirs.try_lock().unwrap();
        let quitting = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(100));
            drop(theirs);
        });
        assert!(take_in(&locks, &dir).unwrap().is_some());
        quitting.join().unwrap();
    }

    #[test]
    fn without_locks_a_project_opens_as_before() {
        let tmp = tempfile::tempdir().unwrap();
        let blocked = tmp.path().join("file");
        std::fs::write(&blocked, "").unwrap();
        assert!(take_in(&blocked.join("locks"), tmp.path()).unwrap().is_none());
    }

    #[test]
    fn the_same_folder_by_another_path() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = (tmp.path().join("a"), tmp.path().join("b"));
        std::fs::create_dir(&a).unwrap();
        std::fs::create_dir(&b).unwrap();
        assert!(same_folder(&a, &b.join("..").join("a")));
        assert!(!same_folder(&a, &b));
        assert!(!same_folder(&a, &tmp.path().join("gone")));
    }
}
