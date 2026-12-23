//! Run-length encoded frames for the remote desktop stream.
//! Pixels are 0x00RRGGBB values. One frame payload is:
//!   width u16 | height u16 | run_count u32 | run_count * (color u32 | length u16)  (big-endian)

pub const MAX_DIMENSION: u32 = 4096;
pub const MAX_PIXELS: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    pub color: u32,
    pub len: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub width: u16,
    pub height: u16,
    pub runs: Vec<Run>,
}

pub fn encode_frame(pixels: &[u32], width: u16, height: u16) -> Frame {
    let want = width as usize * height as usize;
    let mut runs: Vec<Run> = Vec::new();
    for &px in pixels.iter().take(want) {
        let color = px & 0x00ff_ffff;
        let extend = match runs.last_mut() {
            Some(last) if last.color == color && last.len < u16::MAX => {
                last.len += 1;
                true
            }
            _ => false,
        };
        if !extend {
            runs.push(Run { color, len: 1 });
        }
    }
    Frame { width, height, runs }
}

pub fn frame_to_payload(frame: &Frame) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + frame.runs.len() * 6);
    out.extend_from_slice(&frame.width.to_be_bytes());
    out.extend_from_slice(&frame.height.to_be_bytes());
    out.extend_from_slice(&(frame.runs.len() as u32).to_be_bytes());
    for r in &frame.runs {
        out.extend_from_slice(&(r.color & 0x00ff_ffff).to_be_bytes());
        out.extend_from_slice(&r.len.to_be_bytes());
    }
    out
}

pub fn frame_from_payload(payload: &[u8]) -> Result<Frame, String> {
    if payload.len() < 8 {
        return Err("frame payload is too short".into());
    }
    let width = u16::from_be_bytes([payload[0], payload[1]]);
    let height = u16::from_be_bytes([payload[2], payload[3]]);
    let run_count = u32::from_be_bytes([payload[4], payload[5], payload[6], payload[7]]) as usize;
    if width == 0 || height == 0 {
        return Err("frame has a zero dimension".into());
    }
    if width as u32 > MAX_DIMENSION || height as u32 > MAX_DIMENSION {
        return Err(format!("frame {}x{} is too large", width, height));
    }
    let want = (width as usize) * (height as usize);
    if want > MAX_PIXELS {
        return Err("frame has too many pixels".into());
    }
    let body = &payload[8..];
    if run_count == 0 || run_count > body.len() / 6 {
        return Err("frame run count does not match its payload".into());
    }
    if run_count * 6 != body.len() {
        return Err("frame has trailing bytes".into());
    }
    let mut runs = Vec::with_capacity(run_count);
    let mut total: usize = 0;
    for i in 0..run_count {
        let o = i * 6;
        let color = u32::from_be_bytes([body[o], body[o + 1], body[o + 2], body[o + 3]]) & 0x00ff_ffff;
        let len = u16::from_be_bytes([body[o + 4], body[o + 5]]);
        if len == 0 {
            return Err("frame has an empty run".into());
        }
        total += len as usize;
        if total > want {
            return Err("frame runs cover too many pixels".into());
        }
        runs.push(Run { color, len });
    }
    if total != want {
        return Err(format!("frame runs cover {} pixels, expected {}", total, want));
    }
    Ok(Frame { width, height, runs })
}

pub fn decode_frame(frame: &Frame) -> Result<Vec<u32>, String> {
    let want = frame.width as usize * frame.height as usize;
    if want == 0 || want > MAX_PIXELS {
        return Err("frame has an invalid size".into());
    }
    let mut out = Vec::with_capacity(want);
    for r in &frame.runs {
        if r.len == 0 {
            return Err("frame has an empty run".into());
        }
        for _ in 0..r.len {
            out.push(r.color & 0x00ff_ffff);
            if out.len() > want {
                return Err("frame runs cover too many pixels".into());
            }
        }
    }
    if out.len() != want {
        return Err(format!("frame runs cover {} pixels, expected {}", out.len(), want));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_simple() {
        let mut px = vec![0xff0000u32; 4 * 3];
        px[5] = 0x00ff00;
        let f = encode_frame(&px, 4, 3);
        let payload = frame_to_payload(&f);
        let back = frame_from_payload(&payload).unwrap();
        assert_eq!(f, back);
        assert_eq!(decode_frame(&back).unwrap(), px);
    }

    #[test]
    fn long_run_splits() {
        let px = vec![0x123456u32; 70000];
        let f = encode_frame(&px, 100, 700);
        assert_eq!(f.runs.len(), 2);
        assert_eq!(f.runs[0].len, u16::MAX);
        let back = frame_from_payload(&frame_to_payload(&f)).unwrap();
        assert_eq!(decode_frame(&back).unwrap().len(), 70000);
    }

    #[test]
    fn rejects_bad_payloads() {
        let f = encode_frame(&[1, 2, 3, 4], 2, 2);
        let mut p = frame_to_payload(&f);
        assert!(frame_from_payload(&p[..7]).is_err());
        p.pop();
        assert!(frame_from_payload(&p).is_err());
        let zero = Frame { width: 2, height: 2, runs: vec![Run { color: 1, len: 3 }] };
        assert!(decode_frame(&zero).is_err());
    }
}
