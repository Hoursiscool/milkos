use crate::fb::text_width;
use crate::state::*;
use std::fs;

const TEXT_DARK: u32 = 0x18222E;
const TEXT_LIGHT: u32 = 0xF4F8FF;
const ACCENT: u32 = 0x3D8BFF;

fn wrap(s: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    let width = width.max(8);
    for raw in s.split('\n') {
        if raw.is_empty() { out.push(String::new()); continue; }
        let mut cur = String::new();
        let mut n = 0usize;
        for ch in raw.chars() {
            cur.push(ch);
            n += 1;
            if n >= width { out.push(std::mem::take(&mut cur)); n = 0; }
        }
        if !cur.is_empty() { out.push(cur); }
    }
    out
}

fn days_from_civil(year: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let mp = (if m > 2 { m - 3 } else { m + 9 }) as u64;
    let doy = (153 * mp + 2) / 5 + d as u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe as i64 - 719468
}

fn days_in_month(year: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 { 29 } else { 28 },
        _ => 30,
    }
}

impl Desktop {
    pub fn render(&mut self) {
        self.fb.blit_raw(&self.wallpaper);
        self.draw_desktop_icons();
        for i in 0..self.windows.len() {
            if !self.windows[i].minimized { self.draw_window(i); }
        }
        self.draw_taskbar();
        if self.start_open { self.draw_start_menu(); }
        self.draw_cursor();
        self.render_count += 1;
        if self.render_count == 1 || self.render_count % 30 == 0 {
            println!("MILKDESK-RENDER frame={} windows={} start_open={}", self.render_count, self.windows.len(), self.start_open);
        }
    }

    fn draw_desktop_icons(&self) {
        let icons: [(AppKind, &str); 4] = [(AppKind::Files, "FILES"), (AppKind::Terminal, "TERMINAL"), (AppKind::MilkDrive, "MILKDRIVE"), (AppKind::Settings, "SETTINGS")];
        for (i, (kind, label)) in icons.iter().enumerate() {
            let x = 22;
            let y = 22 + i as i32 * 96;
            let fb = &self.fb;
            fb.blend_rounded_rect(x + 1, y + 2, 64, 64, 14, 0x000000, 70);
            fb.rounded_rect(x, y, 64, 64, 14, 0xBFD8F5);
            fb.rounded_rect(x + 3, y + 3, 58, 58, 11, 0x2B4D72);
            match kind {
                AppKind::Files => {
                    fb.rounded_rect(x + 16, y + 22, 32, 24, 4, 0xFFD36E);
                    fb.fill(x + 16, y + 22, 14, 6, 0xFFD36E);
                    fb.fill(x + 20, y + 32, 24, 2, 0xC48F1A);
                    fb.fill(x + 20, y + 37, 16, 2, 0xC48F1A);
                }
                AppKind::Terminal => {
                    fb.rounded_rect(x + 14, y + 20, 36, 26, 4, 0x10161F);
                    fb.text(x + 18, y + 26, ">_", 0x6BF0C8, 2);
                }
                AppKind::MilkDrive => {
                    fb.rounded_rect(x + 15, y + 20, 34, 24, 5, 0xE9F2FF);
                    fb.fill(x + 19, y + 29, 26, 3, 0x3D8BFF);
                    fb.fill(x + 19, y + 35, 18, 3, 0x7C93AE);
                }
                AppKind::Settings => {
                    fb.rounded_rect(x + 20, y + 18, 24, 28, 4, 0xE9F2FF);
                    fb.fill(x + 24, y + 24, 16, 3, 0x3D8BFF);
                    fb.fill(x + 24, y + 31, 16, 3, 0x7C93AE);
                    fb.fill(x + 24, y + 38, 10, 3, 0x7C93AE);
                }
                _ => {}
            }
            fb.text_shadow(x, y + 70, label, TEXT_LIGHT, 2);
        }
    }

