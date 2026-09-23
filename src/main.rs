mod auth;
mod config;
mod control;
#[cfg(target_os = "macos")]
mod hotkey;
mod ipc;
#[cfg(target_os = "macos")]
mod launch;
mod rpc;
mod session;

use serde_json::json;
use std::env;
use std::error::Error;
use std::io;
use std::time::Duration;

fn usage() -> &'static str {
    "Usage: cordmic doctor [--client-id ID]\n       cordmic setup [--client-id ID]\n       cordmic status\n       cordmic watch\n       cordmic daemon [--hotkey Ctrl+Alt+M]\n       cordmic launch install [--hotkey Ctrl+Alt+M]\n       cordmic launch uninstall\n       cordmic mute|unmute|toggle\nSet DISCORD_CLIENT_ID instead of --client-id if preferred."
}

fn client_id(args: impl Iterator<Item = String>) -> Result<String, String> {
    let mut args = args;
    let mut id = None;
    while let Some(arg) = args.next() {
        if arg != "--client-id" || id.is_some() {
            return Err(usage().into());
        }
        id = Some(
            args.next()
                .ok_or_else(|| "--client-id requires an ID".to_string())?,
        );
    }
    let id = id
        .or_else(|| env::var("DISCORD_CLIENT_ID").ok())
        .ok_or_else(|| format!("missing Client ID\n{}", usage()))?;
    config::validate_id(&id).map_err(|err| err.to_string())?;
    Ok(id)
}

fn doctor(id: &str) -> Result<(), Box<dyn Error>> {
    let (mut stream, path) = ipc::connect()?;
    println!("Socket: connected ({})", path.display());
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;

    rpc::write_message(
        &mut stream,
        rpc::HANDSHAKE,
        &json!({"v": 1, "client_id": id}),
    )?;
    println!("Handshake: sent");
    let response = rpc::read_message(&mut stream).map_err(|err| {
        if err.kind() == io::ErrorKind::WouldBlock || err.kind() == io::ErrorKind::TimedOut {
            "timed out waiting for Discord handshake response".to_string()
        } else {
            format!("could not read Discord handshake response: {err}")
        }
    })?;
    if response.opcode == rpc::FRAME
        && response.body.get("evt").and_then(|evt| evt.as_str()) == Some("READY")
    {
        println!("Handshake: READY");
        return Ok(());
    }
    let event = response
        .body
        .get("evt")
        .and_then(|value| value.as_str())
        .unwrap_or("none");
    let message = response
        .body
        .pointer("/data/message")
        .or_else(|| response.body.get("message"))
        .and_then(|value| value.as_str())
        .unwrap_or("no detail");
    let kind = if response.opcode == rpc::CLOSE {
        "CLOSE"
    } else {
        "unexpected frame"
    };
    Err(format!(
        "handshake failed: {kind} (opcode {}, event {event}): {message}",
        response.opcode
    )
    .into())
}

fn setup(id: &str) -> Result<(), Box<dyn Error>> {
    let config = config::Config {
        client_id: id.to_owned(),
        redirect_uri: config::REDIRECT_URI.into(),
    };
    println!("Enter the Client Secret for this application (input hidden):");
    let secret = rpassword::read_password()?;
    if secret.is_empty() {
        return Err("Client Secret cannot be empty".into());
    }
    let mut session = session::Session::connect(id)?;
    println!("Approve the Discord authorization prompt (rpc, rpc.voice.read, rpc.voice.write).");
    let data = session.command(
        "AUTHORIZE",
        json!({"client_id": id, "scopes": ["rpc", "rpc.voice.read", "rpc.voice.write"]}),
        Duration::from_secs(120),
    )?;
    let code = data["code"]
        .as_str()
        .ok_or("AUTHORIZE response has no code")?;
    let tokens = auth::exchange_code(&config, &secret, code)?;
    session.command(
        "AUTHENTICATE",
        json!({"access_token": tokens.access_token}),
        Duration::from_secs(5),
    )?;
    let settings = session.command("GET_VOICE_SETTINGS", json!({}), Duration::from_secs(5))?;
    let muted = mute_state(&settings)?;
    auth::store_secret(id, &secret)?;
    auth::store_tokens(id, &tokens)?;
    config::save(&config)?;
    println!(
        "Setup complete. Client ID and redirect URI saved in config; secret and tokens saved in Keychain."
    );
    println!("Microphone: {}", if muted { "muted" } else { "unmuted" });
    Ok(())
}

