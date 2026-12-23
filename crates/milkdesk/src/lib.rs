//! milkdesk library: framebuffer canvas, app state, renderer and input handling.
//! The desktop can draw to /dev/fb0 (local VM) or to a memory framebuffer (MILKOS Cloud server).

pub mod fb;
pub mod input;
pub mod render;
pub mod state;