    fn draw_window(&self, idx: usize) {
        let w = &self.windows[idx];
        let focused = self.focused_index() == Some(idx);
        let fb = &self.fb;
        fb.blend_rounded_rect(w.x + 6, w.y + 8, w.w, w.h, 12, 0x000000, 70);
        fb.rounded_rect(w.x, w.y, w.w, w.h, 10, if focused { 0x9FB8D4 } else { 0x7C93AD });
        fb.rounded_rect(w.x + 1, w.y + 1, w.w - 2, w.h - 2, 9, if focused { 0xEAF2FC } else { 0xD6E2EF });
        fb.gradient_v(w.x + 1, w.y + 1, w.w - 2, TITLE_H - 2, if focused { 0x5E9BE8 } else { 0xA9BCCF }, if focused { 0x2F65B5 } else { 0x8FA4BA });
        fb.text_shadow(w.x + 14, w.y + 9, app_label(w.kind), TEXT_LIGHT, 2);
        let draw_btn = |r: (i32, i32, i32, i32), color: u32, glyph: &str| {
            fb.blend_rounded_rect(r.0, r.1, r.2, r.3, 5, color, 200);
            fb.rounded_rect(r.0, r.1, r.2, r.3, 5, 0xFFFFFF);
            let tw = text_width(glyph, 2);
            fb.text(r.0 + (r.2 - tw) / 2, r.1 + 5, glyph, 0xFFFFFF, 2);
        };
        draw_btn(close_btn(w), 0xD94A44, "X");
        draw_btn(max_btn(w), 0x7A8DA3, "[]");
        draw_btn(min_btn(w), 0x7A8DA3, "_");
        let (cx, cy, cw, ch) = content_rect(w);
        fb.fill(cx, cy, cw, ch, 0xF3F6FB);
        self.draw_app_content(w, cx, cy, cw, ch);
    }

