use milkos_sys as sys;
use std::fs;
use std::io::{self, BufRead, Write};
use std::time::{SystemTime, UNIX_EPOCH};

const VERSION: &str = "0.1.0";

enum Action { Continue, PowerOff, Reboot }

fn main() {
    let stdin = io::stdin();
    let mut input = stdin.lock();
    let mut out = io::stdout();
    let _ = writeln!(out, "MILKOS shell {} (type 'help' for commands)", VERSION);
    prompt(&mut out);
    let mut line = String::new();
    loop {
        line.clear();
        match input.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {
                let cmd = line.trim().to_string();
                if !cmd.is_empty() {
                    match run(&cmd, &mut out) {
                        Action::Continue => {}
                        Action::PowerOff => { let _ = writeln!(out, "powering off..."); let _ = out.flush(); sys::power_off(); }
                        Action::Reboot => { let _ = writeln!(out, "rebooting..."); let _ = out.flush(); sys::reboot_now(); }
                    }
                }
                prompt(&mut out);
            }
            Err(_) => break,
        }
    }
    sys::power_off()
}

fn prompt(out: &mut io::Stdout) {
    let _ = write!(out, "milkos:~# ");
    let _ = out.flush();
}

fn print_file(out: &mut io::Stdout, path: &str, limit: usize) {
    match fs::read(path) {
        Ok(data) => {
            let n = data.len().min(limit);
            let _ = write!(out, "{}", String::from_utf8_lossy(&data[..n]));
            if n > 0 && data[n - 1] != b'\n' { let _ = writeln!(out); }
        }
        Err(e) => { let _ = writeln!(out, "{}: {}", path, e); }
    }
}

fn meminfo_value(key: &str) -> Option<u64> {
    let text = fs::read_to_string("/proc/meminfo").ok()?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix(key) {
            let v = rest.trim_start_matches(':').trim().split_whitespace().next()?;
            return v.parse().ok();
        }
    }
    None
}

fn print_memory(out: &mut io::Stdout) {
    let total = meminfo_value("MemTotal").unwrap_or(0);
    let free = meminfo_value("MemFree").unwrap_or(0);
    let avail = meminfo_value("MemAvailable").unwrap_or(0);
    let _ = writeln!(out, "memory: total={} MiB free={} MiB available={} MiB", total / 1024, free / 1024, avail / 1024);
}

fn block_devices() -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(rd) = fs::read_dir("/dev") {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if (n.starts_with("vd") || n.starts_with("sd")) && n.len() <= 4 && n.chars().last().map(|c| c.is_ascii_alphabetic()).unwrap_or(false) {
                out.push(format!("/dev/{}", n));
            }
        }
    }
    out.sort();
    out
}

fn print_drives(out: &mut io::Stdout) {
    let devs = block_devices();
    if devs.is_empty() { let _ = writeln!(out, "no block devices found"); return; }
    for dev in devs {
        match fs::read(&dev) {
            Ok(img) => match milkdrive::info(&img) {
                Ok(i) => {
                    let rep = milkdrive::check(&img);
                    let fs_text = match rep { Ok(r) => format!("fsck={} files={} free_blocks={}", r.ok, r.files, r.free_blocks), Err(e) => format!("fsck-error={}", e) };
                    let _ = writeln!(out, "{} MILKDRIVE label={} capacity={} bytes {}", dev, i.label, i.capacity_bytes(), fs_text);
                }
                Err(e) => { let _ = writeln!(out, "{} not MILKDRIVE: {}", dev, e); }
            },
            Err(e) => { let _ = writeln!(out, "{}: {}", dev, e); }
        }
    }
}

