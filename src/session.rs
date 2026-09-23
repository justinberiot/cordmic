use crate::{ipc, rpc};
use serde_json::{Value, json};
use std::error::Error;
use std::io::{self, Read};
use std::os::fd::AsRawFd;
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

    // MSG_PEEK leaves RPC frames untouched while detecting a closed idle socket.
    pub fn is_connected(&self) -> io::Result<bool> {
        let mut byte = [0u8];
        let count = unsafe {
            libc::recv(
                self.stream.as_raw_fd(),
                byte.as_mut_ptr().cast(),
                byte.len(),
                libc::MSG_PEEK | libc::MSG_DONTWAIT,
            )
        };
        if count > 0 {
            return Ok(true);
        }
        if count == 0 {
            return Ok(false);
        }
        let err = io::Error::last_os_error();
        if err.kind() == io::ErrorKind::WouldBlock {
            Ok(true)
        } else {
            Err(err)
        }
    }

    pub fn command(
        &mut self,
        cmd: &str,
        args: Value,
        timeout: Duration,
    ) -> Result<Value, Box<dyn Error>> {
        self.request(cmd, args, None, timeout)
    }

    pub fn subscribe_voice_settings(&mut self) -> Result<(), Box<dyn Error>> {
        self.request(
            "SUBSCRIBE",
            json!({}),
            Some("VOICE_SETTINGS_UPDATE"),
            Duration::from_secs(5),
        )?;
        Ok(())
    }

    // Keep the socket's read timeout; on macOS clearing it can fail for Unix
    // sockets. Retry idle reads without discarding partially received frames.
    pub fn next_voice_settings_update(&mut self) -> Result<Value, Box<dyn Error>> {
        loop {
            let response = rpc::read_message(IdleReader(&mut self.stream)).map_err(|err| {
                if err.kind() == std::io::ErrorKind::UnexpectedEof {
                    "Discord disconnected while watching voice settings".to_string()
                } else {
                    format!("could not read voice settings update: {err}")
                }
            })?;
            if response.opcode != rpc::FRAME {
                return Err("Discord closed RPC connection while watching voice settings".into());
            }
            if response.body["cmd"] == "DISPATCH" && response.body["evt"] == "VOICE_SETTINGS_UPDATE"
            {
                return response
                    .body
                    .get("data")
                    .cloned()
                    .ok_or_else(|| "VOICE_SETTINGS_UPDATE has no data".into());
            }
            if response.body["evt"] == "ERROR" {
                return Err("Discord RPC error while watching voice settings".into());
            }
        }
    }

    fn request(
        &mut self,
        cmd: &str,
        args: Value,
        event: Option<&str>,
        timeout: Duration,
    ) -> Result<Value, Box<dyn Error>> {
        self.next_nonce += 1;
        let nonce = self.next_nonce.to_string();
        self.stream.set_read_timeout(Some(timeout))?;
        let mut request = json!({"cmd": cmd, "args": args, "nonce": nonce});
        if let Some(event) = event {
            request["evt"] = json!(event);
        }
        rpc::write_message(&mut self.stream, rpc::FRAME, &request)?;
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

struct IdleReader<'a>(&'a mut UnixStream);

impl Read for IdleReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            match self.0.read(buf) {
                Err(err)
                    if matches!(
                        err.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    continue;
                }
                result => return result,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn idle_connection_detection_does_not_consume_frames() {
        let (client, mut server) = UnixStream::pair().unwrap();
        let session = Session {
            stream: client,
            next_nonce: 0,
        };
        assert!(session.is_connected().unwrap());
        rpc::write_message(&mut server, rpc::FRAME, &json!({"evt":"READY"})).unwrap();
        assert!(session.is_connected().unwrap());
        assert_eq!(
            rpc::read_message(&mut &session.stream).unwrap().body["evt"],
            "READY"
        );
        drop(server);
        assert!(!session.is_connected().unwrap());
    }

    #[test]
    fn subscribe_and_watch_voice_settings() {
        let (client, mut server) = UnixStream::pair().unwrap();
        let handle = thread::spawn(move || {
            let request = rpc::read_message(&mut server).unwrap();
            assert_eq!(request.body["cmd"], "SUBSCRIBE");
            assert_eq!(request.body["evt"], "VOICE_SETTINGS_UPDATE");
            assert_eq!(request.body["args"], json!({}));
            rpc::write_message(
                &mut server,
                rpc::FRAME,
                &json!({"cmd":"SUBSCRIBE","nonce":"1","data":{"evt":"VOICE_SETTINGS_UPDATE"}}),
            )
            .unwrap();
            rpc::write_message(
                &mut server,
                rpc::FRAME,
                &json!({"cmd":"DISPATCH","evt":"OTHER_EVENT","data":{}}),
            )
            .unwrap();
            thread::sleep(Duration::from_millis(20));
            rpc::write_message(
                &mut server,
                rpc::FRAME,
                &json!({"cmd":"DISPATCH","evt":"VOICE_SETTINGS_UPDATE","data":{"mute":true}}),
            )
            .unwrap();
        });
        let mut session = Session {
            stream: client,
            next_nonce: 0,
        };
        session.subscribe_voice_settings().unwrap();
        session
            .stream
            .set_read_timeout(Some(Duration::from_millis(1)))
            .unwrap();
        assert_eq!(session.next_voice_settings_update().unwrap()["mute"], true);
        handle.join().unwrap();
    }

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
