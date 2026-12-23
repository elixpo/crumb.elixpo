//! The loop's live status, its stop request and its lock, kept under
//! `.crumb/research/` so `crumb research status|stop|log` and `/research`
//! can read them from another process.

use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

/// What a running or finished loop reports.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub(crate) struct ResearchStatus {
    pub branch: String,
    pub spec: String,
    pub metric_name: String,
    pub results: String,
    pub summary: String,
    pub process_id: u32,
    pub job_id: Option<String>,
    pub started_at_unix: u64,
    pub updated_at_unix: u64,
    /// `starting`, `baseline`, `agent turn`, `experiment` or `finished`.
    pub phase: String,
    /// The experiment running now, or the last one.
    pub experiment: u32,
    pub experiments_run: u32,
    pub kept: u32,
    pub discarded: u32,
    pub baseline: Option<f64>,
    pub best: Option<f64>,
    pub finished: bool,
    pub stop_reason: Option<String>,
    /// Whether the experiment command's network rule is enforced on this
    /// machine, as `crumb research status` shows it.
    #[serde(default)]
    pub network: String,
    /// Things the user should know, such as a spec edited during the run.
    pub notes: Vec<String>,
}

impl ResearchStatus {
    /// Time since the loop started.
    pub(crate) fn elapsed(&self) -> Duration {
        let end = if self.finished {
            self.updated_at_unix
        } else {
            unix_now()
        };
        Duration::from_secs(end.saturating_sub(self.started_at_unix))
    }

    /// One line for a status bar or the running view: experiment, best
    /// metric, elapsed time.
    pub(crate) fn line(&self) -> String {
        let best = self
            .best
            .map_or_else(|| "-".to_owned(), |best| format!("{best}"));
        let state = if self.finished {
            "finished"
        } else {
            self.phase.as_str()
        };
        format!(
            "research {} · {state} · experiment {} · best {} {best} · {}",
            self.branch,
            self.experiment,
            self.metric_name,
            elapsed_text(self.elapsed())
        )
    }

    /// Adds a note once.
    pub(crate) fn note(&mut self, note: String) {
        if !self.notes.contains(&note) {
            self.notes.push(note);
        }
    }
}

/// `1h04m`, `12m05s`, `9s`.
pub(crate) fn elapsed_text(elapsed: Duration) -> String {
    let seconds = elapsed.as_secs();
    let (hours, minutes, seconds) = (seconds / 3_600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}h{minutes:02}m")
    } else if minutes > 0 {
        format!("{minutes}m{seconds:02}s")
    } else {
        format!("{seconds}s")
    }
}

pub(crate) fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// `.crumb/research` in the workspace.
pub(crate) fn state_dir(workspace: &Path) -> PathBuf {
    workspace.join(".crumb").join("research")
}

fn status_path(workspace: &Path) -> PathBuf {
    state_dir(workspace).join("status.json")
}

fn stop_path(workspace: &Path) -> PathBuf {
    state_dir(workspace).join("stop")
}

fn lock_path(workspace: &Path) -> PathBuf {
    state_dir(workspace).join("lock")
}

/// The status file of one loop. Every change is written at once, through a
/// temporary file, so readers never see half a file.
pub(crate) struct StatusFile {
    path: Option<PathBuf>,
    pub status: ResearchStatus,
}

impl StatusFile {
    pub(crate) fn new(workspace: &Path, status: ResearchStatus) -> Self {
        Self {
            path: Some(status_path(workspace)),
            status,
        }
    }

    /// A status kept in memory only, for tests.
    #[cfg(test)]
    pub(crate) fn in_memory(status: ResearchStatus) -> Self {
        Self { path: None, status }
    }

    /// Applies `change` and saves the result.
    pub(crate) fn update(&mut self, change: impl FnOnce(&mut ResearchStatus)) -> Result<()> {
        change(&mut self.status);
        self.status.updated_at_unix = unix_now();
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).context("cannot create .crumb/research")?;
        }
        let temporary = path.with_extension("json.tmp");
        std::fs::write(&temporary, serde_json::to_vec_pretty(&self.status)?)
            .context("cannot write the research status")?;
        std::fs::rename(&temporary, path).context("cannot write the research status")
    }
}

