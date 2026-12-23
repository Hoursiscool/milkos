use crate::fb::text_width;
use crate::state::*;
use milkos_sys as sys;
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};

static CTRL_DOWN: AtomicBool = AtomicBool::new(false);

/// Set the Ctrl modifier state (used by remote input from MILKOS Cloud clients).
pub fn set_ctrl(down: bool) {
    CTRL_DOWN.store(down, Ordering::Relaxed);
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Timeval { tv_sec: i64, tv_usec: i64 }

#[repr(C)]
#[derive(Clone, Copy)]
struct InputEvent { time: Timeval, kind: u16, code: u16, value: i32 }

const _: () = assert!(std::mem::size_of::<InputEvent>() == 24);

fn key_char(code: u16) -> Option<char> {
    let map: [(u16, char); 48] = [
        (2, '1'), (3, '2'), (4, '3'), (5, '4'), (6, '5'), (7, '6'), (8, '7'), (9, '8'), (10, '9'), (11, '0'),
        (12, '-'), (13, '='), (16, 'q'), (17, 'w'), (18, 'e'), (19, 'r'), (20, 't'), (21, 'y'), (22, 'u'), (23, 'i'),
        (24, 'o'), (25, 'p'), (26, '['), (27, ']'), (30, 'a'), (31, 's'), (32, 'd'), (33, 'f'), (34, 'g'), (35, 'h'),
        (36, 'j'), (37, 'k'), (38, 'l'), (39, ';'), (40, '\''), (41, '`'), (43, '\\'), (44, 'z'), (45, 'x'), (46, 'c'),
        (47, 'v'), (48, 'b'), (49, 'n'), (50, 'm'), (51, ','), (52, '.'), (53, '/'), (57, ' '),
    ];
    map.iter().find(|(c, _)| *c == code).map(|(_, ch)| *ch)
}

fn calc_click(display: &mut String, acc: &mut i64, op: &mut Option<char>, fresh: &mut bool, key: &str) {
    match key {
        "C" => { *display = "0".into(); *acc = 0; *op = None; *fresh = true; }
        "+" | "-" | "*" | "/" => {
            if let Ok(v) = display.parse::<i64>() { *acc = v; }
            *op = key.chars().next();
            *fresh = true;
        }
        "=" => {
            let rhs = display.parse::<i64>().unwrap_or(0);
            let result = match *op {
                Some('+') => acc.checked_add(rhs),
                Some('-') => acc.checked_sub(rhs),
                Some('*') => acc.checked_mul(rhs),
                Some('/') => if rhs == 0 { None } else { acc.checked_div(rhs) },
                _ => Some(rhs),
            };
            *display = match result { Some(v) => v.to_string(), None => "ERR".into() };
            *op = None;
            *fresh = true;
        }
        d => {
            if *fresh || *display == "0" { *display = d.to_string(); *fresh = false; }
            else if display.len() < 16 { display.push_str(d); }
        }
    }
}

fn terminal_exec(line: &str) -> Vec<String> {
    let parts: Vec<&str> = line.split_whitespace().collect();
    if parts.is_empty() { return vec![]; }
    match parts[0] {
        "help" => vec!["COMMANDS: HELP VER LS CAT DRIVES DF DATE CLEAR ECHO".into()],
        "ver" => vec![format!("MILKOS 0.1.0 - LINUX {}", kernel_release())],
        "ls" => match fs::read_dir("/") {
            Ok(rd) => {
                let mut v: Vec<String> = rd.flatten().map(|e| {
                    let n = e.file_name().to_string_lossy().to_string();
                    if e.file_type().map(|t| t.is_dir()).unwrap_or(false) { format!("{}/", n) } else { n }
                }).collect();
                v.sort();
                vec![v.join("  ")]
            }
            Err(e) => vec![format!("ls: {}", e)],
        },
        "cat" => {
            let p = parts.get(1).copied().unwrap_or("");
            if p.is_empty() { vec!["USAGE: CAT <PATH>".into()] }
            else { match fs::read_to_string(p) { Ok(t) => t.lines().take(10).map(|s| s.to_string()).collect(), Err(e) => vec![format!("cat: {}", e)] } }
        }
        "drives" => {
            let dev = disk_path();
            match fs::read(&dev) {
                Ok(img) => match milkdrive::info(&img) {
                    Ok(i) => vec![format!("MILKDRIVE {} - {} MIB, {} BLOCKS", i.label, i.capacity_bytes() / (1024 * 1024), i.payload_blocks)],
                    Err(e) => vec![format!("NO MILKDRIVE ON {}: {}", dev.to_uppercase(), e)],
                },
                Err(e) => vec![format!("NO {}: {}", dev.to_uppercase(), e)],
            }
        }
        "df" => {
            let total = meminfo_kb("MemTotal");
            let avail = meminfo_kb("MemAvailable");
            vec![format!("RAMFS {} MIB TOTAL / {} MIB AVAILABLE", total / 1024, avail / 1024)]
        }
        "date" => vec![date_time_string(unix_secs())],
        "clear" => vec!["__CLEAR__".into()],
        "echo" => vec![parts[1..].join(" ")],
        other => vec![format!("NOT FOUND: {}", other)],
    }
}

impl Desktop {
    pub fn init_inputs(&mut self) {
        if let Ok(rd) = fs::read_dir("/dev/input") {
            let mut names: Vec<String> = rd.flatten().filter_map(|e| {
                let n = e.file_name().to_string_lossy().to_string();
                if n.starts_with("event") { Some(format!("/dev/input/{}", n)) } else { None }
            }).collect();
            names.sort();
            for n in names {
                if let Ok(fd) = sys::open_raw(&n, sys::O_NONBLOCK) {
                    self.input_fds.push(fd);
                    println!("MILKDESK-INPUT {}", n);
                }
            }
        }
    }

    pub fn start_menu_rect(&self) -> (i32, i32, i32, i32) {
        let mh = 46 + APPS.len() as i32 * 30 + 12;
        (8, self.fb.height - TASKBAR_H - mh - 6, 300, mh)
    }

    /// Remote keyboard input from a MILKOS Cloud client (Linux evdev key codes).
    pub fn inject_key(&mut self, code: u16, down: bool) {
        if code == 29 {
            set_ctrl(down);
        }
        if down {
            self.key_press(code);
        }
        self.dirty = true;
    }

    /// Remote relative mouse movement from a MILKOS Cloud client.
    pub fn inject_mouse_move(&mut self, dx: i32, dy: i32) {
        self.move_cursor(dx.clamp(-12, 12), dy.clamp(-12, 12));
    }

    /// Remote mouse button from a MILKOS Cloud client (button 1 = left).
    pub fn inject_mouse_button(&mut self, down: bool) {
        if down { self.mouse_down(); } else { self.mouse_up(); }
        self.dirty = true;
    }

    pub fn needs_clock_tick(&self) -> bool {
        self.windows.iter().any(|w| !w.minimized && matches!(w.kind, AppKind::Monitor | AppKind::Clock))
    }

    pub fn poll_events(&mut self) -> bool {
        let fds = self.input_fds.clone();
        let mut any = false;
        for fd in fds {
            loop {
                let mut ev = InputEvent { time: Timeval { tv_sec: 0, tv_usec: 0 }, kind: 0, code: 0, value: 0 };
                let buf = unsafe { std::slice::from_raw_parts_mut(&mut ev as *mut InputEvent as *mut u8, 24) };
                match sys::read_raw(fd, buf) {
                    Ok(24) => { any = true; self.handle_event(ev); }
                    _ => break,
                }
            }
        }
        any
    }

    fn handle_event(&mut self, ev: InputEvent) {
        match ev.kind {
            2 => {
                let dx = match ev.code { 0 => ev.value.clamp(-12, 12), _ => 0 };
                let dy = match ev.code { 1 => ev.value.clamp(-12, 12), _ => 0 };
                self.move_cursor(dx, dy);
            }
            1 => {
                if ev.code == 29 {
                    CTRL_DOWN.store(ev.value != 0, Ordering::Relaxed);
                } else if ev.code == 0x110 {
                    if ev.value == 1 { self.mouse_down(); } else if ev.value == 0 { self.mouse_up(); }
                } else if ev.code == 0x111 {
                    if ev.value == 1 { self.start_open = false; self.dirty = true; }
                } else if ev.code < 0x100 && ev.value == 1 {
                    self.key_press(ev.code);
                }
            }
            _ => {}
        }
    }

    fn move_cursor(&mut self, dx: i32, dy: i32) {
        if dx == 0 && dy == 0 { return; }
        self.cursor_x = (self.cursor_x + dx).clamp(0, self.fb.width - 1);
        self.cursor_y = (self.cursor_y + dy).clamp(0, self.fb.height - 1);
        if let Some(idx) = self.windows.iter().position(|w| w.drag.is_some()) {
            if let Some((ox, oy)) = self.windows[idx].drag {
                let max_x = self.fb.width - 40;
                let max_y = self.fb.height - TASKBAR_H - 10;
                let min_x = -self.windows[idx].w + 60;
                self.windows[idx].x = (self.cursor_x - ox).clamp(min_x, max_x);
                self.windows[idx].y = (self.cursor_y - oy).clamp(0, max_y);
            }
        }
        self.dirty = true;
    }

    fn mouse_down(&mut self) {
        let x = self.cursor_x;
        let y = self.cursor_y;
        let now = unix_ms();
        let double = now.saturating_sub(self.last_left_down) < 350;
        self.last_left_down = now;
        self.mouse_left = true;
        let fbw = self.fb.width;
        let fbh = self.fb.height;
        if self.start_open {
            let mr = self.start_menu_rect();
            if in_rect(x, y, mr) && y >= mr.1 + 44 {
                let idx = ((y - (mr.1 + 44)) / 30) as usize;
                if idx < APPS.len() { self.open_app(APPS[idx]); }
            } else {
                self.start_open = false;
                self.dirty = true;
            }
            return;
        }
        if y >= fbh - TASKBAR_H {
            let d = TASKBAR_H - 8;
            if x >= 10 && x < 10 + d { self.start_open = !self.start_open; self.dirty = true; return; }
            let mut bx = 10 + d + 12;
            for i in 0..self.windows.len() {
                let label = app_label(self.windows[i].kind);
                let bw = (text_width(label, 1) + 26).max(90);
                if bx + bw > fbw - 150 { break; }
                if x >= bx && x < bx + bw {
                    if self.focused_index() == Some(i) && !self.windows[i].minimized {
                        self.windows[i].minimized = true;
                    } else {
                        self.windows[i].minimized = false;
                        self.focus_window(i);
                    }
                    self.dirty = true;
                    return;
                }
                bx += bw + 6;
            }
            return;
        }
        for (i, kind) in [(0, AppKind::Files), (1, AppKind::Terminal), (2, AppKind::MilkDrive), (3, AppKind::Settings)] {
            let iy = 22 + i * 96;
            if x >= 22 && x < 86 && y >= iy && y < iy + 88 { self.open_app(kind); return; }
        }
        for idx in (0..self.windows.len()).rev() {
            if self.windows[idx].minimized { continue; }
            let (wx, wy, ww, wh) = (self.windows[idx].x, self.windows[idx].y, self.windows[idx].w, self.windows[idx].h);
            if x < wx || y < wy || x >= wx + ww || y >= wy + wh { continue; }
            self.focus_window(idx);
            let wi = self.windows.len() - 1;
            if in_rect(x, y, close_btn(&self.windows[wi])) { self.windows.remove(wi); self.dirty = true; return; }
            if in_rect(x, y, max_btn(&self.windows[wi])) { self.toggle_maximize(wi); self.dirty = true; return; }
            if in_rect(x, y, min_btn(&self.windows[wi])) { self.windows[wi].minimized = true; self.dirty = true; return; }
            if y < wy + TITLE_H {
                if double { self.toggle_maximize(wi); }
                else { self.windows[wi].drag = Some((x - wx, y - wy)); self.dragging = true; }
                self.dirty = true;
                return;
            }
            let (cx, cy, cw, ch) = content_rect(&self.windows[wi]);
            let lx = x - cx;
            let ly = y - cy;
            if lx >= 0 && ly >= 0 && lx < cw && ly < ch { self.app_click(wi, lx, ly, cw, ch); }
            self.dirty = true;
            return;
        }
    }

    fn mouse_up(&mut self) {
        self.mouse_left = false;
        if let Some(idx) = self.windows.iter().position(|w| w.drag.is_some()) {
            self.windows[idx].drag = None;
            self.dragging = false;
            let x = self.cursor_x;
            let y = self.cursor_y;
            let fbw = self.fb.width;
            if y <= 2 { self.snap_maximize(idx); }
            else if x <= 3 { self.snap_side(idx, true); }
            else if x >= fbw - 4 { self.snap_side(idx, false); }
            self.dirty = true;
        }
    }

    fn toggle_maximize(&mut self, idx: usize) {
        let max_w = self.fb.width;
        let max_h = self.fb.height - TASKBAR_H;
        let w = &mut self.windows[idx];
        match w.prev.take() {
            Some((x, y, ww, hh)) => { w.x = x; w.y = y; w.w = ww; w.h = hh; }
            None => { w.prev = Some((w.x, w.y, w.w, w.h)); w.x = 0; w.y = 0; w.w = max_w; w.h = max_h; }
        }
    }

    fn snap_maximize(&mut self, idx: usize) {
        let max_w = self.fb.width;
        let max_h = self.fb.height - TASKBAR_H;
        let w = &mut self.windows[idx];
        if w.prev.is_none() { w.prev = Some((w.x, w.y, w.w, w.h)); }
        w.x = 0; w.y = 0; w.w = max_w; w.h = max_h;
    }

    fn snap_side(&mut self, idx: usize, left: bool) {
        let max_w = self.fb.width;
        let max_h = self.fb.height - TASKBAR_H;
        let w = &mut self.windows[idx];
        if w.prev.is_none() { w.prev = Some((w.x, w.y, w.w, w.h)); }
        w.x = if left { 0 } else { max_w / 2 };
        w.y = 0;
        w.w = max_w / 2;
        w.h = max_h;
    }

    fn key_press(&mut self, code: u16) {
        match code {
            59 => { self.start_open = !self.start_open; self.dirty = true; } // F1
            60 => self.open_app(AppKind::Files), // F2
            61 => self.open_app(AppKind::Terminal), // F3
            62 => self.open_app(AppKind::Calculator), // F4
            63 => self.open_app(AppKind::Monitor), // F5
            1 => { if self.start_open { self.start_open = false; self.dirty = true; } } // ESC
            _ => {
                if let Some(idx) = self.focused_index() {
                    self.app_key(idx, code);
                    self.dirty = true;
                }
            }
        }
    }

    fn app_key(&mut self, idx: usize, code: u16) {
        let kind = self.windows[idx].kind;
        match kind {
            AppKind::Terminal => {
                if let AppState::Terminal { lines, input } = &mut self.windows[idx].state {
                    if code == 28 {
                        let cmd = std::mem::take(input);
                        lines.push(format!("MILK> {}", cmd));
                        let out = terminal_exec(&cmd);
                        if out.len() == 1 && out[0] == "__CLEAR__" { lines.clear(); }
                        else { for l in out { lines.push(l); } }
                        if lines.len() > 200 { let drop = lines.len() - 200; lines.drain(0..drop); }
                    } else if code == 14 { input.pop(); }
                    else if let Some(ch) = key_char(code) { if input.len() < 80 { input.push(ch); } }
                }
            }
            AppKind::Editor => {
                let mut save_now = code == 67;
                if code == 31 && CTRL_DOWN.load(Ordering::Relaxed) { save_now = true; }
                let mut text_snapshot: Option<String> = None;
                if save_now {
                    if let AppState::Editor { text, .. } = &self.windows[idx].state { text_snapshot = Some(text.clone()); }
                }
                if let AppState::Editor { text, saved } = &mut self.windows[idx].state {
                    if save_now {
                        if let Some(t) = &text_snapshot {
                            let msg = save_note(t);
                            let ok = msg.starts_with("SAVED");
                            *saved = msg;
                            println!("MILKDESK-EDITOR-SAVE {}", if ok { "OK" } else { "FAIL" });
                        }
                    } else {
                        match code {
                            14 => { text.pop(); }
                            28 => { text.push('\n'); }
                            68 => { *text = fs::read_to_string("/tmp/milk-note.txt").unwrap_or_default(); *saved = "RELOADED FROM /TMP/MILK-NOTE.TXT".into(); }
                            _ => { if let Some(ch) = key_char(code) { text.push(ch); } }
                        }
                    }
                }
            }
            AppKind::Calculator => {
                let key: Option<&'static str> = match code {
                    2 => Some("1"), 3 => Some("2"), 4 => Some("3"), 5 => Some("4"), 6 => Some("5"),
                    7 => Some("6"), 8 => Some("7"), 9 => Some("8"), 10 => Some("9"), 11 => Some("0"),
                    12 | 74 => Some("-"), 13 | 28 | 83 => Some("="), 53 | 98 => Some("/"), 55 => Some("*"),
                    78 => Some("+"), 46 => Some("C"),
                    71 => Some("7"), 72 => Some("8"), 73 => Some("9"), 75 => Some("4"), 76 => Some("5"),
                    77 => Some("6"), 79 => Some("1"), 80 => Some("2"), 81 => Some("3"), 82 => Some("0"),
                    _ => None,
                };
                if let Some(k) = key {
                    if let AppState::Calculator { display, acc, op, fresh } = &mut self.windows[idx].state {
                        calc_click(display, acc, op, fresh, k);
                    }
                }
            }
            _ => {}
        }
    }

    fn app_click(&mut self, idx: usize, lx: i32, ly: i32, cw: i32, ch: i32) {
        let kind = self.windows[idx].kind;
        match kind {
            AppKind::Files => {
                if lx < cw / 2 && ly >= 58 {
                    let row = ((ly - 58) / 20) as usize;
                    if row < self.storage.entries.len() {
                        if let AppState::Files { selected } = &mut self.windows[idx].state { *selected = row; }
                    }
                }
            }
            AppKind::Calculator => {
                let keys = ["7", "8", "9", "/", "4", "5", "6", "*", "1", "2", "3", "-", "0", "C", "=", "+"];
                for (i, k) in keys.iter().enumerate() {
                    let col = (i % 4) as i32;
                    let row = (i / 4) as i32;
                    let bx = 14 + col * ((cw - 34) / 4);
                    let bw = (cw - 34) / 4 - 6;
                    let by = 76 + row * 58;
                    if lx >= bx && lx < bx + bw && ly >= by && ly < by + 48 {
                        if let AppState::Calculator { display, acc, op, fresh } = &mut self.windows[idx].state {
                            calc_click(display, acc, op, fresh, k);
                        }
                        break;
                    }
                }
            }
            AppKind::Settings => {
                for i in 0..3 {
                    let bx = 14 + i as i32 * 148;
                    if lx >= bx && lx < bx + 136 && ly >= 34 && ly < 98 {
                        self.apply_theme(i);
                        println!("MILKDESK-THEME {}", i);
                    }
                }
            }
            AppKind::MilkDrive => {
                let create = lx >= 14 && lx < 204 && ly >= ch - 82 && ly < ch - 52;
                let refresh = lx >= 214 && lx < 364 && ly >= ch - 82 && ly < ch - 52;
                if create || refresh {
                    let mut new_status: Option<String> = None;
                    if create {
                        match create_demo_drive() {
                            Ok(name) => {
                                new_status = Some(format!("CREATED {} (4 MIB, MILKFILES FORMATTED)", name));
                                println!("MILKDESK-DRIVE-CREATED {}", name);
                            }
                            Err(e) => new_status = Some(format!("CREATE FAILED: {}", e)),
                        }
                    }
                    let drives = scan_drives();
                    if let AppState::MilkDrive { drives: d, selected, status, created } = &mut self.windows[idx].state {
                        *d = drives;
                        if let Some(s) = new_status { *status = s; *created += 1; }
                        if *selected >= d.len() { *selected = 0; }
                    }
                }
            }
            AppKind::MilkFS => {
                let fsck_b = lx >= 14 && lx < 184 && ly >= ch - 82 && ly < ch - 52;
                let write_b = lx >= 194 && lx < 444 && ly >= ch - 82 && ly < ch - 52;
                if fsck_b {
                    let msg = fsck_disk(&self.disk_dev);
                    println!("MILKDESK-FSCK {}", if msg.starts_with("FSCK OK") { "OK" } else { "FAIL" });
                    if let AppState::MilkFS { status } = &mut self.windows[idx].state { *status = msg; }
                } else if write_b {
                    let text = format!("Written by MilkFS Manager at {} from the MILKOS desktop.\n", date_time_string(unix_secs()));
                    let msg = write_log_to_disk(&self.disk_dev, &text);
                    println!("MILKDESK-FS-WRITE {}", if msg.starts_with("WROTE") { "OK" } else { "FAIL" });
                    self.rescan_storage();
                    if let AppState::MilkFS { status } = &mut self.windows[idx].state { *status = msg; }
                }
            }
            AppKind::Torrent => {
                if lx >= 14 && lx < 184 && ly >= 100 && ly < 128 {
                    let st = demo_torrent_state();
                    let ok = if let AppState::Torrent { ok, .. } = &st { *ok } else { false };
                    println!("MILKDESK-TORRENT-VERIFY {}", if ok { "OK" } else { "FAIL" });
                    self.windows[idx].state = st;
                }
            }
            _ => {}
        }
    }
}
