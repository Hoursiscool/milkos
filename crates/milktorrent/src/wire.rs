//! BitTorrent peer-wire handshake and message codec (BEP 3).

pub const PROTOCOL: &[u8; 19] = b"BitTorrent protocol";

pub fn handshake(info_hash: &[u8; 20], peer_id: &[u8; 20]) -> [u8; 68] {
    let mut out = [0u8; 68];
    out[0] = 19;
    out[1..20].copy_from_slice(PROTOCOL);
    out[28..48].copy_from_slice(info_hash);
    out[48..68].copy_from_slice(peer_id);
    out
}

pub fn parse_handshake(buf: &[u8]) -> Option<([u8; 20], [u8; 20])> {
    if buf.len() < 68 || buf[0] != 19 || &buf[1..20] != PROTOCOL { return None; }
    let mut ih = [0u8; 20];
    let mut pid = [0u8; 20];
    ih.copy_from_slice(&buf[28..48]);
    pid.copy_from_slice(&buf[48..68]);
    Some((ih, pid))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeerMessage {
    KeepAlive,
    Choke,
    Unchoke,
    Interested,
    NotInterested,
    Have(u32),
    Bitfield(Vec<u8>),
    Request { index: u32, begin: u32, length: u32 },
    Piece { index: u32, begin: u32, data: Vec<u8> },
    Cancel { index: u32, begin: u32, length: u32 },
}

impl PeerMessage {
    pub fn encode(&self) -> Vec<u8> {
        let mut payload = Vec::new();
        match self {
            PeerMessage::KeepAlive => return vec![0, 0, 0, 0],
            PeerMessage::Choke => payload.push(0),
            PeerMessage::Unchoke => payload.push(1),
            PeerMessage::Interested => payload.push(2),
            PeerMessage::NotInterested => payload.push(3),
            PeerMessage::Have(i) => { payload.push(4); payload.extend_from_slice(&i.to_be_bytes()); }
            PeerMessage::Bitfield(b) => { payload.push(5); payload.extend_from_slice(b); }
            PeerMessage::Request { index, begin, length } => {
                payload.push(6);
                payload.extend_from_slice(&index.to_be_bytes());
                payload.extend_from_slice(&begin.to_be_bytes());
                payload.extend_from_slice(&length.to_be_bytes());
            }
            PeerMessage::Piece { index, begin, data } => {
                payload.push(7);
                payload.extend_from_slice(&index.to_be_bytes());
                payload.extend_from_slice(&begin.to_be_bytes());
                payload.extend_from_slice(data);
            }
            PeerMessage::Cancel { index, begin, length } => {
                payload.push(8);
                payload.extend_from_slice(&index.to_be_bytes());
                payload.extend_from_slice(&begin.to_be_bytes());
                payload.extend_from_slice(&length.to_be_bytes());
            }
        }
        let mut out = (payload.len() as u32).to_be_bytes().to_vec();
        out.extend_from_slice(&payload);
        out
    }

    pub fn decode(buf: &[u8]) -> Option<(PeerMessage, usize)> {
        if buf.len() < 4 { return None; }
        let len = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
        if len == 0 { return Some((PeerMessage::KeepAlive, 4)); }
        if len > 2 * 1024 * 1024 || buf.len() < 4 + len { return None; }
        let p = &buf[4..4 + len];
        let msg = match p[0] {
            0 if len == 1 => PeerMessage::Choke,
            1 if len == 1 => PeerMessage::Unchoke,
            2 if len == 1 => PeerMessage::Interested,
            3 if len == 1 => PeerMessage::NotInterested,
            4 if len == 5 => PeerMessage::Have(be32(&p[1..5])),
            5 => PeerMessage::Bitfield(p[1..].to_vec()),
            6 if len == 13 => PeerMessage::Request { index: be32(&p[1..5]), begin: be32(&p[5..9]), length: be32(&p[9..13]) },
            7 if len >= 9 => PeerMessage::Piece { index: be32(&p[1..5]), begin: be32(&p[5..9]), data: p[9..].to_vec() },
            8 if len == 13 => PeerMessage::Cancel { index: be32(&p[1..5]), begin: be32(&p[5..9]), length: be32(&p[9..13]) },
            _ => return None,
        };
        Some((msg, 4 + len))
    }
}

fn be32(b: &[u8]) -> u32 { u32::from_be_bytes([b[0], b[1], b[2], b[3]]) }
