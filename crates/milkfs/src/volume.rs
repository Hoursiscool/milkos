use crate::*;
use std::collections::HashSet;

fn bitmap_get(image: &[u8], l: &Layout, block: u32) -> bool {
    let off = l.bitmap_start as usize * BLOCK_SIZE + (block as usize) / 8;
    image[off] & (1u8 << (block % 8)) != 0
}
fn bitmap_set(image: &mut [u8], l: &Layout, block: u32, used: bool) {
    let off =
        l.bitmap_start as usize * BLOCK_SIZE + (block as usize) / 8;
    if used { image[off] |= 1u8 << (block % 8); } else { image[off] &= !(1u8 << (block % 8)); }
}

pub struct Volume<'a> {
    image: &'a mut [u8],
    sb: Superblock,
}

impl<'a> Volume<'a> {
    pub fn format(image: &'a mut [u8], label: &str, inode_count: u32) -> Result<Self> {
        if image.len() % BLOCK_SIZE != 0 { return fail("volume size must be a multiple of 4096 bytes"); }
        let total_blocks = (image.len() / BLOCK_SIZE) as u64;
        let l = layout(total_blocks, inode_count)?;
        for b in image.iter_mut() { *b = 0; }
        let sb = Superblock {
            version: VERSION,
            block_size: BLOCK_SIZE as u32,
            total_blocks,
            inode_count,
            inode_table_start: l.inode_table_start,
            bitmap_start: l.bitmap_start,
            bitmap_blocks: l.bitmap_blocks,
            root_inode: ROOT_INODE,
            free_blocks: (total_blocks - l.data_start as u64) as u32,
            free_inodes: inode_count - 1,
            label: label.to_string(),
        };
        for b in 0..l.data_start { bitmap_set(image, &l, b, true); }
        let root = Inode { mode: MODE_DIR, size: 0, extents: Vec::new() };
        let off = inode_offset(&sb, ROOT_INODE).expect("root inode is valid");
        image[off..off + INODE_SIZE].copy_from_slice(&encode_inode(&root));
        sb.encode(image);
        Ok(Volume { image, sb })
    }

    pub fn mount(image: &'a mut [u8]) -> Result<Self> {
        let sb = Superblock::parse(image)?;
        Ok(Volume { image, sb })
    }

    pub fn superblock(&self) -> &Superblock { &self.sb }
    fn layout(&self) -> Layout { layout(self.sb.total_blocks, self.sb.inode_count).expect("validated superblock") }
    fn sync_sb(&mut self) { self.sb.encode(&mut *self.image); }

    pub fn inode(&self, ino: u32) -> Result<Inode> { read_inode(&*self.image, &self.sb, ino) }

    pub fn read_inode_data(&self, ino: u32) -> Result<Vec<u8>> {
        let image: &[u8] = &*self.image;
        let inode = read_inode(image, &self.sb, ino)?;
        let l = self.layout();
        let cap: usize = inode.extents.iter().map(|e| e.count as usize * BLOCK_SIZE).sum();
        if inode.size as usize > cap { return fail(format!("inode {} size exceeds its allocated blocks", ino)); }
        let mut out = Vec::with_capacity(inode.size as usize);
        for e in &inode.extents {
            let end = e.start.checked_add(e.count).ok_or_else(|| FsError("extent overflow".into()))?;
            if e.start < l.data_start || end as u64 > self.sb.total_blocks { return fail("extent lies outside the data area"); }
            let s = e.start as usize * BLOCK_SIZE;
            out.extend_from_slice(&image[s..s + e.count as usize * BLOCK_SIZE]);
        }
        out.truncate(inode.size as usize);
        Ok(out)
    }

    pub fn lookup(&self, path: &str) -> Result<u32> {
        if !path.starts_with('/') { return fail("path must be absolute"); }
        let mut cur = self.sb.root_inode;
        for comp in path.split('/').filter(|c| !c.is_empty()) {
            let inode = self.inode(cur)?;
            if inode.mode != MODE_DIR { return fail(format!("not a directory: {}", path)); }
            match self.list_dir_inode(cur)?.into_iter().find(|e| e.name == comp) {
                Some(e) => cur = e.inode,
                None => return fail(format!("no such file or directory: {}", path)),
            }
        }
        Ok(cur)
    }

