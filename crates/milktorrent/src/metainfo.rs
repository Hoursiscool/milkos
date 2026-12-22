use crate::bencode::{decode, Value};
use crate::sha1::sha1;
use crate::{err, hex, percent_decode, percent_encode, Result, TorrentError};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

impl From<std::io::Error> for TorrentError {
    fn from(e: std::io::Error) -> Self { TorrentError(format!("I/O error: {}", e)) }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TorrentFile { pub path: String, pub length: u64 }

#[derive(Clone, Debug)]
pub struct TorrentMeta {
    pub announce: String,
    pub name: String,
    pub piece_length: u64,
    pub pieces: Vec<[u8; 20]>,
    pub files: Vec<TorrentFile>,
    pub total_length: u64,
    pub info_hash: [u8; 20],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyReport {
    pub ok: bool,
    pub good_pieces: usize,
    pub bad_pieces: usize,
    pub total_pieces: usize,
    pub total_length: u64,
    pub messages: Vec<String>,
}

impl TorrentMeta {
    pub fn from_torrent_bytes(data: &[u8]) -> Result<Self> {
        let root = decode(data)?;
        let announce = root.get("announce").and_then(|v| v.as_str()).unwrap_or_default();
        let info = root.get("info").ok_or_else(|| TorrentError("torrent has no info dictionary".into()))?;
        let name = info.get("name").and_then(|v| v.as_str()).ok_or_else(|| TorrentError("torrent info has no name".into()))?;
        let pl = info.get("piece length").and_then(|v| v.as_int()).ok_or_else(|| TorrentError("torrent info has no piece length".into()))?;
        if pl <= 0 { return err("torrent piece length must be positive"); }
        let piece_length = pl as u64;
        let pieces_raw = info.get("pieces").and_then(|v| v.as_bytes()).ok_or_else(|| TorrentError("torrent info has no pieces".into()))?;
        if pieces_raw.len() % 20 != 0 { return err("torrent pieces field is not a multiple of 20 bytes"); }
        let pieces: Vec<[u8; 20]> = pieces_raw.chunks_exact(20).map(|c| {
            let mut a = [0u8; 20];
            a.copy_from_slice(c);
            a
        }).collect();
        let mut files = Vec::new();
        if let Some(fl) = info.get("files") {
            let list = fl.as_list().ok_or_else(|| TorrentError("info files is not a list".into()))?;
            for f in list {
                let length = f.get("length").and_then(|v| v.as_int()).ok_or_else(|| TorrentError("file entry has no length".into()))?;
                if length < 0 { return err("negative file length in torrent"); }
                let path_list = f.get("path").and_then(|v| v.as_list()).ok_or_else(|| TorrentError("file entry has no path".into()))?;
                let parts: Vec<String> = path_list.iter().filter_map(|p| p.as_str()).collect();
                files.push(TorrentFile { path: parts.join("/"), length: length as u64 });
            }
        } else {
            let length = info.get("length").and_then(|v| v.as_int()).ok_or_else(|| TorrentError("torrent info has no length".into()))?;
            if length < 0 { return err("negative file length in torrent"); }
            files.push(TorrentFile { path: name.clone(), length: length as u64 });
        }
        let total_length: u64 = files.iter().map(|f| f.length).sum();
        let info_hash = sha1(&info.encode());
        Ok(TorrentMeta { announce, name, piece_length, pieces, files, total_length, info_hash })
    }

    pub fn create_single(name: &str, data: &[u8], piece_length: u64, announce: &str) -> Result<Self> {
        if name.is_empty() { return err("torrent name is empty"); }
        if piece_length < 1024 || piece_length > 64 * 1024 * 1024 { return err("piece length must be 1 KiB..64 MiB"); }
        let pieces: Vec<[u8; 20]> = data.chunks(piece_length as usize).map(sha1).collect();
        let mut info = BTreeMap::new();
        info.insert(b"length".to_vec(), Value::Int(data.len() as i64));
        info.insert(b"name".to_vec(), Value::bytes(name));
        info.insert(b"piece length".to_vec(), Value::Int(piece_length as i64));
        let mut packed = Vec::with_capacity(pieces.len() * 20);
        for p in &pieces { packed.extend_from_slice(p); }
        info.insert(b"pieces".to_vec(), Value::Bytes(packed));
        let info_hash = sha1(&Value::Dict(info).encode());
        Ok(TorrentMeta {
            announce: announce.to_string(),
            name: name.to_string(),
            piece_length,
            pieces,
            files: vec![TorrentFile { path: name.to_string(), length: data.len() as u64 }],
            total_length: data.len() as u64,
            info_hash,
        })
    }

