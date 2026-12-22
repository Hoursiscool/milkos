use milkfs::{crc32, Volume, BLOCK_SIZE};

fn image(blocks: usize) -> Vec<u8> {
    vec![0u8; blocks * BLOCK_SIZE]
}

#[test]
fn crc32_known_vector() {
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
}

#[test]
fn format_mount_and_file_operations() {
    let mut img = image(512);
    {
        let mut vol = Volume::format(&mut img, "MILK", 64).unwrap();
        let root = vol.superblock().root_inode;
        let etc = vol.mkdir_at(root, "etc").unwrap();
        assert_eq!(etc, 2);
        vol.create_file_at(etc, "motd", b"Welcome to MILKOS\n").unwrap();
        assert_eq!(vol.read_path("/etc/motd").unwrap(), b"Welcome to MILKOS\n");
        // root inode is 1, /etc is 2, so the first file created in /etc is inode 3
        assert_eq!(vol.lookup("/etc/motd").unwrap(), 3);
        vol.write_path("/hello.txt", b"hello world").unwrap();
        vol.write_path("/hello.txt", b"updated").unwrap();
        assert_eq!(vol.read_path("/hello.txt").unwrap(), b"updated");
        let rep = vol.fsck();
        assert!(rep.ok, "fsck errors: {:?}", rep.errors);
        assert_eq!(rep.files, 2);
        assert_eq!(rep.dirs, 2);
    }
    let mut vol = Volume::mount(&mut img).unwrap();
    assert_eq!(vol.superblock().label, "MILK");
    assert_eq!(vol.read_path("/hello.txt").unwrap(), b"updated");
    let names: Vec<String> = vol.list_path("/etc").unwrap().into_iter().map(|e| e.name).collect();
    assert_eq!(names, vec!["motd".to_string()]);
    let etc = vol.lookup("/etc").unwrap();
    vol.remove_at(etc, "motd").unwrap();
    assert!(vol.read_path("/etc/motd").is_err());
    let rep = vol.fsck();
    assert!(rep.ok, "fsck errors after remove: {:?}", rep.errors);
}

#[test]
fn large_file_spans_blocks_and_is_removed_cleanly() {
    let mut img = image(512);
    let mut vol = Volume::format(&mut img, "BIG", 64).unwrap();
    let data: Vec<u8> = (0..20_000u32).map(|i| (i % 251) as u8).collect();
    vol.write_path("/data.bin", &data).unwrap();
    assert_eq!(vol.read_path("/data.bin").unwrap(), data);
    let inode = vol.inode(vol.lookup("/data.bin").unwrap()).unwrap();
    assert_eq!(inode.size, 20_000);
    assert!(inode.extents.iter().map(|e| e.count).sum::<u32>() >= 5);
    let root = vol.superblock().root_inode;
    vol.remove_at(root, "data.bin").unwrap();
    let rep = vol.fsck();
    assert!(rep.ok, "fsck errors: {:?}", rep.errors);
    assert_eq!(vol.superblock().free_blocks as u64 + rep.used_blocks as u64, 512);
}

#[test]
fn many_files_and_duplicate_names() {
    let mut img = image(2048);
    let mut vol = Volume::format(&mut img, "MANY", 128).unwrap();
    let root = vol.superblock().root_inode;
    for i in 0..100 {
        let name = format!("file-{:03}.txt", i);
        let body = format!("body {}", i);
        vol.create_file_at(root, &name, body.as_bytes()).unwrap();
    }
    assert!(vol.create_file_at(root, "file-000.txt", b"x").is_err());
    for i in 0..100 {
        let name = format!("file-{:03}.txt", i);
        assert_eq!(vol.read_path(&format!("/{}", name)).unwrap(), format!("body {}", i).as_bytes());
    }
    let rep = vol.fsck();
    assert!(rep.ok, "fsck errors: {:?}", rep.errors);
    assert_eq!(rep.files, 100);
}

#[test]
fn corruption_is_detected() {
    let mut img = image(256);
    {
        let mut vol = Volume::format(&mut img, "SAFE", 64).unwrap();
        vol.write_path("/a.txt", b"integrity matters").unwrap();
        assert!(vol.fsck().ok);
    }
    let inode_off = 3 * BLOCK_SIZE + 128;
    img[inode_off + 4] ^= 0x01;
    let mut vol = Volume::mount(&mut img).unwrap();
    assert!(vol.read_inode_data(1).is_err());
    let rep = vol.fsck();
    assert!(!rep.ok);
    let mut bad_sb = image(256);
    bad_sb[BLOCK_SIZE] ^= 0xff;
    assert!(Volume::mount(&mut bad_sb).is_err());
}

#[test]
fn expand_grows_volume() {
    let mut img = image(256);
    {
        let mut vol = Volume::format(&mut img, "GROW", 64).unwrap();
        vol.write_path("/a", b"a").unwrap();
        let before = vol.superblock().total_blocks;
        assert_eq!(before, 256);
    }
    img.resize(384 * BLOCK_SIZE, 0);
    {
        let mut vol = Volume::mount(&mut img).unwrap();
        vol.expand(384).unwrap();
        assert!(vol.fsck().ok);
        vol.write_path("/b", &vec![7u8; 8192]).unwrap();
        assert!(vol.fsck().ok);
    }
}
