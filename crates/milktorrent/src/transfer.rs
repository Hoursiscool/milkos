//! Verified peer download for MILKOS beta (BEP 3), using only the Rust standard library.
//!
//! Connect to peers, request pieces in 16 KiB pipelined blocks, check every piece
//! with SHA-1 before writing it, skip corrupt peers, drop stalled peers, and resume
//! from valid pieces already on disk.

use crate::metainfo::TorrentMeta;
use crate::sha1::sha1;
use crate::wire::{handshake, parse_handshake, PeerMessage};
use crate::Result;
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub use crate::seed::{seed_serve, serve_connection, SeedStats};
pub use crate::store::{safe_rel_path, validate_meta, FileStore};

pub const BLOCK_SIZE: u32 = 16 * 1024;
pub const MAX_BLOCK_REQUEST: u32 = 128 * 1024;
const MAX_MESSAGE_BYTES: usize = 2 * 1024 * 1024;

fn terr<T>(m: impl Into<String>) -> Result<T> {
    Err(crate::TorrentError(m.into()))
}

/// Make a 20-byte peer id like `-MK0200-1a2b3c4d5e6f` (tag picks a role byte).
pub fn make_peer_id(tag: u8) -> [u8; 20] {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    let s = format!(
        "-MK0200-{:06x}{:04x}{:02x}",
        ((nanos / 1000) as u32) & 0x00ff_ffff,
        (pid.wrapping_add(nanos as u32)) & 0xffff,
        tag
    );
    let mut out = [b'0'; 20];
    let b = s.as_bytes();
    let n = b.len().min(20);
    out[..n].copy_from_slice(&b[..n]);
    out
}

#[derive(Debug, Clone)]
pub struct TransferOptions {
    pub timeout_ms: u64,
    pub pipeline: usize,
}

