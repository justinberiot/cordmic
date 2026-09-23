use crate::session::Session;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::env;
use std::error::Error;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Status,
    Mute,
    Unmute,
    Toggle,
    Watch,
}

fn directory() -> Result<PathBuf, Box<dyn Error>> {
    let home = env::var_os("HOME").ok_or("HOME is not set")?;
    Ok(PathBuf::from(home).join("Library/Application Support/cordmic/run"))
}

pub(crate) fn private_directory(create: bool) -> Result<PathBuf, Box<dyn Error>> {
    let dir = directory()?;
    if create && !dir.exists() {
        fs::create_dir_all(&dir)?;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
    }
    let meta = fs::symlink_metadata(&dir)?;
    // The socket and lock must not be accessible through a shared or redirected directory.
    if !meta.is_dir()
        || meta.uid() != unsafe { libc::geteuid() }
        || meta.permissions().mode() & 0o077 != 0
    {
        return Err(format!(
            "{} must be a private directory owned by you (mode 0700)",
            dir.display()
        )
        .into());
    }
    Ok(dir)
}

fn socket_path(create: bool) -> Result<PathBuf, Box<dyn Error>> {
    Ok(private_directory(create)?.join("control.sock"))
}

// One newline-terminated JSON object per connection. Bound reads so a local peer
// cannot keep the daemon allocating or block it indefinitely.
fn read_line(stream: &mut UnixStream) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut byte = [0];
    while bytes.len() < 4096 {
        stream.read_exact(&mut byte)?;
        if byte[0] == b'\n' {
            return Ok(bytes);
        }
        bytes.push(byte[0]);
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        "control request too long",
    ))
}

fn send(stream: &mut UnixStream, value: &impl Serialize) -> io::Result<()> {
    serde_json::to_writer(&mut *stream, value)?;
    stream.write_all(b"\n")
}

fn connect() -> Result<UnixStream, Box<dyn Error>> {
    let path = socket_path(false)
        .map_err(|err| format!("daemon unavailable: {err} (run `cordmic daemon`)"))?;
    UnixStream::connect(path)
        .map_err(|err| format!("daemon unavailable: {err} (run `cordmic daemon`)").into())
}

pub fn client(action: Action) -> Result<bool, Box<dyn Error>> {
    let mut stream = connect()?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    send(&mut stream, &action)?;
    let line = read_line(&mut stream)?;
    parse_reply(&line)
}

fn parse_reply(line: &[u8]) -> Result<bool, Box<dyn Error>> {
    let reply: Reply = serde_json::from_slice(line)?;
    match reply {
        Reply {
            muted: Some(muted),
            error: None,
        } => Ok(muted),
        Reply {
            error: Some(err), ..
        } => Err(err.into()),
        _ => Err("invalid daemon response".into()),
    }
}

// A long-lived local subscriber receives the initial state, then changes.
// EOF means the daemon stopped; launchd may restart it, so consumers reconnect.
pub fn watch(mut on_state: impl FnMut(bool)) -> Result<(), Box<dyn Error>> {
    let mut stream = connect()?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    send(&mut stream, &Action::Watch)?;
    loop {
        let line = read_line(&mut stream).map_err(|err| {
            if err.kind() == io::ErrorKind::UnexpectedEof {
                "daemon disconnected; reconnect to watch again".to_string()
            } else {
                format!("could not read daemon event: {err}")
            }
        })?;
        on_state(parse_reply(&line)?);
    }
}