/// The last loop's status in `workspace`, if any.
pub(crate) fn read_status(workspace: &Path) -> Option<ResearchStatus> {
    let bytes = std::fs::read(status_path(workspace)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// One line about the running loop in `workspace`, or `None` when no loop
/// is running there.
///
/// Hook for the running view (PR #660): register this with
/// `RunningBoard::register` so the loop shows next to agents and jobs.
/// `/research` prints it today.
pub(crate) fn running_line(workspace: &Path) -> Option<String> {
    read_status(workspace)
        .filter(|status| !status.finished)
        .map(|status| status.line())
}

/// Asks the loop in `workspace` to stop after its current step.
pub(crate) fn request_stop(workspace: &Path) -> Result<()> {
    std::fs::create_dir_all(state_dir(workspace)).context("cannot create .crumb/research")?;
    std::fs::write(stop_path(workspace), b"stop\n").context("cannot write the stop request")
}

pub(crate) fn stop_requested(workspace: &Path) -> bool {
    stop_path(workspace).exists()
}

pub(crate) fn clear_stop(workspace: &Path) {
    let _ = std::fs::remove_file(stop_path(workspace));
}

/// Held while a loop runs, so two loops never share a working tree.
pub(crate) struct LoopLock {
    path: PathBuf,
}

impl LoopLock {
    /// # Errors
    ///
    /// Returns an error when another loop holds the lock.
    pub(crate) fn acquire(workspace: &Path) -> Result<Self> {
        std::fs::create_dir_all(state_dir(workspace)).context("cannot create .crumb/research")?;
        let path = lock_path(workspace);
        let mut file = match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                let holder = std::fs::read_to_string(&path).unwrap_or_default();
                bail!(
                    "another research loop is running in this folder (process {}). If it is not, delete {}",
                    holder.trim(),
                    path.display()
                );
            }
            Err(error) => return Err(error).context("cannot create the research lock"),
        };
        writeln!(file, "{}", std::process::id()).context("cannot write the research lock")?;
        Ok(Self { path })
    }

    /// Whether a loop holds the lock in `workspace`.
    pub(crate) fn held(workspace: &Path) -> bool {
        lock_path(workspace).exists()
    }
}

impl Drop for LoopLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{
        LoopLock, ResearchStatus, StatusFile, clear_stop, elapsed_text, read_status, request_stop,
        running_line, stop_requested,
    };

    #[test]
    fn status_round_trips_and_reports_one_line() {
        let workspace = tempfile::tempdir().expect("workspace");
        let mut file = StatusFile::new(
            workspace.path(),
            ResearchStatus {
                branch: "research/x".to_owned(),
                metric_name: "val_bpb".to_owned(),
                phase: "experiment".to_owned(),
                started_at_unix: super::unix_now(),
                ..ResearchStatus::default()
            },
        );
        file.update(|status| {
            status.experiment = 7;
            status.best = Some(0.98);
        })
        .expect("saved");
        let read = read_status(workspace.path()).expect("readable");
        assert_eq!(read, file.status);
        let line = running_line(workspace.path()).expect("running");
        assert!(line.contains("experiment 7"), "{line}");
        assert!(line.contains("best val_bpb 0.98"), "{line}");
        file.update(|status| status.finished = true).expect("saved");
        assert_eq!(running_line(workspace.path()), None);
    }

    #[test]
    fn stop_requests_and_the_lock_are_files() {
        let workspace = tempfile::tempdir().expect("workspace");
        assert!(!stop_requested(workspace.path()));
        request_stop(workspace.path()).expect("stop");
        assert!(stop_requested(workspace.path()));
        clear_stop(workspace.path());
        assert!(!stop_requested(workspace.path()));

        let lock = LoopLock::acquire(workspace.path()).expect("first lock");
        assert!(LoopLock::held(workspace.path()));
        assert!(LoopLock::acquire(workspace.path()).is_err());
        drop(lock);
        assert!(LoopLock::acquire(workspace.path()).is_ok());
    }

    #[test]
    fn elapsed_time_is_short() {
        assert_eq!(elapsed_text(Duration::from_secs(9)), "9s");
        assert_eq!(elapsed_text(Duration::from_secs(725)), "12m05s");
        assert_eq!(elapsed_text(Duration::from_mins(64)), "1h04m");
    }
}