fn run(cmd: &str, out: &mut io::Stdout) -> Action {
    let parts: Vec<&str> = cmd.split_whitespace().collect();
    let name = parts[0];
    match name {
        "help" | "?" => {
            let _ = writeln!(out, "commands: help ver ls cat echo write mkdir rm df mem drives lsfs catfs fsckfs torrent date motd clear poweroff reboot");
        }
        "ver" | "uname" => {
            let rel = fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
            let _ = writeln!(out, "MILKOS {} (Linux kernel {})", VERSION, rel.trim());
        }
        "motd" => print_file(out, "/etc/motd", 4096),
        "ls" => {
            let path = parts.get(1).copied().unwrap_or("/");
            match fs::read_dir(path) {
                Ok(rd) => {
                    let mut items: Vec<String> = Vec::new();
                    for e in rd.flatten() {
                        let n = e.file_name().to_string_lossy().to_string();
                        let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
                        items.push(if is_dir { format!("{}/", n) } else { n });
                    }
                    items.sort();
                    let _ = writeln!(out, "{}", items.join("  "));
                }
                Err(e) => { let _ = writeln!(out, "ls: {}: {}", path, e); }
            }
        }
        "cat" => {
            if let Some(p) = parts.get(1) { print_file(out, p, 8192); } else { let _ = writeln!(out, "usage: cat <path>"); }
        }
        "echo" => { let _ = writeln!(out, "{}", parts[1..].join(" ")); }
        "write" => {
            if parts.len() >= 3 {
                let text = parts[2..].join(" ") + "\n";
                match fs::write(parts[1], text.as_bytes()) {
                    Ok(()) => { let _ = writeln!(out, "wrote {} bytes to {}", text.len(), parts[1]); }
                    Err(e) => { let _ = writeln!(out, "write: {}: {}", parts[1], e); }
                }
            } else { let _ = writeln!(out, "usage: write <path> <text>"); }
        }
        "mkdir" => {
            if let Some(p) = parts.get(1) {
                match fs::create_dir_all(p) { Ok(()) => { let _ = writeln!(out, "created {}", p); } Err(e) => { let _ = writeln!(out, "mkdir: {}", e); } }
            } else { let _ = writeln!(out, "usage: mkdir <path>"); }
        }
        "rm" => {
            if let Some(p) = parts.get(1) {
                match fs::remove_file(p) { Ok(()) => { let _ = writeln!(out, "removed {}", p); } Err(e) => { let _ = writeln!(out, "rm: {}", e); } }
            } else { let _ = writeln!(out, "usage: rm <path>"); }
        }
        "df" | "mem" => print_memory(out),
        "date" => {
            let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            let _ = writeln!(out, "epoch_seconds={}", secs);
        }
        "clear" => { let _ = write!(out, "\x1b[2J\x1b[H"); }
        "drives" => print_drives(out),
        "lsfs" => {
            let dev = parts.get(1).copied().unwrap_or("");
            let path = parts.get(2).copied().unwrap_or("/");
            if dev.is_empty() { let _ = writeln!(out, "usage: lsfs <device> [path]"); return Action::Continue; }
            match fs::read(dev) {
                Ok(mut img) => match milkdrive::fs_slice_mut(&mut img) {
                    Ok(payload) => match milkfs::Volume::mount(payload) {
                        Ok(vol) => match vol.list_path(path) {
                            Ok(entries) => { for e in entries { let _ = writeln!(out, "{} {:>4} {}", if e.kind == 2 { "d" } else { "-" }, e.inode, e.name); } }
                            Err(e) => { let _ = writeln!(out, "lsfs: {}", e); }
                        },
                        Err(e) => { let _ = writeln!(out, "lsfs: {}", e); }
                    },
                    Err(e) => { let _ = writeln!(out, "lsfs: {}", e); }
                },
                Err(e) => { let _ = writeln!(out, "lsfs: {}: {}", dev, e); }
            }
        }
        "catfs" => {
            let dev = parts.get(1).copied().unwrap_or("");
            let path = parts.get(2).copied().unwrap_or("");
            if dev.is_empty() || path.is_empty() { let _ = writeln!(out, "usage: catfs <device> <path>"); return Action::Continue; }
            match fs::read(dev) {
                Ok(mut img) => match milkdrive::fs_slice_mut(&mut img) {
                    Ok(payload) => match milkfs::Volume::mount(payload) {
                        Ok(vol) => match vol.read_path(path) {
                            Ok(data) => { let _ = write!(out, "{}", String::from_utf8_lossy(&data)); if !data.ends_with(b"\n") { let _ = writeln!(out); } }
                            Err(e) => { let _ = writeln!(out, "catfs: {}", e); }
                        },
                        Err(e) => { let _ = writeln!(out, "catfs: {}", e); }
                    },
                    Err(e) => { let _ = writeln!(out, "catfs: {}", e); }
                },
                Err(e) => { let _ = writeln!(out, "catfs: {}: {}", dev, e); }
            }
        }
        "fsckfs" => {
            let dev = parts.get(1).copied().unwrap_or("");
            if dev.is_empty() { let _ = writeln!(out, "usage: fsckfs <device>"); return Action::Continue; }
            match fs::read(dev) {
                Ok(img) => match milkdrive::check(&img) {
                    Ok(r) => { let _ = writeln!(out, "fsckfs: ok={} files={} dirs={} used_blocks={} free_blocks={}", r.ok, r.files, r.dirs, r.used_blocks, r.free_blocks); for e in &r.errors { let _ = writeln!(out, "  error: {}", e); } }
                    Err(e) => { let _ = writeln!(out, "fsckfs: {}", e); }
                },
                Err(e) => { let _ = writeln!(out, "fsckfs: {}: {}", dev, e); }
            }
        }
        "torrent" => {
            if let Some(p) = parts.get(1) {
                match fs::read(p) {
                    Ok(data) => {
                        let name = p.rsplit('/').next().unwrap_or("file");
                        match milktorrent::metainfo::TorrentMeta::create_single(name, &data, 262144, "http://127.0.0.1:6969/announce") {
                            Ok(m) => { let rep = m.verify_data(&data); let _ = writeln!(out, "torrent name={} bytes={} pieces={} info_hash={} verify_ok={} magnet={}", m.name, m.total_length, m.piece_count(), m.info_hash_hex(), rep.ok, m.magnet_uri()); }
                            Err(e) => { let _ = writeln!(out, "torrent: {}", e); }
                        }
                    }
                    Err(e) => { let _ = writeln!(out, "torrent: {}: {}", p, e); }
                }
            } else { let _ = writeln!(out, "usage: torrent <file>"); }
        }
        "poweroff" | "halt" => return Action::PowerOff,
        "reboot" => return Action::Reboot,
        other => { let _ = writeln!(out, "milk-shell: command not found: {}", other); }
    }
    Action::Continue
}