fn mute_state(settings: &serde_json::Value) -> Result<bool, Box<dyn Error>> {
    Ok(settings["mute"]
        .as_bool()
        .ok_or("Discord voice settings have no mute flag")?)
}

fn authenticated_session() -> Result<session::Session, Box<dyn Error>> {
    let config = config::load()?;
    // When launchd starts before Discord, avoid touching Keychain on each retry.
    let mut session = session::Session::connect(&config.client_id)?;
    let mut tokens = auth::load_tokens(&config.client_id)?;
    let authentication = session.command(
        "AUTHENTICATE",
        json!({"access_token": tokens.access_token}),
        Duration::from_secs(5),
    );
    if let Err(err) = authentication {
        if !err.to_string().starts_with("Discord rejected AUTHENTICATE") {
            return Err(err);
        }
        tokens = auth::refresh(&config, &tokens)
            .map_err(|_| "could not refresh OAuth token; run `cordmic setup` again")?;
        auth::store_tokens(&config.client_id, &tokens)?;
        session.command(
            "AUTHENTICATE",
            json!({"access_token": tokens.access_token}),
            Duration::from_secs(5),
        )?;
    }
    Ok(session)
}

fn watch() -> Result<(), Box<dyn Error>> {
    let mut session = authenticated_session()?;
    session.subscribe_voice_settings()?;
    let settings = session.command("GET_VOICE_SETTINGS", json!({}), Duration::from_secs(5))?;
    let mut muted = mute_state(&settings)?;
    println!("Microphone: {}", if muted { "muted" } else { "unmuted" });
    println!("Watching Discord voice settings (Ctrl-C to stop).");
    loop {
        let settings = session.next_voice_settings_update()?;
        let current = mute_state(&settings)?;
        if current != muted {
            muted = current;
            println!("Microphone: {}", if muted { "muted" } else { "unmuted" });
        }
    }
}

fn print_control(action: control::Action) -> Result<(), Box<dyn Error>> {
    let muted = control::client(action)?;
    println!("Microphone: {}", if muted { "muted" } else { "unmuted" });
    Ok(())
}

fn run() -> Result<(), Box<dyn Error>> {
    let mut args = env::args().skip(1);
    match args.next().as_deref() {
        Some("doctor") => doctor(&client_id(args)?),
        Some("setup") => setup(&client_id(args)?),
        Some("status") if args.next().is_none() => print_control(control::Action::Status),
        Some("mute") if args.next().is_none() => print_control(control::Action::Mute),
        Some("unmute") if args.next().is_none() => print_control(control::Action::Unmute),
        Some("toggle") if args.next().is_none() => print_control(control::Action::Toggle),
        Some("daemon") => {
            let hotkey = match args.next().as_deref() {
                None => None,
                Some("--hotkey") => Some(args.next().ok_or("--hotkey requires a shortcut")?),
                _ => return Err(usage().into()),
            };
            if args.next().is_some() {
                return Err(usage().into());
            }
            // Validate before connecting or prompting for Keychain access.
            #[cfg(target_os = "macos")]
            if let Some(ref spec) = hotkey {
                hotkey::parse(spec)?;
            }
            control::daemon(authenticated_session()?, hotkey.as_deref())
        }
        #[cfg(target_os = "macos")]
        Some("launch") => match args.next().as_deref() {
            Some("install") => {
                let hotkey = match args.next().as_deref() {
                    None => None,
                    Some("--hotkey") => Some(args.next().ok_or("--hotkey requires a shortcut")?),
                    _ => return Err(usage().into()),
                };
                if args.next().is_some() {
                    return Err(usage().into());
                }
                if let Some(ref spec) = hotkey {
                    hotkey::parse(spec)?;
                }
                launch::install(hotkey.as_deref())
            }
            Some("uninstall") if args.next().is_none() => launch::uninstall(),
            _ => Err(usage().into()),
        },
        Some("watch") if args.next().is_none() => watch(),
        _ => Err(usage().into()),
    }
}

fn main() {
    if let Err(err) = run() {
        eprintln!("Error: {err}");
        std::process::exit(1);
    }
}