    pub fn list_dir_inode(&self, ino: u32) -> Result<Vec<DirEntry>> {
        let image: &[u8] = &*self.image;
        let inode = read_inode(image, &self.sb, ino)?;
        if inode.mode != MODE_DIR { return fail("not a directory"); }
        let data = self.read_inode_data(ino)?;
        if data.len() % DIR_ENTRY_SIZE != 0 { return fail("directory size is not a multiple of 64 bytes"); }
        let mut out = Vec::new();
        for chunk in data.chunks_exact(DIR_ENTRY_SIZE) {
            let child = le32(chunk, 0);
            if child == 0 { continue; }
            let nlen = chunk[4] as usize;
            if nlen == 0 || nlen > DIR_NAME_MAX { return fail("invalid directory entry name length"); }
            let kind = chunk[5] as u16;
            let name = std::str::from_utf8(&chunk[6..6 + nlen])
                .map_err(|_| FsError("directory name is not valid UTF-8".into()))?
                .to_string();
            out.push(DirEntry { name, inode: child, kind });
        }
        Ok(out)
    }

    pub fn list_path(&self, path: &str) -> Result<Vec<DirEntry>> {
        let ino = self.lookup(path)?;
        self.list_dir_inode(ino)
    }

    pub fn read_path(&self, path: &str) -> Result<Vec<u8>> {
        let ino = self.lookup(path)?;
        let inode = self.inode(ino)?;
        if inode.mode != MODE_FILE { return fail(format!("not a regular file: {}", path)); }
        self.read_inode_data(ino)
    }

    fn check_name(name: &str) -> Result<()> {
        if name.is_empty() || name == "." || name == ".." { return fail("invalid name"); }
        if name.len() > DIR_NAME_MAX { return fail("name is too long (58 bytes max in MilkFS v1)"); }
        if name.contains('/') || name.contains('\0') { return fail("name contains a forbidden character"); }
        Ok(())
    }

    fn dir_find(&self, parent: u32, name: &str) -> Result<Option<DirEntry>> {
        Ok(self.list_dir_inode(parent)?.into_iter().find(|e| e.name == name))
    }

    fn rollback(&mut self, l: &Layout, extents: &[Extent]) {
        for e in extents {
            for x in e.start..e.start + e.count { bitmap_set(self.image, l, x, false); }
            self.sb.free_blocks += e.count;
        }
    }

    fn alloc_extents(&mut self, l: &Layout, blocks: u32) -> Result<Vec<Extent>> {
        let mut remaining = blocks;
        let mut out: Vec<Extent> = Vec::new();
        let total = self.sb.total_blocks as u32;
        while remaining > 0 {
            let mut best_start = 0u32;
            let mut best_len = 0u32;
            let mut run_start = 0u32;
            let mut run_len = 0u32;
            for b in l.data_start..total {
                if !bitmap_get(&*self.image, l, b) {
                    if run_len == 0 { run_start = b; }
                    run_len += 1;
                    if run_len > best_len { best_len = run_len; best_start = run_start; }
                } else {
                    run_len = 0;
                }
            }
            if best_len == 0 {
                self.rollback(l, &out);
                return fail("MilkFS volume is full");
            }
            if out.len() >= EXTENTS {
                self.rollback(l, &out);
                return fail("file is too fragmented (12 extents max in MilkFS v1)");
            }
            let take = best_len.min(remaining);
            for x in best_start..best_start + take { bitmap_set(self.image, l, x, true); }
            self.sb.free_blocks -= take;
            out.push(Extent { start: best_start, count: take });
            remaining -= take;
        }
        Ok(out)
    }

