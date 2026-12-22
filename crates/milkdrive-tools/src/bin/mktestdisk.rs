//! Build a MILKDRIVE test disk with a MilkFS volume and sample files.
//! Usage: mktestdisk <out.milkdrive>

use milkfs::Volume;
use std::env;
use std::fs;

fn main() {
    let out = env::args().nth(1).unwrap_or_else(|| "testdisk.milkdrive".into());
    let blocks: u64 = 2048; // 8 MiB payload
    let mut img = milkdrive::create(blocks, "MILKTEST", "MILKFILES", 256).expect("create milkdrive");
    {
        let payload = milkdrive::fs_slice_mut(&mut img).expect("payload slice");
        let mut vol = Volume::mount(payload).expect("mount milkfs");
        let root = vol.lookup("/").expect("root");
        let etc = vol.mkdir_at(root, "etc").expect("mkdir /etc");
        vol.create_file_at(etc, "motd", b"MILKOS MilkFS volume on MILKDRIVE\nWelcome to the MILKOS beta storage test.\n").expect("write /etc/motd");
        vol.create_file_at(etc, "hosts", b"127.0.0.1 localhost milkos\n").expect("write /etc/hosts");
        vol.mkdir_at(root, "docs").expect("mkdir /docs");
        vol.write_path("/docs/readme.txt", b"MilkFS v1 beta: 4096-byte blocks, 128-byte inodes, 64-byte directory entries.\nFiles support up to 12 extents; names up to 58 bytes. No journal yet.\n").expect("write readme");
        vol.write_path("/docs/plan.txt", b"1. Boot the real Linux kernel from the MILKOS image\n2. Read and write MilkFS on MILKDRIVE, then run fsck\n3. Create, duplicate, snapshot and grow MILKDRIVE images\n").expect("write plan");
        vol.write_path("/welcome.txt", b"Welcome to MILKOS beta 0.1.0.\nOpen Files to browse this volume. Open MilkFS Manager to run fsck or write a note.\n").expect("write welcome");
        let big = "MILKOS ".repeat(400);
        vol.write_path("/big.txt", big.as_bytes()).expect("write big.txt");
        let rep = vol.fsck();
        assert!(rep.ok, "fsck failed: {:?}", rep.errors);
        println!("mktestdisk: files={} dirs={} free_blocks={}", rep.files, rep.dirs, rep.free_blocks);
    }
    fs::write(&out, &img).expect("write drive image");
    println!("mktestdisk: wrote {} ({} bytes)", out, img.len());
}
