use milktorrent::bencode::{decode, Value};
use milktorrent::metainfo::{http_announce, parse_tracker_response, TorrentMeta};
use milktorrent::sha1::sha1;
use milktorrent::wire::{handshake, parse_handshake, PeerMessage};
use milktorrent::{hex, parse_magnet};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpListener;

#[test]
fn sha1_known_vectors() {
    assert_eq!(hex(&sha1(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
    assert_eq!(hex(&sha1(b"abc")), "a9993e364706816aba3e25717850c26c9cd0d89d");
    assert_eq!(hex(&sha1(&vec![b'a'; 1000])).len(), 40);
}

#[test]
fn bencode_roundtrip_and_errors() {
    let raw = b"d3:bar4:spam3:fooi42e4:listli1e3:abcee";
    let v = decode(raw).unwrap();
    assert_eq!(v.get("foo").and_then(|x| x.as_int()), Some(42));
    assert_eq!(v.get("bar").and_then(|x| x.as_str()).as_deref(), Some("spam"));
    assert_eq!(v.encode(), raw.to_vec());
    assert!(decode(b"i05e").is_err());
    assert!(decode(b"i42eZZ").is_err());
    assert!(decode(b"5:hello").is_ok());
    assert!(decode(b"9:hi").is_err());
}

#[test]
fn torrent_create_verify_and_magnet() {
    let data: Vec<u8> = (0..10_000u32).map(|i| (i * 7 % 251) as u8).collect();
    let meta = TorrentMeta::create_single("milk.bin", &data, 2048, "http://127.0.0.1:6969/announce").unwrap();
    assert_eq!(meta.piece_count(), 5);
    let bytes = meta.to_torrent_bytes();
    let back = TorrentMeta::from_torrent_bytes(&bytes).unwrap();
    assert_eq!(back.info_hash_hex(), meta.info_hash_hex());
    assert_eq!(back.name, "milk.bin");
    assert_eq!(back.piece_length, 2048);
    assert_eq!(back.total_length, 10_000);
    let rep = back.verify_data(&data);
    assert!(rep.ok, "{:?}", rep.messages);
    assert_eq!(rep.good_pieces, 5);
    let mut bad = data.clone();
    bad[3000] ^= 0xff;
    let rep = back.verify_data(&bad);
    assert!(!rep.ok);
    assert_eq!(rep.bad_pieces, 1);
    assert_eq!(rep.good_pieces, 4);
    assert!(!back.verify_data(&data[..100]).ok);
    let parsed = parse_magnet(&back.magnet_uri()).unwrap();
    assert_eq!(parsed.info_hash, back.info_hash);
    assert_eq!(parsed.name.as_deref(), Some("milk.bin"));
    assert!(parse_magnet("magnet:?xt=urn:btih:zz").is_err());
    let url = back.announce_url(&[b'p'; 20], 6881, 0, 0, data.len() as u64, "started");
    assert!(url.starts_with("http://127.0.0.1:6969/announce?info_hash="));
    assert!(url.contains("&port=6881"));
    assert!(url.contains("&event=started"));
}

#[test]
fn tracker_response_and_http_announce() {
    let mut d = BTreeMap::new();
    d.insert(b"interval".to_vec(), Value::Int(900));
    d.insert(b"peers".to_vec(), Value::Bytes(vec![127, 0, 0, 1, 0x1a, 0xe1]));
    let body = Value::Dict(d).encode();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let body2 = body.clone();
    let handle = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        let mut buf = [0u8; 2048];
        let _ = s.read(&mut buf);
        let header = format!("HTTP/1.0 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\r\n", body2.len());
        s.write_all(header.as_bytes()).unwrap();
        s.write_all(&body2).unwrap();
    });
    let url = format!("http://{}/announce?info_hash=abc", addr);
    let resp = http_announce(&url, 3000).unwrap();
    handle.join().unwrap();
    assert_eq!(resp.interval, 900);
    assert_eq!(resp.peers.len(), 1);
    assert_eq!(resp.peers[0].to_string(), "127.0.0.1:6881");
    let mut d = BTreeMap::new();
    d.insert(b"failure reason".to_vec(), Value::bytes("nope"));
    let r = parse_tracker_response(&Value::Dict(d).encode()).unwrap();
    assert_eq!(r.failure.as_deref(), Some("nope"));
    assert!(http_announce("https://example.com/announce", 100).is_err());
}

#[test]
fn peer_wire_roundtrip() {
    let hs = handshake(&[1u8; 20], &[2u8; 20]);
    assert_eq!(hs.len(), 68);
    let (ih, pid) = parse_handshake(&hs).unwrap();
    assert_eq!(ih, [1u8; 20]);
    assert_eq!(pid, [2u8; 20]);
    let msgs = vec![
        PeerMessage::KeepAlive,
        PeerMessage::Choke,
        PeerMessage::Unchoke,
        PeerMessage::Interested,
        PeerMessage::NotInterested,
        PeerMessage::Have(7),
        PeerMessage::Bitfield(vec![0xff, 0x0f]),
        PeerMessage::Request { index: 1, begin: 0, length: 16384 },
        PeerMessage::Piece { index: 1, begin: 0, data: vec![9, 8, 7] },
        PeerMessage::Cancel { index: 1, begin: 0, length: 16384 },
    ];
    for m in msgs {
        let enc = m.encode();
        let (dec, used) = PeerMessage::decode(&enc).unwrap();
        assert_eq!(dec, m);
        assert_eq!(used, enc.len());
    }
    assert!(PeerMessage::decode(&[0, 0]).is_none());
    let mut bad = hs; bad[1] ^= 1;
    assert!(parse_handshake(&bad).is_none());
}
