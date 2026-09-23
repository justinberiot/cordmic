use std::env;
use std::fs;
use std::io;
use std::os::unix::fs::FileTypeExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

pub fn connect() -> Result<(UnixStream, PathBuf), String> {
    let mut dirs = Vec::new();
    for key in ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"] {
        if let Some(dir) = env::var_os(key).filter(|value| !value.is_empty()) {
            let path = PathBuf::from(dir);
            if !dirs.contains(&path) {
                dirs.push(path);
            }
        }
    }
    let fallback = PathBuf::from("/tmp");
    if !dirs.contains(&fallback) {
        dirs.push(fallback);
    }

    let mut found = false;
    let mut failures = Vec::new();
    for dir in dirs {
        for index in 0..10 {
            let path = dir.join(format!("discord-ipc-{index}"));
            match fs::symlink_metadata(&path) {
                Ok(meta) if meta.file_type().is_socket() => {
                    found = true;
                    match UnixStream::connect(&path) {
                        Ok(stream) => return Ok((stream, path)),
                        Err(err) => failures.push(format!("{}: {err}", path.display())),
                    }
                }
                Ok(_) => continue,
                Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
                Err(err) => failures.push(format!("{}: {err}", path.display())),
            }
        }
    }
    if found || !failures.is_empty() {
        Err(format!(
            "could not connect to a Discord IPC socket:\n  {}",
            failures.join("\n  ")
        ))
    } else {
        Err("no Discord IPC socket found (discord-ipc-0 through discord-ipc-9); is Discord running?".into())
    }
}
