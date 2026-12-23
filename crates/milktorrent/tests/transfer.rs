use milktorrent::bencode::Value;
use milktorrent::metainfo::{http_announce, parse_tracker_response, TorrentFile, TorrentMeta};
use milktorrent::sha1::sha1;
use milktorrent::tracker::{serve_tracker, Tracker};
use milktorrent::transfer::{self, FileStore, TransferOptions};
use milktorrent::wire::{handshake, parse_handshake, PeerMessage};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

fn temp_base(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "milktorrent-test-{}-{}",
        std::process::id(),
        tag
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn sample_data(n: usize) -> Vec<u8> {
    (0..n as u32)
        .map(|i| ((i * 13 + 7) % 251) as u8)
        .collect()
}

fn start_seeder(
    meta: &TorrentMeta,
    root: &PathBuf,
) -> (SocketAddr, std::thread::JoinHandle<milktorrent::Result<transfer::SeedStats>>) {
    let (tx, rx) = mpsc::channel();
    let meta_c = meta.clone();
    let root_c = root.clone();
    let h = std::thread::spawn(move || {
        transfer::seed_serve(
            &meta_c,
            &root_c,
            "127.0.0.1:0",
            Some(1),
            5000,
            &transfer::make_peer_id(b's'),
            move |addr| -> milktorrent::Result<()> {
                tx.send(addr).unwrap();
                Ok(())
            },
        )
    });
    let addr = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    (addr, h)
}

#[test]
fn download_and_seed_over_tcp() {
    let data = sample_data(70_000);
    let meta = TorrentMeta::create_single("milk.bin", &data, 16_384, "").unwrap();
    assert_eq!(meta.piece_count(), 5);
    let base = temp_base("dlseed");
    let seed_dir = base.join("seed");
    let dl_dir = base.join("dl");
    fs::create_dir_all(&seed_dir).unwrap();
    fs::create_dir_all(&dl_dir).unwrap();
    fs::write(seed_dir.join("milk.bin"), &data).unwrap();

    let (addr, h) = start_seeder(&meta, &seed_dir);
    let opts = TransferOptions {
        timeout_ms: 4000,
        pipeline: 4,
    };
    let stats = transfer::download(&meta, &dl_dir, &[addr], &opts).unwrap();
    assert_eq!(stats.pieces_total, 5);
    assert_eq!(stats.pieces_done, 5);
    assert_eq!(stats.resumed_pieces, 0);
    assert_eq!(stats.bad_piece_hashes, 0);
    assert_eq!(stats.bytes_downloaded, 70_000);
    assert_eq!(stats.peers_used, 1);
    assert_eq!(fs::read(dl_dir.join("milk.bin")).unwrap(), data);
    let sstats = h.join().unwrap().unwrap();
    assert_eq!(sstats.connections, 1);
    assert!(sstats.requests_served >= 5);
    assert_eq!(sstats.bytes_uploaded, 70_000);
    assert_eq!(sstats.rejected_handshakes, 0);
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn download_resumes_valid_pieces() {
    let data = sample_data(70_000);
    let meta = TorrentMeta::create_single("milk.bin", &data, 16_384, "").unwrap();
    let base = temp_base("resume");
    let seed_dir = base.join("seed");
    let dl_dir = base.join("dl");
    fs::create_dir_all(&seed_dir).unwrap();
    fs::create_dir_all(&dl_dir).unwrap();
    fs::write(seed_dir.join("milk.bin"), &data).unwrap();
    // Two valid pieces, then garbage where the other three pieces must go.
    let mut partial = data.clone();
    for b in partial.iter_mut().skip(2 * 16_384) {
        *b = 0;
    }
    fs::write(dl_dir.join("milk.bin"), &partial).unwrap();

    let (addr, h) = start_seeder(&meta, &seed_dir);
    let opts = TransferOptions {
        timeout_ms: 4000,
        pipeline: 4,
    };
    let stats = transfer::download(&meta, &dl_dir, &[addr], &opts).unwrap();
    assert_eq!(stats.pieces_done, 5);
    assert_eq!(stats.resumed_pieces, 2);
    assert_eq!(stats.bytes_downloaded, 70_000 - 2 * 16_384);
    assert_eq!(fs::read(dl_dir.join("milk.bin")).unwrap(), data);
    let sstats = h.join().unwrap().unwrap();
    assert_eq!(sstats.bytes_uploaded, 70_000 - 2 * 16_384);
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn corrupt_peer_is_rejected_and_good_peer_completes() {
    let data = sample_data(70_000);
    let meta = TorrentMeta::create_single("milk.bin", &data,16_384, "").unwrap();
    let base = temp_base("corrupt");
    let good_dir = base.join("good");
    let bad_dir = base.join("bad");
    let dl_dir = base.join("dl");
    fs::create_dir_all(&good_dir).unwrap();
    fs::create_dir_all(&bad_dir).unwrap();
    fs::create_dir_all(&dl_dir).unwrap();
    fs::write(good_dir.join("milk.bin"), &data).unwrap();
    let mut bad = data.clone();
    bad[10] ^= 0xff;
    fs::write(bad_dir.join("milk.bin"), &bad).unwrap();

    // A corrupt seeder built directly on a bad store (no source verification).
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let bad_addr = listener.local_addr().unwrap();
    let bad_meta = meta.clone();
    let bad_store = FileStore::new(&meta, &bad_dir).unwrap();
    let bad_handle = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        transfer::serve_connection(&bad_meta, &bad_store, stream, &transfer::make_peer_id(b'x'), 5000)
            .unwrap()
    });

    let (good_addr, good_handle) = start_seeder(&meta, &good_dir);
    let opts = TransferOptions {
        timeout_ms: 4000,
        pipeline: 4,
    };
    let stats = transfer::download(&meta, &dl_dir, &[bad_addr, good_addr], &opts).unwrap();
    assert_eq!(stats.pieces_done, 5);
    assert!(stats.bad_piece_hashes >= 1, "bad piece was not rejected");
    assert_eq!(stats.peers_tried, 2);
    assert_eq!(stats.peers_used, 1);
    assert_eq!(fs::read(dl_dir.join("milk.bin")).unwrap(), data);
    let bad_stats = bad_handle.join().unwrap();
    assert!(bad_stats.requests_served >= 1);
    let good_stats = good_handle.join().unwrap().unwrap();
    assert_eq!(good_stats.bytes_uploaded, 70_000);
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn seeder_refuses_corrupt_source() {
    let data = sample_data(40_000);
    let meta = TorrentMeta::create_single("milk.bin", &data, 16_384, "").unwrap();
    let base = temp_base("badsource");
    let dir = base.join("seed");
    fs::create_dir_all(&dir).unwrap();
    let mut bad = data.clone();
    bad[100] ^= 0xff;
    fs::write(dir.join("milk.bin"), &bad).unwrap();
    let err = transfer::seed_serve(
        &meta,
        &dir,
        "127.0.0.1:0",
        Some(1),
        2000,
        &transfer::make_peer_id(b's'),
        |_| Ok(()),
    );
    assert!(err.is_err());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn unsafe_torrent_paths_are_rejected() {
    let mut info = BTreeMap::new();
    info.insert(b"name".to_vec(), Value::bytes("evil"));
    info.insert(b"piece length".to_vec(), Value::Int(16_384));
    info.insert(b"pieces".to_vec(), Value::Bytes(vec![0u8; 20]));
    let mut f = BTreeMap::new();
    f.insert(b"length".to_vec(), Value::Int(1));
    f.insert(
        b"path".to_vec(),
        Value::List(vec![Value::bytes(".."), Value::bytes("evil.txt")]),
    );
    info.insert(b"files".to_vec(), Value::List(vec![Value::Dict(f)]));
    let mut root = BTreeMap::new();
    root.insert(b"info".to_vec(), Value::Dict(info));
    let meta = TorrentMeta::from_torrent_bytes(&Value::Dict(root).encode()).unwrap();
    let base = temp_base("paths");
    assert!(FileStore::new(&meta, &base).is_err());
    let dotted = TorrentMeta::create_single("..", b"abc", 1024, "").unwrap();
    assert!(FileStore::new(&dotted, &base).is_err());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn tracker_tracks_peers_and_serves_http() {
    let data = sample_data(5000);
    let meta = TorrentMeta::create_single("milk.bin", &data, 2048, "http://tracker.invalid/announce").unwrap();
    let ih = meta.info_hash;
    let mut tr = Tracker::new(30);
    let q = |peer: &str, port: u16, ev: &str| {
        format!(
            "info_hash={}&peer_id={}&port={}&event={}&compact=1",
            milktorrent::percent_encode(&ih[..]),
            peer,
            port,
            ev
        )
    };
    let body = tr.announce(&q("seeder", 6881, "started"), "127.0.0.1:50000".parse().unwrap());
    let resp = parse_tracker_response(&body).unwrap();
    assert!(resp.failure.is_none());
    assert!(resp.peers.is_empty());
    let body = tr.announce(&q("leecher", 6882, ""), "127.0.0.1:50001".parse().unwrap());
    let resp = parse_tracker_response(&body).unwrap();
    assert_eq!(resp.peers, vec!["127.0.0.1:6881".parse::<SocketAddr>().unwrap()]);
    assert_eq!(resp.interval, 30);
    let body = tr.announce(&q("seeder", 6881, "stopped"), "127.0.0.1:50000".parse().unwrap());
    let resp = parse_tracker_response(&body).unwrap();
    assert_eq!(resp.peers, vec!["127.0.0.1:6882".parse::<SocketAddr>().unwrap()]);
    assert_eq!(tr.peer_count(&ih), 1);
    let body = tr.announce("info_hash=abc&port=1", "127.0.0.1:50000".parse().unwrap());
    let resp = parse_tracker_response(&body).unwrap();
    assert!(resp.failure.is_some());

    // Real HTTP announce against a one-request tracker server.
    let (tx, rx) = mpsc::channel();
    let h = std::thread::spawn(move || {
        serve_tracker("127.0.0.1:0", 45, Some(1), move |addr| {
            tx.send(addr).unwrap();
        })
    });
    let addr = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let url = format!(
        "http://{}/announce?info_hash={}&peer_id=httpPeer&port=7000&event=started&compact=1",
        addr,
        milktorrent::percent_encode(&ih[..])
    );
    let resp = http_announce(&url, 3000).unwrap();
    assert!(resp.failure.is_none());
    assert_eq!(resp.interval, 45);
    let st = h.join().unwrap().unwrap();
    assert_eq!(st.requests, 1);
    assert_eq!(st.announces, 1);
}

#[test]
fn multi_file_download_crosses_file_boundaries() {
    let first = sample_data(10_000);
    let second: Vec<u8> = sample_data(9_000).iter().map(|b| b ^ 0x5a).collect();
    let mut all = first.clone();
    all.extend_from_slice(&second);
    let meta = TorrentMeta {
        announce: String::new(),
        name: "pack".into(),
        piece_length: 4096,
        pieces: all.chunks(4096).map(sha1).collect(),
        files: vec![
            TorrentFile { path: "a.txt".into(), length: first.len() as u64 },
            TorrentFile { path: "sub/b.txt".into(), length: second.len() as u64 },
        ],
        total_length: all.len() as u64,
        info_hash: [0u8; 20],
    };
    let meta = TorrentMeta::from_torrent_bytes(&meta.to_torrent_bytes()).unwrap();
    assert_eq!(meta.piece_count(), 5);
    let base = temp_base("multifile");
    let seed_dir = base.join("seed");
    let dl_dir = base.join("dl");
    fs::create_dir_all(seed_dir.join("sub")).unwrap();
    fs::create_dir_all(&dl_dir).unwrap();
    fs::write(seed_dir.join("a.txt"), &first).unwrap();
    fs::write(seed_dir.join("sub/b.txt"), &second).unwrap();
    let (addr, h) = start_seeder(&meta, &seed_dir);
    let opts = TransferOptions { timeout_ms: 4000, pipeline: 4 };
    let stats = transfer::download(&meta, &dl_dir, &[addr], &opts).unwrap();
    assert_eq!(stats.pieces_done, 5);
    assert_eq!(fs::read(dl_dir.join("a.txt")).unwrap(), first);
    assert_eq!(fs::read(dl_dir.join("sub/b.txt")).unwrap(), second);
    assert_eq!(h.join().unwrap().unwrap().bytes_uploaded, all.len() as u64);
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn stalled_peer_times_out() {
    let data = sample_data(40_000);
    let meta = TorrentMeta::create_single("milk.bin", &data, 16_384, "").unwrap();
    let base = temp_base("stall");
    let dl_dir = base.join("dl");
    fs::create_dir_all(&dl_dir).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let meta_c = meta.clone();
    let h = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut hs = [0u8; 68];
        s.read_exact(&mut hs).unwrap();
        assert!(parse_handshake(&hs).is_some());
        s.write_all(&handshake(&meta_c.info_hash, &transfer::make_peer_id(b'x')))
            .unwrap();
        let n = meta_c.piece_count();
        let mut bf = vec![0xffu8; n.div_ceil(8)];
        let spare = bf.len() * 8 - n;
        if spare > 0 {
            *bf.last_mut().unwrap() &= 0xffu8 << spare;
        }
        s.write_all(&PeerMessage::Bitfield(bf).encode()).unwrap();
        s.write_all(&PeerMessage::Unchoke.encode()).unwrap();
        // Keep-alive traffic only: no piece data ever arrives.
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(60));
            if s.write_all(&PeerMessage::KeepAlive.encode()).is_err() {
                break;
            }
        }
    });
    let opts = TransferOptions {
        timeout_ms: 600,
        pipeline: 4,
    };
    let started = std::time::Instant::now();
    let err = transfer::download(&meta, &dl_dir, &[addr], &opts).unwrap_err();
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "download did not time out promptly"
    );
    assert!(err.0.contains("stalled"), "unexpected error: {}", err.0);
    h.join().unwrap();
    let _ = fs::remove_dir_all(&base);
}