    fn draw_app_content(&self, w: &Window, cx: i32, cy: i32, cw: i32, ch: i32) {
        let fb = &self.fb;
        match w.kind {
            AppKind::Files => {
                fb.text(cx + 12, cy + 10, "MILKDRIVE / MILKFILES", ACCENT, 2);
                let st = &self.storage;
                if st.present {
                    fb.text(cx + 12, cy + 28, &st.drive_line, TEXT_DARK, 1);
                    fb.text(cx + 12, cy + 40, &st.fs_line, TEXT_DARK, 1);
                    let selected = if let AppState::Files { selected } = &w.state { *selected } else { 0 };
                    let mut preview = String::new();
                    let list_y = cy + 58;
                    for (i, e) in st.entries.iter().enumerate() {
                        let y = list_y + i as i32 * 20;
                        if y + 18 > cy + ch { break; }
                        if i == selected { fb.fill(cx + 8, y - 2, cw / 2 - 12, 18, 0xD7E7FB); }
                        let line = format!("{} {}", if e.is_dir { "[D]" } else { "[F]" }, e.name);
                        fb.text(cx + 14, y, &line, TEXT_DARK, 1);
                        fb.text(cx + cw / 2 - 76, y, &format!("{} B", e.size), 0x516274, 1);
                        if i == selected { preview = e.preview.clone(); }
                    }
                    if st.entries.is_empty() { fb.text(cx + 14, list_y, "VOLUME ROOT IS EMPTY", 0x516274, 1); }
                    let px = cx + cw / 2 + 4;
                    fb.rounded_rect(px - 1, cy + 55, cw / 2 - 16, ch - 76, 4, 0xC3D2E3);
                    fb.fill(px, cy + 56, cw / 2 - 18, ch - 78, 0xFFFFFF);
                    let mut ly = cy + 64;
                    let max_chars = ((cw / 2 - 34) / 4).max(8) as usize;
                    for line in preview.lines().take(16) {
                        let cut: String = line.chars().take(max_chars).collect();
                        fb.text(px + 8, ly, &cut, TEXT_DARK, 1);
                        ly += 12;
                    }
                    fb.text(cx + 12, cy + ch - 14, "CLICK A FILE TO PREVIEW IT", 0x516274, 1);
                } else {
                    fb.text(cx + 12, cy + 50, "NO MILKDRIVE VOLUME FOUND AT /DEV/VDA", TEXT_DARK, 1);
                    fb.text(cx + 12, cy + 66, &st.error, 0xA33A3A, 1);
                }
            }
            AppKind::Terminal => {
                fb.fill(cx, cy, cw, ch, 0x10161F);
                if let AppState::Terminal { lines, input } = &w.state {
                    let max_chars = ((cw - 24) / 4).max(10) as usize;
                    let mut wrapped: Vec<String> = Vec::new();
                    for line in lines.iter().rev().take(30).collect::<Vec<_>>().into_iter().rev() {
                        wrapped.extend(wrap(line, max_chars));
                    }
                    let max_rows = ((ch - 40) / 12).max(1) as usize;
                    let start = wrapped.len().saturating_sub(max_rows);
                    let mut y = cy + 10;
                    for part in &wrapped[start..] {
                        fb.text(cx + 10, y, part, 0xBFEADF, 1);
                        y += 12;
                    }
                    let full = format!("MILK> {}", input);
                    let shown: String = full.chars().rev().take(max_chars).collect::<String>().chars().rev().collect();
                    fb.fill(cx + 6, cy + ch - 24, cw - 12, 18, 0x1C2633);
                    fb.text(cx + 10, cy + ch - 19, &shown, 0xF2F7FF, 1);
                    let cxp = cx + 10 + text_width(&shown, 1);
                    if cxp < cx + cw - 14 { fb.fill(cxp, cy + ch - 20, 2, 10, 0x7FE7E0); }
                }
            }
            AppKind::Calculator => {
                if let AppState::Calculator { display, .. } = &w.state {
                    fb.rounded_rect(cx + 12, cy + 12, cw - 24, 50, 6, 0x10161F);
                    let maxc = ((cw - 48) / 12).max(6) as usize;
                    let shown: String = display.chars().rev().take(maxc).collect::<String>().chars().rev().collect();
                    let tw = text_width(&shown, 3);
                    fb.text(cx + cw - 24 - tw, cy + 26, &shown, 0xBFEADF, 3);
                    let keys = ["7", "8", "9", "/", "4", "5", "6", "*", "1", "2", "3", "-", "0", "C", "=", "+"];
                    for (i, k) in keys.iter().enumerate() {
                        let col = (i % 4) as i32;
                        let row = (i / 4) as i32;
                        let bx = cx + 14 + col * ((cw - 34) / 4);
                        let bw = (cw - 34) / 4 - 6;
                        let by = cy + 76 + row * 58;
                        let is_op = matches!(*k, "/" | "*" | "-" | "+" | "=" | "C");
                        fb.rounded_rect(bx, by, bw, 48, 7, if is_op { 0x2F65B5 } else { 0xC3D2E3 });
                        fb.rounded_rect(bx + 1, by + 1, bw - 2, 46, 6, if is_op { 0x3D8BFF } else { 0xFFFFFF });
                        let tc = if is_op { 0xFFFFFF } else { TEXT_DARK };
                        let tw = text_width(k, 2);
                        fb.text(bx + (bw - tw) / 2, by + 17, k, tc, 2);
                    }
                }
            }
            AppKind::Editor => {
                if let AppState::Editor { text, saved } = &w.state {
                    fb.rounded_rect(cx + 9, cy + 9, cw - 18, ch - 40, 4, 0xC3D2E3);
                    fb.fill(cx + 10, cy + 10, cw - 20, ch - 42, 0xFFFFFF);
                    let maxc = ((cw - 40) / 4).max(10) as usize;
                    let mut y = cy + 18;
                    for line in wrap(text, maxc) {
                        if y > cy + ch - 36 { break; }
                        fb.text(cx + 18, y, &line, TEXT_DARK, 1);
                        y += 12;
                    }
                    fb.text(cx + 12, cy + ch - 18, saved, ACCENT, 1);
                }
            }
            AppKind::Settings => {
                fb.text(cx + 12, cy + 12, "APPEARANCE", ACCENT, 2);
                let names = ["AURORA", "SUNSET", "STORM"];
                for (i, n) in names.iter().enumerate() {
                    let bx = cx + 14 + i as i32 * 148;
                    let by = cy + 34;
                    fb.rounded_rect(bx, by, 136, 64, 8, if self.theme == i { 0x3D8BFF } else { 0xC3D2E3 });
                    fb.rounded_rect(bx + 2, by + 2, 132, 36, 7, match i { 1 => 0xC46A3B, 2 => 0x5F82A8, _ => 0x0F5B66 });
                    fb.text(bx + 10, by + 46, n, TEXT_DARK, 2);
                }
                fb.text(cx + 12, cy + 118, "ABOUT MILKOS", ACCENT, 2);
                let lines = vec![
                    "MILKOS BETA 0.1.0 - LINUX KERNEL + RUST USERLAND".to_string(),
                    format!("KERNEL {}", kernel_release()),
                    format!("UPTIME {} S - PROCESSES {}", uptime_secs(), process_count()),
                    format!("MEMORY {} MIB TOTAL", meminfo_kb("MemTotal") / 1024),
                    "DESKTOP: MILKDESK FRAMEBUFFER SHELL".to_string(),
                ];
                for (i, l) in lines.iter().enumerate() {
                    fb.text(cx + 12, cy + 140 + i as i32 * 14, l, TEXT_DARK, 1);
                }
            }
            AppKind::Monitor => {
                fb.fill(cx, cy, cw, ch, 0x10161F);
                let total = meminfo_kb("MemTotal").max(1);
                let avail = meminfo_kb("MemAvailable");
                let used = total.saturating_sub(avail);
                let pct = (used * 100 / total) as i32;
                let rows = vec![
                    ("MEMORY USED".to_string(), format!("{} MIB / {} MIB ({}%)", used / 1024, total / 1024, pct)),
                    ("UPTIME".to_string(), format!("{} S", uptime_secs())),
                    ("LOAD AVERAGE".to_string(), loadavg()),
                    ("PROCESSES".to_string(), format!("{}", process_count())),
                    ("KERNEL".to_string(), kernel_release()),
                ];
                let mut y = cy + 14;
                for (i, (label, value)) in rows.iter().enumerate() {
                    fb.text(cx + 14, y, label, 0x7FE7E0, 1);
                    y += 12;
                    fb.text(cx + 14, y, value, 0xF2F7FF, 2);
                    y += 28;
                    if i == 0 {
                        fb.fill(cx + 14, y, cw - 28, 10, 0x243244);
                        fb.fill(cx + 14, y, ((cw - 28) * pct.clamp(0, 100)) / 100, 10, 0x6BF0C8);
                        y += 18;
                    }
                }
                fb.text(cx + 14, cy + ch - 16, &format!("LIVE FROM /PROC - FRAME {}", self.render_count), 0x7C93AE, 1);
            }
            AppKind::MilkDrive => {
                if let AppState::MilkDrive { drives, selected, status, .. } = &w.state {
                    fb.text(cx + 12, cy + 10, "MILKDRIVE MANAGER", ACCENT, 2);
                    fb.text(cx + 12, cy + 30, "INDEPENDENT VIRTUAL DRIVES IN /VAR/MILKDRIVE", 0x516274, 1);
                    fb.fill(cx + 12, cy + 46, cw - 24, 1, 0xC3D2E3);
                    let mut y = cy + 56;
                    if drives.is_empty() { fb.text(cx + 14, y, "NO DRIVES YET - CREATE ONE BELOW", 0x516274, 1); }
                    for (i, name) in drives.iter().enumerate() {
                        let path = format!("/var/milkdrive/{}", name);
                        let info = fs::read(&path).ok().and_then(|d| milkdrive::info(&d).ok());
                        if i == *selected { fb.fill(cx + 8, y - 2, cw - 16, 18, 0xD7E7FB); }
                        let desc = match info {
                            Some(ii) => format!("{} - {} MIB, {} BLOCKS, LABEL {}", name, ii.capacity_bytes() / (1024 * 1024), ii.payload_blocks, ii.label),
                            None => format!("{} (UNREADABLE)", name),
                        };
                        fb.text(cx + 14, y, &desc.chars().take(((cw - 28) / 4) as usize).collect::<String>(), TEXT_DARK, 1);
                        y += 18;
                        if y > cy + ch - 104 { break; }
                    }
                    let b1 = (cx + 14, cy + ch - 82, 190, 30);
                    let b2 = (cx + 214, cy + ch - 82, 150, 30);
                    fb.rounded_rect(b1.0, b1.1, b1.2, b1.3, 6, 0x2F65B5);
                    fb.rounded_rect(b1.0 + 1, b1.1 + 1, b1.2 - 2, b1.3 - 2, 6, 0x3D8BFF);
                    fb.text(b1.0 + 16, b1.1 + 9, "NEW DRIVE 4 MIB", 0xFFFFFF, 2);
                    fb.rounded_rect(b2.0, b2.1, b2.2, b2.3, 6, 0x7A8DA3);
                    fb.text(b2.0 + 14, b2.1 + 9, "REFRESH LIST", 0xFFFFFF, 2);
                    fb.text(cx + 14, cy + ch - 42, status, ACCENT, 1);
                }
            }
            AppKind::MilkFS => {
                if let AppState::MilkFS { status } = &w.state {
                    fb.text(cx + 12, cy + 10, "MILKFS MANAGER", ACCENT, 2);
                    if self.storage.present {
                        fb.text(cx + 12, cy + 32, &self.storage.fs_line, TEXT_DARK, 1);
                        fb.text(cx + 12, cy + 46, &self.storage.drive_line, TEXT_DARK, 1);
                        let mut y = cy + 66;
                        for e in &self.storage.entries {
                            let line = format!("{} {} ({} B)", if e.is_dir { "DIR " } else { "FILE" }, e.name, e.size);
                            fb.text(cx + 16, y, &line, TEXT_DARK, 1);
                            y += 14;
                            if y > cy + ch - 96 { break; }
                        }
                    } else {
                        fb.text(cx + 12, cy + 44, &self.storage.error, 0xA33A3A, 1);
                    }
                    let b1 = (cx + 14, cy + ch - 82, 170, 30);
                    let b2 = (cx + 194, cy + ch - 82, 250, 30);
                    fb.rounded_rect(b1.0, b1.1, b1.2, b1.3, 6, 0x2F65B5);
                    fb.rounded_rect(b1.0 + 1, b1.1 + 1, b1.2 - 2, b1.3 - 2, 6, 0x3D8BFF);
                    fb.text(b1.0 + 16, b1.1 + 9, "RUN FSCK", 0xFFFFFF, 2);
                    fb.rounded_rect(b2.0, b2.1, b2.2, b2.3, 6, 0x2F8F6B);
                    fb.text(b2.0 + 14, b2.1 + 9, "WRITE /UI-NOTE.TXT", 0xFFFFFF, 2);
                    fb.text(cx + 14, cy + ch - 42, status, ACCENT, 1);
                }
            }
            AppKind::Torrent => {
                if let AppState::Torrent { name, size, pieces, hash, ok, status, present } = &w.state {
                    fb.text(cx + 12, cy + 10, "TORRENT ENGINE", ACCENT, 2);
                    fb.text(cx + 12, cy + 30, "BENCODE + SHA1 + METAINFO + PEER WIRE CORE", 0x516274, 1);
                    if *present {
                        fb.text(cx + 14, cy + 52, &format!("NAME: {}", name), TEXT_DARK, 1);
                        fb.text(cx + 14, cy + 66, &format!("SIZE: {} BYTES - PIECES: {}", size, pieces), TEXT_DARK, 1);
                        fb.text(cx + 14, cy + 80, &format!("INFO HASH: {}", &hash[..hash.len().min(32)]), TEXT_DARK, 1);
                        fb.rounded_rect(cx + 14, cy + 100, 170, 28, 6, if *ok { 0x2F8F6B } else { 0xA33A3A });
                        fb.text(cx + 26, cy + 108, if *ok { "PIECES VERIFIED" } else { "VERIFY FAILED" }, 0xFFFFFF, 2);
                    }
                    fb.text(cx + 14, cy + 148, status, ACCENT, 1);
                    fb.text(cx + 14, cy + ch - 20, "CLICK THE BADGE TO VERIFY AGAIN", 0x516274, 1);
                }
            }
            AppKind::Clock => {
                let now = unix_secs();
                let (yy, mo, d, h, mi, s) = civil_from_unix(now);
                fb.fill(cx, cy, cw, ch, 0x10161F);
                let hm = format!("{:02}:{:02}", h, mi);
                let tw = text_width(&hm, 5);
                fb.text(cx + (cw - tw) / 2, cy + 16, &hm, 0xBFEADF, 5);
                let ds = format!("{:04}-{:02}-{:02}  {:02}:{:02}:{:02} UTC", yy, mo, d, h, mi, s);
                fb.text(cx + (cw - text_width(&ds, 1)) / 2, cy + 58, &ds, 0x7C93AE, 1);
                let first = days_from_civil(yy, mo, 1);
                let wd = weekday(first) as i32;
                let dim = days_in_month(yy, mo);
                let cell = 32i32;
                let grid_w = cell * 7;
                let gx = cx + (cw - grid_w) / 2;
                let gy = cy + 86;
                let names = ["SU", "MO", "TU", "WE", "TH", "FR", "SA"];
                for (i, n) in names.iter().enumerate() {
                    fb.text(gx + i as i32 * cell + 10, gy, n, 0x7FE7E0, 1);
                }
                for day in 1..=dim {
                    let pos = wd + day as i32 - 1;
                    let col = pos % 7;
                    let row = pos / 7;
                    let px = gx + col * cell;
                    let py = gy + 18 + row * 26;
                    if day == d { fb.rounded_rect(px + 2, py - 4, 26, 20, 5, 0x3D8BFF); }
                    let label = format!("{}", day);
                    fb.text(px + (cell - text_width(&label, 2)) / 2, py, &label, 0xF2F7FF, 2);
                }
            }
        }
    }

