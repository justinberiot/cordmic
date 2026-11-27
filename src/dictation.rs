//! Muting Discord while a dictation tool records, so people in the call do
//! not hear you dictate. Two parts, both independent of AppKit:
//!
//! - `HexLog` reads whether Hex (anoma.ly/hex) is dictating, from the state
//!   lines Hex appends to its live event log. This is Hex's internal log,
//!   not a documented API: if Hex changes it, dictation is simply never
//!   detected.
//! - `AutoMute` decides when to mute and when to restore.
use crate::control::{Action, State};
use std::env;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::PathBuf;

/// How much of the log's end is read to find the current state, at start
/// and after Hex trims the file.
const TAIL: u64 = 64 * 1024;
/// A longer line (a long transcript) is skipped rather than buffered.
const MAX_LINE: usize = 1024 * 1024;

/// Hex's support folder on macOS.
fn hex_dir() -> Option<PathBuf> {
    let home = env::var_os("HOME")?;
    Some(PathBuf::from(home).join("Library/Application Support/hex"))
}

/// Whether a line is a Hex state event; Some(true) while it records.
fn state_line(line: &[u8]) -> Option<bool> {
    let event: serde_json::Value = serde_json::from_slice(line).ok()?;
    if event["kind"] != "state" {
        return None;
    }
    Some(event["state"].as_str()? == "dictating")
}

/// The last state event in `bytes`, if any.
fn last_state(bytes: &[u8]) -> Option<bool> {
    bytes
        .split(|&byte| byte == b'\n')
        .rev()
        .find_map(state_line)
}

/// Follows Hex's `live.ndjson`.
pub struct HexLog {
    log: PathBuf,
    discovery: PathBuf,
    offset: u64,
    partial: Vec<u8>,
    // The current line is too long to be a state line: skip to its end.
    skipping: bool,
    // The state the log last reported; `dictating` also checks that Hex runs.
    recording: bool,
    started: bool,
}

impl HexLog {
    pub fn new() -> Option<Self> {
        let dir = hex_dir()?;
        Some(Self::at(
            dir.join("logs/live.ndjson"),
            dir.join("local-api.json"),
        ))
    }

    fn at(log: PathBuf, discovery: PathBuf) -> Self {
        HexLog {
            log,
            discovery,
            offset: 0,
            partial: Vec::new(),
            skipping: false,
            recording: false,
            started: false,
        }
    }

    /// Read what Hex appended since the last call. Cheap when nothing changed.
    pub fn poll(&mut self) {
        if self.read().is_err() {
            // No log (Hex not installed or not started yet): not dictating.
            *self = Self::at(self.log.clone(), self.discovery.clone());
        }
    }

    fn read(&mut self) -> io::Result<()> {
        let mut file = File::open(&self.log)?;
        let len = file.metadata()?.len();
        if !self.started || len < self.offset {
            // First read, or Hex trimmed the log: take the state from its end
            // rather than replaying its history.
            let start = len.saturating_sub(TAIL);
            file.seek(SeekFrom::Start(start))?;
            let mut tail = Vec::new();
            file.read_to_end(&mut tail)?;
            self.recording = last_state(&tail).unwrap_or(false);
            self.offset = start + tail.len() as u64;
            self.partial.clear();
            self.skipping = false;
            // A tail that ends mid-line finishes on the next read.
            if let Some(end) = tail.iter().rposition(|&byte| byte == b'\n') {
                self.partial.extend_from_slice(&tail[end + 1..]);
            }
            self.started = true;
            return Ok(());
        }
        if len == self.offset {
            return Ok(());
        }
        file.seek(SeekFrom::Start(self.offset))?;
        let mut new = Vec::new();
        file.read_to_end(&mut new)?;
        self.offset += new.len() as u64;
        self.feed(&new);
        Ok(())
    }

    fn feed(&mut self, bytes: &[u8]) {
        let mut rest = bytes;
        loop {
            let end = rest.iter().position(|&byte| byte == b'\n');
            let chunk = &rest[..end.unwrap_or(rest.len())];
            if !self.skipping {
                if self.partial.len() + chunk.len() > MAX_LINE {
                    self.skipping = true;
                    self.partial.clear();
                } else {
                    self.partial.extend_from_slice(chunk);
                }
            }
            let Some(end) = end else {
                return;
            };
            if !self.skipping
                && let Some(recording) = state_line(&self.partial)
            {
                self.recording = recording;
            }
            self.partial.clear();
            self.skipping = false;
            rest = &rest[end + 1..];
        }
    }

    /// Hex is dictating. A Hex that quit or crashed mid-dictation leaves
    /// `dictating` as its last line, so check that its process still runs.
    pub fn dictating(&self) -> bool {
        self.recording && hex_running(&self.discovery)
    }
}

