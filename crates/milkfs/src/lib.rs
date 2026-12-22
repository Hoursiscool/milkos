//! MilkFS v1: MILKOS filesystem core (beta).
//!
//! On-disk layout (4096-byte blocks, little-endian):
//!   block 0  reserved
//!   block 1  superblock (magic MILKFS01, CRC32)
//!   block 2  block allocation bitmap (1 bit per block, LSB first)
//!   next     inode table (128-byte inodes, 32 per block, CRC32 each)
//!   next     data blocks
//!
//! v1 limits: 12 extents per inode, 58-byte names, no journal yet.

mod volume;
pub use volume::Volume;

use std::fmt;

pub const BLOCK_SIZE: usize = 4096;
pub const MAGIC: &[u8; 8] = b"MILKFS01";
pub const VERSION: u32 = 1;
pub const INODE_SIZE: usize = 128;
pub const DIR_ENTRY_SIZE: usize = 64;
pub const DIR_NAME_MAX: usize = 58;
pub const EXTENTS: usize = 12;
pub const MODE_FILE: u16 = 1;
pub const MODE_DIR: u16 = 2;
pub(crate) const ROOT_INODE: u32 = 1;
pub(crate) const SUPERBLOCK_BLOCK: usize = 1;
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FsError(pub String);
impl fmt::Display for FsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "{}", self.0) }
}
impl std::error::Error for FsError {}
pub type Result<T> = std::result::Result<T, FsError>;
pub(crate) fn fail<T>(msg: impl Into<String>) -> Result<T> { Err(FsError(msg.into())) }

pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

