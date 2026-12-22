//! MILKDRIVE v1: MILKOS virtual drive container (beta).
//!
//! A drive is a 4096-byte header followed by a MilkFS volume. The header
//! carries a magic value, geometry, label and CRC32. Snapshots in beta are
//! full copies of the drive image.

use std::fmt;

pub const HEADER_SIZE: usize = 4096;
pub const MAGIC: &[u8; 8] = b"MILKDRV1";
pub const VERSION: u32 = 1;
pub const BLOCK_SIZE: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveError(pub String);
impl fmt::Display for DriveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "{}", self.0) }
}
impl std::error::Error for DriveError {}
impl From<milkfs::FsError> for DriveError {
    fn from(e: milkfs::FsError) -> Self { DriveError(e.0) }
}

type Result<T> = std::result::Result<T, DriveError>;
fn fail<T>(m: impl Into<String>) -> Result<T> { Err(DriveError(m.into())) }

fn le32(b: &[u8], o: usize) -> u32 { u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) }
fn le64(b: &[u8], o: usize) -> u64 {
    let mut a = [0u8; 8];
    a.copy_from_slice(&b[o..o + 8]);
    u64::from_le_bytes(a)
}
fn put32(b: &mut [u8], o: usize, v: u32) { b[o..o + 4].copy_from_slice(&v.to_le_bytes()); }
fn put64(b: &mut [u8], o: usize, v: u64) { b[o..o + 8].copy_from_slice(&v.to_le_bytes()); }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveInfo {
    pub version: u32,
    pub block_size: u32,
    pub payload_blocks: u64,
    pub label: String,
    pub payload_offset: u64,
}
impl DriveInfo {
    pub fn capacity_bytes(&self) -> u64 { self.payload_blocks * self.block_size as u64 }
}

fn write_header(image: &mut [u8], label: &str, payload_blocks: u64) {
    let h = &mut image[0..HEADER_SIZE];
    for x in &mut h[0..77] { *x = 0; }
    h[0..8].copy_from_slice(MAGIC);
    put32(h, 8, VERSION);
    put32(h, 12, BLOCK_SIZE as u32);
    put64(h, 16, payload_blocks);
    put32(h, 24, 0);
    let lab = label.as_bytes();
    let n = lab.len().min(31);
    h[28..28 + n].copy_from_slice(&lab[..n]);
    let c = milkfs::crc32(&h[0..60]);
    put32(h, 60, c);
    put64(h, 64, HEADER_SIZE as u64);
}

pub fn info(image: &[u8]) -> Result<DriveInfo> {
    if image.len() < HEADER_SIZE { return fail("image is smaller than a MILKDRIVE header"); }
    let h = &image[0..HEADER_SIZE];
    if &h[0..8] != MAGIC { return fail("not a MILKDRIVE image (bad magic)"); }
    let version = le32(h, 8);
    if version != VERSION { return fail(format!("unsupported MILKDRIVE version {}", version)); }
    let block_size = le32(h, 12);
    if block_size as usize != BLOCK_SIZE { return fail("unsupported MILKDRIVE block size"); }
    let payload_blocks = le64(h, 16);
    let payload_offset = le64(h, 64);
    if payload_offset != HEADER_SIZE as u64 { return fail("unsupported payload offset"); }
    if milkfs::crc32(&h[0..60]) != le32(h, 60) { return fail("MILKDRIVE header checksum mismatch"); }
    let need = HEADER_SIZE as u64 + payload_blocks.saturating_mul(block_size as u64);
    if need > image.len() as u64 { return fail("MILKDRIVE payload is truncated"); }
    let lab = &h[28..60];
    let end = lab.iter().position(|&c| c == 0).unwrap_or(32);
    let label = String::from_utf8_lossy(&lab[..end]).to_string();
    Ok(DriveInfo { version, block_size, payload_blocks, label, payload_offset })
}

pub fn create(payload_blocks: u64, label: &str, fs_label: &str, inode_count: u32) -> Result<Vec<u8>> {
    if payload_blocks < 64 { return fail("drive is too small (need at least 64 blocks)"); }
    let total = payload_blocks.checked_mul(BLOCK_SIZE as u64).and_then(|n| n.checked_add(HEADER_SIZE as u64))
        .ok_or_else(|| DriveError("drive size overflow".into()))?;
    if total > usize::MAX as u64 { return fail("drive is too large for this host"); }
    let mut image = vec![0u8; total as usize];
    {
        let payload = &mut image[HEADER_SIZE..HEADER_SIZE + payload_blocks as usize * BLOCK_SIZE];
        milkfs::Volume::format(payload, fs_label, inode_count)?;
    }
    write_header(&mut image, label, payload_blocks);
    Ok(image)
}

pub fn fs_slice(image: &[u8]) -> Result<&[u8]> {
    let i = info(image)?;
    let start = HEADER_SIZE;
    let end = start + i.payload_blocks as usize * BLOCK_SIZE;
    Ok(&image[start..end])
}

pub fn fs_slice_mut(image: &mut [u8]) -> Result<&mut [u8]> {
    let i = info(image)?;
    let start = HEADER_SIZE;
    let end = start + i.payload_blocks as usize * BLOCK_SIZE;
    Ok(&mut image[start..end])
}

pub fn duplicate(image: &[u8]) -> Result<Vec<u8>> {
    info(image)?;
    Ok(image.to_vec())
}

/// Full snapshot of the drive at this moment (copy-on-write is not implemented in beta).
pub fn snapshot(image: &[u8]) -> Result<Vec<u8>> {
    info(image)?;
    Ok(image.to_vec())
}

pub fn resize_grow(image: &mut Vec<u8>, new_payload_blocks: u64) -> Result<DriveInfo> {
    let old = info(image)?;
    if new_payload_blocks <= old.payload_blocks { return fail("new size must be larger than the current size"); }
    let new_len = HEADER_SIZE as u64 + new_payload_blocks * BLOCK_SIZE as u64;
    if new_len > usize::MAX as u64 { return fail("drive is too large for this host"); }
    image.resize(new_len as usize, 0);
    {
        let end = HEADER_SIZE + new_payload_blocks as usize * BLOCK_SIZE;
        let payload = &mut image[HEADER_SIZE..end];
        let mut vol = milkfs::Volume::mount(payload)?;
        vol.expand(new_payload_blocks)?;
    }
    write_header(image, &old.label, new_payload_blocks);
    info(image)
}

pub fn check(image: &[u8]) -> Result<milkfs::FsckReport> {
    let payload = fs_slice(image)?;
    let mut copy = payload.to_vec();
    let vol = milkfs::Volume::mount(&mut copy)?;
    Ok(vol.fsck())
}
