//! MILKOS Cloud wire protocol (version 1, beta).
//! One message on the wire: length u32 BE (type + payload) | type u8 | payload.

use crate::rle::{frame_from_payload, frame_to_payload, Frame};
use milktorrent::sha1::sha1;
use std::io::{Read, Write};

pub const PROTOCOL_VERSION: u16 = 1;
pub const MAX_PAYLOAD: usize = 8 * 1024 * 1024;
pub const NONCE_LEN: usize = 32;
pub const MAX_NAME: usize = 32;
pub const DIGEST_LEN: usize = 20;

pub const T_CHALLENGE: u8 = 0x01;
pub const T_HELLO: u8 = 0x02;
pub const T_WELCOME: u8 = 0x03;
pub const T_ERROR: u8 = 0x04;
pub const T_KEY: u8 = 0x05;
pub const T_MOUSE: u8 = 0x06;
pub const T_BUTTON: u8 = 0x07;
pub const T_PING: u8 = 0x08;
pub const T_PONG: u8 = 0x09;
pub const T_FRAME: u8 = 0x0a;
pub const T_BYE: u8 = 0x0b;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hello {
    pub version: u16,
    pub auth: [u8; DIGEST_LEN],
    pub client: String,
    pub session: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Welcome {
    pub width: u16,
    pub height: u16,
    pub resumed: bool,
    pub session: String,
    pub server: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    Challenge([u8; NONCE_LEN]),
    Hello(Hello),
    Welcome(Welcome),
    Error(String),
    Key { code: u16, down: bool },
    Mouse { dx: i16, dy: i16 },
    Button { button: u8, down: bool },
    Ping(u32),
    Pong(u32),
    Frame(Frame),
    Bye,
}

/// Proof of the shared token: SHA-1(nonce || token). The token itself is never sent.
pub fn auth_digest(nonce: &[u8; NONCE_LEN], token: &[u8]) -> [u8; DIGEST_LEN] {
    let mut buf = Vec::with_capacity(NONCE_LEN + token.len());
    buf.extend_from_slice(nonce);
    buf.extend_from_slice(token);
    sha1(&buf)
}

pub fn verify_digest(a: &[u8; DIGEST_LEN], b: &[u8; DIGEST_LEN]) -> bool {
    let mut diff = 0u8;
    for i in 0..DIGEST_LEN {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

fn put_str(out: &mut Vec<u8>, s: &str) -> Result<(), String> {
    let b = s.as_bytes();
    if b.len() > MAX_NAME {
        return Err(format!("string is too long (max {} bytes)", MAX_NAME));
    }
    if b.len() > 255 {
        return Err("string is too long".into());
    }
    out.push(b.len() as u8);
    out.extend_from_slice(b);
    Ok(())
}

fn get_str(p: &[u8], pos: &mut usize) -> Result<String, String> {
    if *pos >= p.len() {
        return Err("truncated string length".into());
    }
    let n = p[*pos] as usize;
    *pos += 1;
    if *pos + n > p.len() {
        return Err("truncated string".into());
    }
    let s = String::from_utf8(p[*pos..*pos + n].to_vec()).map_err(|_| "string is not UTF-8".to_string())?;
    *pos += n;
    Ok(s)
}

fn encode_payload(msg: &Message) -> Result<(u8, Vec<u8>), String> {
    let mut out = Vec::new();
    let ty = match msg {
        Message::Challenge(nonce) => {
            out.extend_from_slice(nonce);
            T_CHALLENGE
        }
        Message::Hello(h) => {
            out.extend_from_slice(&h.version.to_be_bytes());
            out.extend_from_slice(&h.auth);
            put_str(&mut out, &h.client)?;
            put_str(&mut out, &h.session)?;
            T_HELLO
        }
        Message::Welcome(w) => {
            out.extend_from_slice(&w.width.to_be_bytes());
            out.extend_from_slice(&w.height.to_be_bytes());
            out.push(if w.resumed { 1 } else { 0 });
            put_str(&mut out, &w.session)?;
            put_str(&mut out, &w.server)?;
            T_WELCOME
        }
        Message::Error(text) => {
            let b = text.as_bytes();
            if b.len() > 4096 {
                return Err("error text is too long".into());
            }
            out.extend_from_slice(b);
            T_ERROR
        }
        Message::Key { code, down } => {
            out.extend_from_slice(&code.to_be_bytes());
            out.push(if *down { 1 } else { 0 });
            T_KEY
        }
        Message::Mouse { dx, dy } => {
            out.extend_from_slice(&dx.to_be_bytes());
            out.extend_from_slice(&dy.to_be_bytes());
            T_MOUSE
        }
        Message::Button { button, down } => {
            out.push(*button);
            out.push(if *down { 1 } else { 0 });
            T_BUTTON
        }
        Message::Ping(seq) => {
            out.extend_from_slice(&seq.to_be_bytes());
            T_PING
        }
        Message::Pong(seq) => {
            out.extend_from_slice(&seq.to_be_bytes());
            T_PONG
        }
        Message::Frame(f) => {
            out.extend_from_slice(&frame_to_payload(f));
            T_FRAME
        }
        Message::Bye => T_BYE,
    };
    Ok((ty, out))
}

fn decode_payload(ty: u8, p: &[u8]) -> Result<Message, String> {
    let need = |n: usize| -> Result<(), String> {
        if p.len() < n {
            Err("message payload is too short".to_string())
        } else {
            Ok(())
        }
    };
    match ty {
        T_CHALLENGE => {
            need(NONCE_LEN)?;
            if p.len() != NONCE_LEN {
                return Err("bad challenge size".into());
            }
            let mut nonce = [0u8; NONCE_LEN];
            nonce.copy_from_slice(p);
            Ok(Message::Challenge(nonce))
        }
        T_HELLO => {
            need(2 + DIGEST_LEN + 1)?;
            let version = u16::from_be_bytes([p[0], p[1]]);
            let mut auth = [0u8; DIGEST_LEN];
            auth.copy_from_slice(&p[2..2 + DIGEST_LEN]);
            let mut pos = 2 + DIGEST_LEN;
            let client = get_str(p, &mut pos)?;
            let session = get_str(p, &mut pos)?;
            if pos != p.len() {
                return Err("trailing bytes in hello".into());
            }
            Ok(Message::Hello(Hello { version, auth, client, session }))
        }
        T_WELCOME => {
            need(6)?;
            let width = u16::from_be_bytes([p[0], p[1]]);
            let height = u16::from_be_bytes([p[2], p[3]]);
            let resumed = p[4] != 0;
            let mut pos = 5;
            let session = get_str(p, &mut pos)?;
            let server = get_str(p, &mut pos)?;
            if pos != p.len() {
                return Err("trailing bytes in welcome".into());
            }
            Ok(Message::Welcome(Welcome { width, height, resumed, session, server }))
        }
        T_ERROR => Ok(Message::Error(String::from_utf8_lossy(p).to_string())),
        T_KEY => {
            need(3)?;
            let code = u16::from_be_bytes([p[0], p[1]]);
            Ok(Message::Key { code, down: p[2] != 0 })
        }
        T_MOUSE => {
            need(4)?;
            let dx = i16::from_be_bytes([p[0], p[1]]);
            let dy = i16::from_be_bytes([p[2], p[3]]);
            Ok(Message::Mouse { dx, dy })
        }
        T_BUTTON => {
            need(2)?;
            Ok(Message::Button { button: p[0], down: p[1] != 0 })
        }
        T_PING => {
            need(4)?;
            Ok(Message::Ping(u32::from_be_bytes([p[0], p[1], p[2], p[3]])))
        }
        T_PONG => {
            need(4)?;
            Ok(Message::Pong(u32::from_be_bytes([p[0], p[1], p[2], p[3]])))
        }
        T_FRAME => Ok(Message::Frame(frame_from_payload(p)?)),
        T_BYE => Ok(Message::Bye),
        other => Err(format!("unknown message type 0x{:02x}", other)),
    }
}

/// Encode one message as it appears on the wire: length u32 BE (type + payload), type u8, payload.
pub fn encode_message(msg: &Message) -> Result<Vec<u8>, String> {
    let (ty, payload) = encode_payload(msg)?;
    let len = payload.len() + 1;
    if len > MAX_PAYLOAD {
        return Err(format!("message is too large ({} bytes)", len));
    }
    let mut out = Vec::with_capacity(4 + len);
    out.extend_from_slice(&(len as u32).to_be_bytes());
    out.push(ty);
    out.extend_from_slice(&payload);
    Ok(out)
}

pub fn write_msg<W: Write>(w: &mut W, msg: &Message) -> std::io::Result<()> {
    let bytes = encode_message(msg).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
    w.write_all(&bytes)?;
    w.flush()
}

pub fn read_msg<R: Read>(r: &mut R) -> std::io::Result<Message> {
    let mut hdr = [0u8; 4];
    r.read_exact(&mut hdr)?;
    let len = u32::from_be_bytes(hdr) as usize;
    if len == 0 || len > MAX_PAYLOAD {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, format!("invalid message length {}", len)));
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body)?;
    let ty = body[0];
    decode_payload(ty, &body[1..]).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rle::encode_frame;

    #[test]
    fn message_roundtrip() {
        let msgs = vec![
            Message::Challenge([7u8; NONCE_LEN]),
            Message::Hello(Hello { version: 1, auth: [3u8; DIGEST_LEN], client: "laptop".into(), session: "abc".into() }),
            Message::Welcome(Welcome { width: 1280, height: 800, resumed: true, session: "s1".into(), server: "MILKOS-CLOUD".into() }),
            Message::Error("AUTH FAILED".into()),
            Message::Key { code: 61, down: true },
            Message::Mouse { dx: -5, dy: 9 },
            Message::Button { button: 1, down: false },
            Message::Ping(42),
            Message::Pong(42),
            Message::Frame(encode_frame(&[0x112233, 0x112233, 0x445566], 3, 1)),
            Message::Bye,
        ];
        for m in msgs {
            let bytes = encode_message(&m).unwrap();
            let mut cur = std::io::Cursor::new(bytes);
            assert_eq!(read_msg(&mut cur).unwrap(), m);
            assert_eq!(cur.position() as usize, cur.get_ref().len());
        }
    }

    #[test]
    fn rejects_bad_frames() {
        let mut r = std::io::Cursor::new(vec![0u8, 0, 0, 1, 0xff]);
        assert!(read_msg(&mut r).is_err());
        let mut r = std::io::Cursor::new(vec![0xff, 0xff, 0xff, 0xff]);
        assert!(read_msg(&mut r).is_err());
        let mut r = std::io::Cursor::new(Vec::new());
        assert!(read_msg(&mut r).is_err());
    }

    #[test]
    fn auth_digest_is_bound_to_nonce_and_token() {
        let n = [1u8; NONCE_LEN];
        let a = auth_digest(&n, b"secret");
        assert!(verify_digest(&a, &auth_digest(&n, b"secret")));
        assert!(!verify_digest(&a, &auth_digest(&n, b"secrex")));
        assert!(!verify_digest(&a, &auth_digest(&[2u8; NONCE_LEN], b"secret")));
    }
}