    pub fn to_torrent_bytes(&self) -> Vec<u8> {
        let mut info = BTreeMap::new();
        info.insert(b"name".to_vec(), Value::bytes(&self.name));
        info.insert(b"piece length".to_vec(), Value::Int(self.piece_length as i64));
        let mut packed = Vec::new();
        for p in &self.pieces { packed.extend_from_slice(p); }
        info.insert(b"pieces".to_vec(), Value::Bytes(packed));
        if self.files.len() == 1 && self.files[0].path == self.name {
            info.insert(b"length".to_vec(), Value::Int(self.files[0].length as i64));
        } else {
            let fl: Vec<Value> = self.files.iter().map(|f| {
                let mut m = BTreeMap::new();
                m.insert(b"length".to_vec(), Value::Int(f.length as i64));
                m.insert(b"path".to_vec(), Value::List(f.path.split('/').map(Value::bytes).collect()));
                Value::Dict(m)
            }).collect();
            info.insert(b"files".to_vec(), Value::List(fl));
        }
        let mut root = BTreeMap::new();
        if !self.announce.is_empty() { root.insert(b"announce".to_vec(), Value::bytes(&self.announce)); }
        root.insert(b"info".to_vec(), Value::Dict(info));
        Value::Dict(root).encode()
    }

    pub fn info_hash_hex(&self) -> String { hex(&self.info_hash) }
    pub fn piece_count(&self) -> usize { self.pieces.len() }

    pub fn expected_piece_len(&self, index: usize) -> usize {
        let start = index as u64 * self.piece_length;
        self.total_length.saturating_sub(start).min(self.piece_length) as usize
    }

    pub fn verify_data(&self, data: &[u8]) -> VerifyReport {
        if data.len() as u64 != self.total_length {
            return VerifyReport {
                ok: false,
                good_pieces: 0,
                bad_pieces: self.pieces.len(),
                total_pieces: self.pieces.len(),
                total_length: self.total_length,
                messages: vec![format!("length mismatch: data has {} bytes, torrent expects {}", data.len(), self.total_length)],
            };
        }
        let mut good = 0usize;
        let mut bad = 0usize;
        for (i, expected) in self.pieces.iter().enumerate() {
            let start = (i as u64 * self.piece_length) as usize;
            let end = start + self.expected_piece_len(i);
            if &sha1(&data[start..end]) == expected { good += 1; } else { bad += 1; }
        }
        VerifyReport { ok: bad == 0, good_pieces: good, bad_pieces: bad, total_pieces: self.pieces.len(), total_length: self.total_length, messages: Vec::new() }
    }

    pub fn magnet_uri(&self) -> String {
        format!("magnet:?xt=urn:btih:{}&dn={}", self.info_hash_hex(), percent_encode(self.name.as_bytes()))
    }

