//! A lock file shared by every Crumb process of one project, for the Discord
//! state that `crumb discord serve` and the shell's background job may both
//! change: the drafts file and the digest ledger.
//!
//! The lock is `<file>.lock`, created with `create_new` so only one process
//! holds it. It is removed when the guard drops. A lock older than
//! [`STALE_AFTER`] belongs to a process that died while holding it and is
//! taken over.

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result, bail};

/// A held lock is never this old: the work it guards is a read, a small
/// change and a write.
const STALE_AFTER: Duration = Duration::from_secs(30);
/// How long to wait for another process before giving up.
const WAIT: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(20);

/// Holds `<file>.lock` until dropped.
#[derive(Debug)]
pub(crate) struct FileLock {
    path: PathBuf,
}

impl FileLock {
    /// Takes the lock for `file`, waiting up to a few seconds for another
    /// process and taking over a stale lock.
    ///
    /// # Errors
    ///
    /// Returns an error when the lock stays busy or cannot be created.
    pub(crate) fn acquire(file: &Path) -> Result<Self> {
        let path = lock_path(file);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("could not create {}", parent.display()))?;
        }
        let started = SystemTime::now();
        loop {
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(mut lock) => {
                    // The holder's pid, for whoever finds a stale lock.
                    let _ = write!(lock, "{}", std::process::id());
                    return Ok(Self { path });
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                    if is_stale(&path) {
                        let _ = fs::remove_file(&path);
                        continue;
                    }
                    if started.elapsed().unwrap_or_default() >= WAIT {
                        bail!(
                            "{} is busy (another Crumb process holds {})",
                            file.display(),
                            path.display()
                        );
                    }
                    thread::sleep(POLL);
                }
                Err(error) => {
                    return Err(error)
                        .with_context(|| format!("could not create {}", path.display()));
                }
            }
        }
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn lock_path(file: &Path) -> PathBuf {
    let mut name = file.file_name().unwrap_or_default().to_os_string();
    name.push(".lock");
    file.with_file_name(name)
}

fn is_stale(path: &Path) -> bool {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|modified| modified.elapsed().ok())
        .is_some_and(|age| age >= STALE_AFTER)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_holder_at_a_time_and_released_on_drop() {
        let directory = tempfile::tempdir().expect("directory");
        let file = directory.path().join("state.json");
        let lock = FileLock::acquire(&file).expect("first");
        assert!(directory.path().join("state.json.lock").exists());
        let waiter = {
            let file = file.clone();
            thread::spawn(move || FileLock::acquire(&file).map(drop))
        };
        thread::sleep(Duration::from_millis(100));
        drop(lock);
        waiter
            .join()
            .expect("thread")
            .expect("second after release");
        assert!(!directory.path().join("state.json.lock").exists());
    }

    #[test]
    fn a_stale_lock_is_taken_over() {
        let directory = tempfile::tempdir().expect("directory");
        let file = directory.path().join("state.json");
        let lock = directory.path().join("state.json.lock");
        fs::write(&lock, "999999").expect("stale lock");
        let old = SystemTime::now() - Duration::from_secs(120);
        fs::File::options()
            .write(true)
            .open(&lock)
            .and_then(|handle| handle.set_modified(old))
            .expect("age the lock");
        FileLock::acquire(&file).expect("taken over");
    }
}
