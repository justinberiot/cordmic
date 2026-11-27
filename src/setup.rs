//! Connecting to Discord with saved credentials, and the first-run setup that
//! creates them. The menu-bar app runs both: setup from its window, the
//! authenticated connection from the engine thread.
use crate::config::{self, Config};
use crate::session::Session;
use crate::{auth, ipc};
use serde_json::json;
use std::error::Error;
use std::io;
use std::thread;
use std::time::Duration;

/// Connect and authenticate with the saved config and Keychain tokens,
/// refreshing the access token once if Discord rejects it.
pub fn connect_saved() -> Result<Session, Box<dyn Error>> {
    let config = config::load()?;
    // Reach Discord before touching Keychain, so retries while Discord is
    // closed never read credentials.
    let mut session = Session::connect(&config.client_id)?;
    let mut tokens = auth::load_tokens(&config.client_id)?;
    let authentication = authenticate(&mut session, &tokens.access_token);
    if let Err(err) = authentication {
        if !err.to_string().starts_with("Discord rejected AUTHENTICATE") {
            return Err(err);
        }
        tokens = auth::refresh(&config, &tokens)
            .map_err(|_| "could not refresh OAuth token; click Authorize in Cordmic Settings")?;
        auth::store_tokens(&config.client_id, &tokens)?;
        authenticate(&mut session, &tokens.access_token)?;
    }
    Ok(session)
}

fn authenticate(session: &mut Session, access_token: &str) -> Result<(), Box<dyn Error>> {
    session.command(
        "AUTHENTICATE",
        json!({"access_token": access_token}),
        Duration::from_secs(5),
    )?;
    Ok(())
}

/// Return once Discord Desktop accepts connections, calling `on_wait` first
/// if it does not yet.
pub fn wait_for_discord(on_wait: impl FnOnce()) {
    if ipc::connect().is_ok() {
        return;
    }
    on_wait();
    while ipc::connect().is_err() {
        thread::sleep(Duration::from_secs(2));
    }
}

/// Handshake with Discord as the application `id`, which checks the ID.
pub fn connect_as(id: &str) -> Result<Session, Box<dyn Error>> {
    config::validate_id(id)?;
    Session::connect(id)
        .map_err(|err| format!("Discord did not accept this Application ID ({err})").into())
}

/// Ask the user to approve Cordmic in Discord, exchange the code for tokens,
/// then save the config and the Keychain items. Returns the saved config and
/// whether the microphone is muted.
pub fn authorize(
    session: &mut Session,
    id: &str,
    secret: &str,
) -> Result<(Config, bool), Box<dyn Error>> {
    // Switching Discord applications keeps the other settings.
    let config = match config::load() {
        Ok(existing) => Config {
            client_id: id.to_owned(),
            ..existing
        },
        Err(_) => Config {
            client_id: id.to_owned(),
            shortcut: Some(config::DEFAULT_SHORTCUT.into()),
            mute_while_dictating: false,
        },
    };
    let data = session
        .command(
            "AUTHORIZE",
            json!({"client_id": id, "scopes": ["rpc", "rpc.voice.read", "rpc.voice.write"]}),
            Duration::from_secs(120),
        )
        .map_err(
            |err| match err.downcast_ref::<io::Error>().map(io::Error::kind) {
                Some(io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                    "timed out waiting for approval in Discord".to_string()
                }
                _ => err.to_string(),
            },
        )?;
    let code = data["code"]
        .as_str()
        .ok_or("AUTHORIZE response has no code")?;
    let tokens = auth::exchange_code(&config, secret, code)?;
    authenticate(session, &tokens.access_token)?;
    let settings = session.command("GET_VOICE_SETTINGS", json!({}), Duration::from_secs(5))?;
    let muted = settings["mute"]
        .as_bool()
        .ok_or("Discord voice settings have no mute flag")?;
    auth::store_secret(id, secret)?;
    auth::store_tokens(id, &tokens)?;
    config::save(&config)?;
    Ok((config, muted))
}