    pub fn announce_url(&self, peer_id: &[u8; 20], port: u16, uploaded: u64, downloaded: u64, left: u64, event: &str) -> String {
        let base = if self.announce.contains('?') { format!("{}&", self.announce) } else { format!("{}?", self.announce) };
        let mut out = format!(
            "{}info_hash={}&peer_id={}&port={}&uploaded={}&downloaded={}&left={}&compact=1&numwant=50",
            base, percent_encode(&self.info_hash), percent_encode(peer_id), port, uploaded, downloaded, left
        );
        if !event.is_empty() { out.push_str(&format!("&event={}", percent_encode(event.as_bytes()))); }
        out
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Magnet {
    pub info_hash: [u8; 20],
    pub name: Option<String>,
    pub trackers: Vec<String>,
}

pub fn parse_magnet(uri: &str) -> Result<Magnet> {
    let rest = uri.strip_prefix("magnet:?").ok_or_else(|| TorrentError("not a magnet URI".into()))?;
    let mut info_hash: Option<[u8; 20]> = None;
    let mut name: Option<String> = None;
    let mut trackers = Vec::new();
    for pair in rest.split('&') {
        let (k, v) = match pair.split_once('=') { Some(x) => x, None => continue };
        match k {
            "xt" => {
                let d = percent_decode(v);
                let lower = d.to_ascii_lowercase();
                if let Some(h) = lower.strip_prefix("urn:btih:") {
                    if h.len() != 40 { return err("only 40-character hex magnet hashes are supported in beta"); }
                    let bytes = crate::from_hex(h).ok_or_else(|| TorrentError("bad magnet info hash".into()))?;
                    let mut a = [0u8; 20];
                    a.copy_from_slice(&bytes);
                    info_hash = Some(a);
                }
            }
            "dn" => name = Some(percent_decode(v)),
            "tr" => trackers.push(percent_decode(v)),
            _ => {}
        }
    }
    let info_hash = info_hash.ok_or_else(|| TorrentError("magnet URI has no btih info hash".into()))?;
    Ok(Magnet { info_hash, name, trackers })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackerResponse {
    pub interval: u64,
    pub peers: Vec<SocketAddr>,
    pub failure: Option<String>,
}

pub fn parse_tracker_response(data: &[u8]) -> Result<TrackerResponse> {
    let root = decode(data)?;
    if let Some(f) = root.get("failure reason").and_then(|v| v.as_str()) {
        return Ok(TrackerResponse { interval: 0, peers: Vec::new(), failure: Some(f) });
    }
    let interval = root.get("interval").and_then(|v| v.as_int()).unwrap_or(1800).max(0) as u64;
    let mut peers = Vec::new();
    if let Some(p) = root.get("peers") {
        if let Some(bytes) = p.as_bytes() {
            for c in bytes.chunks_exact(6) {
                let ip = std::net::Ipv4Addr::new(c[0], c[1], c[2], c[3]);
                let port = u16::from_be_bytes([c[4], c[5]]);
                peers.push(SocketAddr::from((ip, port)));
            }
        } else if let Some(list) = p.as_list() {
            for item in list {
                let ip = item.get("ip").and_then(|v| v.as_str()).unwrap_or_default();
                let port = item.get("port").and_then(|v| v.as_int()).unwrap_or(0) as u16;
                if let Ok(addr) = ip.parse::<std::net::IpAddr>() { peers.push(SocketAddr::new(addr, port)); }
            }
        }
    }
    Ok(TrackerResponse { interval, peers, failure: None })
}

/// Minimal HTTP/1.0 tracker announce. HTTPS and UDP trackers are not supported in beta.
pub fn http_announce(url: &str, timeout_ms: u64) -> Result<TrackerResponse> {
    let rest = url.strip_prefix("http://").ok_or_else(|| TorrentError("only http:// trackers are supported in beta".into()))?;
    let (host_port, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse::<u16>().map_err(|_| TorrentError("bad tracker port".into()))?),
        None => (host_port.to_string(), 80u16),
    };
    let addr = (host.as_str(), port).to_socket_addrs()?.next().ok_or_else(|| TorrentError("cannot resolve tracker host".into()))?;
    let timeout = Duration::from_millis(timeout_ms);
    let mut stream = TcpStream::connect_timeout(&addr, timeout)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    let req = format!("GET {} HTTP/1.0\r\nHost: {}\r\nUser-Agent: milktorrent/0.1\r\nConnection: close\r\n\r\n", path, host_port);
    stream.write_all(req.as_bytes())?;
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf)?;
    let body_start = buf.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4)
        .ok_or_else(|| TorrentError("malformed tracker HTTP response".into()))?;
    let head = String::from_utf8_lossy(&buf[..body_start]);
    let first = head.lines().next().unwrap_or("");
    if !first.contains(" 200") { return err(format!("tracker returned an error: {}", first)); }
    parse_tracker_response(&buf[body_start..])
}
