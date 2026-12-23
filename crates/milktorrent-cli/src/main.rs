use milktorrent::metainfo::TorrentMeta;
use milktorrent::parse_magnet;
use milktorrent::tracker::serve_tracker;
use milktorrent::transfer::{self, TransferOptions};
use std::env;
use std::fs;
use std::net::{SocketAddr, ToSocketAddrs};
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if let Err(e) = run(&args) {
        eprintln!("milktorrent: {}", e);
        std::process::exit(1);
    }
}

fn load_meta(path: &str) -> Result<TorrentMeta, String> {
    let data = fs::read(path).map_err(|e| format!("{}: {}", path, e))?;
    TorrentMeta::from_torrent_bytes(&data).map_err(|e| e.to_string())
}

fn next_val<'a>(args: &'a [String], i: &mut usize, opt: &str) -> Result<&'a str, String> {
    *i += 1;
    args.get(*i)
        .map(|s| s.as_str())
        .ok_or_else(|| format!("{} needs a value", opt))
}

fn resolve_peer(s: &str) -> Result<SocketAddr, String> {
    if let Ok(a) = s.parse::<SocketAddr>() {
        return Ok(a);
    }
    let mut it = s
        .to_socket_addrs()
        .map_err(|e| format!("bad peer address {}: {}", s, e))?;
    it.next()
        .ok_or_else(|| format!("cannot resolve peer address {}", s))
}

