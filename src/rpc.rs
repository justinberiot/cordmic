use serde_json::Value;
use std::io::{self, Read, Write};

const MAX_PAYLOAD: usize = 1024 * 1024;
pub const HANDSHAKE: i32 = 0;
pub const FRAME: i32 = 1;
pub const CLOSE: i32 = 2;

pub struct Message {
    pub opcode: i32,
    pub body: Value,
}

pub fn write_message(mut writer: impl Write, opcode: i32, body: &Value) -> io::Result<()> {
    let payload = serde_json::to_vec(body).map_err(io::Error::other)?;
    if payload.len() > MAX_PAYLOAD {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "RPC payload too large",
        ));
    }
    writer.write_all(&opcode.to_le_bytes())?;
    writer.write_all(&(payload.len() as i32).to_le_bytes())?;
    writer.write_all(&payload)
}

pub fn read_message(mut reader: impl Read) -> io::Result<Message> {
    let mut header = [0_u8; 8];
    reader.read_exact(&mut header)?;
    let [o0, o1, o2, o3, l0, l1, l2, l3] = header;
    let opcode = i32::from_le_bytes([o0, o1, o2, o3]);
    let length = i32::from_le_bytes([l0, l1, l2, l3]);
    if length < 0 || length as usize > MAX_PAYLOAD {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid RPC payload length: {length}"),
        ));
    }
    let mut payload = vec![0; length as usize];
    reader.read_exact(&mut payload)?;
    let body = serde_json::from_slice(&payload).map_err(|err| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid RPC JSON: {err}"),
        )
    })?;
    Ok(Message { opcode, body })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn handshake_frame_round_trip() {
        let body = json!({"v": 1, "client_id": "123"});
        let mut bytes = Vec::new();
        write_message(&mut bytes, HANDSHAKE, &body).unwrap();
        assert_eq!(&bytes[..4], &[0, 0, 0, 0]);
        assert_eq!(
            i32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize,
            bytes.len() - 8
        );
        let decoded = read_message(bytes.as_slice()).unwrap();
        assert_eq!(decoded.opcode, HANDSHAKE);
        assert_eq!(decoded.body, body);
    }

    #[test]
    fn fragmented_reads_and_truncated_body() {
        let mut bytes = Vec::new();
        write_message(&mut bytes, FRAME, &json!({"evt": "READY"})).unwrap();
        let decoded = read_message(OneByte(bytes.as_slice())).unwrap();
        assert_eq!(decoded.body["evt"], "READY");
        assert_eq!(
            read_message(&bytes[..bytes.len() - 1])
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::UnexpectedEof
        );
    }

    struct OneByte<'a>(&'a [u8]);
    impl Read for OneByte<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let count = buf.len().min(self.0.len()).min(1);
            buf[..count].copy_from_slice(&self.0[..count]);
            self.0 = &self.0[count..];
            Ok(count)
        }
    }

    #[test]
    fn rejects_bad_lengths_and_json() {
        for length in [-1_i32, (MAX_PAYLOAD + 1) as i32] {
            let mut bytes = [0_u8; 8];
            bytes[4..].copy_from_slice(&length.to_le_bytes());
            assert_eq!(
                read_message(bytes.as_slice()).err().unwrap().kind(),
                io::ErrorKind::InvalidData
            );
        }
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&FRAME.to_le_bytes());
        bytes.extend_from_slice(&3_i32.to_le_bytes());
        bytes.extend_from_slice(b"bad");
        assert_eq!(
            read_message(bytes.as_slice()).err().unwrap().kind(),
            io::ErrorKind::InvalidData
        );
    }
}