pub(crate) fn le16(b: &[u8], o: usize) -> u16 { u16::from_le_bytes([b[o], b[o + 1]]) }
pub(crate) fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
pub(crate) fn le64(b: &[u8], o: usize) -> u64 {
    let mut a = [0u8; 8];
    a.copy_from_slice(&b[o..o + 8]);
    u64::from_le_bytes(a)
}
pub(crate) fn put16(b: &mut [u8], o: usize, v: u16) { b[o..o + 2].copy_from_slice(&v.to_le_bytes()); }
pub(crate) fn put32(b: &mut [u8], o: usize, v: u32) { b[o..o + 4].copy_from_slice(&v.to_le_bytes()); }
pub(crate) fn put64(b: &mut [u8], o: usize, v: u64) { b[o..o + 8].copy_from_slice(&v.to_le_bytes()); }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Superblock {
    pub version: u32,
    pub block_size: u32,
    pub total_blocks: u64,
    pub inode_count: u32,
    pub inode_table_start: u32,
    pub bitmap_start: u32,
    pub bitmap_blocks: u32,
    pub root_inode: u32,
    pub free_blocks: u32,
    pub free_inodes: u32,
    pub label: String,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Layout {
    pub bitmap_start: u32,
    pub bitmap_blocks: u32,
    pub inode_table_start: u32,
    pub data_start: u32,
}

pub(crate) fn layout(total_blocks: u64, inode_count: u32) -> Result<Layout> {
    if total_blocks > u32::MAX as u64 { return fail("volume has too many blocks for MilkFS v1"); }
    if inode_count < 32 || inode_count > 8192 || inode_count % 32 != 0 {
        return fail("inode count must be a multiple of 32 in the range 32..8192");
    }
    let bitmap_blocks = ((total_blocks + 32767) / 32768) as u32;
    let bitmap_start = 2u32;
    let inode_blocks = inode_count / 32;
    let inode_table_start = bitmap_start + bitmap_blocks;
    let data_start = inode_table_start + inode_blocks;
    if total_blocks < data_start as u64 + 4 { return fail("volume is too small for this inode count"); }
    Ok(Layout { bitmap_start, bitmap_blocks, inode_table_start, data_start })
}

impl Superblock {
    pub fn data_start(&self) -> u32 {
        self.inode_table_start + self.inode_count / 32
    }

    pub(crate) fn parse(image: &[u8]) -> Result<Self> {
        if image.len() < 2 * BLOCK_SIZE { return fail("image is too small for a MilkFS volume"); }
        let b = &image[SUPERBLOCK_BLOCK * BLOCK_SIZE..(SUPERBLOCK_BLOCK + 1) * BLOCK_SIZE];
        if &b[0..8] != MAGIC { return fail("not a MilkFS volume (bad magic)"); }
        if crc32(&b[0..92]) != le32(b, 92) { return fail("superblock checksum mismatch"); }
        let version = le32(b, 8);
        if version != VERSION { return fail(format!("unsupported MilkFS version {}", version)); }
        let block_size = le32(b, 12);
        if block_size as usize != BLOCK_SIZE { return fail("unsupported MilkFS block size"); }
        let total_blocks = le64(b, 16);
        let inode_count = le32(b, 24);
        let inode_table_start = le32(b, 28);
        let bitmap_start = le32(b, 32);
        let bitmap_blocks = le32(b, 36);
        let root_inode = le32(b, 40);
        let free_blocks = le32(b, 44);
        let free_inodes = le32(b, 48);
        let label_bytes = &b[60..92];
        let end = label_bytes.iter().position(|&c| c == 0).unwrap_or(32);
        let label = String::from_utf8_lossy(&label_bytes[..end]).to_string();
        let l = layout(total_blocks, inode_count)?;
        if bitmap_start != l.bitmap_start || bitmap_blocks != l.bitmap_blocks || inode_table_start != l.inode_table_start {
            return fail("superblock layout fields are inconsistent");
        }
        if root_inode != ROOT_INODE { return fail("invalid root inode number"); }
        if free_blocks as u64 + l.data_start as u64 > total_blocks { return fail("free block count is out of range"); }
        if total_blocks.saturating_mul(BLOCK_SIZE as u64) > image.len() as u64 { return fail("volume is larger than its image"); }
        Ok(Superblock { version, block_size, total_blocks, inode_count, inode_table_start, bitmap_start, bitmap_blocks, root_inode, free_blocks, free_inodes, label })
    }

    pub(crate) fn encode(&self, image: &mut [u8]) {
        let off = SUPERBLOCK_BLOCK * BLOCK_SIZE;
        let b = &mut image[off..off + BLOCK_SIZE];
        for x in &mut b[0..96] { *x = 0; }
        b[0..8].copy_from_slice(MAGIC);
        put32(b, 8, self.version);
        put32(b, 12, self.block_size);
        put64(b, 16, self.total_blocks);
        put32(b, 24, self.inode_count);
        put32(b, 28, self.inode_table_start);
        put32(b, 32, self.bitmap_start);
        put32(b, 36, self.bitmap_blocks);
        put32(b, 40, self.root_inode);
        put32(b, 44, self.free_blocks);
        put32(b, 48, self.free_inodes);
        let lab = self.label.as_bytes();
        let n = lab.len().min(31);
        b[60..60 + n].copy_from_slice(&lab[..n]);
        let c = crc32(&b[0..92]);
        put32(b, 92, c);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Extent { pub start: u32, pub count: u32 }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inode { pub mode: u16, pub size: u64, pub extents: Vec<Extent> }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntry { pub name: String, pub inode: u32, pub kind: u16 }

#[derive(Debug, Clone)]
pub struct FsckReport {
    pub ok: bool,
    pub errors: Vec<String>,
    pub files: u32,
    pub dirs: u32,
    pub used_blocks: u32,
    pub free_blocks: u32,
    pub inodes_used: u32,
}

pub(crate) fn inode_offset(sb: &Superblock, ino: u32) -> Option<usize> {
    if ino == 0 || ino >= sb.inode_count { return None; }
    Some(sb.inode_table_start as usize * BLOCK_SIZE + ino as usize * INODE_SIZE)
}

pub(crate) fn raw_inode_mode(image: &[u8], sb: &Superblock, ino: u32) -> u16 {
    match inode_offset(sb, ino) {
        Some(o) if o + 2 <= image.len() => le16(image, o),
        _ => 0,
    }
}

pub(crate) fn read_inode(image: &[u8], sb: &Superblock, ino: u32) -> Result<Inode> {
    let off = inode_offset(sb, ino).ok_or_else(|| FsError(format!("inode {} is out of range", ino)))?;
    let raw = &image[off..off + INODE_SIZE];
    let mode = le16(raw, 0);
    if mode != MODE_FILE && mode != MODE_DIR { return fail(format!("inode {} is not allocated", ino)); }
    if crc32(&raw[0..112]) != le32(raw, 112) { return fail(format!("inode {} checksum mismatch", ino)); }
    let size = le64(raw, 4);
    let mut extents = Vec::new();
    for i in 0..EXTENTS {
        let start = le32(raw, 16 + i * 8);
        let count = le32(raw, 16 + i * 8 + 4);
        if count > 0 { extents.push(Extent { start, count }); }
    }
    Ok(Inode { mode, size, extents })
}

pub(crate) fn encode_inode(ino: &Inode) -> [u8; INODE_SIZE] {
    let mut raw = [0u8; INODE_SIZE];
    put16(&mut raw, 0, ino.mode);
    put64(&mut raw, 4, ino.size);
    let blocks_used: u32 = ino.extents.iter().map(|e| e.count).sum();
    put32(&mut raw, 12, blocks_used);
    for (i, e) in ino.extents.iter().enumerate().take(EXTENTS) {
        put32(&mut raw, 16 + i * 8, e.start);
        put32(&mut raw, 16 + i * 8 + 4, e.count);
    }
    let c = crc32(&raw[0..112]);
    put32(&mut raw, 112, c);
    raw
}
