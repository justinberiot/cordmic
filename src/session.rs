use crate::{ipc, rpc};
use serde_json::{Value, json};
use std::error::Error;
use std::os::unix::net::UnixStream;
use std::time::Duration;

pub struct Session {
    stream: UnixStream,
    next_nonce: u64,
}

impl Session {
    pub fn connect(id: &str) -> Result<Self, Box<dyn Error>> {
        let (stream, _) = ipc::connect()?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        stream.set_write_timeout(Some(Duration::from_secs(5)))?;
        let mut session = Self {
            stream,
            next_nonce: 0,
        };
        rpc::write_message(
            &mut session.stream,
            rpc::HANDSHAKE,
            &json!({"v": 1, "client_id": id}),
        )?;
        let ready = rpc::read_message(&mut session.stream)?;
        if ready.opcode != rpc::FRAME || ready.body["evt"] != "READY" {
            return Err("Discord RPC handshake failed (try `cordmic doctor`)".into());
        }
        Ok(session)
    }

    pub fn command(
        &mut self,
        cmd: &str,
        args: Value,
        timeout: Duration,
    ) -> Result<Value, Box<dyn Error>> {
        self.next_nonce += 1;
        let nonce = self.next_nonce.to_string();
        self.stream.set_read_timeout(Some(timeout))?;
        rpc::write_message(
            &mut self.stream,
            rpc::FRAME,
            &json!({"cmd": cmd, "args": args, "nonce": nonce}),
        )?;
        loop {
            let response = rpc::read_message(&mut self.stream)?;
            if response.opcode != rpc::FRAME {
                return Err(format!("Discord closed RPC connection during {cmd}").into());
            }
            // Unsolicited dispatches can arrive while waiting for a command response.
            if response.body["cmd"] == "DISPATCH" {
                continue;
            }
            if response.body["nonce"] != nonce || response.body["cmd"] != cmd {
                return Err(format!("unexpected Discord RPC response to {cmd}").into());
            }
            if response.body["evt"] == "ERROR" {
                let code = response.body["data"]["code"].as_i64().unwrap_or(0);
                return Err(format!("Discord rejected {cmd} (RPC error {code})").into());
            }
            return response
                .body
                .get("data")
                .cloned()
                .ok_or_else(|| format!("{cmd} response has no data").into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn command_skips_dispatch_and_rejects_error() {
        let (client, mut server) = UnixStream::pair().unwrap();
        let handle = thread::spawn(move || {
            let request = rpc::read_message(&mut server).unwrap();
            assert_eq!(request.body["cmd"], "GET_VOICE_SETTINGS");
            rpc::write_message(
                &mut server,
                rpc::FRAME,
                &json!({"cmd":"DISPATCH","evt":"READY","data":{}}),
            )
            .unwrap();
            rpc::write_message(
                &mut server,
                rpc::FRAME,
                &json!({"cmd":"GET_VOICE_SETTINGS","nonce":"1","data":{"mute":true}}),
            )
            .unwrap();
            let request = rpc::read_message(&mut server).unwrap();
            assert_eq!(request.body["nonce"], "2");
            rpc::write_message(&mut server, rpc::FRAME, &json!({"cmd":"AUTHENTICATE","nonce":"2","evt":"ERROR","data":{"code":4006,"message":"private"}})).unwrap();
        });
        let mut session = Session {
            stream: client,
            next_nonce: 0,
        };
        assert_eq!(
            session
                .command("GET_VOICE_SETTINGS", json!({}), Duration::from_secs(1))
                .unwrap()["mute"],
            true
        );
        let error = session
            .command("AUTHENTICATE", json!({}), Duration::from_secs(1))
            .unwrap_err()
            .to_string();
        assert!(error.contains("4006"));
        assert!(!error.contains("private"));
        handle.join().unwrap();
    }
}