fn hex_running(discovery: &PathBuf) -> bool {
    let Ok(bytes) = std::fs::read(discovery) else {
        return false;
    };
    let Ok(document) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return false;
    };
    document["pid"]
        .as_u64()
        .and_then(|pid| i32::try_from(pid).ok())
        .and_then(rustix::process::Pid::from_raw)
        .is_some_and(|pid| {
            // Signal 0 only checks that the process exists; EPERM still means it does.
            match rustix::process::test_kill_process(pid) {
                Ok(()) => true,
                Err(err) => err == rustix::io::Errno::PERM,
            }
        })
}

/// When to mute and restore around a dictation. It restores only what it
/// changed: Discord already muted stays muted, and if you unmute by hand
/// during the dictation, Cordmic leaves your choice alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AutoMute {
    #[default]
    Idle,
    /// A dictation is running. `restore`: Cordmic muted Discord for it and
    /// will unmute when it ends.
    Dictating { restore: bool },
}

impl AutoMute {
    /// Dictation started or stopped, with Discord's current state. Returns
    /// the action to run, if any.
    pub fn dictation(&mut self, dictating: bool, state: State) -> Option<Action> {
        match (*self, dictating) {
            (AutoMute::Idle, true) => {
                let mute = state == State::Connected { muted: false };
                *self = AutoMute::Dictating { restore: mute };
                mute.then_some(Action::Mute)
            }
            (AutoMute::Dictating { restore }, false) => {
                *self = AutoMute::Idle;
                (restore && state == (State::Connected { muted: true })).then_some(Action::Unmute)
            }
            _ => None,
        }
    }

    /// Discord's state changed. Unmuting by hand, or losing Discord, during
    /// a dictation cancels the restore.
    pub fn observe(&mut self, state: State) {
        if let AutoMute::Dictating { restore } = self
            && state != (State::Connected { muted: true })
        {
            *restore = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const MUTED: State = State::Connected { muted: true };
    const UNMUTED: State = State::Connected { muted: false };

    fn line(state: &str) -> String {
        format!(
            "{{\"kind\":\"state\",\"timestamp_ms\":1,\"state\":\"{state}\",\"device\":\"Mic\"}}\n"
        )
    }

    #[test]
    fn mutes_and_restores_only_what_it_changed() {
        let mut auto = AutoMute::default();
        assert_eq!(auto.dictation(true, UNMUTED), Some(Action::Mute));
        auto.observe(MUTED);
        assert_eq!(auto.dictation(true, MUTED), None);
        assert_eq!(auto.dictation(false, MUTED), Some(Action::Unmute));
        assert_eq!(auto, AutoMute::Idle);

        // Already muted: leave it muted afterwards.
        assert_eq!(auto.dictation(true, MUTED), None);
        assert_eq!(auto.dictation(false, MUTED), None);

        // Unmuted by hand during the dictation: keep that choice.
        auto.dictation(true, UNMUTED);
        auto.observe(MUTED);
        auto.observe(UNMUTED);
        assert_eq!(auto.dictation(false, UNMUTED), None);

        // Discord gone: nothing to do, now or after.
        assert_eq!(auto.dictation(true, State::Disconnected), None);
        assert_eq!(auto.dictation(false, MUTED), None);
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("cordmic-hex-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn follows_the_log_from_its_end() {
        let dir = scratch("follow");
        let path = dir.join("live.ndjson");
        let append = |text: &str| {
            File::options()
                .create(true)
                .append(true)
                .open(&path)
                .unwrap()
                .write_all(text.as_bytes())
                .unwrap()
        };
        let mut log = HexLog::at(path.clone(), dir.join("local-api.json"));
        log.poll();
        assert!(!log.recording, "no log yet");

        // History before Cordmic started: only the last state counts.
        append(&(line("dictating") + &line("listening")));
        log.poll();
        assert!(!log.recording);

        // A line split across writes, and other events in between.
        let dictating = line("dictating");
        let (head, tail) = dictating.split_at(20);
        append(head);
        log.poll();
        assert!(!log.recording);
        append(tail);
        append("{\"kind\":\"transcript\",\"text\":\"hi\"}\n");
        log.poll();
        assert!(log.recording);

        // Hex trims the log: re-read its end.
        std::fs::write(&path, line("transcribing")).unwrap();
        log.poll();
        assert!(!log.recording);

        // Hex not running: never dictating, whatever the log says.
        append(&line("dictating"));
        log.poll();
        assert!(log.recording);
        assert!(!log.dictating());
        std::fs::write(
            dir.join("local-api.json"),
            format!("{{\"pid\":{}}}", std::process::id()),
        )
        .unwrap();
        assert!(log.dictating());

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn skips_overlong_lines() {
        let mut log = HexLog::at(PathBuf::from("/nonexistent"), PathBuf::new());
        log.started = true;
        log.feed(&vec![b'a'; MAX_LINE + 10]);
        log.feed(format!("tail of the long line\n{}", line("dictating")).as_bytes());
        assert!(log.recording);
    }
}
