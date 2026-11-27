//! Restart on the new build after `brew upgrade` or `install-app.sh` replaces
//! the executable. LaunchAgents run Cordmic through a stable path (Homebrew's
//! `opt` link or `~/Applications/Cordmic.app`); a running process keeps the old
//! file open, so it notices that the path now leads to a different file and
//! re-executes itself. `exec` keeps the PID, so launchd sees no exit.
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

pub const CHECK_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Identity {
    dev: u64,
    ino: u64,
    size: u64,
    mtime: i64,
    mtime_nsec: i64,
}

fn identity(path: &PathBuf) -> Option<Identity> {
    let meta = fs::metadata(path).ok()?;
    Some(Identity {
        dev: meta.dev(),
        ino: meta.ino(),
        size: meta.size(),
        mtime: meta.mtime(),
        mtime_nsec: meta.mtime_nsec(),
    })
}

pub struct Watcher {
    path: PathBuf,
    args: Vec<OsString>,
    running: Option<Identity>,
    // A replacement must look the same on two checks in a row, so a copy in
    // progress is not executed half-written.
    candidate: Option<Identity>,
    next_check: Instant,
}

impl Watcher {
    /// Watch the path this process was started from (not its resolved target).
    pub fn current() -> io::Result<Self> {
        let path = env::current_exe()?;
        let running = identity(&path);
        Ok(Watcher {
            path,
            args: env::args_os().skip(1).collect(),
            running,
            candidate: None,
            next_check: Instant::now() + CHECK_INTERVAL,
        })
    }

    /// True once a different, settled executable is installed at the path.
    pub fn replaced(&mut self, now: Instant) -> bool {
        if now < self.next_check {
            return false;
        }
        self.next_check = now + CHECK_INTERVAL;
        self.observe(identity(&self.path))
    }

    fn observe(&mut self, found: Option<Identity>) -> bool {
        let Some(found) = found else {
            // Mid-upgrade, or uninstalled: keep running the current build.
            self.candidate = None;
            return false;
        };
        if self.running.is_none() {
            self.running = Some(found);
        }
        if Some(found) == self.running {
            self.candidate = None;
            return false;
        }
        if self.candidate == Some(found) {
            return true;
        }
        self.candidate = Some(found);
        false
    }

    /// Replace this process with the new build. Returns only on failure.
    pub fn exec(&self) -> io::Error {
        Command::new(&self.path).args(&self.args).exec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(ino: u64) -> Option<Identity> {
        Some(Identity {
            dev: 1,
            ino,
            size: 10,
            mtime: 0,
            mtime_nsec: 0,
        })
    }

    fn watcher(running: Option<Identity>) -> Watcher {
        Watcher {
            path: PathBuf::from("/nonexistent/cordmic"),
            args: Vec::new(),
            running,
            candidate: None,
            next_check: Instant::now(),
        }
    }

    #[test]
    fn restarts_only_after_a_settled_replacement() {
        let mut w = watcher(id(1));
        assert!(!w.observe(id(1)));
        assert!(!w.observe(None));
        assert!(!w.observe(id(2)));
        // Still being written: the identity changed again.
        assert!(!w.observe(id(3)));
        assert!(w.observe(id(3)));
    }

    #[test]
    fn missing_file_at_start_adopts_first_build_seen() {
        let mut w = watcher(None);
        assert!(!w.observe(id(1)));
        assert!(!w.observe(id(1)));
        assert!(!w.observe(id(2)));
        assert!(w.observe(id(2)));
    }

    #[test]
    fn checks_are_rate_limited() {
        let mut w = watcher(id(1));
        let now = Instant::now();
        w.next_check = now + CHECK_INTERVAL;
        assert!(!w.replaced(now));
    }
}