    fn free_extents(&mut self, l: &Layout, extents: &[Extent]) {
        for e in extents {
            for x in e.start..e.start + e.count { bitmap_set(self.image, l, x, false); }
            self.sb.free_blocks += e.count;
        }
    }

    fn write_inode_raw(&mut self, ino: u32, inode: &Inode) {
        let off = inode_offset(&self.sb, ino).expect("valid inode number");
        self.image[off..off + INODE_SIZE].copy_from_slice(&encode_inode(inode));
    }

    fn alloc_inode(&mut self, mode: u16) -> Result<u32> {
        for ino in 1..self.sb.inode_count {
            if raw_inode_mode(&*self.image, &self.sb, ino) == 0 {
                let inode = Inode { mode, size: 0, extents: Vec::new() };
                self.write_inode_raw(ino, &inode);
                self.sb.free_inodes -= 1;
                return Ok(ino);
            }
        }
        fail("no free inodes left on this MilkFS volume")
    }

    fn write_inode_data(&mut self, ino: u32, data: &[u8], mode: u16) -> Result<()> {
        let l = self.layout();
        let old = read_inode(&*self.image, &self.sb, ino)?;
        if old.mode != mode { return fail("inode mode mismatch"); }
        self.free_extents(&l, &old.extents);
        let blocks = ((data.len() + BLOCK_SIZE - 1) / BLOCK_SIZE) as u32;
        let extents = if blocks == 0 {
            Vec::new()
        } else {
            match self.alloc_extents(&l, blocks) {
                Ok(e) => e,
                Err(e) => {
                    let empty = Inode { mode, size: 0, extents: Vec::new() };
                    self.write_inode_raw(ino, &empty);
                    self.sync_sb();
                    return Err(e);
                }
            }
        };
        let mut pos = 0usize;
        for e in &extents {
            let byte_start = e.start as usize * BLOCK_SIZE;
            let byte_len = e.count as usize * BLOCK_SIZE;
            let take = byte_len.min(data.len().saturating_sub(pos));
            self.image[byte_start..byte_start + take].copy_from_slice(&data[pos..pos + take]);
            for x in &mut self.image[byte_start + take..byte_start + byte_len] { *x = 0; }
            pos += take;
        }
        let inode = Inode { mode, size: data.len() as u64, extents };
        self.write_inode_raw(ino, &inode);
        self.sync_sb();
        Ok(())
    }

    fn dir_insert(&mut self, parent: u32, name: &str, child: u32, kind: u16) -> Result<()> {
        Self::check_name(name)?;
        if self.dir_find(parent, name)?.is_some() { return fail(format!("entry already exists: {}", name)); }
        let mut data = self.read_inode_data(parent)?;
        let nb = name.as_bytes();
        let mut placed = false;
        for chunk in data.chunks_exact_mut(DIR_ENTRY_SIZE) {
            if le32(chunk, 0) == 0 {
                chunk.fill(0);
                put32(chunk, 0, child);
                chunk[4] = nb.len() as u8;
                chunk[5] = kind as u8;
                chunk[6..6 + nb.len()].copy_from_slice(nb);
                placed = true;
                break;
            }
        }
        if !placed {
            let mut entry = [0u8; DIR_ENTRY_SIZE];
            put32(&mut entry, 0, child);
            entry[4] = nb.len() as u8;
            entry[5] = kind as u8;
            entry[6..6 + nb.len()].copy_from_slice(nb);
            data.extend_from_slice(&entry);
        }
        self.write_inode_data(parent, &data, MODE_DIR)
    }

    fn dir_remove(&mut self, parent: u32, name: &str) -> Result<()> {
        let mut data = self.read_inode_data(parent)?;
        let mut found = false;
        for chunk in data.chunks_exact_mut(DIR_ENTRY_SIZE) {
            if le32(chunk, 0) == 0 { continue; }
            let nlen = chunk[4] as usize;
            if nlen <= DIR_NAME_MAX && &chunk[6..6 + nlen] == name.as_bytes() {
                chunk.fill(0);
                found = true;
                break;
            }
        }
        if !found { return fail(format!("entry not found: {}", name)); }
        self.write_inode_data(parent, &data, MODE_DIR)
    }

