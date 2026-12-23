//! milkserv: MILKOS Cloud desktop server (beta, version 0.2.0).
//!
//! Runs the MILKOS desktop in memory on a cloud Linux host. A thin client connects over TCP,
//! authenticates with a shared token (challenge-response, the token is not sent), receives
//! run-length encoded frames and sends keyboard and mouse input.
//! Cloud storage (MILKDRIVE image, downloads, Wine environments, backups) lives in --data-dir.

use milkcloud::rle::encode_frame;
use milkcloud::{
    auth_digest, encode_message, read_msg, verify_digest, write_msg, Hello, Message, Welcome,
    NONCE_LEN, PROTOCOL_VERSION,
};
use milkdesk::fb::Framebuffer;
use milkdesk::state::{self, Desktop};
use std::collections::{HashMap, VecDeque};
use std::env;
use std::fs;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

const VERSION: &str = "0.2.0";

fn log(msg: &str) {
    println!("{}", msg);
}

struct Config {
    listen: String,
    data_dir: String,
    token: String,
    width: i32,
    height: i32,
}

fn usage() {
    println!("milkserv {} - MILKOS Cloud desktop server", VERSION);
    println!("usage: milkserv [--listen HOST:PORT] [--data-dir DIR] [--token TOKEN] [--width N] [--height N]");
    println!("  --listen    default 127.0.0.1:7000 (use 0.0.0.0:7000 in a cloud server)");
    println!("  --data-dir  cloud storage directory, default ./milkos-cloud-data");
    println!("  --token     shared cloud token; if omitted a random token is generated and printed");
    println!("  --width/--height  remote desktop size, default 1280x800");
}

fn take_value(argv: &[String], i: &mut usize, key: &str) -> Result<String, String> {
    *i += 1;
    argv.get(*i).cloned().ok_or_else(|| format!("missing value for {}", key))
}

fn parse_args() -> Result<Config, String> {
    let mut cfg = Config {
        listen: "127.0.0.1:7000".into(),
        data_dir: "milkos-cloud-data".into(),
        token: String::new(),
        width: 1280,
        height: 800,
    };
    let argv: Vec<String> = env::args().skip(1).collect();
    let mut i = 0;
    while i < argv.len() {
        let key = argv[i].as_str();
        match key {
            "--help" | "-h" => {
                usage();
                std::process::exit(0);
            }
            "--listen" => cfg.listen = take_value(&argv, &mut i, key)?,
            "--data-dir" => cfg.data_dir = take_value(&argv, &mut i, key)?,
            "--token" => cfg.token = take_value(&argv, &mut i, key)?,
            "--width" => cfg.width = take_value(&argv, &mut i, key)?.parse().map_err(|_| "bad --width".to_string())?,
            "--height" => cfg.height = take_value(&argv, &mut i, key)?.parse().map_err(|_| "bad --height".to_string())?,
            other => return Err(format!("unknown argument {}", other)),
        }
        i += 1;
    }
    if cfg.width < 320 || cfg.width > 2560 || cfg.height < 240 || cfg.height > 1600 {
        return Err("size out of range: width 320..2560, height 240..1600".into());
    }
    Ok(cfg)
}

#[derive(Clone, Debug)]
enum InEvent {
    Key(u16, bool),
    Mouse(i16, i16),
    Button(u8, bool),
}

struct Shared {
    token: String,
    session_id: String,
    width: u16,
    height: u16,
    clients: Mutex<HashMap<u64, mpsc::SyncSender<Arc<Vec<u8>>>>>,
    next_id: AtomicU64,
    inputs: Mutex<VecDeque<InEvent>>,
    new_client: AtomicBool,
    max_clients: usize,
}

fn random_bytes(n: usize) -> Vec<u8> {
    let mut buf = vec![0u8; n];
    if let Ok(mut f) = fs::File::open("/dev/urandom") {
        if f.read_exact(&mut buf).is_ok() {
            return buf;
        }
    }
    let mut seed = (state::unix_ms() as u64) ^ ((std::process::id() as u64) << 32) | 1;
    for b in buf.iter_mut() {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        *b = seed as u8;
    }
    buf
}

