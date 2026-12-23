use crate::fb::{text_width, Framebuffer};
use std::fs;
use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};

pub const TASKBAR_H: i32 = 44;
pub const TITLE_H: i32 = 28;
pub const BORDER: i32 = 5;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AppKind { Files, Terminal, Calculator, Editor, Settings, Monitor, MilkDrive, MilkFS, Torrent, Clock }

pub const APPS: [AppKind; 10] = [
    AppKind::Files, AppKind::Terminal, AppKind::Calculator, AppKind::Editor, AppKind::Settings,
    AppKind::Monitor, AppKind::MilkDrive, AppKind::MilkFS, AppKind::Torrent, AppKind::Clock,
];

pub fn app_label(kind: AppKind) -> &'static str {
    match kind {
        AppKind::Files => "FILES",
        AppKind::Terminal => "TERMINAL",
        AppKind::Calculator => "CALCULATOR",
        AppKind::Editor => "TEXT EDITOR",
        AppKind::Settings => "SETTINGS",
        AppKind::Monitor => "SYSTEM MONITOR",
        AppKind::MilkDrive => "MILKDRIVE",
        AppKind::MilkFS => "MILKFS",
        AppKind::Torrent => "TORRENT",
        AppKind::Clock => "CLOCK",
    }
}

#[derive(Clone)]
pub struct DriveEntry { pub name: String, pub size: u64, pub is_dir: bool, pub preview: String }

#[derive(Clone)]
pub struct StorageCache {
    pub present: bool,
    pub drive_line: String,
    pub fs_line: String,
    pub entries: Vec<DriveEntry>,
    pub error: String,
}

/// MILKDRIVE-backed storage device path. The cloud server sets MILKOS_DISK to its cloud drive.
pub fn disk_path() -> String {
    std::env::var("MILKOS_DISK").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/dev/vda".into())
}

/// Directory for MILKDRIVE manager volumes. The cloud server sets MILKOS_MILKDRIVE_DIR.
pub fn milkdrive_dir() -> String {
    std::env::var("MILKOS_MILKDRIVE_DIR").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/var/milkdrive".into())
}

pub fn load_storage(dev: &str) -> StorageCache {
    let mut cache = StorageCache { present: false, drive_line: String::new(), fs_line: String::new(), entries: Vec::new(), error: String::new() };
    let mut img = match fs::read(dev) { Ok(i) => i, Err(e) => { cache.error = format!("{}: {}", dev, e); return cache; } };
    let info = match milkdrive::info(&img) { Ok(i) => i, Err(e) => { cache.error = e.to_string(); return cache; } };
    cache.drive_line = format!("MILKDRIVE '{}' - {} MIB / {} BLOCKS", info.label, info.capacity_bytes() / (1024 * 1024), info.payload_blocks);
    let payload = match milkdrive::fs_slice_mut(&mut img) { Ok(p) => p, Err(e) => { cache.error = e.to_string(); return cache; } };
    let vol = match milkfs::Volume::mount(payload) { Ok(v) => v, Err(e) => { cache.error = e.to_string(); return cache; } };
    let sb = vol.superblock();
    let rep = vol.fsck();
    cache.fs_line = format!("MILKFS '{}' V{} - {} BLOCKS, {} FREE, FSCK {}", sb.label, sb.version, sb.total_blocks, sb.free_blocks, if rep.ok { "OK" } else { "FAILED" });
    if let Ok(list) = vol.list_path("/") {
        for e in list {
            if let Ok(inode) = vol.inode(e.inode) {
                let is_dir = inode.mode == milkfs::MODE_DIR;
                let mut preview = String::new();
                if !is_dir {
                    if let Ok(data) = vol.read_inode_data(e.inode) {
                        preview = String::from_utf8_lossy(&data).chars().take(400).collect();
                    }
                }
                cache.entries.push(DriveEntry { name: e.name, size: inode.size, is_dir, preview });
            }
        }
    }
    cache.present = true;
    cache
}

#[derive(Clone)]
pub enum AppState {
    Files { selected: usize },
    Terminal { lines: Vec<String>, input: String },
    Calculator { display: String, acc: i64, op: Option<char>, fresh: bool },
    Editor { text: String, saved: String },
    Settings,
    Monitor,
    MilkDrive { drives: Vec<String>, selected: usize, status: String, created: u32 },
    MilkFS { status: String },
    Torrent { name: String, size: u64, pieces: usize, hash: String, ok: bool, status: String, present: bool },
    Clock,
}

