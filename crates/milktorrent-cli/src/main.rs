use milktorrent::metainfo::TorrentMeta;
use milktorrent::parse_magnet;
use std::env;
use std::fs;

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

fn run(args: &[String]) -> Result<(), String> {
    if args.is_empty() { return Err("usage: milktorrent <create|info|verify|magnet|parse-magnet> ...".into()); }
    match args[0].as_str() {
        "create" => {
            if args.len() < 4 || args.len() > 5 { return Err("usage: milktorrent create <file> <tracker_url> <out.torrent> [piece_size]".into()); }
            let data = fs::read(&args[1]).map_err(|e| format!("{}: {}", args[1], e))?;
            let piece_size: u64 = if args.len() == 5 { args[4].parse().map_err(|_| "bad piece_size".to_string())? } else { 262_144 };
            let name = args[1].rsplit(['/', '\\']).next().unwrap_or("file");
            let meta = TorrentMeta::create_single(name, &data, piece_size, &args[2]).map_err(|e| e.to_string())?;
            fs::write(&args[3], meta.to_torrent_bytes()).map_err(|e| format!("{}: {}", args[3], e))?;
            println!("created {} pieces={} info_hash={}", args[3], meta.piece_count(), meta.info_hash_hex());
        }
        "info" => {
            if args.len() != 2 { return Err("usage: milktorrent info <file.torrent>".into()); }
            let m = load_meta(&args[1])?;
            println!("name: {}", m.name);
            println!("length: {}", m.total_length);
            println!("pieces: {}", m.piece_count());
            println!("piece_length: {}", m.piece_length);
            println!("info_hash: {}", m.info_hash_hex());
            println!("announce: {}", m.announce);
            println!("magnet: {}", m.magnet_uri());
            for f in &m.files { println!("file: {} ({} bytes)", f.path, f.length); }
        }
        "verify" => {
            if args.len() != 3 { return Err("usage: milktorrent verify <file.torrent> <data_file>".into()); }
            let m = load_meta(&args[1])?;
            let data = fs::read(&args[2]).map_err(|e| format!("{}: {}", args[2], e))?;
            let rep = m.verify_data(&data);
            println!("verify: ok={} good_pieces={} bad_pieces={} total_pieces={} total_length={}", rep.ok, rep.good_pieces, rep.bad_pieces, rep.total_pieces, rep.total_length);
            for msg in &rep.messages { eprintln!("  {}", msg); }
            if !rep.ok { return Err("piece verification failed".into()); }
        }
        "magnet" => {
            if args.len() != 2 { return Err("usage: milktorrent magnet <file.torrent>".into()); }
            println!("{}", load_meta(&args[1])?.magnet_uri());
        }
        "parse-magnet" => {
            if args.len() != 2 { return Err("usage: milktorrent parse-magnet <magnet_uri>".into()); }
            let m = parse_magnet(&args[1]).map_err(|e| e.to_string())?;
            println!("info_hash={} name={} trackers={}", milktorrent::hex(&m.info_hash), m.name.unwrap_or_default(), m.trackers.len());
        }
        other => return Err(format!("unknown command {}", other)),
    }
    Ok(())
}
