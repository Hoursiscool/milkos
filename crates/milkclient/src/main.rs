//! milkclient: MILKOS Cloud thin client (beta, version 0.2.0).
//!
//! Connects a booted MILKOS client to a MILKOS Cloud server, shows the remote desktop on
//! /dev/fb0, forwards keyboard and mouse input, and shows a local offline error screen with
//! automatic reconnect and session restore. No local disk is needed.

use milkcloud::rle::decode_frame;
use milkcloud::{auth_digest, read_msg, write_msg, Hello, Message, PROTOCOL_VERSION};
use milkdesk::fb::Framebuffer;
use milkos_sys as sys;
use std::fs;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

const VERSION: &str = "0.2.0";
const CONFIG_PATH: &str = "/etc/milkos/client.conf";
const STATE_PATH: &str = "/tmp/milkclient.session";

struct Config {
    server: String,
    token: String,
    name: String,
    state_file: String,
}

enum SessionError {
    Net(String),
    Auth(String),
}

fn load_config_file(path: &str, cfg: &mut Config) {
    if let Ok(text) = fs::read_to_string(path) {
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                let v = v.trim().to_string();
                match k.trim() {
                    "server" => cfg.server = v,
                    "token" => cfg.token = v,
                    "name" => cfg.name = v,
                    "state_file" => cfg.state_file = v,
                    _ => {}
                }
            }
        }
    }
}

fn usage() {
    println!("milkclient {} - MILKOS Cloud thin client", VERSION);
    println!("usage: milkclient [--server HOST:PORT] [--token TOKEN] [--name NAME] [--state-file PATH] [--config PATH]");
    println!("  --server     MILKOS Cloud server address, for example 192.0.2.10:7000");
    println!("  --token      shared cloud token (or MILKOS_CLOUD_TOKEN)");
    println!("  --name       client name shown in the server log, default milkos-client");
    println!("  --config     config file, default /etc/milkos/client.conf (lines: server=, token=, name=)");
    println!("  --state-file reconnect session file, default /tmp/milkclient.session");
}

fn parse_args(cfg: &mut Config) -> Result<(), String> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < argv.len() {
        if argv[i] == "--config" {
            let p = argv.get(i + 1).cloned().ok_or_else(|| "missing value for --config".to_string())?;
            load_config_file(&p, cfg);
            i += 2;
            continue;
        }
        i += 1;
    }
    let mut i = 0;
    while i < argv.len() {
        let key = argv[i].as_str();
        let value = |i: &mut usize, key: &str| -> Result<String, String> {
            *i += 1;
            argv.get(*i).cloned().ok_or_else(|| format!("missing value for {}", key))
        };
        match key {
            "--help" | "-h" => {
                usage();
                std::process::exit(0);
            }
            "--server" => cfg.server = value(&mut i, key)?,
            "--token" => cfg.token = value(&mut i, key)?,
            "--name" => cfg.name = value(&mut i, key)?,
            "--state-file" => cfg.state_file = value(&mut i, key)?,
            "--config" => {
                i += 1;
            }
            other => return Err(format!("unknown argument {}", other)),
        }
        i += 1;
    }
    Ok(())
}

