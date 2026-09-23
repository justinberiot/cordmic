mod ipc;
mod rpc;

use serde_json::json;
use std::env;
use std::error::Error;
use std::io;
use std::time::Duration;

fn usage() -> &'static str {
    "Usage: cordmic doctor [--client-id ID]\nSet DISCORD_CLIENT_ID instead of --client-id if preferred."
}

fn client_id() -> Result<String, String> {
    let mut args = env::args().skip(1);
    if args.next().as_deref() != Some("doctor") {
        return Err(usage().into());
    }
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
    if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("Client ID must be a numeric Discord application ID".into());
    }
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

fn main() {
    let result = client_id()
        .map_err(|err| err.into())
        .and_then(|id: String| doctor(&id));
    if let Err(err) = result {
        eprintln!("Error: {err}");
        std::process::exit(1);
    }
}
