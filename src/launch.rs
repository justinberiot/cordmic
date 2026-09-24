//! Per-user launchd integration for the Discord daemon and native menu-bar UI.
use std::env;
use std::error::Error;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

const DAEMON_LABEL: &str = "local.cordmic.daemon";
const MENUBAR_LABEL: &str = "local.cordmic.menubar";

fn plist_path(label: &str) -> Result<PathBuf, Box<dyn Error>> {
    let home = env::var_os("HOME").ok_or("HOME is not set")?;
    Ok(PathBuf::from(home)
        .join("Library/LaunchAgents")
        .join(format!("{label}.plist")))
}

fn xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn plist(label: &str, binary: &str, args: &[&str], log: &str, keep_alive: bool) -> String {
    let args = args
        .iter()
        .map(|arg| format!("<string>{}</string>", xml(arg)))
        .collect::<String>();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key><string>{}</string>
    <key>ProgramArguments</key>
    <array><string>{}</string>{args}</array>
    <key>RunAtLoad</key><true/>
    <key>KeepAlive</key><{}/>
    <key>ThrottleInterval</key><integer>15</integer>
    <key>StandardOutPath</key><string>{}</string>
    <key>StandardErrorPath</key><string>{}</string>
</dict>
</plist>
"#,
        xml(label),
        xml(binary),
        if keep_alive { "true" } else { "false" },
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

fn bootout(label: &str) -> Result<(), Box<dyn Error>> {
    let target = format!("{}/{}", domain(), label);
    let output = Command::new("launchctl")
        .args(["bootout", &target])
        .output()?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    // A user can quit the non-KeepAlive menu process before uninstalling.
    if stderr.contains("No such process") || stderr.contains("Could not find specified service") {
        return Ok(());
    }
    Err(format!("launchctl bootout failed: {}", stderr.trim()).into())
}

fn write_plist(path: &Path, text: &str) -> Result<(), Box<dyn Error>> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    if let Err(err) = file
        .write_all(text.as_bytes())
        .and_then(|_| file.sync_all())
    {
        let _ = fs::remove_file(path);
        return Err(err.into());
    }
    Ok(())
}

pub fn install() -> Result<(), Box<dyn Error>> {
    let binary = env::current_exe()?.canonicalize()?;
    let menubar = binary.with_file_name("cordmic-menubar");
    if !menubar.is_file() {
        return Err(format!(
            "{} is missing; build both cordmic binaries before installing",
            menubar.display()
        )
        .into());
    }
    let dir = crate::control::private_directory(true)?;
    let daemon_path = plist_path(DAEMON_LABEL)?;
    let menubar_path = plist_path(MENUBAR_LABEL)?;
    for path in [&daemon_path, &menubar_path] {
        if path.exists() {
            return Err(format!("{} already exists; uninstall first", path.display()).into());
        }
    }

    // Resolve credentials interactively before launchd starts the daemon.
    let config = crate::config::load()?;
    let _tokens = crate::auth::load_tokens(&config.client_id)?;
    fs::create_dir_all(
        daemon_path
            .parent()
            .ok_or("invalid LaunchAgents directory")?,
    )?;
    let daemon_log = dir.join("daemon.log");
    let menubar_log = dir.join("menubar.log");
    write_plist(
        &daemon_path,
        &plist(
            DAEMON_LABEL,
            &binary.to_string_lossy(),
            &["daemon"],
            &daemon_log.to_string_lossy(),
            true,
        ),
    )?;
    if let Err(err) = write_plist(
        &menubar_path,
        &plist(
            MENUBAR_LABEL,
            &menubar.to_string_lossy(),
            &[],
            &menubar_log.to_string_lossy(),
            false,
        ),
    ) {
        let _ = fs::remove_file(&daemon_path);
        return Err(err);
    }

    let daemon_path_str = daemon_path
        .to_str()
        .ok_or("LaunchAgent path is not UTF-8")?;
    let menubar_path_str = menubar_path
        .to_str()
        .ok_or("LaunchAgent path is not UTF-8")?;
    if let Err(err) = launchctl(&["bootstrap", &domain(), daemon_path_str]) {
        let _ = fs::remove_file(&daemon_path);
        let _ = fs::remove_file(&menubar_path);
        return Err(err);
    }
    if let Err(err) = launchctl(&["bootstrap", &domain(), menubar_path_str]) {
        let _ = bootout(DAEMON_LABEL);
        let _ = fs::remove_file(&daemon_path);
        let _ = fs::remove_file(&menubar_path);
        return Err(err);
    }

    println!("Installed {DAEMON_LABEL} ({})", daemon_path.display());
    println!("Installed {MENUBAR_LABEL} ({})", menubar_path.display());
    println!(
        "Logs: {} and {}",
        daemon_log.display(),
        menubar_log.display()
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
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
    let mut removed = false;
    for label in [MENUBAR_LABEL, DAEMON_LABEL] {
        let path = plist_path(label)?;
        if !path.exists() {
            continue;
        }
        let content = fs::read_to_string(&path)?;
        if !content.contains(&format!("<string>{label}</string>")) {
            return Err(format!(
                "{} does not contain the expected cordmic label",
                path.display()
            )
            .into());
        }
        bootout(label)?;
        fs::remove_file(&path)?;
        println!("Removed {label}");
        removed = true;
    }
    if !removed {
        return Err("cordmic LaunchAgents are not installed".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plist_escapes_arguments() {
        let text = plist(
            "local.test",
            "/tmp/a&b",
            &["daemon", "a<'b"],
            "/tmp/<log>",
            true,
        );
        assert!(text.contains("/tmp/a&amp;b"));
        assert!(text.contains("a&lt;&apos;b"));
        assert!(text.contains("/tmp/&lt;log&gt;"));
        assert!(text.contains("<key>KeepAlive</key><true/>"));
    }
}
