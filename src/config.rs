use serde::{Deserialize, Serialize};
use std::env;
use std::error::Error;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

pub const REDIRECT_URI: &str = "http://127.0.0.1/callback";

#[derive(Serialize, Deserialize)]
pub struct Config {
    pub client_id: String,
    pub redirect_uri: String,
}

fn path() -> Result<PathBuf, Box<dyn Error>> {
    let home = env::var_os("HOME").ok_or("HOME is not set")?;
    Ok(PathBuf::from(home).join("Library/Application Support/cordmic/config.json"))
}

pub fn load() -> Result<Config, Box<dyn Error>> {
    let config: Config = serde_json::from_slice(
        &fs::read(path()?)
            .map_err(|err| format!("could not read config (run `cordmic setup` first): {err}"))?,
    )?;
    validate_id(&config.client_id)?;
    Ok(config)
}

pub fn save(config: &Config) -> Result<(), Box<dyn Error>> {
    let path = path()?;
    fs::create_dir_all(path.parent().unwrap())?;
    // A new temporary file avoids exposing partially written config to another invocation.
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let result = (|| -> Result<(), Box<dyn Error>> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        file.write_all(&serde_json::to_vec_pretty(config)?)?;
        file.sync_all()?;
        fs::rename(&tmp, &path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

pub fn validate_id(id: &str) -> Result<(), Box<dyn Error>> {
    if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("Client ID must be a numeric Discord application ID".into());
    }
    Ok(())
}