#[derive(Serialize, Deserialize)]
struct Reply {
    #[serde(skip_serializing_if = "Option::is_none")]
    muted: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

struct SocketGuard(PathBuf);
impl Drop for SocketGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub fn daemon(mut session: Session, hotkey: Option<&str>) -> Result<(), Box<dyn Error>> {
    #[cfg(target_os = "macos")]
    let shortcut = hotkey.map(crate::hotkey::Shortcut::register).transpose()?;
    #[cfg(not(target_os = "macos"))]
    if hotkey.is_some() {
        return Err("global hotkeys are supported only on macOS".into());
    }
    let path = socket_path(true)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path.with_extension("lock"))?;
    // Prevent two daemons from racing to replace each other's socket.
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err("another cordmic daemon is running".into());
    }
    if let Ok(meta) = fs::symlink_metadata(&path) {
        if !meta.file_type().is_socket() || meta.uid() != unsafe { libc::geteuid() } {
            return Err("control socket path is occupied by an unexpected file".into());
        }
        // With the lock held, an existing socket is stale unless another daemon
        // predates the lock protocol. Do not displace a live listener.
        if UnixStream::connect(&path).is_ok() {
            return Err("another cordmic daemon is running".into());
        }
        fs::remove_file(&path)?;
    }
    session
        .subscribe_voice_settings()
        .map_err(|err| format!("subscribe to Discord voice settings: {err}"))?;
    let mut current =
        voice_state(&mut session).map_err(|err| format!("initial Discord voice state: {err}"))?;
    let listener = UnixListener::bind(&path)?;
    let _guard = SocketGuard(path.clone());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    println!("Daemon listening at {} (Ctrl-C to stop).", path.display());
    if let Some(spec) = hotkey {
        println!("Toggle hotkey: {spec}");
    }
    let mut watchers = Vec::new();
    listener
        .set_nonblocking(true)
        .map_err(|err| format!("make control listener nonblocking: {err}"))?;
    loop {
        if !session
            .is_connected()
            .map_err(|err| format!("check Discord connection: {err}"))?
        {
            return Err("Discord disconnected; daemon exiting".into());
        }
        // A dispatch may precede a GET reply. Re-read the actual state rather
        // than publishing possibly stale event payloads.
        if session
            .poll_voice_settings_update()
            .map_err(|err| format!("read Discord update: {err}"))?
        {
            let muted = voice_state(&mut session)
                .map_err(|err| format!("refresh Discord voice state: {err}"))?;
            publish(&mut current, muted, &mut watchers);
        }
        #[cfg(target_os = "macos")]
        if let Some(ref shortcut) = shortcut {
            shortcut
                .pump()
                .map_err(|err| format!("pump hotkey events: {err}"))?;
            if shortcut.pressed() {
                let muted = execute(&mut session, Action::Toggle)
                    .map_err(|err| format!("hotkey toggle: {err}"))?;
                publish(&mut current, muted, &mut watchers);
            }
        } else {
            std::thread::sleep(Duration::from_millis(50));
        }
        #[cfg(not(target_os = "macos"))]
        std::thread::sleep(Duration::from_millis(50));
        loop {
            match listener.accept() {
                Ok((stream, _)) => handle_client(&mut session, stream, &mut current, &mut watchers)
                    .map_err(|err| format!("handle control client: {err}"))?,
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => break,
                Err(err) => return Err(format!("accept control client: {err}").into()),
            }
        }
    }
}

fn publish(current: &mut bool, muted: bool, watchers: &mut Vec<UnixStream>) {
    if *current != muted {
        *current = muted;
        println!("Microphone: {}", if muted { "muted" } else { "unmuted" });
        // Nonblocking writes: an unresponsive subscriber must not stall Discord.
        watchers.retain_mut(|stream| {
            send(
                stream,
                &Reply {
                    muted: Some(muted),
                    error: None,
                },
            )
            .is_ok()
        });
    }
}

fn configure_client(stream: &UnixStream) -> bool {
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .is_ok()
        && stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .is_ok()
}