pub struct Window {
    pub kind: AppKind,
    pub x: i32, pub y: i32, pub w: i32, pub h: i32,
    pub minimized: bool,
    pub prev: Option<(i32, i32, i32, i32)>,
    pub drag: Option<(i32, i32)>,
    pub state: AppState,
}

pub struct Desktop {
    pub fb: Framebuffer,
    pub theme: usize,
    pub wallpaper: Vec<u32>,
    pub windows: Vec<Window>,
    pub start_open: bool,
    pub cursor_x: i32,
    pub cursor_y: i32,
    pub dirty: bool,
    pub last_minute: u64,
    pub storage: StorageCache,
    pub disk_dev: String,
    pub input_fds: Vec<i32>,
    pub win_serial: u32,
    pub render_count: u32,
    pub last_left_down: u64,
    pub mouse_left: bool,
    pub dragging: bool,
}

pub fn in_rect(x: i32, y: i32, r: (i32, i32, i32, i32)) -> bool {
    x >= r.0 && y >= r.1 && x < r.0 + r.2 && y < r.1 + r.3
}
pub fn content_rect(w: &Window) -> (i32, i32, i32, i32) {
    (w.x + BORDER, w.y + TITLE_H + 2, w.w - BORDER * 2, w.h - TITLE_H - 2 - BORDER)
}
pub fn close_btn(w: &Window) -> (i32, i32, i32, i32) { (w.x + w.w - 36, w.y + 4, 28, 20) }
pub fn max_btn(w: &Window) -> (i32, i32, i32, i32) { (w.x + w.w - 68, w.y + 4, 28, 20) }
pub fn min_btn(w: &Window) -> (i32, i32, i32, i32) { (w.x + w.w - 100, w.y + 4, 28, 20) }

pub fn unix_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}
pub fn unix_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

pub fn civil_from_unix(secs: u64) -> (i64, u32, u32, u32, u32, u32) {
    let days = (secs / 86400) as i64;
    let rem = secs % 86400;
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = if m <= 2 { y + 1 } else { y };
    (year, m, d, (rem / 3600) as u32, ((rem % 3600) / 60) as u32, (rem % 60) as u32)
}

pub fn time_hm(secs: u64) -> String {
    let s = secs % 86400;
    format!("{:02}:{:02}", s / 3600, (s % 3600) / 60)
}
pub fn date_time_string(secs: u64) -> String {
    let (y, mo, d, h, mi, s) = civil_from_unix(secs);
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC", y, mo, d, h, mi, s)
}
pub fn weekday(days: i64) -> u32 { (((days % 7) + 11) % 7) as u32 }

pub fn scan_drives() -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(rd) = fs::read_dir(milkdrive_dir()) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if n.ends_with(".milkdrive") { out.push(n); }
        }
    }
    out.sort();
    out
}

pub fn demo_torrent_state() -> AppState {
    let mut name = String::new();
    let mut size = 0u64;
    let mut pieces = 0usize;
    let mut hash = String::new();
    let mut ok = false;
    let mut status;
    let mut present = false;
    match (fs::read("/etc/milkos/demo.torrent"), fs::read("/etc/motd")) {
        (Ok(tb), Ok(data)) => match milktorrent::metainfo::TorrentMeta::from_torrent_bytes(&tb) {
            Ok(meta) => {
                let rep = meta.verify_data(&data);
                name = meta.name.clone();
                size = meta.total_length;
                pieces = meta.piece_count();
                hash = meta.info_hash_hex();
                ok = rep.ok;
                present = true;
                status = if rep.ok { format!("VERIFIED {}/{} PIECES", rep.good_pieces, rep.total_pieces) } else { format!("FAILED {} BAD PIECES", rep.bad_pieces) };
            }
            Err(e) => status = format!("TORRENT ERROR: {}", e),
        },
        _ => status = "NO /etc/milkos/DEMO.TORRENT".into(),
    }
    // keep variables used
    let _ = (&mut status, name.as_str());
    AppState::Torrent { name, size, pieces, hash, ok, status, present }
}

pub fn create_demo_drive() -> Result<String, String> {
    let dir = milkdrive_dir();
    let _ = fs::create_dir_all(&dir);
    for n in 1..100u32 {
        let name = format!("drive-{}.milkdrive", n);
        let path = format!("{}/{}", dir, name);
        if fs::metadata(&path).is_ok() { continue; }
        let img = milkdrive::create(1024, "MILK-DATA", "MILK-DATA", 64).map_err(|e| e.to_string())?;
        fs::write(&path, &img).map_err(|e| format!("{}: {}", path, e))?;
        return Ok(name);
    }
    Err("no free drive names".into())
}