/// Create the cloud system MILKDRIVE (16 MiB MilkFS volume) inside the server data directory.
fn ensure_system_drive(data: &Path) -> Result<PathBuf, String> {
    let dir = data.join("drives");
    let path = dir.join("system.milkdrive");
    if path.exists() {
        return Ok(path);
    }
    let blocks: u64 = 4096; // 16 MiB cloud system drive
    let mut img = milkdrive::create(blocks, "MILKCLOUD", "MILKFILES", 256).map_err(|e| e.to_string())?;
    {
        let payload = milkdrive::fs_slice_mut(&mut img).map_err(|e| e.to_string())?;
        let mut vol = milkfs::Volume::mount(payload).map_err(|e| e.to_string())?;
        let root = vol.lookup("/").map_err(|e| e.to_string())?;
        let etc = vol.mkdir_at(root, "etc").map_err(|e| e.to_string())?;
        vol.create_file_at(etc, "motd", b"MILKOS Cloud desktop.\nThis MILKDRIVE lives in the cloud server data directory.\n").map_err(|e| e.to_string())?;
        vol.create_file_at(etc, "hosts", b"127.0.0.1 localhost milkos-cloud\n").map_err(|e| e.to_string())?;
        vol.mkdir_at(root, "docs").map_err(|e| e.to_string())?;
        vol.write_path("/docs/cloud.txt", b"MILKOS Cloud beta: this MILKDRIVE is stored on the server, not on the client.\nOpen Files to browse it from a diskless client.\n").map_err(|e| e.to_string())?;
        vol.write_path("/welcome.txt", b"Welcome to MILKOS Cloud beta 0.2.0.\nOpen Files to browse this cloud drive. Open MilkFS to check it.\n").map_err(|e| e.to_string())?;
        let big = "MILKOS CLOUD ".repeat(200);
        vol.write_path("/big.txt", big.as_bytes()).map_err(|e| e.to_string())?;
        let rep = vol.fsck();
        if !rep.ok {
            return Err(format!("fsck of new cloud drive failed: {:?}", rep.errors));
        }
    }
    fs::write(&path, &img).map_err(|e| format!("write {}: {}", path.display(), e))?;
    Ok(path)
}

fn sanitize(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_graphic() && *c != '=').take(32).collect()
}

