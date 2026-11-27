//! Starting Cordmic at login: one per-user LaunchAgent for the menu-bar app.
use std::env;
use std::error::Error;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

// The label dates from when the app was only the menu bar; kept so existing
// installs upgrade in place.
const APP_LABEL: &str = "local.cordmic.menubar";
// Cordmic 0.1 ran Discord in a separate daemon; the app does that work now.
const LEGACY_DAEMON_LABEL: &str = "local.cordmic.daemon";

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

// RunAtLoad starts Cordmic at login. KeepAlive restarts it after a crash but
// not after Quit, which exits successfully.
fn plist(label: &str, binary: &str, log: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key><string>{}</string>
    <key>ProgramArguments</key>
    <array><string>{}</string></array>
    <key>RunAtLoad</key><true/>
    <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
    <key>ThrottleInterval</key><integer>15</integer>
    <key>StandardOutPath</key><string>{}</string>
    <key>StandardErrorPath</key><string>{}</string>
</dict>
</plist>
"#,
        xml(label),
        xml(binary),
        xml(log),
        xml(log)
    )
}

fn domain() -> String {
    format!("gui/{}", crate::control::current_uid())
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

// Homebrew installs into a versioned keg (…/Cellar/cordmic/0.1.0/bin/cordmic)
// and deletes it on upgrade. Point LaunchAgents at the keg's stable
// …/opt/cordmic symlink instead, when it resolves to the same file.
fn stable_path(binary: &Path) -> PathBuf {
    homebrew_opt_path(binary)
        .filter(|opt| opt.canonicalize().ok().as_deref() == Some(binary))
        .unwrap_or_else(|| binary.to_path_buf())
}

fn homebrew_opt_path(binary: &Path) -> Option<PathBuf> {
    let parts: Vec<_> = binary.components().collect();
    let cellar = parts
        .iter()
        .rposition(|part| part.as_os_str() == "Cellar")?;
    let name = parts.get(cellar + 1)?;
    // Need at least the version directory and one path inside the keg.
    if parts.len() < cellar + 4 {
        return None;
    }
    let mut opt: PathBuf = parts[..cellar].iter().collect();
    opt.push("opt");
    opt.push(name);
    opt.extend(&parts[cellar + 3..]);
    Some(opt)
}

fn loaded(label: &str) -> bool {
    Command::new("launchctl")
        .args(["print", &format!("{}/{label}", domain())])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn check_label(path: &Path, label: &str) -> Result<(), Box<dyn Error>> {
    let content = fs::read_to_string(path)?;
    if !content.contains(&format!("<string>{label}</string>")) {
        return Err(format!(
            "{} does not contain the expected cordmic label",
            path.display()
        )
        .into());
    }
    Ok(())
}

// The menu-bar app's executable, by a path that survives upgrades.
fn app_executable() -> Result<PathBuf, Box<dyn Error>> {
    let app = stable_path(&env::current_exe()?.canonicalize()?).with_file_name("cordmic-menubar");
    if !app.is_file() {
        return Err(format!("{} is missing; build both binaries first", app.display()).into());
    }
    Ok(app)
}

/// Start Cordmic at login, and now if it is not running. Safe to repeat.
pub fn install() -> Result<(), Box<dyn Error>> {
    remove_legacy_daemon()?;
    let app = app_executable()?;
    let log = crate::control::private_directory(true)?.join("cordmic.log");
    let path = plist_path(APP_LABEL)?;
    let text = plist(APP_LABEL, &app.to_string_lossy(), &log.to_string_lossy());
    let changed = fs::read_to_string(&path).ok().as_deref() != Some(text.as_str());
    if changed {
        if path.exists() {
            check_label(&path, APP_LABEL)?;
        }
        fs::create_dir_all(path.parent().ok_or("invalid LaunchAgents directory")?)?;
        // Replace atomically: launchd may read the file at any time.
        let tmp = path.with_extension(format!("plist.{}.tmp", std::process::id()));
        write_plist(&tmp, &text)?;
        if let Err(err) = fs::rename(&tmp, &path) {
            let _ = fs::remove_file(&tmp);
            return Err(err.into());
        }
        println!("Installed {APP_LABEL} ({})", path.display());
    }
    let path = path.to_str().ok_or("LaunchAgent path is not UTF-8")?;
    let target = format!("{}/{APP_LABEL}", domain());
    if !loaded(APP_LABEL) {
        // Starts Cordmic. If a copy already runs (opened from Finder), it keeps
        // the control socket and the new one quits at once.
        launchctl(&["bootstrap", &domain(), path])?;
    } else if !crate::control::running() {
        if changed {
            bootout(APP_LABEL)?;
            launchctl(&["bootstrap", &domain(), path])?;
        } else {
            launchctl(&["kickstart", &target])?;
        }
    }
    println!("Cordmic starts at login. Log: {}", log.display());
    Ok(())
}

/// Whether Cordmic starts at login.
pub fn starts_at_login() -> bool {
    plist_path(APP_LABEL).is_ok_and(|path| path.exists())
}

/// Stop starting Cordmic at login, from the running app. Removes the agent's
/// file but leaves it loaded: unloading would stop this process. It is gone
/// from the next login; `install` brings it back.
pub fn stop_starting_at_login() -> Result<(), Box<dyn Error>> {
    let path = plist_path(APP_LABEL)?;
    if path.exists() {
        check_label(&path, APP_LABEL)?;
        fs::remove_file(&path)?;
    }
    Ok(())
}

/// Remove Cordmic 0.1's separate daemon agent. Returns whether it existed.
pub fn remove_legacy_daemon() -> Result<bool, Box<dyn Error>> {
    let path = plist_path(LEGACY_DAEMON_LABEL)?;
    let had_file = path.exists();
    if had_file {
        check_label(&path, LEGACY_DAEMON_LABEL)?;
        // Delete first: launchd must not find it again if bootout stops us.
        fs::remove_file(&path)?;
    }
    let was_loaded = loaded(LEGACY_DAEMON_LABEL);
    if was_loaded {
        bootout(LEGACY_DAEMON_LABEL)?;
    }
    if had_file || was_loaded {
        println!("Removed {LEGACY_DAEMON_LABEL}: the app now connects to Discord itself.");
    }
    Ok(had_file || was_loaded)
}

/// Stop starting Cordmic at login, and stop it if launchd started it.
pub fn uninstall() -> Result<(), Box<dyn Error>> {
    let mut removed = remove_legacy_daemon()?;
    let path = plist_path(APP_LABEL)?;
    if path.exists() {
        check_label(&path, APP_LABEL)?;
        bootout(APP_LABEL)?;
        fs::remove_file(&path)?;
        println!("Removed {APP_LABEL}");
        removed = true;
    }
    if !removed {
        return Err("Cordmic does not start at login".into());
    }
    if crate::control::running() {
        println!("Cordmic is still running; quit it from its menu.");
    }
    Ok(())
}

/// Whether this executable runs from inside a Cordmic.app bundle, such as the
/// installed app or the Homebrew formula's app, rather than a development build.
pub fn running_from_app() -> bool {
    env::current_exe()
        .and_then(|exe| exe.canonicalize())
        .is_ok_and(|exe| in_app_bundle(&exe))
}

fn in_app_bundle(exe: &Path) -> bool {
    let macos = exe.parent();
    let contents = macos.and_then(Path::parent);
    let app = contents.and_then(Path::parent);
    macos
        .and_then(Path::file_name)
        .is_some_and(|name| name == "MacOS")
        && contents
            .and_then(Path::file_name)
            .is_some_and(|name| name == "Contents")
        && app
            .and_then(Path::extension)
            .is_some_and(|ext| ext == "app")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn homebrew_keg_maps_to_opt_path() {
        assert_eq!(
            homebrew_opt_path(Path::new("/opt/homebrew/Cellar/cordmic/0.1.0/bin/cordmic")),
            Some(PathBuf::from("/opt/homebrew/opt/cordmic/bin/cordmic"))
        );
        assert_eq!(
            homebrew_opt_path(Path::new(
                "/usr/local/Cellar/cordmic/HEAD-9ec5ae3/bin/cordmic"
            )),
            Some(PathBuf::from("/usr/local/opt/cordmic/bin/cordmic"))
        );
        assert_eq!(
            homebrew_opt_path(Path::new(
                "/Users/me/Applications/Cordmic.app/Contents/MacOS/cordmic"
            )),
            None
        );
        assert_eq!(
            homebrew_opt_path(Path::new("/opt/homebrew/Cellar/cordmic/0.1.0")),
            None
        );
        // Without a matching opt symlink, keep the real path.
        let keg = Path::new("/nonexistent/Cellar/cordmic/0.1.0/bin/cordmic");
        assert_eq!(stable_path(keg), keg);
    }

    #[test]
    fn detects_app_bundle_executables() {
        assert!(in_app_bundle(Path::new(
            "/opt/homebrew/Cellar/cordmic/0.1.0/Cordmic.app/Contents/MacOS/cordmic"
        )));
        assert!(!in_app_bundle(Path::new(
            "/Users/me/src/cordmic/target/release/cordmic"
        )));
        assert!(!in_app_bundle(Path::new("/opt/homebrew/bin/cordmic")));
    }

    #[test]
    fn plist_escapes_arguments() {
        let text = plist("local.test", "/tmp/a&b<'c", "/tmp/<log>");
        assert!(text.contains("<string>/tmp/a&amp;b&lt;&apos;c</string>"));
        assert!(text.contains("/tmp/&lt;log&gt;"));
        assert!(
            text.contains("<key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>")
        );
    }
}
