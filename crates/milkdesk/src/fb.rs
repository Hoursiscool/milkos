//! Framebuffer canvas, alpha blending and a compact 3x5 bitmap font.

use milkos_sys as sys;
use std::os::raw::c_void;

const FBIOGET_VSCREENINFO: u64 = 0x4600;
const FBIOGET_FSCREENINFO: u64 = 0x4602;
const O_RDWR: i32 = 2;

#[repr(C)]
#[derive(Clone, Copy)]
struct Bitfield { offset: u32, length: u32, msb_right: u32 }

#[repr(C)]
#[derive(Clone, Copy)]
struct VarScreeninfo {
    xres: u32, yres: u32, xres_virtual: u32, yres_virtual: u32, xoffset: u32, yoffset: u32,
    bits_per_pixel: u32, grayscale: u32,
    red: Bitfield, green: Bitfield, blue: Bitfield, transp: Bitfield,
    nonstd: u32, activate: u32, height: u32, width: u32, accel_flags: u32,
    pixclock: u32, left_margin: u32, right_margin: u32, upper_margin: u32, lower_margin: u32,
    hsync_len: u32, vsync_len: u32, sync: u32, vmode: u32, rotate: u32, colorspace: u32,
    reserved: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct FixScreeninfo {
    id: [u8; 16], smem_start: u64, smem_len: u32, type_: u32, type_aux: u32, visual: u32,
    xpanstep: u16, ypanstep: u16, ywrapstep: u16, line_length: u32,
    mmio_start: u64, mmio_len: u32, accel: u32, capabilities: u16, reserved: [u16; 2],
}

const _: () = assert!(std::mem::size_of::<VarScreeninfo>() == 160);
const _: () = assert!(std::mem::size_of::<FixScreeninfo>() == 80);

pub struct Framebuffer {
    pub width: i32,
    pub height: i32,
    stride: usize,
    mem: *mut u8,
    r_off: u32, g_off: u32, b_off: u32,
    r_len: u32, g_len: u32, b_len: u32,
    /// Backing storage for memory framebuffers (cloud server rendering).
    #[allow(dead_code)]
    owned: Option<Box<[u32]>>,
}

fn channel_to8(v: u32, len: u32) -> u32 {
    if len == 0 { 0 } else if len >= 8 { (v >> (len - 8)) & 0xff } else { (v << (8 - len)) & 0xff }
}

impl Framebuffer {
    pub fn open(path: &str) -> Result<Framebuffer, String> {
        let fd = sys::open_raw(path, O_RDWR).map_err(|e| format!("open {}: {}", path, e))?;
        let mut var: VarScreeninfo = unsafe { std::mem::zeroed() };
        sys::ioctl_raw(fd, FBIOGET_VSCREENINFO, &mut var as *mut VarScreeninfo as *mut c_void)
            .map_err(|e| format!("FBIOGET_VSCREENINFO: {}", e))?;
        let mut fix: FixScreeninfo = unsafe { std::mem::zeroed() };
        sys::ioctl_raw(fd, FBIOGET_FSCREENINFO, &mut fix as *mut FixScreeninfo as *mut c_void)
            .map_err(|e| format!("FBIOGET_FSCREENINFO: {}", e))?;
        if var.bits_per_pixel != 32 { return Err(format!("unsupported framebuffer depth {} bpp (need 32)", var.bits_per_pixel)); }
        if var.xres == 0 || var.yres == 0 || var.xres > 4096 || var.yres > 4096 {
            return Err(format!("unsupported framebuffer size {}x{}", var.xres, var.yres));
        }
        let len = fix.smem_len as usize;
        if len == 0 { return Err("framebuffer has zero length".into()); }
        let mem = sys::mmap_shared(fd, len).map_err(|e| format!("mmap /dev/fb0: {}", e))?;
        let mut fb = Framebuffer {
            width: var.xres as i32, height: var.yres as i32,
            stride: (fix.line_length as usize).max(var.xres as usize * 4), mem,
            r_off: var.red.offset, g_off: var.green.offset, b_off: var.blue.offset,
            r_len: var.red.length, g_len: var.green.length, b_len: var.blue.length,
            owned: None,
        };
        if fb.r_len == 0 || fb.g_len == 0 || fb.b_len == 0 {
            fb.r_off = 16; fb.g_off = 8; fb.b_off = 0;
            fb.r_len = 8; fb.g_len = 8; fb.b_len = 8;
        }
        Ok(fb)
    }