impl Default for TransferOptions {
    fn default() -> Self {
        TransferOptions {
            timeout_ms: 5000,
            pipeline: 8,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DownloadStats {
    pub pieces_total: usize,
    pub pieces_done: usize,
    pub resumed_pieces: usize,
    pub bad_piece_hashes: usize,
    pub bytes_downloaded: u64,
    pub peers_tried: usize,
    pub peers_used: usize,
    pub elapsed_ms: u128,
}

pub(crate) struct PeerConn {
    pub(crate) stream: TcpStream,
    buf: Vec<u8>,
}

impl PeerConn {
    pub(crate) fn connect(addr: SocketAddr, timeout: Duration) -> Result<Self> {
        let stream = TcpStream::connect_timeout(&addr, timeout)?;
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        let _ = stream.set_nodelay(true);
        Ok(PeerConn {
            stream,
            buf: Vec::new(),
        })
    }

    pub(crate) fn new(stream: TcpStream) -> Self {
        PeerConn {
            stream,
            buf: Vec::new(),
        }
    }

    pub(crate) fn send(&mut self, m: &PeerMessage) -> Result<()> {
        self.stream.write_all(&m.encode())?;
        Ok(())
    }

    pub(crate) fn read_message(&mut self) -> Result<PeerMessage> {
        loop {
            if self.buf.len() >= 4 {
                let len =
                    u32::from_be_bytes([self.buf[0], self.buf[1], self.buf[2], self.buf[3]])
                        as usize;
                if len > MAX_MESSAGE_BYTES {
                    return terr("peer message is too large");
                }
                if self.buf.len() >= 4 + len {
                    let (msg, used) = PeerMessage::decode(&self.buf)
                        .ok_or_else(|| crate::TorrentError("invalid peer message".into()))?;
                    if used != 4 + len {
                        return terr("invalid peer message length");
                    }
                    self.buf.drain(..used);
                    return Ok(msg);
                }
            }
            let mut tmp = [0u8; 16 * 1024];
            let n = self.stream.read(&mut tmp)?;
            if n == 0 {
                return terr("peer closed the connection");
            }
            self.buf.extend_from_slice(&tmp[..n]);
            if self.buf.len() > MAX_MESSAGE_BYTES + 64 * 1024 {
                return terr("peer sent too much data");
            }
        }
    }
}

fn set_bitfield(dst: &mut [bool], bits: &[u8]) {
    for (i, slot) in dst.iter_mut().enumerate() {
        let byte = bits.get(i / 8).copied().unwrap_or(0);
        *slot = (byte & (0x80 >> (i % 8))) != 0;
    }
}

fn fetch_piece(
    conn: &mut PeerConn,
    meta: &TorrentMeta,
    index: usize,
    opts: &TransferOptions,
    stats: &mut DownloadStats,
) -> Result<Vec<u8>> {
    let plen = meta.expected_piece_len(index);
    if plen == 0 {
        return terr("empty piece");
    }
    let blocks: Vec<(u32, u32)> = (0..plen)
        .step_by(BLOCK_SIZE as usize)
        .map(|b| (b as u32, (plen - b).min(BLOCK_SIZE as usize) as u32))
        .collect();
    let mut data = vec![0u8; plen];
    let mut got = vec![false; blocks.len()];
    let mut next_req = 0usize;
    let mut completed = 0usize;
    let window = opts.pipeline.max(1);
    let stall_limit = Duration::from_millis(opts.timeout_ms.max(500));
    let mut last_progress = Instant::now();
    while next_req < blocks.len() && next_req < window {
        conn.send(&PeerMessage::Request {
            index: index as u32,
            begin: blocks[next_req].0,
            length: blocks[next_req].1,
        })?;
        next_req += 1;
    }
    while completed < blocks.len() {
        let msg = conn.read_message()?;
        match msg {
            PeerMessage::Piece {
                index: pi,
                begin,
                data: d,
            } => {
                if pi as usize != index {
                    return terr(format!("peer sent unexpected piece {}", pi));
                }
                let bi = blocks
                    .iter()
                    .position(|&(b, l)| b == begin && l as usize == d.len());
                let bi = match bi {
                    Some(x) => x,
                    None => {
                        return terr(format!(
                            "peer sent an unexpected block begin={} len={}",
                            begin,
                            d.len()
                        ))
                    }
                };
                if !got[bi] {
                    got[bi] = true;
                    last_progress = Instant::now();
                    let b = begin as usize;
                    data[b..b + d.len()].copy_from_slice(&d);
                    completed += 1;
                    stats.bytes_downloaded += d.len() as u64;
                }
                if next_req < blocks.len() {
                    conn.send(&PeerMessage::Request {
                        index: index as u32,
                        begin: blocks[next_req].0,
                        length: blocks[next_req].1,
                    })?;
                    next_req += 1;
                }
            }
            PeerMessage::Unchoke => {}
            PeerMessage::Choke => return terr("peer choked the connection during a piece"),
            PeerMessage::KeepAlive
            | PeerMessage::Interested
            | PeerMessage::NotInterested
            | PeerMessage::Have(_)
            | PeerMessage::Bitfield(_)
            | PeerMessage::Request { .. }
            | PeerMessage::Cancel { .. } => {}
        }
        if last_progress.elapsed() > stall_limit {
            return terr("peer stalled during a piece");
        }
    }
    if sha1(&data) != meta.pieces[index] {
        stats.bad_piece_hashes += 1;
        return terr(format!("piece {} failed the SHA-1 check", index));
    }
    Ok(data)
}

fn fetch_from_peer(
    meta: &TorrentMeta,
    store: &FileStore,
    addr: SocketAddr,
    have: &mut [bool],
    opts: &TransferOptions,
    stats: &mut DownloadStats,
) -> Result<usize> {
    let timeout = Duration::from_millis(opts.timeout_ms.max(500));
    let mut conn = PeerConn::connect(addr, timeout)?;
    let peer_id = make_peer_id(b'd');
    conn.stream.write_all(&handshake(&meta.info_hash, &peer_id))?;
    let mut hs = [0u8; 68];
    conn.stream.read_exact(&mut hs)?;
    let (ih, _pid) = parse_handshake(&hs)
        .ok_or_else(|| crate::TorrentError("peer sent an invalid handshake".into()))?;
    if ih != meta.info_hash {
        return terr("peer serves a different torrent");
    }
    let n = meta.piece_count();
    let mut peer_have = vec![false; n];
    let mut unchoked = false;
    conn.send(&PeerMessage::Interested)?;
    // Wait for Unchoke; keep Bitfield and Have messages that arrive before it.
    let wait_start = Instant::now();
    while !unchoked {
        match conn.read_message()? {
            PeerMessage::Bitfield(b) => set_bitfield(&mut peer_have, &b),
            PeerMessage::Have(i) => {
                if (i as usize) < n {
                    peer_have[i as usize] = true;
                }
            }
            PeerMessage::Unchoke => unchoked = true,
            PeerMessage::Choke => unchoked = false,
            PeerMessage::KeepAlive => {}
            _ => {}
        }
        if wait_start.elapsed() > timeout {
            return terr("peer did not unchoke within the timeout");
        }
    }
    let mut fetched = 0usize;
    loop {
        let next = (0..n).find(|&i| !have[i] && peer_have[i]);
        let idx = match next {
            Some(i) => i,
            None => break,
        };
        let data = match fetch_piece(&mut conn, meta, idx, opts, stats) {
            Ok(d) => d,
            Err(e) => {
                let _ = conn.stream.shutdown(Shutdown::Both);
                return Err(e);
            }
        };
        store.write_bytes(idx as u64 * meta.piece_length, &data)?;
        have[idx] = true;
        stats.pieces_done += 1;
        fetched += 1;
    }
    let _ = conn.stream.shutdown(Shutdown::Both);
    Ok(fetched)
}

/// Download all missing pieces from the given peers into `root`.
/// Pieces already on disk with a valid SHA-1 are kept (resume).
pub fn download(
    meta: &TorrentMeta,
    root: &Path,
    peers: &[SocketAddr],
    opts: &TransferOptions,
) -> Result<DownloadStats> {
    let started = Instant::now();
    let store = FileStore::new(meta, root)?;
    let n = meta.piece_count();
    if n == 0 {
        return terr("torrent has no pieces");
    }
    let mut have = store.scan_existing();
    let resumed = have.iter().filter(|&&h| h).count();
    let mut stats = DownloadStats {
        pieces_total: n,
        pieces_done: resumed,
        resumed_pieces: resumed,
        ..Default::default()
    };
    if resumed == n {
        store.verify_complete()?;
        stats.elapsed_ms = started.elapsed().as_millis();
        return Ok(stats);
    }
    if peers.is_empty() {
        return terr("no peers to download from");
    }
    let mut last_err: Option<String> = None;
    for &addr in peers {
        if stats.pieces_done == n {
            break;
        }
        stats.peers_tried += 1;
        match fetch_from_peer(meta, &store, addr, &mut have, opts, &mut stats) {
            Ok(fetched) => {
                if fetched > 0 {
                    stats.peers_used += 1;
                }
                last_err = None;
            }
            Err(e) => {
                last_err = Some(format!("{}: {}", addr, e));
            }
        }
    }
    stats.elapsed_ms = started.elapsed().as_millis();
    if stats.pieces_done != n {
        let msg = match last_err {
            Some(e) => format!(
                "download incomplete: {}/{} pieces (last error: {})",
                stats.pieces_done, n, e
            ),
            None => format!(
                "download incomplete: {}/{} pieces (peers have no more matching pieces)",
                stats.pieces_done, n
            ),
        };
        return terr(msg);
    }
    store.verify_complete()?;
    Ok(stats)
}

/// Ask the torrent's HTTP tracker for peers (announce event "started").
pub fn discover_peers(
    meta: &TorrentMeta,
    peer_id: &[u8; 20],
    port: u16,
    timeout_ms: u64,
) -> Result<Vec<SocketAddr>> {
    if meta.announce.is_empty() {
        return terr("torrent has no tracker URL");
    }
    let url = meta.announce_url(peer_id, port, 0, 0, meta.total_length, "started");
    let resp = crate::metainfo::http_announce(&url, timeout_ms)?;
    if let Some(f) = resp.failure {
        return terr(format!("tracker refused announce: {}", f));
    }
    Ok(resp.peers)
}
