//! Peer seeding for MILKOS beta (BEP 3): serve verified local data to peers over TCP.
//! Seeding is read-only: it never writes to the source files.

use crate::metainfo::TorrentMeta;
use crate::store::FileStore;
use crate::transfer::PeerConn;
use crate::wire::{handshake, parse_handshake, PeerMessage};
use crate::Result;
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::time::Duration;

pub const MAX_BLOCK_REQUEST: u32 = 128 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SeedStats {
    pub connections: u64,
    pub requests_served: u64,
    pub bytes_uploaded: u64,
    pub completed_connections: u64,
    pub rejected_handshakes: u64,
}

/// Serve one peer connection. Never writes to disk.
pub fn serve_connection(
    meta: &TorrentMeta,
    store: &FileStore,
    mut stream: TcpStream,
    peer_id: &[u8; 20],
    timeout_ms: u64,
) -> Result<SeedStats> {
    let timeout = Duration::from_millis(timeout_ms.max(500));
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    let _ = stream.set_nodelay(true);
    let mut stats = SeedStats::default();
    let mut hs = [0u8; 68];
    if stream.read_exact(&mut hs).is_err() {
        stats.rejected_handshakes += 1;
        return Ok(stats);
    }
    let (ih, _pid) = match parse_handshake(&hs) {
        Some(x) => x,
        None => {
            stats.rejected_handshakes += 1;
            return Ok(stats);
        }
    };
    if ih != meta.info_hash {
        stats.rejected_handshakes += 1;
        return Ok(stats);
    }
    let n = meta.piece_count();
    let mut bf = vec![0u8; n.div_ceil(8)];
    for (i, b) in bf.iter_mut().enumerate() {
        let bit = i * 8;
        for j in 0..8 {
            if bit + j < n {
                *b |= 0x80 >> j;
            }
        }
    }
    let mut conn = PeerConn::new(stream);
    conn.stream.write_all(&handshake(&meta.info_hash, peer_id))?;
    if conn.send(&PeerMessage::Bitfield(bf)).is_err() {
        return Ok(stats);
    }
    stats.completed_connections = 1;
    let mut unchoked = false;
    loop {
        let msg = match conn.read_message() {
            Ok(m) => m,
            Err(_) => break,
        };
        match msg {
            PeerMessage::Interested => {
                if !unchoked {
                    if conn.send(&PeerMessage::Unchoke).is_err() {
                        break;
                    }
                    unchoked = true;
                }
            }
            PeerMessage::Request {
                index,
                begin,
                length,
            } => {
                let idx = index as usize;
                if idx >= n
                    || length == 0
                    || length > MAX_BLOCK_REQUEST
                    || begin
                        .checked_add(length)
                        .map_or(true, |end| end as usize > meta.expected_piece_len(idx))
                {
                    break;
                }
                let offset = idx as u64 * meta.piece_length + begin as u64;
                let data = match store.read_bytes(offset, length as usize) {
                    Ok(d) => d,
                    Err(_) => break,
                };
                if conn
                    .send(&PeerMessage::Piece {
                        index,
                        begin,
                        data,
                    })
                    .is_err()
                {
                    break;
                }
                stats.requests_served += 1;
                stats.bytes_uploaded += length as u64;
            }
            PeerMessage::KeepAlive
            | PeerMessage::Choke
            | PeerMessage::Unchoke
            | PeerMessage::NotInterested
            | PeerMessage::Have(_)
            | PeerMessage::Bitfield(_)
            | PeerMessage::Piece { .. }
            | PeerMessage::Cancel { .. } => {}
        }
    }
    let _ = conn.stream.shutdown(Shutdown::Both);
    Ok(stats)
}

/// Verify the source data, listen on `bind`, and serve peers.
/// `max_connections = None` serves until the process is stopped.
/// `on_ready` runs after bind and before the first accept; an error there stops the server.
pub fn seed_serve<F>(
    meta: &TorrentMeta,
    root: &Path,
    bind: &str,
    max_connections: Option<u64>,
    timeout_ms: u64,
    peer_id: &[u8; 20],
    on_ready: F,
) -> Result<SeedStats>
where
    F: FnOnce(SocketAddr) -> Result<()>,
{
    let store = FileStore::new(meta, root)?;
    store.verify_complete()?;
    let listener = TcpListener::bind(bind)?;
    let addr = listener.local_addr()?;
    on_ready(addr)?;
    let mut total = SeedStats::default();
    let mut handles = Vec::new();
    let mut accepted: u64 = 0;
    loop {
        if let Some(m) = max_connections {
            if accepted >= m {
                break;
            }
        }
        let (stream, _peer) = listener.accept()?;
        accepted += 1;
        total.connections += 1;
        let meta_c = meta.clone();
        let store_c = store.clone();
        let pid = *peer_id;
        let h = std::thread::spawn(move || {
            serve_connection(&meta_c, &store_c, stream, &pid, timeout_ms)
        });
        handles.push(h);
    }
    for h in handles {
        if let Ok(Ok(s)) = h.join() {
            total.requests_served += s.requests_served;
            total.bytes_uploaded += s.bytes_uploaded;
            total.completed_connections += s.completed_connections;
            total.rejected_handshakes += s.rejected_handshakes;
        }
    }
    Ok(total)
}
