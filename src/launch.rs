//! Minimal per-user launchd integration. launchd owns restarts; the daemon
//! stays a single-session foreground process and exits when Discord drops.
use std::env;
use std::error::Error;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

const LABEL: &str = "local.cordmic.daemon";

fn plist_path() -> Result<PathBuf, Box<dyn Error>> {
    let home = env::var_os("HOME").ok_or("HOME is not set")?;
    Ok(PathBuf::from(home)
        .join("Library/LaunchAgents")
        .join(format!("{LABEL}.plist")))
}

fn xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn plist(binary: &str, log: &str, hotkey: Option<&str>) -> String {
    let args = match hotkey {
        Some(spec) => format!(
            "<string>--hotkey</string>\n    <string>{}</string>",
            xml(spec)
        ),
        None => String::new(),
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key><string>{LABEL}</string>
    <key>ProgramArguments</key>
    <array><string>{}</string><string>daemon</string>{args}</array>
    <key>RunAtLoad</key><true/>
    <key>KeepAlive</key><true/>
    <key>ThrottleInterval</key><integer>15</integer>
    <key>StandardOutPath</key><string>{}</string>
    <key>StandardErrorPath</key><string>{}</string>
</dict>
</plist>
"#,
        xml(binary),
        xml(log),
        xml(log)
    )
}

fn domain() -> String {
    format!("gui/{}", unsafe { libc::geteuid() })
}

fn launchctl(args: &[&str]) -> Result<(), Box<dyn Error>> {
    let output = Command::new("launchctl").args(args).output()?;
    if !output.status.success() {
        return Err(format!(
            "launchctl {} failed: {}",
            args[0],
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into());
    }
    Ok(())
}

pub fn install(hotkey: Option<&str>) -> Result<(), Box<dyn Error>> {
    let binary = env::current_exe()?.canonicalize()?;
    let dir = crate::control::private_directory(true)?;
    let path = plist_path()?;
    // Resolve credentials in the interactive installer, before launchd starts
    // the daemon. macOS can display a native Keychain approval dialog here.
    if path.exists() {
        return Err(format!("{} already exists; uninstall first", path.display()).into());
    }
    let config = crate::config::load()?;
    let _tokens = crate::auth::load_tokens(&config.client_id)?;
    fs::create_dir_all(path.parent().ok_or("invalid LaunchAgents path")?)?;
    let text = plist(
        &binary.to_string_lossy(),
        &dir.join("daemon.log").to_string_lossy(),
        hotkey,
    );
    // Refuse to overwrite an existing agent; remove it explicitly first.
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)?;
    if let Err(err) = file
        .write_all(text.as_bytes())
        .and_then(|_| file.sync_all())
    {
        let _ = fs::remove_file(&path);
        return Err(err.into());
    }
    drop(file);
    let path_str = path.to_str().ok_or("LaunchAgents path is not UTF-8")?;
    if let Err(err) = launchctl(&["bootstrap", &domain(), path_str]) {
        let _ = fs::remove_file(&path);
        return Err(err);
    }
    println!("Installed {LABEL} ({})", path.display());
    println!("Logs: {}", dir.join("daemon.log").display());
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        // A completed status request proves the daemon is serving clients.
        // Connecting and immediately closing can itself upset macOS socket
        // timeout setup on the accepted stream.
        if crate::control::client(crate::control::Action::Status).is_ok() {
            println!("Daemon ready.");
            break;
        }
        if Instant::now() >= deadline {
            println!(
                "Daemon not ready yet; launchd will retry. Check the log if Discord is running."
            );
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

pub fn uninstall() -> Result<(), Box<dyn Error>> {
    let path = plist_path()?;
    // Never boot out or delete a plist that isn't ours.
    let content = fs::read_to_string(&path)?;
    if !content.contains(&format!("<string>{LABEL}</string>")) {
        return Err("LaunchAgent file does not contain the cordmic label".into());
    }
    launchctl(&["bootout", &format!("{}/{}", domain(), LABEL)])?;
    fs::remove_file(&path)?;
    println!("Removed {LABEL}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plist_escapes_arguments() {
        let text = plist("/tmp/a&b", "/tmp/<log>", Some("Cmd+Alt+'M'"));
        assert!(text.contains("/tmp/a&amp;b"));
        assert!(text.contains("/tmp/&lt;log&gt;"));
        assert!(text.contains("Cmd+Alt+&apos;M&apos;"));
        assert!(text.contains("<key>KeepAlive</key><true/>"));
    }
}