    /// A memory framebuffer for headless rendering (MILKOS Cloud server).
    pub fn memory(width: i32, height: i32) -> Framebuffer {
        let w = width.clamp(1, 4096);
        let h = height.clamp(1, 4096);
        let mut owned = vec![0u32; (w * h) as usize].into_boxed_slice();
        let ptr = owned.as_mut_ptr() as *mut u8;
        Framebuffer {
            width: w, height: h, stride: (w as usize) * 4, mem: ptr,
            r_off: 16, g_off: 8, b_off: 0, r_len: 8, g_len: 8, b_len: 8,
            owned: Some(owned),
        }
    }

    pub fn encode(&self, color: u32) -> u32 {
        let r = (color >> 16) & 0xff;
        let g = (color >> 8) & 0xff;
        let b = color & 0xff;
        let enc = |v: u32, off: u32, len: u32| -> u32 {
            if len == 0 { 0 } else if len >= 8 { (v >> (len - 8)) << off } else { (v >> (8 - len)) << off }
        };
        enc(r, self.r_off, self.r_len) | enc(g, self.g_off, self.g_len) | enc(b, self.b_off, self.b_len)
    }

    fn decode_raw(&self, raw: u32) -> u32 {
        let r = channel_to8((raw >> self.r_off) & mask(self.r_len), self.r_len);
        let g = channel_to8((raw >> self.g_off) & mask(self.g_len), self.g_len);
        let b = channel_to8((raw >> self.b_off) & mask(self.b_len), self.b_len);
        (r << 16) | (g << 8) | b
    }

    fn put_raw(&self, x: i32, y: i32, raw: u32) {
        unsafe { (self.mem.add(y as usize * self.stride + x as usize * 4) as *mut u32).write_volatile(raw); }
    }

    pub fn put(&self, x: i32, y: i32, color: u32) {
        if x < 0 || y < 0 || x >= self.width || y >= self.height { return; }
        self.put_raw(x, y, self.encode(color));
    }

    pub fn get(&self, x: i32, y: i32) -> u32 {
        if x < 0 || y < 0 || x >= self.width || y >= self.height { return 0; }
        let raw = unsafe { (self.mem.add(y as usize * self.stride + x as usize * 4) as *const u32).read_volatile() };
        self.decode_raw(raw)
    }

