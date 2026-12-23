//! File-backed piece storage for the torrent transfer engine.
//! Maps piece byte ranges to one or more files under a root directory and
//! checks the torrent paths and lengths before any disk work.

use crate::metainfo::TorrentMeta;
use crate::sha1::sha1;
use crate::Result;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

fn terr<T>(m: impl Into<String>) -> Result<T> {
    Err(crate::TorrentError(m.into()))
}

/// Check a torrent file path and turn it into a relative path under the destination.
/// Rejects empty parts, `.`, `..`, backslashes, NUL and drive separators.
pub fn safe_rel_path(meta: &TorrentMeta, file_idx: usize) -> Result<PathBuf> {
    let f = meta
        .files
        .get(file_idx)
        .ok_or_else(|| crate::TorrentError("bad torrent file index".into()))?;
    if f.path.is_empty() {
        return terr("empty path in torrent");
    }
    let mut out = PathBuf::new();
    for part in f.path.split('/') {
        if part.is_empty()
            || part == "."
            || part == ".."
            || part.contains('\\')
            || part.contains('\0')
            || part.contains(':')
        {
            return terr(format!("unsafe path in torrent: {:?}", f.path));
        }
        out.push(part);
    }
    Ok(out)
}

/// Validate paths, lengths and piece count before any disk or network work.
pub fn validate_meta(meta: &TorrentMeta) -> Result<()> {
    if meta.files.is_empty() {
        return terr("torrent has no files");
    }
    if meta.piece_length == 0 {
        return terr("torrent piece length is zero");
    }
    let mut total: u64 = 0;
    for i in 0..meta.files.len() {
        safe_rel_path(meta, i)?;
        total = total
            .checked_add(meta.files[i].length)
            .ok_or_else(|| crate::TorrentError("torrent length overflow".into()))?;
    }
    if total != meta.total_length {
        return terr(format!(
            "torrent total length is inconsistent: files add to {}, header says {}",
            total, meta.total_length
        ));
    }
    let want = meta.total_length.div_ceil(meta.piece_length) as usize;
    if want != meta.pieces.len() {
        return terr(format!(
            "torrent piece count mismatch: pieces field has {}, length needs {}",
            meta.pieces.len(),
            want
        ));
    }
    Ok(())
}

/// File-backed piece storage rooted at a destination directory.
#[derive(Clone)]
pub struct FileStore {
    meta: TorrentMeta,
    root: PathBuf,
}

impl FileStore {
    pub fn new(meta: &TorrentMeta, root: impl AsRef<Path>) -> Result<Self> {
        validate_meta(meta)?;
        Ok(FileStore {
            meta: meta.clone(),
            root: root.as_ref().to_path_buf(),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn meta(&self) -> &TorrentMeta {
        &self.meta
    }

    pub fn path_of(&self, idx: usize) -> Result<PathBuf> {
        Ok(self.root.join(safe_rel_path(&self.meta, idx)?))
    }

    fn file_start(&self, idx: usize) -> u64 {
        let mut start = 0u64;
        for i in 0..idx {
            start += self.meta.files[i].length;
        }
        start
    }

    /// Read `len` bytes at a byte offset in the torrent (can cross files).
    pub fn read_bytes(&self, mut offset: u64, mut len: usize) -> Result<Vec<u8>> {
        if offset
            .checked_add(len as u64)
            .map_or(true, |end| end > self.meta.total_length)
        {
            return terr("read range is outside the torrent");
        }
        let mut out = Vec::with_capacity(len);
        for fi in 0..self.meta.files.len() {
            if len == 0 {
                break;
            }
            let fs = self.file_start(fi);
            let fl = self.meta.files[fi].length;
            if offset < fs + fl && offset >= fs {
                let within = offset - fs;
                let take = ((fl - within) as usize).min(len);
                let path = self.path_of(fi)?;
                let mut f = File::open(&path).map_err(|e| {
                    crate::TorrentError(format!("cannot open {}: {}", path.display(), e))
                })?;
                f.seek(SeekFrom::Start(within)).map_err(|e| {
                    crate::TorrentError(format!("seek {}: {}", path.display(), e))
                })?;
                let mut buf = vec![0u8; take];
                f.read_exact(&mut buf).map_err(|e| {
                    crate::TorrentError(format!("read {}: {}", path.display(), e))
                })?;
                out.extend_from_slice(&buf);
                offset += take as u64;
                len -= take;
            }
        }
        if len != 0 {
            return terr("short read across torrent files");
        }
        Ok(out)
    }

    /// Write bytes at a byte offset in the torrent (can cross files). Creates files and parents.
    pub fn write_bytes(&self, mut offset: u64, data: &[u8]) -> Result<()> {
        if offset
            .checked_add(data.len() as u64)
            .map_or(true, |end| end > self.meta.total_length)
        {
            return terr("write range is outside the torrent");
        }
        let mut remaining = data;
        for fi in 0..self.meta.files.len() {
            if remaining.is_empty() {
                break;
            }
            let fs = self.file_start(fi);
            let fl = self.meta.files[fi].length;
            if offset < fs + fl && offset >= fs {
                let within = offset - fs;
                let take = ((fl - within) as usize).min(remaining.len());
                let path = self.path_of(fi)?;
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent).map_err(|e| {
                        crate::TorrentError(format!("mkdir {}: {}", parent.display(), e))
                    })?;
                }
                let mut f = OpenOptions::new()
                    .create(true)
                    .read(true)
                    .write(true)
                    .open(&path)
                    .map_err(|e| crate::TorrentError(format!("open {}: {}", path.display(), e)))?;
                f.seek(SeekFrom::Start(within)).map_err(|e| {
                    crate::TorrentError(format!("seek {}: {}", path.display(), e))
                })?;
                f.write_all(&remaining[..take]).map_err(|e| {
                    crate::TorrentError(format!("write {}: {}", path.display(), e))
                })?;
                offset += take as u64;
                remaining = &remaining[take..];
            }
        }
        if !remaining.is_empty() {
            return terr("short write across torrent files");
        }
        Ok(())
    }

    /// Mark pieces already present on disk with a valid SHA-1 (used for resume).
    pub fn scan_existing(&self) -> Vec<bool> {
        let n = self.meta.piece_count();
        let mut have = vec![false; n];
        for (i, slot) in have.iter_mut().enumerate() {
            let start = i as u64 * self.meta.piece_length;
            let len = self.meta.expected_piece_len(i);
            if let Ok(data) = self.read_bytes(start, len) {
                if sha1(&data) == self.meta.pieces[i] {
                    *slot = true;
                }
            }
        }
        have
    }

    /// Read every piece from disk and check its SHA-1 hash.
    pub fn verify_complete(&self) -> Result<()> {
        for i in 0..self.meta.piece_count() {
            let start = i as u64 * self.meta.piece_length;
            let len = self.meta.expected_piece_len(i);
            let data = self.read_bytes(start, len)?;
            if sha1(&data) != self.meta.pieces[i] {
                return terr(format!("piece {} failed verification", i));
            }
        }
        Ok(())
    }
}