fn handle_client(
    session: &mut Session,
    mut stream: UnixStream,
    current: &mut bool,
    watchers: &mut Vec<UnixStream>,
) -> Result<(), Box<dyn Error>> {
    // On macOS, setsockopt(SO_RCVTIMEO) returns EINVAL when a peer has
    // connected and already closed (including the installer's readiness probe).
    // Dropping that client must not terminate the Discord daemon.
    if !configure_client(&stream) {
        return Ok(());
    }
    let action: Action = match read_line(&mut stream)
        .and_then(|line| serde_json::from_slice(&line).map_err(io::Error::other))
    {
        Ok(action) => action,
        Err(err) => {
            let _ = send(
                &mut stream,
                &Reply {
                    muted: None,
                    error: Some(format!("invalid request: {err}")),
                },
            );
            return Ok(());
        }
    };
    if action == Action::Watch {
        if watchers.len() >= 64 {
            let _ = send(
                &mut stream,
                &Reply {
                    muted: None,
                    error: Some("too many watchers".into()),
                },
            );
            return Ok(());
        }
        // A subscriber may close before receiving its initial frame.
        if send(
            &mut stream,
            &Reply {
                muted: Some(*current),
                error: None,
            },
        )
        .is_err()
        {
            return Ok(());
        }
        stream
            .set_nonblocking(true)
            .map_err(|err| format!("make watch stream nonblocking: {err}"))?;
        watchers.push(stream);
        return Ok(());
    }
    // Discord errors terminate the daemon rather than serving an outdated state.
    let result = execute(session, action);
    match result {
        Ok(muted) => {
            publish(current, muted, watchers);
            let _ = send(
                &mut stream,
                &Reply {
                    muted: Some(muted),
                    error: None,
                },
            );
        }
        Err(err) => {
            let _ = send(
                &mut stream,
                &Reply {
                    muted: None,
                    error: Some(err.to_string()),
                },
            );
            return Err(err);
        }
    }
    Ok(())
}

fn voice_state(session: &mut Session) -> Result<bool, Box<dyn Error>> {
    let settings = session.command("GET_VOICE_SETTINGS", json!({}), Duration::from_secs(5))?;
    settings["mute"]
        .as_bool()
        .ok_or_else(|| "Discord voice settings have no mute flag".into())
}

fn execute(session: &mut Session, action: Action) -> Result<bool, Box<dyn Error>> {
    let current = voice_state(session)?;
    let desired = match action {
        Action::Status => return Ok(current),
        Action::Mute => true,
        Action::Unmute => false,
        Action::Toggle => !current,
        Action::Watch => return Err("watch is not a voice command".into()),
    };
    if current == desired {
        return Ok(current);
    }
    session.command(
        "SET_VOICE_SETTINGS",
        json!({"mute": desired}),
        Duration::from_secs(5),
    )?;
    voice_state(session)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn action_wire_format() {
        for (action, wire) in [
            (Action::Status, "\"status\""),
            (Action::Mute, "\"mute\""),
            (Action::Unmute, "\"unmute\""),
            (Action::Toggle, "\"toggle\""),
            (Action::Watch, "\"watch\""),
        ] {
            assert_eq!(serde_json::to_string(&action).unwrap(), wire);
            assert_eq!(serde_json::from_str::<Action>(wire).unwrap(), action);
        }
        assert!(serde_json::from_str::<Action>("\"unknown\"").is_err());
    }

    #[test]
    fn closed_peer_does_not_crash_daemon() {
        let (stream, peer) = UnixStream::pair().unwrap();
        assert!(configure_client(&stream));
        drop(peer);
        #[cfg(target_os = "macos")]
        assert!(!configure_client(&stream));
    }

    #[test]
    fn watch_socket_can_become_nonblocking_after_timeouts() {
        let (stream, _peer) = UnixStream::pair().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream.set_nonblocking(true).unwrap();
    }

    #[test]
    fn watch_initial_state_and_changes() {
        let (mut client, server) = UnixStream::pair().unwrap();
        let mut watchers = vec![server];
        let mut current = false;
        send(
            &mut watchers[0],
            &Reply {
                muted: Some(current),
                error: None,
            },
        )
        .unwrap();
        assert!(!parse_reply(&read_line(&mut client).unwrap()).unwrap());
        publish(&mut current, false, &mut watchers);
        publish(&mut current, true, &mut watchers);
        assert!(parse_reply(&read_line(&mut client).unwrap()).unwrap());
        assert!(current);
        drop(client);
        publish(&mut current, false, &mut watchers);
        assert!(watchers.is_empty());
    }

    #[test]
    fn control_line_is_bounded() {
        let (mut writer, mut reader) = UnixStream::pair().unwrap();
        writer.write_all(b"\"toggle\"\n").unwrap();
        assert_eq!(read_line(&mut reader).unwrap(), b"\"toggle\"");
        writer.write_all(&vec![b'a'; 4096]).unwrap();
        assert_eq!(
            read_line(&mut reader).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }
}