    /// Copy every pixel as 0x00RRGGBB (used by the cloud server frame encoder).
    pub fn snapshot_rgb(&self) -> Vec<u32> {
        let w = self.width as usize;
        let h = self.height as usize;
        let mut out = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let raw = unsafe { (self.mem.add(y * self.stride + x * 4) as *const u32).read_volatile() };
                out.push(self.decode_raw(raw));
            }
        }
        out
    }

    /// Blit 0x00RRGGBB pixels (cloud client frames) to this framebuffer.
    pub fn blit_rgb(&self, pixels: &[u32]) {
        let w = self.width;
        let h = self.height;
        if w <= 0 || h <= 0 || pixels.len() < (w as usize) * (h as usize) { return; }
        let identity = self.r_off == 16 && self.g_off == 8 && self.b_off == 0
            && self.r_len == 8 && self.g_len == 8 && self.b_len == 8;
        if identity {
            let row = w as usize;
            for y in 0..h as usize {
                for x in 0..row {
                    let raw = pixels[y * row + x] & 0x00ff_ffff;
                    unsafe { (self.mem.add(y * self.stride + x * 4) as *mut u32).write_volatile(raw); }
                }
            }
        } else {
            for y in 0..h {
                for x in 0..w {
                    self.put(x, y, pixels[(y * w + x) as usize]);
                }
            }
        }
    }

    pub fn blit_raw(&self, pixels: &[u32]) {
        let n = (self.width * self.height) as usize;
        if pixels.len() < n { return; }
        for y in 0..self.height {
            let row = (y * self.width) as usize;
            for x in 0..self.width {
                self.put_raw(x, y, pixels[row + x as usize]);
            }
        }
    }

    pub fn fill(&self, x: i32, y: i32, w: i32, h: i32, color: u32) {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w).min(self.width);
        let y1 = (y + h).min(self.height);
        if x0 >= x1 || y0 >= y1 { return; }
        let raw = self.encode(color);
        for yy in y0..y1 {
            for xx in x0..x1 { self.put_raw(xx, yy, raw); }
        }
    }

    pub fn blend(&self, x: i32, y: i32, w: i32, h: i32, color: u32, alpha: u32) {
        let a = alpha.min(255);
        if a == 255 { self.fill(x, y, w, h, color); return; }
        let sr = (color >> 16) & 0xff;
        let sg = (color >> 8) & 0xff;
        let sb = color & 0xff;
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w).min(self.width);
        let y1 = (y + h).min(self.height);
        for yy in y0..y1 {
            for xx in x0..x1 {
                let d = self.get(xx, yy);
                let dr = (d >> 16) & 0xff;
                let dg = (d >> 8) & 0xff;
                let db = d & 0xff;
                let r = (sr * a + dr * (255 - a)) / 255;
                let g = (sg * a + dg * (255 - a)) / 255;
                let b = (sb * a + db * (255 - a)) / 255;
                self.put(xx, yy, (r << 16) | (g << 8) | b);
            }
        }
    }

    pub fn gradient_v(&self, x: i32, y: i32, w: i32, h: i32, top: u32, bottom: u32) {
        if h <= 0 { return; }
        let (tr, tg, tb) = ((top >> 16) & 255, (top >> 8) & 255, top & 255);
        let (br, bg, bb) = ((bottom >> 16) & 255, (bottom >> 8) & 255, bottom & 255);
        for yy in 0..h {
            let t = yy as i64 * 255 / (h - 1).max(1) as i64;
            let r = tr as i64 + ((br as i64 - tr as i64) * t / 255);
            let g = tg as i64 + ((bg as i64 - tg as i64) * t / 255);
            let b = tb as i64 + ((bb as i64 - tb as i64) * t / 255);
            self.fill(x, y + yy, w, 1, ((r as u32) << 16) | ((g as u32) << 8) | b as u32);
        }
    }

    pub fn rounded_rect(&self, x: i32, y: i32, w: i32, h: i32, radius: i32, color: u32) {
        if w <= 0 || h <= 0 { return; }
        let r = radius.max(0).min(w / 2).min(h / 2);
        for yy in 0..h {
            let inset = if yy < r { corner_inset(r, yy) } else if yy >= h - r { corner_inset(r, h - 1 - yy) } else { 0 };
            self.fill(x + inset, y + yy, w - 2 * inset, 1, color);
        }
    }

    pub fn blend_rounded_rect(&self, x: i32, y: i32, w: i32, h: i32, radius: i32, color: u32, alpha: u32) {
        if w <= 0 || h <= 0 { return; }
        let r = radius.max(0).min(w / 2).min(h / 2);
        for yy in 0..h {
            let inset = if yy < r { corner_inset(r, yy) } else if yy >= h - r { corner_inset(r, h - 1 - yy) } else { 0 };
            self.blend(x + inset, y + yy, w - 2 * inset, 1, color, alpha);
        }
    }

    pub fn text(&self, x: i32, y: i32, s: &str, color: u32, scale: i32) {
        let sc = scale.max(1);
        let mut cx = x;
        for ch in s.chars() {
            let g = glyph(ch);
            for (row, bits) in g.iter().enumerate() {
                for col in 0..3 {
                    if bits & (1 << (2 - col)) != 0 {
                        for sy in 0..sc {
                            for sx in 0..sc {
                                self.put(cx + col * sc + sx, y + row as i32 * sc + sy, color);
                            }
                        }
                    }
                }
            }
            cx += 4 * sc;
        }
    }

    pub fn text_shadow(&self, x: i32, y: i32, s: &str, color: u32, scale: i32) {
        self.text(x + 1, y + 1, s, 0x0010141c, scale);
        self.text(x, y, s, color, scale);
    }
}

fn mask(len: u32) -> u32 {
    if len == 0 { 0 } else if len >= 32 { u32::MAX } else { (1u32 << len) - 1 }
}

pub fn text_width(s: &str, scale: i32) -> i32 {
    s.chars().count() as i32 * 4 * scale.max(1)
}

fn corner_inset(r: i32, dy: i32) -> i32 {
    if r <= 0 { return 0; }
    let d = r - dy;
    let rr = r * r - d * d;
    if rr <= 0 { return r; }
    let mut s = 0;
    while (s + 1) * (s + 1) <= rr { s += 1; }
    r - s
}