    pub fn create_file_at(&mut self, parent: u32, name: &str, data: &[u8]) -> Result<u32> {
        let p = self.inode(parent)?;
        if p.mode != MODE_DIR { return fail("parent is not a directory"); }
        Self::check_name(name)?;
        if self.dir_find(parent, name)?.is_some() { return fail(format!("entry already exists: {}", name)); }
        let ino = self.alloc_inode(MODE_FILE)?;
        self.write_inode_data(ino, data, MODE_FILE)?;
        self.dir_insert(parent, name, ino, MODE_FILE)?;
        Ok(ino)
    }

    pub fn mkdir_at(&mut self, parent: u32, name: &str) -> Result<u32> {
        let p = self.inode(parent)?;
        if p.mode != MODE_DIR { return fail("parent is not a directory"); }
        Self::check_name(name)?;
        if self.dir_find(parent, name)?.is_some() { return fail(format!("entry already exists: {}", name)); }
        let ino = self.alloc_inode(MODE_DIR)?;
        self.dir_insert(parent, name, ino, MODE_DIR)?;
        Ok(ino)
    }

    fn split_parent(&self, path: &str) -> Result<(u32, String)> {
        if !path.starts_with('/') || path == "/" { return fail("invalid file path"); }
        let trimmed = path.trim_end_matches('/');
        let idx = trimmed.rfind('/').unwrap_or(0);
        let parent_path = if idx == 0 { "/" } else { &trimmed[..idx] };
        let name = trimmed[idx + 1..].to_string();
        Self::check_name(&name)?;
        let parent = self.lookup(parent_path)?;
        let p = self.inode(parent)?;
        if p.mode != MODE_DIR { return fail("parent is not a directory"); }
        Ok((parent, name))
    }

    pub fn write_path(&mut self, path: &str, data: &[u8]) -> Result<u32> {
        let (parent, name) = self.split_parent(path)?;
        if let Some(e) = self.dir_find(parent, &name)? {
            let inode = self.inode(e.inode)?;
            if inode.mode != MODE_FILE { return fail(format!("is a directory: {}", path)); }
            self.write_inode_data(e.inode, data, MODE_FILE)?;
            return Ok(e.inode);
        }
        self.create_file_at(parent, &name, data)
    }

    pub fn remove_at(&mut self, parent: u32, name: &str) -> Result<()> {
        let entry = self.dir_find(parent, name)?.ok_or_else(|| FsError(format!("entry not found: {}", name)))?;
        let inode = self.inode(entry.inode)?;
        if inode.mode == MODE_DIR && !self.list_dir_inode(entry.inode)?.is_empty() {
            return fail("directory is not empty");
        }
        self.dir_remove(parent, name)?;
        let l = self.layout();
        self.free_extents(&l, &inode.extents);
        let off = inode_offset(&self.sb, entry.inode).expect("valid inode");
        for x in &mut self.image[off..off + INODE_SIZE] { *x = 0; }
        self.sb.free_inodes += 1;
        self.sync_sb();
        Ok(())
    }

    /// Grow the volume inside a larger image buffer. Limited to one bitmap block in beta.
    pub fn expand(&mut self, new_total_blocks: u64) -> Result<()> {
        if new_total_blocks <= self.sb.total_blocks { return fail("new size must be larger"); }
        if new_total_blocks.saturating_mul(BLOCK_SIZE as u64) > self.image.len() as u64 {
            return fail("image buffer is smaller than the new volume size");
        }
        let old_l = self.layout();
        let new_l = layout(new_total_blocks, self.sb.inode_count)?;
        if new_l.bitmap_blocks != old_l.bitmap_blocks || new_l.data_start != old_l.data_start {
            return fail("resize across the 128 MiB bitmap boundary is not supported in beta");
        }
        let added = (new_total_blocks - self.sb.total_blocks) as u32;
        self.sb.total_blocks = new_total_blocks;
        self.sb.free_blocks += added;
        self.sync_sb();
        Ok(())
    }