fn draw_offline(fb: &Framebuffer, big: &str, lines: &[String], footer: &str) {
    let w = fb.width;
    let h = fb.height;
    fb.gradient_v(0, 0, w, h, 0x081A33, 0x0F2A3F);
    let cw = (w - 80).min(860).max(360);
    let ch = 300;
    let cx = (w - cw) / 2;
    let cy = (h - ch) / 2 - 20;
    fb.blend_rounded_rect(cx + 4, cy + 6, cw, ch, 14, 0x000000, 90);
    fb.rounded_rect(cx, cy, cw, ch, 14, 0x5E9BE8);
    fb.rounded_rect(cx + 2, cy + 2, cw - 4, ch - 4, 12, 0x10233B);
    fb.gradient_v(cx + 4, cy + 4, cw - 8, 44, 0x2F65B5, 0x1B3F78);
    fb.text_shadow(cx + 22, cy + 16, "MILKOS CLOUD CLIENT", 0xFFFFFF, 2);
    let max_chars = ((cw - 56) / 4).max(24) as usize;
    let big_cut: String = big.chars().take(((cw - 48) / 12).max(8) as usize).collect();
    fb.text(cx + 24, cy + 66, &big_cut, 0xFFD36E, 3);
    let mut y = cy + 112;
    for line in lines {
        let cut: String = line.chars().take(max_chars).collect();
        fb.text(cx + 24, y, &cut, 0xEAF3FF, 1);
        y += 18;
    }
    fb.fill(cx + 24, cy + ch - 52, cw - 48, 1, 0x2B4D72);
    let fcut: String = footer.chars().take(max_chars).collect();
    fb.text(cx + 24, cy + ch - 36, &fcut, 0x9FD8FF, 1);
    fb.text(24, h - 28, "OFFLINE SCREEN DRAWN ON THE CLIENT - NO LOCAL STORAGE USED", 0x7C93AE, 1);
}

fn main() {
    println!("MILKCLIENT-START version={}", VERSION);
    let mut cfg = Config {
        server: std::env::var("MILKOS_SERVER").unwrap_or_default(),
        token: std::env::var("MILKOS_CLOUD_TOKEN").unwrap_or_default(),
        name: "milkos-client".into(),
        state_file: STATE_PATH.into(),
    };
    load_config_file(CONFIG_PATH, &mut cfg);
    if let Err(e) = parse_args(&mut cfg) {
        eprintln!("milkclient: {}\nmilkclient: use --help", e);
        std::process::exit(2);
    }
    let fb = match Framebuffer::open("/dev/fb0") {
        Ok(f) => f,
        Err(e) => {
            eprintln!("MILKCLIENT-ERROR framebuffer: {}", e);
            std::process::exit(1);
        }
    };
    println!("MILKCLIENT-FB {}x{}", fb.width, fb.height);
    let mut session = fs::read_to_string(&cfg.state_file).map(|s| s.trim().to_string()).unwrap_or_default();
    let mut attempt: u32 = 0;
    loop {
        attempt += 1;
        if cfg.server.is_empty() {
            draw_offline(
                &fb,
                "NO CLOUD SERVER CONFIGURED",
                &[
                    "SET --SERVER OR /ETC/MILKOS/CLIENT.CONF".to_string(),
                    "REBUILD THE CLIENT IMAGE WITH MILKOS_SERVER AND MILKOS_TOKEN".to_string(),
                ],
                "WAITING FOR CONFIGURATION",
            );
            println!("MILKCLIENT-OFFLINE-SCREEN attempt={} reason=no-server", attempt);
            println!("MILKCLIENT-RETRY attempt={} in=5s", attempt);
            thread::sleep(Duration::from_secs(5));
            continue;
        }
        match connect_and_run(&cfg, &fb, &mut session) {
            Ok(reason) => {
                draw_offline(
                    &fb,
                    "CLOUD CONNECTION LOST",
                    &[
                        format!("SERVER: {}", cfg.server),
                        format!("REASON: {}", reason),
                        format!("SESSION: {}", if session.is_empty() { "NONE" } else { session.as_str() }),
                    ],
                    "RETRYING - THE DESKTOP SESSION STAYS ON THE SERVER",
                );
                println!("MILKCLIENT-OFFLINE-SCREEN attempt={} reason=disconnected", attempt);
            }
            Err(SessionError::Auth(msg)) => {
                draw_offline(
                    &fb,
                    "ACCESS DENIED",
                    &[
                        format!("SERVER: {}", cfg.server),
                        format!("REASON: {}", msg),
                        "CHECK THE CLOUD TOKEN".to_string(),
                    ],
                    "RETRYING",
                );
                println!("MILKCLIENT-AUTH-FAILED attempt={} reason={}", attempt, msg);
            }
            Err(SessionError::Net(msg)) => {
                draw_offline(
                    &fb,
                    "NO CLOUD CONNECTION",
                    &[
                        format!("SERVER: {}", cfg.server),
                        format!("REASON: {}", msg),
                    ],
                    "CHECK THE NETWORK AND THE SERVER - RETRYING",
                );
                println!("MILKCLIENT-OFFLINE-SCREEN attempt={} reason={}", attempt, msg);
            }
        }
        let wait = (attempt as u64).clamp(1, 5);
        println!("MILKCLIENT-RETRY attempt={} in={}s", attempt, wait);
        thread::sleep(Duration::from_secs(wait));
    }
}