fn run(args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        return Err("usage: milktorrent <create|info|verify|magnet|parse-magnet|download|seed|tracker> ...".into());
    }
    match args[0].as_str() {
        "create" => {
            if args.len() < 4 || args.len() > 5 {
                return Err("usage: milktorrent create <file> <tracker_url> <out.torrent> [piece_size]".into());
            }
            let data = fs::read(&args[1]).map_err(|e| format!("{}: {}", args[1], e))?;
            let piece_size: u64 = if args.len() == 5 {
                args[4].parse().map_err(|_| "bad piece_size".to_string())?
            } else {
                262_144
            };
            let name = args[1].rsplit(['/', '\\']).next().unwrap_or("file");
            let meta = TorrentMeta::create_single(name, &data, piece_size, &args[2])
                .map_err(|e| e.to_string())?;
            fs::write(&args[3], meta.to_torrent_bytes())
                .map_err(|e| format!("{}: {}", args[3], e))?;
            println!(
                "created {} pieces={} info_hash={}",
                args[3],
                meta.piece_count(),
                meta.info_hash_hex()
            );
        }
        "info" => {
            if args.len() != 2 {
                return Err("usage: milktorrent info <file.torrent>".into());
            }
            let m = load_meta(&args[1])?;
            println!("name: {}", m.name);
            println!("length: {}", m.total_length);
            println!("pieces: {}", m.piece_count());
            println!("piece_length: {}", m.piece_length);
            println!("info_hash: {}", m.info_hash_hex());
            println!("announce: {}", m.announce);
            println!("magnet: {}", m.magnet_uri());
            for f in &m.files {
                println!("file: {} ({} bytes)", f.path, f.length);
            }
        }
        "verify" => {
            if args.len() != 3 {
                return Err("usage: milktorrent verify <file.torrent> <data_file>".into());
            }
            let m = load_meta(&args[1])?;
            let data = fs::read(&args[2]).map_err(|e| format!("{}: {}", args[2], e))?;
            let rep = m.verify_data(&data);
            println!(
                "verify: ok={} good_pieces={} bad_pieces={} total_pieces={} total_length={}",
                rep.ok, rep.good_pieces, rep.bad_pieces, rep.total_pieces, rep.total_length
            );
            for msg in &rep.messages {
                eprintln!("  {}", msg);
            }
            if !rep.ok {
                return Err("piece verification failed".into());
            }
        }
        "magnet" => {
            if args.len() != 2 {
                return Err("usage: milktorrent magnet <file.torrent>".into());
            }
            println!("{}", load_meta(&args[1])?.magnet_uri());
        }
        "parse-magnet" => {
            if args.len() != 2 {
                return Err("usage: milktorrent parse-magnet <magnet_uri>".into());
            }
            let m = parse_magnet(&args[1]).map_err(|e| e.to_string())?;
            println!(
                "info_hash={} name={} trackers={}",
                milktorrent::hex(&m.info_hash),
                m.name.unwrap_or_default(),
                m.trackers.len()
            );
        }
        "download" => {
            if args.len() < 3 {
                return Err("usage: milktorrent download <file.torrent> <dest_dir> [--peer host:port]... [--no-tracker] [--timeout-ms N] [--pipeline N]".into());
            }
            let meta = load_meta(&args[1])?;
            let dest = PathBuf::from(&args[2]);
            let mut peers: Vec<SocketAddr> = Vec::new();
            let mut use_tracker = true;
            let mut opts = TransferOptions::default();
            let mut i = 3;
            while i < args.len() {
                match args[i].as_str() {
                    "--peer" => {
                        let v = next_val(args, &mut i, "--peer")?;
                        let addr = resolve_peer(v)?;
                        if !peers.contains(&addr) {
                            peers.push(addr);
                        }
                    }
                    "--no-tracker" => use_tracker = false,
                    "--timeout-ms" => {
                        let v = next_val(args, &mut i, "--timeout-ms")?;
                        opts.timeout_ms = v.parse().map_err(|_| "bad --timeout-ms value".to_string())?;
                    }
                    "--pipeline" => {
                        let v = next_val(args, &mut i, "--pipeline")?;
                        opts.pipeline = v.parse().map_err(|_| "bad --pipeline value".to_string())?;
                    }
                    other => return Err(format!("unknown download option {}", other)),
                }
                i += 1;
            }
            let peer_id = transfer::make_peer_id(b'd');
            if use_tracker && !meta.announce.is_empty() {
                match milktorrent::metainfo::http_announce(
                    &meta.announce_url(&peer_id, 6881, 0, 0, meta.total_length, "started"),
                    opts.timeout_ms.max(3000),
                ) {
                    Ok(resp) => match resp.failure {
                        Some(f) => println!("DOWNLOAD-TRACKER error=\"{}\"", f),
                        None => {
                            println!(
                                "DOWNLOAD-TRACKER peers={} interval={}",
                                resp.peers.len(),
                                resp.interval
                            );
                            for p in resp.peers {
                                if !peers.contains(&p) {
                                    peers.push(p);
                                }
                            }
                        }
                    },
                    Err(e) => println!("DOWNLOAD-TRACKER error=\"{}\"", e),
                }
            }
            println!(
                "DOWNLOAD-START name={} pieces={} piece_length={} dest={} peers={}",
                meta.name,
                meta.piece_count(),
                meta.piece_length,
                dest.display(),
                peers.len()
            );
            if peers.is_empty() {
                return Err("no peers: give --peer host:port or use a torrent with a working tracker".into());
            }
            let stats = match transfer::download(&meta, &dest, &peers, &opts) {
                Ok(s) => s,
                Err(e) => {
                    println!("DOWNLOAD-FAILED {}", e);
                    return Err(e.to_string());
                }
            };
            let single = meta.files.len() == 1 && meta.files[0].path == meta.name;
            let out_path = if single {
                dest.join(&meta.name)
            } else {
                dest.clone()
            };
            println!(
                "DOWNLOAD-OK pieces={} resumed={} bad_piece_hashes={} bytes={} peers_used={} peers_tried={} elapsed_ms={} path={}",
                stats.pieces_done,
                stats.resumed_pieces,
                stats.bad_piece_hashes,
                stats.bytes_downloaded,
                stats.peers_used,
                stats.peers_tried,
                stats.elapsed_ms,
                out_path.display()
            );
        }
        "seed" => {
            if args.len() < 3 {
                return Err("usage: milktorrent seed <file.torrent> <data_dir> [--bind addr:port] [--connections N] [--announce] [--timeout-ms N]".into());
            }
            let meta = load_meta(&args[1])?;
            let root = PathBuf::from(&args[2]);
            let mut bind = "127.0.0.1:6881".to_string();
            let mut connections: Option<u64> = None;
            let mut announce = false;
            let mut timeout_ms: u64 = 60_000;
            let mut i = 3;
            while i < args.len() {
                match args[i].as_str() {
                    "--bind" => {
                        let v = next_val(args, &mut i, "--bind")?;
                        bind = v.to_string();
                    }
                    "--connections" => {
                        let v = next_val(args, &mut i, "--connections")?;
                        connections = Some(v.parse().map_err(|_| "bad --connections value".to_string())?);
                    }
                    "--announce" => announce = true,
                    "--timeout-ms" => {
                        let v = next_val(args, &mut i, "--timeout-ms")?;
                        timeout_ms = v.parse().map_err(|_| "bad --timeout-ms value".to_string())?;
                    }
                    other => return Err(format!("unknown seed option {}", other)),
                }
                i += 1;
            }
            let peer_id = transfer::make_peer_id(b's');
            let stats = transfer::seed_serve(
                &meta,
                &root,
                &bind,
                connections,
                timeout_ms,
                &peer_id,
                |addr| -> milktorrent::Result<()> {
                    println!(
                        "SEEDER-READY addr={} info_hash={} name={} pieces={}",
                        addr,
                        meta.info_hash_hex(),
                        meta.name,
                        meta.piece_count()
                    );
                    if announce {
                        if meta.announce.is_empty() {
                            return Err(milktorrent::TorrentError("torrent has no tracker URL".into()));
                        }
                        let url = meta.announce_url(
                            &peer_id,
                            addr.port(),
                            0,
                            0,
                            meta.total_length,
                            "started",
                        );
                        let r = milktorrent::metainfo::http_announce(&url, 3000)?;
                        if let Some(f) = r.failure {
                            return Err(milktorrent::TorrentError(format!(
                                "tracker refused announce: {}",
                                f
                            )));
                        }
                        println!(
                            "SEEDER-ANNOUNCE ok peers={} interval={}",
                            r.peers.len(),
                            r.interval
                        );
                    }
                    Ok(())
                },
            )
            .map_err(|e| {
                let m = e.to_string();
                println!("SEED-FAILED {}", m);
                m
            })?;
            println!(
                "SEED-OK connections={} requests={} bytes_uploaded={} rejected_handshakes={}",
                stats.connections, stats.requests_served, stats.bytes_uploaded, stats.rejected_handshakes
            );
        }
        "tracker" => {
            if args.len() < 2 {
                return Err("usage: milktorrent tracker <bind_addr> [--interval N] [--max-requests N]".into());
            }
            let bind = args[1].clone();
            let mut interval: u64 = 60;
            let mut max_requests: Option<u64> = None;
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--interval" => {
                        let v = next_val(args, &mut i, "--interval")?;
                        interval = v.parse().map_err(|_| "bad --interval value".to_string())?;
                    }
                    "--max-requests" => {
                        let v = next_val(args, &mut i, "--max-requests")?;
                        max_requests = Some(v.parse().map_err(|_| "bad --max-requests value".to_string())?);
                    }
                    other => return Err(format!("unknown tracker option {}", other)),
                }
                i += 1;
            }
            let stats = serve_tracker(&bind, interval, max_requests, |addr| {
                println!("TRACKER-READY addr={} interval={}", addr, interval);
            })
            .map_err(|e| {
                let m = e.to_string();
                println!("TRACKER-FAILED {}", m);
                m
            })?;
            println!(
                "TRACKER-OK requests={} announces={} bad_requests={}",
                stats.requests, stats.announces, stats.bad_requests
            );
        }
        other => return Err(format!("unknown command {}", other)),
    }
    Ok(())
}