fn glyph(c: char) -> [u8; 5] {
    match c.to_ascii_uppercase() {
        'A' => [0b010, 0b101, 0b111, 0b101, 0b101],
        'B' => [0b110, 0b101, 0b110, 0b101, 0b110],
        'C' => [0b011, 0b100, 0b100, 0b100, 0b011],
        'D' => [0b110, 0b101, 0b101, 0b101, 0b110],
        'E' => [0b111, 0b100, 0b110, 0b100, 0b111],
        'F' => [0b111, 0b100, 0b110, 0b100, 0b100],
        'G' => [0b011, 0b100, 0b101, 0b101, 0b011],
        'H' => [0b101, 0b101, 0b111, 0b101, 0b101],
        'I' => [0b111, 0b010, 0b010, 0b010, 0b111],
        'J' => [0b001, 0b001, 0b001, 0b101, 0b010],
        'K' => [0b101, 0b101, 0b110, 0b101, 0b101],
        'L' => [0b100, 0b100, 0b100, 0b100, 0b111],
        'M' => [0b101, 0b111, 0b111, 0b101, 0b101],
        'N' => [0b110, 0b101, 0b101, 0b101, 0b101],
        'O' => [0b010, 0b101, 0b101, 0b101, 0b010],
        'P' => [0b110, 0b101, 0b110, 0b100, 0b100],
        'Q' => [0b010, 0b101, 0b101, 0b111, 0b011],
        'R' => [0b110, 0b101, 0b110, 0b101, 0b101],
        'S' => [0b011, 0b100, 0b010, 0b001, 0b110],
        'T' => [0b111, 0b010, 0b010, 0b010, 0b010],
        'U' => [0b101, 0b101, 0b101, 0b101, 0b111],
        'V' => [0b101, 0b101, 0b101, 0b101, 0b010],
        'W' => [0b101, 0b101, 0b111, 0b111, 0b101],
        'X' => [0b101, 0b101, 0b010, 0b101, 0b101],
        'Y' => [0b101, 0b101, 0b010, 0b010, 0b010],
        'Z' => [0b111, 0b001, 0b010, 0b100, 0b111],
        '0' => [0b111, 0b101, 0b101, 0b101, 0b111],
        '1' => [0b010, 0b110, 0b010, 0b010, 0b111],
        '2' => [0b110, 0b001, 0b010, 0b100, 0b111],
        '3' => [0b110, 0b001, 0b010, 0b001, 0b110],
        '4' => [0b101, 0b101, 0b111, 0b001, 0b001],
        '5' => [0b111, 0b100, 0b110, 0b001, 0b110],
        '6' => [0b011, 0b100, 0b110, 0b101, 0b010],
        '7' => [0b111, 0b001, 0b010, 0b010, 0b010],
        '8' => [0b010, 0b101, 0b010, 0b101, 0b010],
        '9' => [0b010, 0b101, 0b011, 0b001, 0b110],
        '.' => [0, 0, 0, 0, 0b010],
        ',' => [0, 0, 0, 0b010, 0b100],
        ':' => [0, 0b010, 0, 0b010, 0],
        ';' => [0, 0b010, 0, 0b010, 0b100],
        '-' => [0, 0, 0b111, 0, 0],
        '_' => [0, 0, 0, 0, 0b111],
        '/' => [0b001, 0b001, 0b010, 0b100, 0b100],
        '\\' => [0b100, 0b100, 0b010, 0b001, 0b001],
        '(' => [0b001, 0b010, 0b010, 0b010, 0b001],
        ')' => [0b100, 0b010, 0b010, 0b010, 0b100],
        '[' => [0b011, 0b010, 0b010, 0b010, 0b011],
        ']' => [0b110, 0b010, 0b010, 0b010, 0b110],
        '+' => [0, 0b010, 0b111, 0b010, 0],
        '=' => [0, 0b111, 0, 0b111, 0],
        '%' => [0b101, 0b001, 0b010, 0b100, 0b101],
        '!' => [0b010, 0b010, 0b010, 0, 0b010],
        '?' => [0b110, 0b001, 0b010, 0, 0b010],
        '<' => [0b001, 0b010, 0b100, 0b010, 0b001],
        '>' => [0b100, 0b010, 0b001, 0b010, 0b100],
        '\'' => [0b010, 0b010, 0, 0, 0],
        '"' => [0b101, 0b101, 0, 0, 0],
        '*' => [0, 0b101, 0b010, 0b101, 0],
        '#' => [0b101, 0b111, 0b101, 0b111, 0b101],
        '&' => [0b010, 0b101, 0b010, 0b101, 0b011],
        '@' => [0b010, 0b101, 0b111, 0b100, 0b011],
        '|' => [0b010, 0b010, 0b010, 0b010, 0b010],
        '~' => [0, 0b011, 0b110, 0, 0],
        '^' => [0b010, 0b101, 0, 0, 0],
        '$' => [0b011, 0b110, 0b011, 0b110, 0b010],
        ' ' => [0, 0, 0, 0, 0],
        _ => [0b111, 0b101, 0b101, 0b101, 0b111],
    }
}