pub fn fsck_disk(dev: &str) -> String {
    match fs::read(dev) {
        Ok(img) => match milkdrive::check(&img) {
            Ok(r) => if r.ok { format!("FSCK OK: {} FILES, {} DIRS, {} FREE BLOCKS", r.files, r.dirs, r.free_blocks) } else { format!("FSCK FAILED: {} ERRORS", r.errors.len()) },
            Err(e) => format!("FSCK ERROR: {}", e),
        },
        Err(e) => format!("READ ERROR: {}", e),
    }
}

pub fn write_log_to_disk(dev: &str, text: &str) -> String {
    let mut img = match fs::read(dev) { Ok(i) => i, Err(e) => return format!("READ ERROR: {}", e) };
    {
        let payload = match milkdrive::fs_slice_mut(&mut img) { Ok(p) => p, Err(e) => return format!("ERROR: {}", e) };
        let mut vol = match milkfs::Volume::mount(payload) { Ok(v) => v, Err(e) => return format!("MOUNT ERROR: {}", e) };
        if let Err(e) = vol.write_path("/ui-note.txt", text.as_bytes()) { return format!("WRITE ERROR: {}", e); }
    }
    match fs::OpenOptions::new().write(true).open(dev).and_then(|mut f| f.write_all(&img)) {
        Ok(()) => "WROTE /ui-note.txt TO MILKFILES ON MILKDRIVE".into(),
        Err(e) => format!("DISK WRITE ERROR: {}", e),
    }
}

pub fn save_note(text: &str) -> String {
    match fs::write("/tmp/milk-note.txt", text.as_bytes()) { Ok(()) => "SAVED /TMP/MILK-NOTE.TXT".into(), Err(e) => format!("SAVE ERROR: {}", e) }
}

pub fn meminfo_kb(key: &str) -> u64 {
    let text = match fs::read_to_string("/proc/meminfo") { Ok(t) => t, Err(_) => return 0 };
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix(key) {
            if let Some(v) = rest.trim_start_matches(':').trim().split_whitespace().next() {
                return v.parse().unwrap_or(0);
            }
        }
    }
    0
}
pub fn uptime_secs() -> u64 {
    let text = fs::read_to_string("/proc/uptime").unwrap_or_default();
    text.split_whitespace().next().and_then(|v| v.split('.').next()).and_then(|v| v.parse().ok()).unwrap_or(0)
}
pub fn loadavg() -> String {
    let text = fs::read_to_string("/proc/loadavg").unwrap_or_default();
    text.split_whitespace().take(3).collect::<Vec<_>>().join(" ")
}
pub fn process_count() -> usize {
    match fs::read_dir("/proc") {
        Ok(rd) => rd.flatten().filter(|e| e.file_name().to_string_lossy().chars().all(|c| c.is_ascii_digit())).count(),
        Err(_) => 0,
    }
}
pub fn kernel_release() -> String {
    fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default().trim().to_string()
}

impl Desktop {
    pub fn new(fb: Framebuffer) -> Desktop {
        let disk = disk_path();
        let mut d = Desktop {
            fb, theme: 0, wallpaper: Vec::new(), windows: Vec::new(), start_open: false,
            cursor_x: 0, cursor_y: 0, dirty: true, last_minute: u64::MAX,
            storage: load_storage(&disk), disk_dev: disk,
            input_fds: Vec::new(), win_serial: 0, render_count: 0, last_left_down: 0,
            mouse_left: false, dragging: false,
        };
        d.cursor_x = d.fb.width / 2;
        d.cursor_y = d.fb.height / 2;
        d.build_wallpaper();
        // The cloud server injects input from clients and sets MILKOS_NO_LOCAL_INPUT=1.
        if std::env::var("MILKOS_NO_LOCAL_INPUT").is_err() {
            d.init_inputs();
        }
        d
    }