    fn draw_start_menu(&self) {
        let fb = &self.fb;
        let (mx, my, mw, mh) = self.start_menu_rect();
        fb.blend_rounded_rect(mx + 4, my + 5, mw, mh, 12, 0x000000, 80);
        fb.rounded_rect(mx, my, mw, mh, 12, 0x9FB8D4);
        fb.rounded_rect(mx + 1, my + 1, mw - 2, mh - 2, 11, 0xF4F8FD);
        fb.gradient_v(mx + 2, my + 2, mw - 4, 36, 0x5E9BE8, 0x2F65B5);
        fb.text_shadow(mx + 14, my + 13, "MILKOS START", 0xFFFFFF, 2);
        for (i, kind) in APPS.iter().enumerate() {
            let y = my + 44 + i as i32 * 30;
            fb.fill(mx + 10, y + 28, mw - 20, 1, 0xDCE7F3);
            fb.text(mx + 22, y + 9, app_label(*kind), TEXT_DARK, 2);
        }
    }

    fn draw_taskbar(&self) {
        let fb = &self.fb;
        let y = fb.height - TASKBAR_H;
        fb.gradient_v(0, y, fb.width, TASKBAR_H, 0x152A44, 0x0A1626);
        fb.fill(0, y, fb.width, 1, 0x5E9BE8);
        let d = TASKBAR_H - 8;
        let orb_x = 10;
        let orb_y = y + 4;
        fb.rounded_rect(orb_x, orb_y, d, d, d / 2, 0xBFD8F5);
        fb.rounded_rect(orb_x + 3, orb_y + 3, d - 6, d - 6, (d - 6) / 2, 0x2F7FE0);
        fb.rounded_rect(orb_x + 7, orb_y + 7, d - 14, d - 14, (d - 14) / 2, 0x63B3FF);
        let tw = text_width("M", 4);
        fb.text(orb_x + (d - tw) / 2, orb_y + d / 2 - 10, "M", 0xFFFFFF, 4);
        let mut bx = orb_x + d + 12;
        for (i, w) in self.windows.iter().enumerate() {
            let label = app_label(w.kind);
            let bw = (text_width(label, 1) + 26).max(90);
            if bx + bw > fb.width - 150 { break; }
            let focused = self.focused_index() == Some(i) && !w.minimized;
            fb.rounded_rect(bx, y + 7, bw, TASKBAR_H - 14, 6, if focused { 0x4D8FE0 } else { 0x223D5E });
            fb.text(bx + 10, y + 18, label, 0xEAF3FF, 1);
            bx += bw + 6;
        }
        let now = unix_secs();
        let hm = time_hm(now);
        let clock_w = text_width(&hm, 2);
        fb.text(fb.width - clock_w - 16, y + 10, &hm, 0xF4F8FF, 2);
        let (yy, mo, dd, ..) = civil_from_unix(now);
        let date = format!("{:04}-{:02}-{:02}", yy, mo, dd);
        fb.text(fb.width - text_width(&date, 1) - 16, y + 29, &date, 0x9FB8D4, 1);
        if self.storage.present {
            fb.rounded_rect(fb.width - clock_w - 40, y + 18, 10, 10, 5, 0x6BF0C8);
        }
    }

    fn draw_cursor(&self) {
        let fb = &self.fb;
        let cx = self.cursor_x;
        let cy = self.cursor_y;
        for row in 0..17 {
            let width = if row < 11 { row / 2 + 1 } else if row < 14 { 3 + (row - 11) } else { 2 };
            for col in 0..width { fb.put(cx + col + 1, cy + row + 1, 0x0A1522); }
        }
        for row in 0..17 {
            let width = if row < 11 { row / 2 + 1 } else if row < 14 { 3 + (row - 11) } else { 2 };
            for col in 0..width { fb.put(cx + col, cy + row, 0xFFFFFF); }
        }
    }
}
