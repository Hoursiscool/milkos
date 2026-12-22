use milkdrive::*;

#[test]
fn create_info_fsck_resize_snapshot() {
    let mut img = create(1024, "SYSTEM", "MILK", 64).unwrap();
    assert_eq!(img.len(), HEADER_SIZE + 1024 * 4096);
    let i = info(&img).unwrap();
    assert_eq!(i.label, "SYSTEM");
    assert_eq!(i.payload_blocks, 1024);
    assert_eq!(i.capacity_bytes(), 4 * 1024 * 1024);
    {
        let mut vol = milkfs::Volume::mount(fs_slice_mut(&mut img).unwrap()).unwrap();
        vol.write_path("/hello.txt", b"hello").unwrap();
    }
    let rep = check(&img).unwrap();
    assert!(rep.ok, "{:?}", rep.errors);
    let dup = duplicate(&img).unwrap();
    assert_eq!(dup, img);
    let snap = snapshot(&img).unwrap();
    assert_eq!(snap, img);
    let grown = resize_grow(&mut img, 1536).unwrap();
    assert_eq!(grown.payload_blocks, 1536);
    let rep = check(&img).unwrap();
    assert!(rep.ok, "{:?}", rep.errors);
    {
        let mut vol = milkfs::Volume::mount(fs_slice_mut(&mut img).unwrap()).unwrap();
        assert_eq!(vol.read_path("/hello.txt").unwrap(), b"hello");
        vol.write_path("/big", &vec![1u8; 100_000]).unwrap();
        let rep = vol.fsck();
        assert!(rep.ok, "{:?}", rep.errors);
    }
    // The MilkFS superblock is the second block of the payload (block 0 is reserved).
    let mut bad = dup.clone();
    bad[HEADER_SIZE + 4096] ^= 0xff;
    assert!(check(&bad).is_err());
    let mut bad2 = dup.clone();
    bad2[0] ^= 0xff;
    assert!(info(&bad2).is_err());
    assert!(resize_grow(&mut dup.clone(), 512).is_err());
}