fn connect_stream(server: &str) -> Result<TcpStream, String> {
    let addrs: Vec<_> = server.to_socket_addrs().map_err(|e| format!("RESOLVE {}: {}", server, e))?.collect();
    if addrs.is_empty() {
        return Err(format!("NO ADDRESS FOR {}", server));
    }
    let mut last = format!("NO ADDRESS FOR {}", server);
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, Duration::from_secs(3)) {
            Ok(s) => return Ok(s),
            Err(e) => last = format!("CONNECT {}: {}", addr, e),
        }
    }
    Err(last)
}

fn connect_and_run(cfg: &Config, fb: &Framebuffer, session: &mut String) -> Result<String, SessionError> {
    let mut stream = connect_stream(&cfg.server).map_err(SessionError::Net)?;
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let nonce = match read_msg(&mut stream) {
        Ok(Message::Challenge(n)) => n,
        Ok(_) => return Err(SessionError::Net("SERVER DID NOT SEND A CHALLENGE".into())),
        Err(e) => return Err(SessionError::Net(format!("HANDSHAKE: {}", e))),
    };
    let hello = Message::Hello(Hello {
        version: PROTOCOL_VERSION,
        auth: auth_digest(&nonce, cfg.token.as_bytes()),
        client: cfg.name.clone(),
        session: session.clone(),
    });
    write_msg(&mut stream, &hello).map_err(|e| SessionError::Net(format!("SEND HELLO: {}", e)))?;
    let welcome = match read_msg(&mut stream) {
        Ok(Message::Welcome(w)) => w,
        Ok(Message::Error(e)) => {
            let up = e.to_uppercase();
            if up.contains("AUTH") {
                return Err(SessionError::Auth(e));
            }
            return Err(SessionError::Net(e));
        }
        Ok(_) => return Err(SessionError::Net("UNEXPECTED SERVER REPLY".into())),
        Err(e) => return Err(SessionError::Net(format!("WAITING FOR WELCOME: {}", e))),
    };
    *session = welcome.session.clone();
    let _ = fs::write(&cfg.state_file, session.as_bytes());
    println!(
        "MILKCLIENT-CONNECTED server={} session={} resumed={} size={}x{}",
        cfg.server,
        welcome.session,
        welcome.resumed,
        welcome.width,
        welcome.height
    );
    let _ = stream.set_read_timeout(None);
    let running = Arc::new(AtomicBool::new(true));
    let input_stream = match stream.try_clone() {
        Ok(s) => s,
        Err(e) => return Err(SessionError::Net(format!("STREAM: {}", e))),
    };
    let running_in = Arc::clone(&running);
    let input_thread = thread::spawn(move || input_loop(input_stream, running_in));
    let fbw = fb.width.max(0) as usize;
    let fbh = fb.height.max(0) as usize;
    let mut local = vec![0u32; fbw * fbh];
    let mut frames: u32 = 0;
    let mut result: Result<String, SessionError> = Ok("SERVER CLOSED THE SESSION".to_string());
    loop {
        match read_msg(&mut stream) {
            Ok(Message::Frame(frame)) => match decode_frame(&frame) {
                Ok(pixels) => {
                    // Fit the server frame to the local screen: draw at the top-left, clip
                    // what does not fit and keep the rest black. The server desktop size can
                    // differ from the client framebuffer size (for example 1280x800 on 1920x1080).
                    let fw = frame.width as usize;
                    let fh = frame.height as usize;
                    if fw > 0 && fh > 0 && fbw > 0 && fbh > 0 && pixels.len() >= fw * fh {
                        if frames == 0 && (fw != fbw || fh != fbh) {
                            println!("MILKCLIENT-FIT server={}x{} local={}x{} mode=top-left-clip", fw, fh, fbw, fbh);
                        }
                        for px in local.iter_mut() { *px = 0; }
                        let cw = fw.min(fbw);
                        let ch = fh.min(fbh);
                        for y in 0..ch {
                            let dst = y * fbw;
                            let src = y * fw;
                            local[dst..dst + cw].copy_from_slice(&pixels[src..src + cw]);
                        }
                        fb.blit_rgb(&local);
                    }
                    frames += 1;
                    if frames <= 3 || frames % 20 == 0 {
                        println!(
                            "MILKCLIENT-FRAME n={} size={}x{} runs={}",
                            frames, frame.width, frame.height, frame.runs.len()
                        );
                    }
                }
                Err(e) => {
                    result = Err(SessionError::Net(format!("BAD FRAME: {}", e)));
                    break;
                }
            },
            Ok(Message::Pong(_)) => {}
            Ok(Message::Error(e)) => {
                result = Err(SessionError::Net(e));
                break;
            }
            Ok(_) => {}
            Err(e) => {
                result = Ok(format!("CONNECTION ERROR: {}", e));
                break;
            }
        }
    }
    running.store(false, Ordering::SeqCst);
    let _ = input_thread.join();
    let _ = stream.shutdown(std::net::Shutdown::Both);
    result
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Timeval {
    tv_sec: i64,
    tv_usec: i64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct InputEvent {
    time: Timeval,
    kind: u16,
    code: u16,
    value: i32,
}

fn input_loop(mut stream: TcpStream, running: Arc<AtomicBool>) {
    let mut fds: Vec<i32> = Vec::new();
    if let Ok(rd) = fs::read_dir("/dev/input") {
        let mut names: Vec<String> = rd
            .flatten()
            .filter_map(|e| {
                let n = e.file_name().to_string_lossy().to_string();
                if n.starts_with("event") {
                    Some(format!("/dev/input/{}", n))
                } else {
                    None
                }
            })
            .collect();
        names.sort();
        for n in names {
            if let Ok(fd) = sys::open_raw(&n, sys::O_NONBLOCK) {
                fds.push(fd);
                println!("MILKCLIENT-INPUT {}", n);
            }
        }
    }
    while running.load(Ordering::SeqCst) {
        for fd in &fds {
            loop {
                let mut ev = InputEvent {
                    time: Timeval { tv_sec: 0, tv_usec: 0 },
                    kind: 0,
                    code: 0,
                    value: 0,
                };
                let size = std::mem::size_of::<InputEvent>();
                let buf = unsafe { std::slice::from_raw_parts_mut(&mut ev as *mut InputEvent as *mut u8, size) };
                match sys::read_raw(*fd, buf) {
                    Ok(24) => {
                        let msg: Option<Message> = match ev.kind {
                            1 => {
                                if ev.code == 0x110 {
                                    Some(Message::Button { button: 1, down: ev.value == 1 })
                                } else if ev.code < 0x100 && (ev.value == 1 || ev.value == 0) {
                                    Some(Message::Key { code: ev.code, down: ev.value == 1 })
                                } else {
                                    None
                                }
                            }
                            2 => match ev.code {
                                0 => Some(Message::Mouse { dx: ev.value.clamp(-16, 16) as i16, dy: 0 }),
                                1 => Some(Message::Mouse { dx: 0, dy: ev.value.clamp(-16, 16) as i16 }),
                                _ => None,
                            },
                            _ => None,
                        };
                        if let Some(m) = msg {
                            if write_msg(&mut stream, &m).is_err() {
                                return;
                            }
                        }
                    }
                    _ => break,
                }
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
}
