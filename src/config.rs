use serde::{Deserialize, Serialize};
use std::env;
use std::error::Error;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

pub const REDIRECT_URI: &str = "http://127.0.0.1/callback";
pub const DEFAULT_SHORTCUT: &str = "Ctrl+Alt+M";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub client_id: String,
    pub shortcut: Option<String>,
    /// Mute Discord while Hex dictates (`dictation.rs`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mute_while_dictating: bool,
}

pub fn path() -> Result<PathBuf, Box<dyn Error>> {
    if let Some(dir) = env::var_os("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(dir).join("cordmic/config.toml"));
    }
    let home = env::var_os("HOME").ok_or("HOME is not set")?;
    Ok(PathBuf::from(home).join(".config/cordmic/config.toml"))
}

pub fn load() -> Result<Config, Box<dyn Error>> {
    let config: Config = toml::from_str(
        &fs::read_to_string(path()?)
            .map_err(|err| format!("Cordmic is not set up (open Cordmic.app): {err}"))?,
    )?;
    validate_id(&config.client_id)?;
    if let Some(ref shortcut) = config.shortcut {
        crate::shortcut::Chord::parse(shortcut)
            .map_err(|why| format!("shortcut {shortcut:?} in config.toml: {why}"))?;
    }
    Ok(config)
}

pub fn save(config: &Config) -> Result<(), Box<dyn Error>> {
    let path = path()?;
    fs::create_dir_all(path.parent().ok_or("config path has no parent directory")?)?;
    // A new temporary file avoids exposing partially written config to another invocation.
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let result = (|| -> Result<(), Box<dyn Error>> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        file.write_all(toml::to_string_pretty(config)?.as_bytes())?;
        file.sync_all()?;
        fs::rename(&tmp, &path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

/// Turn muting Discord while Hex dictates on or off.
pub fn set_mute_while_dictating(on: bool) -> Result<(), Box<dyn Error>> {
    let mut config = load()?;
    config.mute_while_dictating = on;
    save(&config)
}

/// Save a new shortcut (None: no shortcut) in the existing config.
pub fn set_shortcut(shortcut: Option<String>) -> Result<(), Box<dyn Error>> {
    let mut config = load()?;
    config.shortcut = shortcut;
    save(&config)
}

pub fn validate_id(id: &str) -> Result<(), Box<dyn Error>> {
    if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("Client ID must be a numeric Discord application ID".into());
    }
    Ok(())
}
