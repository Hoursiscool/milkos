//! Small HTTP tracker for MILKOS beta LAN use and tests (BEP 3, compact peers only).
//! The tracker keeps peers in memory only. It has no authentication and no persistence.

use crate::bencode::Value;
use crate::Result;
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

fn percent_decode_bytes(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hs = std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("");
            if let Ok(v) = u8::from_str_radix(hs, 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        if b[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(b[i]);
        }
        i += 1;
    }
    out
}

fn query_param<'a>(query: &'a str, key: &str) -> Option<&'a str> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key {
                return Some(v);
            }
        }
    }
    None
}

fn bencode_failure(msg: &str) -> Vec<u8> {
    let mut d = BTreeMap::new();
    d.insert(b"failure reason".to_vec(), Value::bytes(msg));
    Value::Dict(d).encode()
}

/// In-memory tracker state. `announce` returns a bencoded response body.
pub struct Tracker {
    interval: u64,
    peers: HashMap<[u8; 20], BTreeMap<Vec<u8>, SocketAddr>>,
}

impl Tracker {
    pub fn new(interval: u64) -> Self {
        Tracker {
            interval: interval.max(1),
            peers: HashMap::new(),
        }
    }

    pub fn peer_count(&self, info_hash: &[u8; 20]) -> usize {
        self.peers.get(info_hash).map_or(0, |m| m.len())
    }

    pub fn announce(&mut self, query: &str, remote: SocketAddr) -> Vec<u8> {
        let info_hash_raw = match query_param(query, "info_hash") {
            Some(v) => percent_decode_bytes(v),
            None => return bencode_failure("missing info_hash"),
        };
        if info_hash_raw.len() != 20 {
            return bencode_failure("info_hash must be 20 bytes");
        }
        let mut info_hash = [0u8; 20];
        info_hash.copy_from_slice(&info_hash_raw);
        let peer_id = query_param(query, "peer_id")
            .map(percent_decode_bytes)
            .unwrap_or_default();
        if peer_id.is_empty() {
            return bencode_failure("missing peer_id");
        }
        let port: u16 = match query_param(query, "port").and_then(|p| p.parse().ok()) {
            Some(p) if p != 0 => p,
            _ => return bencode_failure("missing or bad port"),
        };
        let event = query_param(query, "event").unwrap_or("");
        if event == "stopped" {
            if let Some(m) = self.peers.get_mut(&info_hash) {
                m.remove(&peer_id);
            }
        } else {
            let ip = match remote.ip() {
                IpAddr::V4(v4) => v4,
                IpAddr::V6(_) => Ipv4Addr::LOCALHOST,
            };
            self.peers
                .entry(info_hash)
                .or_default()
                .insert(peer_id.clone(), SocketAddr::new(IpAddr::V4(ip), port));
        }
        let mut packed = Vec::new();
        if let Some(m) = self.peers.get(&info_hash) {
            for (pid, addr) in m {
                if pid == &peer_id {
                    continue;
                }
                if packed.len() >= 6 * 50 {
                    break;
                }
                if let SocketAddr::V4(v4) = addr {
                    packed.extend_from_slice(&v4.ip().octets());
                    packed.extend_from_slice(&v4.port().to_be_bytes());
                }
            }
        }
        let mut d = BTreeMap::new();
        d.insert(b"interval".to_vec(), Value::Int(self.interval as i64));
        d.insert(b"peers".to_vec(), Value::Bytes(packed));
        Value::Dict(d).encode()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TrackerStats {
    pub requests: u64,
    pub announces: u64,
    pub bad_requests: u64,
}

fn handle_client(tracker: &mut Tracker, mut stream: TcpStream, remote: SocketAddr, stats: &mut TrackerStats) {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(3000)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(3000)));
    let mut buf = Vec::new();
    let mut tmp = [0u8; 2048];
    loop {
        match stream.read(&mut tmp) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&tmp[..n]);
                if buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.len() > 16 * 1024 {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    let text = String::from_utf8_lossy(&buf);
    let line = text.lines().next().unwrap_or("");
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    let (status, body) = if method != "GET" || target.is_empty() {
        stats.bad_requests += 1;
        ("400 Bad Request", bencode_failure("bad request"))
    } else if let Some((_path, query)) = target.split_once('?') {
        let body = tracker.announce(query, remote);
        stats.announces += 1;
        ("200 OK", body)
    } else {
        stats.bad_requests += 1;
        ("400 Bad Request", bencode_failure("missing query"))
    };
    let head = format!(
        "HTTP/1.0 {}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        status,
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&body);
    let _ = stream.flush();
    let _ = stream.shutdown(Shutdown::Both);
}

/// Run the HTTP tracker on `bind`. With `max_requests = None` it runs until stopped.
/// `on_ready` runs after bind and before the first accept.
pub fn serve_tracker<F>(
    bind: &str,
    interval: u64,
    max_requests: Option<u64>,
    on_ready: F,
) -> Result<TrackerStats>
where
    F: FnOnce(SocketAddr),
{
    let listener = TcpListener::bind(bind)?;
    let addr = listener.local_addr()?;
    on_ready(addr);
    let mut tracker = Tracker::new(interval);
    let mut stats = TrackerStats::default();
    loop {
        if let Some(m) = max_requests {
            if stats.requests >= m {
                break;
            }
        }
        let (stream, remote) = listener.accept()?;
        stats.requests += 1;
        handle_client(&mut tracker, stream, remote, &mut stats);
    }
    Ok(stats)
}