    pub fn fsck(&self) -> FsckReport {
        let mut errors: Vec<String> = Vec::new();
        let sb = &self.sb;
        let l = match layout(sb.total_blocks, sb.inode_count) {
            Ok(x) => x,
            Err(e) => {
                errors.push(e.0);
                return FsckReport { ok: false, errors, files: 0, dirs: 0, used_blocks: 0, free_blocks: 0, inodes_used: 0 };
            }
        };
        let image: &[u8] = &*self.image;
        let mut used: HashSet<u32> = HashSet::new();
        let mut files = 0u32;
        let mut dirs = 0u32;
        let mut used_inodes = 0u32;
        for ino in 1..sb.inode_count {
            let mode = raw_inode_mode(image, sb, ino);
            if mode == 0 { continue; }
            used_inodes += 1;
            let inode = match read_inode(image, sb, ino) {
                Ok(i) => i,
                Err(e) => { errors.push(format!("inode {}: {}", ino, e)); continue; }
            };
            if inode.mode == MODE_FILE { files += 1; } else { dirs += 1; }
            let mut cap: u64 = 0;
            for e in &inode.extents {
                let end = match e.start.checked_add(e.count) {
                    Some(v) => v,
                    None => { errors.push(format!("inode {}: extent overflow", ino)); continue; }
                };
                if e.start < l.data_start || end as u64 > sb.total_blocks {
                    errors.push(format!("inode {}: extent {}..{} is out of bounds", ino, e.start, end));
                    continue;
                }
                for b in e.start..end {
                    if !used.insert(b) { errors.push(format!("inode {}: block {} is used twice", ino, b)); }
                }
                cap += e.count as u64 * BLOCK_SIZE as u64;
            }
            if inode.size > cap { errors.push(format!("inode {}: size {} exceeds capacity {}", ino, inode.size, cap)); }
            if inode.mode == MODE_DIR && inode.size % DIR_ENTRY_SIZE as u64 != 0 {
                errors.push(format!("inode {}: directory size {} is not a multiple of 64", ino, inode.size));
            }
        }
        let mut mismatch = 0u32;
        for b in 0..sb.total_blocks as u32 {
            let expect = b < l.data_start || used.contains(&b);
            if bitmap_get(image, &l, b) != expect { mismatch += 1; }
        }
        if mismatch > 0 { errors.push(format!("block bitmap differs from the inode table in {} block(s)", mismatch)); }
        let used_total = l.data_start as u64 + used.len() as u64;
        let expected_free = sb.total_blocks.saturating_sub(used_total) as u32;
        if sb.free_blocks != expected_free {
            errors.push(format!("superblock free_blocks={} but computed {}", sb.free_blocks, expected_free));
        }
        let expected_free_inodes = sb.inode_count - 1 - used_inodes;
        if sb.free_inodes != expected_free_inodes { errors.push(format!("superblock free_inodes={} but computed {}", sb.free_inodes, expected_free_inodes)); }
        for ino in 1..sb.inode_count {
            if raw_inode_mode(image, sb, ino) != MODE_DIR { continue; }
            if read_inode(image, sb, ino).is_err() { continue; }
            match self.list_dir_inode(ino) {
                Ok(entries) => {
                    let mut seen: HashSet<String> = HashSet::new();
                    for e in entries {
                        if !seen.insert(e.name.clone()) { errors.push(format!("dir inode {}: duplicate name {}", ino, e.name)); }
                        if raw_inode_mode(image, sb, e.inode) == 0 {
                            errors.push(format!("dir inode {}: entry {} points to free inode {}", ino, e.name, e.inode));
                        }
                    }
                }
                Err(e) => errors.push(format!("dir inode {}: {}", ino, e)),
            }
        }
        FsckReport {
            ok: errors.is_empty(),
            errors,
            files,
            dirs,
            used_blocks: used_total as u32,
            free_blocks: expected_free,
            inodes_used: used_inodes,
        }
    }
}