    pub fn build_wallpaper(&mut self) {
        let w = self.fb.width;
        let h = self.fb.height;
        let mut px = vec![0u32; (w * h) as usize];
        let (top, bot, glow_color, gx, gy): (u32, u32, u32, i32, i32) = match self.theme {
            1 => (0x2A1B44, 0xD8703A, 0xFFD9A0, w * 3 / 4, h * 2 / 3),
            2 => (0x2F4C6E, 0x9CC3E6, 0xE8F4FF, w / 4, h / 4),
            _ => (0x081A33, 0x0F5B66, 0x7FE7E0, w * 2 / 3, h / 3),
        };
        let (tr, tg, tb) = ((top >> 16) & 255, (top >> 8) & 255, top & 255);
        let (br, bg, bb) = ((bot >> 16) & 255, (bot >> 8) & 255, bot & 255);
        let (gr, gg, gb) = ((glow_color >> 16) & 255, (glow_color >> 8) & 255, glow_color & 255);
        for y in 0..h {
            let t = y as i64 * 255 / (h - 1).max(1) as i64;
            let r = tr as i64 + (br as i64 - tr as i64) * t / 255;
            let g = tg as i64 + (bg as i64 - tg as i64) * t / 255;
            let b = tb as i64 + (bb as i64 - tb as i64) * t / 255;
            for x in 0..w {
                let dist = (x - gx).abs() + (y - gy).abs() * 2;
                let glow = (220 - dist / 4).max(0) as i64;
                let nr = (r + gr as i64 * glow / 255).min(255) as u32;
                let ng = (g + gg as i64 * glow / 255).min(255) as u32;
                let nb = (b + gb as i64 * glow / 255).min(255) as u32;
                px[(y * w + x) as usize] = self.fb.encode((nr << 16) | (ng << 8) | nb);
            }
        }
        self.wallpaper = px;
    }

    pub fn apply_theme(&mut self, idx: usize) {
        self.theme = idx % 3;
        self.build_wallpaper();
        self.dirty = true;
    }

    pub fn rescan_storage(&mut self) { self.storage = load_storage(&self.disk_dev); }

    pub fn focus_window(&mut self, idx: usize) {
        if idx >= self.windows.len() || idx + 1 == self.windows.len() { return; }
        let w = self.windows.remove(idx);
        self.windows.push(w);
    }

    pub fn focused_index(&self) -> Option<usize> {
        self.windows.iter().rposition(|w| !w.minimized)
    }

    pub fn open_app(&mut self, kind: AppKind) {
        if let Some(idx) = self.windows.iter().position(|w| w.kind == kind) {
            self.windows[idx].minimized = false;
            self.focus_window(idx);
            self.start_open = false;
            self.dirty = true;
            return;
        }
        let (w, h) = match kind {
            AppKind::Files => (660, 440),
            AppKind::Terminal => (600, 380),
            AppKind::Calculator => (330, 400),
            AppKind::Editor => (560, 400),
            AppKind::Settings => (480, 360),
            AppKind::Monitor => (500, 340),
            AppKind::MilkDrive => (560, 360),
            AppKind::MilkFS => (640, 400),
            AppKind::Torrent => (600, 360),
            AppKind::Clock => (420, 380),
        };
        let step = self.win_serial % 6;
        self.win_serial += 1;
        let max_x = (self.fb.width - w - 8).max(8);
        let max_y = (self.fb.height - TASKBAR_H - h - 8).max(8);
        let x = (72 + step as i32 * 34).min(max_x);
        let y = (44 + step as i32 * 26).min(max_y);
        let state = match kind {
            AppKind::Files => AppState::Files { selected: 0 },
            AppKind::Terminal => AppState::Terminal { lines: vec!["MILKOS TERMINAL 0.1 - TYPE HELP".into()], input: String::new() },
            AppKind::Calculator => AppState::Calculator { display: "0".into(), acc: 0, op: None, fresh: true },
            AppKind::Editor => {
                let text = fs::read_to_string("/tmp/milk-note.txt").unwrap_or_default();
                AppState::Editor { text, saved: "CTRL+S SAVES TO /TMP/MILK-NOTE.TXT".into() }
            }
            AppKind::Settings => AppState::Settings,
            AppKind::Monitor => AppState::Monitor,
            AppKind::MilkDrive => AppState::MilkDrive { drives: scan_drives(), selected: 0, status: "READY".into(), created: 0 },
            AppKind::MilkFS => AppState::MilkFS { status: "READY".into() },
            AppKind::Torrent => demo_torrent_state(),
            AppKind::Clock => AppState::Clock,
        };
        self.windows.push(Window { kind, x, y, w, h, minimized: false, prev: None, drag: None, state });
        let idx = self.windows.len() - 1;
        self.focus_window(idx);
        self.start_open = false;
        self.dirty = true;
        println!("MILKDESK-OPEN {}", app_label(kind));
    }
}

pub fn unused_width_helper() { let _ = text_width("", 1); }