fn handle_client(mut stream: TcpStream, shared: Arc<Shared>) {
    let peer = stream.peer_addr().map(|a| a.to_string()).unwrap_or_else(|_| "?".into());
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
    let nonce_vec = random_bytes(NONCE_LEN);
    let mut nonce = [0u8; NONCE_LEN];
    nonce.copy_from_slice(&nonce_vec);
    if write_msg(&mut stream, &Message::Challenge(nonce)).is_err() {
        return;
    }
    let hello: Hello = match read_msg(&mut stream) {
        Ok(Message::Hello(h)) => h,
        Ok(_) => {
            let _ = write_msg(&mut stream, &Message::Error("EXPECTED HELLO".into()));
            return;
        }
        Err(_) => return,
    };
    if hello.version != PROTOCOL_VERSION {
        let _ = write_msg(&mut stream, &Message::Error(format!("BAD PROTOCOL VERSION (SERVER {})", PROTOCOL_VERSION)));
        log(&format!("MILKSERV-CLIENT auth=fail reason=version peer={}", peer));
        return;
    }
    let expected = auth_digest(&nonce, shared.token.as_bytes());
    if !verify_digest(&hello.auth, &expected) {
        let _ = write_msg(&mut stream, &Message::Error("AUTH FAILED - CHECK THE CLOUD TOKEN".into()));
        log(&format!("MILKSERV-CLIENT auth=fail reason=token peer={}", peer));
        return;
    }
    {
        let clients = shared.clients.lock().unwrap();
        if clients.len() >= shared.max_clients {
            let _ = write_msg(&mut stream, &Message::Error("SESSION FULL - TOO MANY CLIENTS".into()));
            log(&format!("MILKSERV-CLIENT auth=ok client={} rejected=session-full peer={}", sanitize(&hello.client), peer));
            return;
        }
    }
    let resumed = !hello.session.is_empty() && hello.session == shared.session_id;
    let id = shared.next_id.fetch_add(1, Ordering::SeqCst);
    let mut writer = match stream.try_clone() {
        Ok(w) => w,
        Err(_) => return,
    };
    let (tx, rx) = mpsc::sync_channel::<Arc<Vec<u8>>>(16);
    let writer_thread = thread::spawn(move || {
        while let Ok(msg) = rx.recv() {
            if writer.write_all(&msg).is_err() {
                break;
            }
        }
        let _ = writer.shutdown(Shutdown::Both);
    });
    let welcome = Message::Welcome(Welcome {
        width: shared.width,
        height: shared.height,
        resumed,
        session: shared.session_id.clone(),
        server: "MILKOS-CLOUD".into(),
    });
    let sent = match encode_message(&welcome) {
        Ok(bytes) => tx.send(Arc::new(bytes)).is_ok(),
        Err(_) => false,
    };
    if !sent {
        drop(tx);
        let _ = writer_thread.join();
        return;
    }
    shared.clients.lock().unwrap().insert(id, tx.clone());
    shared.new_client.store(true, Ordering::SeqCst);
    log(&format!(
        "MILKSERV-CLIENT auth=ok client={} session={} resumed={} mode={} peer={}",
        sanitize(&hello.client),
        shared.session_id,
        resumed,
        if resumed { "restore" } else { "new" },
        peer
    ));
    let _ = stream.set_read_timeout(None);
    loop {
        match read_msg(&mut stream) {
            Ok(Message::Key { code, down }) => shared.inputs.lock().unwrap().push_back(InEvent::Key(code, down)),
            Ok(Message::Mouse { dx, dy }) => shared.inputs.lock().unwrap().push_back(InEvent::Mouse(dx, dy)),
            Ok(Message::Button { button, down }) => shared.inputs.lock().unwrap().push_back(InEvent::Button(button, down)),
            Ok(Message::Ping(seq)) => {
                if let Ok(bytes) = encode_message(&Message::Pong(seq)) {
                    let _ = tx.try_send(Arc::new(bytes));
                }
            }
            Ok(Message::Bye) => break,
            Ok(_) => {}
            Err(_) => break,
        }
    }
    shared.clients.lock().unwrap().remove(&id);
    drop(tx);
    let _ = stream.shutdown(Shutdown::Both);
    let _ = writer_thread.join();
    log(&format!(
        "MILKSERV-CLIENT-DISCONNECT client={} session={} (session kept for reconnect)",
        sanitize(&hello.client),
        shared.session_id
    ));
}

