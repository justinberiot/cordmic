//! Restart on the new build after `brew upgrade` or `install-app.sh` replaces
//! the executable. LaunchAgents run Cordmic through a stable path (Homebrew's
//! `opt` link or `~/Applications/Cordmic.app`); a running process keeps the old
//! file open, so it notices that the path now leads to a different file.
//!
//! The new build must be a new process. Up to 0.2.0 Cordmic re-executed itself
//! in place, and on macOS 27 the menu bar item never came back: the window
//! server knows the process by its PID. `reexecuted` spots a build started
//! that way by an older Cordmic, so it can restart once more, properly.
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{self, Command};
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

    /// Start the build at the path as a new process and end this one. Returns
    /// only on failure. `by_launchd`: launchd runs this process as the login
    /// item, and starts it again after an unsuccessful exit.
    pub fn restart(&self, by_launchd: bool) -> io::Error {
        if by_launchd {
            process::exit(1);
        }
        // Its own process group, so nothing that cleans up after this process
        // takes the new one with it.
        let started = Command::new(&self.path)
            .args(&self.args)
            .env(RESTARTED, "1")
            .process_group(0)
            .spawn();
        match started {
            Ok(_) => process::exit(0),
            Err(err) => err,
        }
    }
}

// Set for a build that `restart` started.
const RESTARTED: &str = "CORDMIC_RESTARTED";

/// Whether the previous build started this one and may still be exiting.
pub fn restarted() -> bool {
    env::var_os(RESTARTED).is_some()
}

/// Whether an older Cordmic turned into this build in place. Call it first
/// thing in `main`: such a process is already old, since a build runs for two
/// checks before it is replaced, while a new one has just started.
pub fn reexecuted() -> bool {
    // Never restart twice in a row.
    if restarted() {
        return false;
    }
    let id = process::id().to_string();
    Command::new("/bin/ps")
        .args(["-o", "etime=", "-p", &id])
        .output()
        .ok()
        .and_then(|output| elapsed(&String::from_utf8_lossy(&output.stdout)))
        .is_some_and(|age| age >= 2 * CHECK_INTERVAL)
}

/// Read ps's `[[days-]hours:]minutes:seconds`.
fn elapsed(text: &str) -> Option<Duration> {
    let text = text.trim();
    let (days, clock) = match text.split_once('-') {
        Some((days, clock)) => (days.parse::<u64>().ok()?, clock),
        None => (0, text),
    };
    let mut seconds = 0_u64;
    for part in clock.split(':') {
        seconds = seconds.checked_mul(60)?.checked_add(part.parse().ok()?)?;
    }
    let days = days.checked_mul(24 * 60 * 60)?;
    Some(Duration::from_secs(days.checked_add(seconds)?))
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

    #[test]
    fn reads_how_long_a_process_has_run() {
        let seconds = |text| elapsed(text).map(|age| age.as_secs());
        assert_eq!(seconds("   00:03\n"), Some(3));
        assert_eq!(seconds("12:05"), Some(725));
        assert_eq!(seconds("02:00:01"), Some(7201));
        assert_eq!(seconds("3-01:00:00"), Some(3 * 86400 + 3600));
        assert_eq!(seconds(""), None);
        assert_eq!(seconds("ELAPSED"), None);
    }

    #[test]
    fn a_new_process_was_not_reexecuted() {
        assert!(!reexecuted());
    }
}
