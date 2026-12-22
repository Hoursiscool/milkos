//! milkdesk: MILKOS graphical desktop for a 32 bpp framebuffer.

mod fb;
mod input;
mod render;
mod state;

use fb::Framebuffer;
use state::{unix_secs, Desktop};
use std::time::Duration;

fn main() {
    println!("MILKDESK-START");
    let fb = match Framebuffer::open("/dev/fb0") {
        Ok(f) => f,
        Err(e) => {
            eprintln!("MILKDESK-ERROR {}", e);
            std::process::exit(1);
        }
    };
    println!("MILKDESK-READY {}x{}x32", fb.width, fb.height);
    let mut desktop = Desktop::new(fb);
    if std::env::args().any(|a| a == "--open-files") {
        desktop.open_app(state::AppKind::Files);
    }
    desktop.render();
    let mut last_render = 0u64;
    let mut last_minute = unix_secs() / 60;
    let mut last_tick = unix_secs();
    loop {
        let _ = desktop.poll_events();
        let now_ms = state::unix_ms();
        let now_s = unix_secs();
        if now_s / 60 != last_minute {
            last_minute = now_s / 60;
            desktop.dirty = true;
        }
        if desktop.needs_clock_tick() && now_s != last_tick {
            last_tick = now_s;
            desktop.dirty = true;
        }
        if desktop.dirty && now_ms.saturating_sub(last_render) >= 50 {
            desktop.render();
            desktop.dirty = false;
            last_render = now_ms;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}