fn main() {
    let cfg = match parse_args() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("milkserv: {}\nmilkserv: use --help", e);
            std::process::exit(2);
        }
    };
    println!("MILKSERV-START version={} protocol={}", VERSION, PROTOCOL_VERSION);
    let data = PathBuf::from(&cfg.data_dir);
    if let Err(e) = fs::create_dir_all(&data) {
        eprintln!("milkserv: cannot create data dir {}: {}", data.display(), e);
        std::process::exit(1);
    }
    let data = fs::canonicalize(&data).unwrap_or(data);
    for sub in ["drives", "winenvs", "backups", "downloads", "logs"] {
        let _ = fs::create_dir_all(data.join(sub));
    }
    let disk = match ensure_system_drive(&data) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("milkserv: cloud drive: {}", e);
            std::process::exit(1);
        }
    };
    env::set_var("MILKOS_DISK", &disk);
    env::set_var("MILKOS_MILKDRIVE_DIR", data.join("drives"));
    env::set_var("MILKOS_NO_LOCAL_INPUT", "1");
    println!(
        "MILKSERV-DATA dir={} disk={} dirs=drives,winenvs,backups,downloads,logs",
        data.display(),
        disk.display()
    );
    let fb = Framebuffer::memory(cfg.width, cfg.height);
    let mut desktop = Desktop::new(fb);
    println!("MILKSERV-DESKTOP {}x{} renderer=milkdesk", cfg.width, cfg.height);

    let token = if cfg.token.is_empty() {
        let generated = milktorrent::hex(&random_bytes(12));
        println!("MILKSERV-TOKEN-GENERATED {}", generated);
        generated
    } else {
        cfg.token.clone()
    };
    let session_id = milktorrent::hex(&random_bytes(8));
    let shared = Arc::new(Shared {
        token,
        session_id,
        width: cfg.width as u16,
        height: cfg.height as u16,
        clients: Mutex::new(HashMap::new()),
        next_id: AtomicU64::new(1),
        inputs: Mutex::new(VecDeque::new()),
        new_client: AtomicBool::new(true),
        max_clients: 8,
    });
    let listener = match TcpListener::bind(&cfg.listen) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("milkserv: bind {}: {}", cfg.listen, e);
            std::process::exit(1);
        }
    };
    let local = listener.local_addr().map(|a| a.to_string()).unwrap_or_else(|_| cfg.listen.clone());
    println!("MILKSERV-LISTEN {} session={} auth=challenge-sha1", local, shared.session_id);
    {
        let shared = Arc::clone(&shared);
        thread::spawn(move || {
            for conn in listener.incoming() {
                match conn {
                    Ok(stream) => {
                        let s = Arc::clone(&shared);
                        thread::spawn(move || handle_client(stream, s));
                    }
                    Err(e) => eprintln!("MILKSERV-ACCEPT-ERROR {}", e),
                }
            }
        });
    }

    let mut last_render_ms = 0u64;
    let mut last_minute = state::unix_secs() / 60;
    let mut last_tick = state::unix_secs();
    loop {
        loop {
            let ev = shared.inputs.lock().unwrap().pop_front();
            match ev {
                Some(InEvent::Key(code, down)) => desktop.inject_key(code, down),
                Some(InEvent::Mouse(dx, dy)) => desktop.inject_mouse_move(dx as i32, dy as i32),
                Some(InEvent::Button(button, down)) => {
                    if button == 1 {
                        desktop.inject_mouse_button(down);
                    }
                }
                None => break,
            }
        }
        if shared.new_client.swap(false, Ordering::SeqCst) {
            desktop.dirty = true;
        }
        let now_s = state::unix_secs();
        let now_ms = state::unix_ms();
        if now_s / 60 != last_minute {
            last_minute = now_s / 60;
            desktop.dirty = true;
        }
        if desktop.needs_clock_tick() && now_s != last_tick {
            last_tick = now_s;
            desktop.dirty = true;
        }
        if desktop.dirty && now_ms.saturating_sub(last_render_ms) >= 60 {
            desktop.render();
            desktop.dirty = false;
            last_render_ms = now_ms;
            let pixels = desktop.fb.snapshot_rgb();
            let frame = encode_frame(&pixels, shared.width, shared.height);
            match encode_message(&Message::Frame(frame)) {
                Ok(bytes) => {
                    let arc = Arc::new(bytes);
                    let clients = shared.clients.lock().unwrap();
                    let mut delivered = 0usize;
                    for tx in clients.values() {
                        if tx.try_send(arc.clone()).is_ok() {
                            delivered += 1;
                        }
                    }
                    println!(
                        "MILKSERV-FRAME frame={} bytes={} clients={} delivered={}",
                        desktop.render_count,
                        arc.len(),
                        clients.len(),
                        delivered
                    );
                }
                Err(e) => eprintln!("MILKSERV-FRAME-ERROR {}", e),
            }
        }
        thread::sleep(Duration::from_millis(15));
    }
}
