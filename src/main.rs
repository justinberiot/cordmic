//! `cordmic`: scripting commands for the running Cordmic app, plus `doctor`
//! and the login-item commands. The app (`cordmic-menubar`) does the work.
#[cfg(target_os = "macos")]
use cordmic::launch;
use cordmic::{config, control, ipc, rpc};
use serde_json::json;
use std::env;
use std::error::Error;
use std::io::{self, Write};
use std::time::Duration;

fn usage() -> &'static str {
    "Usage: cordmic status\n       cordmic mute|unmute|toggle\n       cordmic watch [--json]\n       cordmic doctor [--client-id ID]\n       cordmic launch install|uninstall\nThese talk to the running Cordmic app; set it up from its window."
}

fn client_id(args: impl Iterator<Item = String>) -> Result<Option<String>, Box<dyn Error>> {
    let mut args = args;
    let mut id = None;
    while let Some(arg) = args.next() {
        if arg != "--client-id" || id.is_some() {
            return Err(usage().into());
        }
        id = Some(args.next().ok_or("--client-id requires an ID")?);
    }
    let id = id
        .or_else(|| {
            env::var("DISCORD_CLIENT_ID")
                .ok()
                .filter(|id| !id.is_empty())
        })
        .or_else(|| config::load().ok().map(|config| config.client_id));
    if let Some(ref id) = id {
        config::validate_id(id)?;
    }
    Ok(id)
}
fn require_client_id(id: Option<String>) -> Result<String, Box<dyn Error>> {
    id.ok_or_else(|| {
        format!(
            "missing Client ID: set up Cordmic (open Cordmic.app) or pass --client-id\n{}",
            usage()
        )
        .into()
    })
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

fn watch(json_output: bool) -> Result<(), Box<dyn Error>> {
    control::watch(|state| {
        match (state, json_output) {
            (control::State::Connected { muted }, true) => println!("{}", json!({"muted": muted})),
            (control::State::Connected { muted }, false) => {
                println!("Microphone: {}", if muted { "muted" } else { "unmuted" })
            }
            (control::State::Disconnected, true) => println!("{}", json!({"connected": false})),
            (control::State::Disconnected, false) => println!("Discord: disconnected"),
        }
        let _ = io::stdout().flush();
    })
}
fn print_control(action: control::Action) -> Result<(), Box<dyn Error>> {
    match control::client(action)? {
        control::State::Connected { muted } => {
            println!("Microphone: {}", if muted { "muted" } else { "unmuted" });
            Ok(())
        }
        control::State::Disconnected => {
            Err("Discord is not connected; Cordmic reconnects when Discord is running".into())
        }
    }
}

// Cordmic 0.1's LaunchAgent ran `cordmic daemon`. After an upgrade it restarts
// on this build: remove that agent (which stops this process) and leave the
// work to the app, instead of failing and being restarted every 15 seconds.
#[cfg(target_os = "macos")]
fn legacy_daemon() -> Result<(), Box<dyn Error>> {
    launch::remove_legacy_daemon()?;
    Ok(())
}

fn run() -> Result<(), Box<dyn Error>> {
    let mut args = env::args().skip(1);
    match args.next().as_deref() {
        Some("status") if args.next().is_none() => print_control(control::Action::Status),
        Some("mute") if args.next().is_none() => print_control(control::Action::Mute),
        Some("unmute") if args.next().is_none() => print_control(control::Action::Unmute),
        Some("toggle") if args.next().is_none() => print_control(control::Action::Toggle),
        Some("watch") => match args.next().as_deref() {
            None => watch(false),
            Some("--json") if args.next().is_none() => watch(true),
            _ => Err(usage().into()),
        },
        Some("doctor") => doctor(&require_client_id(client_id(args)?)?),
        #[cfg(target_os = "macos")]
        Some("launch") => match args.next().as_deref() {
            Some("install") if args.next().is_none() => launch::install(),
            Some("uninstall") if args.next().is_none() => launch::uninstall(),
            _ => Err(usage().into()),
        },
        #[cfg(target_os = "macos")]
        Some("daemon") if args.next().is_none() => legacy_daemon(),
        _ => Err(usage().into()),
    }
}

fn main() {
    if let Err(err) = run() {
        eprintln!("Error: {err}");
        std::process::exit(1);
    }
}
