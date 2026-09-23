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

pub fn client(action: Action) -> Result<bool, Box<dyn Error>> {
    let path = socket_path(false)
        .map_err(|err| format!("daemon unavailable: {err} (run `cordmic daemon`)"))?;
    let mut stream = UnixStream::connect(path)
        .map_err(|err| format!("daemon unavailable: {err} (run `cordmic daemon`)"))?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    send(&mut stream, &action)?;
    let line = read_line(&mut stream)?;
    let reply: Reply = serde_json::from_slice(&line)?;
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
    let listener = UnixListener::bind(&path)?;
    let _guard = SocketGuard(path.clone());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    println!("Daemon listening at {} (Ctrl-C to stop).", path.display());
    if let Some(spec) = hotkey {
        println!("Toggle hotkey: {spec}");
    }
    listener.set_nonblocking(true)?;
    loop {
        if !session.is_connected()? {
            return Err("Discord disconnected; daemon exiting".into());
        }
        #[cfg(target_os = "macos")]
        if let Some(ref shortcut) = shortcut {
            shortcut.pump()?;
            if shortcut.pressed() {
                let muted = execute(&mut session, Action::Toggle)?;
                println!("Microphone: {}", if muted { "muted" } else { "unmuted" });
            }
        } else {
            std::thread::sleep(Duration::from_millis(50));
        }
        #[cfg(not(target_os = "macos"))]
        std::thread::sleep(Duration::from_millis(50));
        loop {
            match listener.accept() {
                Ok((stream, _)) => handle_client(&mut session, stream)?,
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => break,
                Err(err) => return Err(err.into()),
            }
        }
    }
}

fn handle_client(session: &mut Session, mut stream: UnixStream) -> Result<(), Box<dyn Error>> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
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
    // Discord errors terminate the daemon rather than serving an outdated state.
    let result = execute(session, action);
    match result {
        Ok(muted) => {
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

fn execute(session: &mut Session, action: Action) -> Result<bool, Box<dyn Error>> {
    let settings = session.command("GET_VOICE_SETTINGS", json!({}), Duration::from_secs(5))?;
    let current = settings["mute"]
        .as_bool()
        .ok_or("Discord voice settings have no mute flag")?;
    let desired = match action {
        Action::Status => return Ok(current),
        Action::Mute => true,
        Action::Unmute => false,
        Action::Toggle => !current,
    };
    if current == desired {
        return Ok(current);
    }
    session.command(
        "SET_VOICE_SETTINGS",
        json!({"mute": desired}),
        Duration::from_secs(5),
    )?;
    let settings = session.command("GET_VOICE_SETTINGS", json!({}), Duration::from_secs(5))?;
    settings["mute"]
        .as_bool()
        .ok_or_else(|| "Discord voice settings have no mute flag".into())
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
        ] {
            assert_eq!(serde_json::to_string(&action).unwrap(), wire);
            assert_eq!(serde_json::from_str::<Action>(wire).unwrap(), action);
        }
        assert!(serde_json::from_str::<Action>("\"unknown\"").is_err());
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
