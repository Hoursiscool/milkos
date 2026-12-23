//! milktorrent: BitTorrent engine core for MILKOS (beta).
//! Pure-Rust bencode, SHA-1, metainfo, piece verification, tracker client,
//! magnet parsing, peer-wire message codec, verified TCP download/seeding,
//! and a small in-memory HTTP tracker. No external crates.

pub mod bencode;
pub mod metainfo;
pub mod seed;
pub mod sha1;
pub mod store;
pub mod tracker;
pub mod transfer;
pub mod wire;

pub use bencode::Value;
pub use metainfo::{parse_magnet, TorrentMeta, TrackerResponse, VerifyReport};

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TorrentError(pub String);
impl fmt::Display for TorrentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "{}", self.0) }
}
impl std::error::Error for TorrentError {}
pub type Result<T> = std::result::Result<T, TorrentError>;
pub(crate) fn err<T>(m: impl Into<String>) -> Result<T> { Err(TorrentError(m.into())) }

pub fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes { s.push_str(&format!("{:02x}", b)); }
    s
}

pub fn from_hex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 { return None; }
    let mut out = Vec::with_capacity(s.len() / 2);
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let hi = (b[i] as char).to_digit(16)?;
        let lo = (b[i + 1] as char).to_digit(16)?;
        out.push((hi * 16 + lo) as u8);
        i += 2;
    }
    Some(out)
}

pub fn percent_encode(bytes: &[u8]) -> String {
    let mut s = String::new();
    for &b in bytes {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            s.push(b as char);
        } else {
            s.push_str(&format!("%{:02X}", b));
        }
    }
    s
}

pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hs = std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("");
            if let Ok(v) = u8::from_str_radix(hs, 16) { out.push(v); i += 3; continue; }
        }
        if b[i] == b'+' { out.push(b' '); } else { out.push(b[i]); }
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}
