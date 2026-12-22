use milkdrive as md;
use milkfs::Volume;
use std::env;
use std::fs;

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if let Err(e) = run(&args) {
        eprintln!("milkdrive: {}", e);
        std::process::exit(1);
    }
}

fn read_img(path: &str) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("{}: {}", path, e))
}

fn run(args: &[String]) -> Result<(), String> {
    if args.is_empty() { return Err("usage: milkdrive <create|info|ls|cat|put|fsck|dup|snapshot|resize> ...".into()); }
    match args[0].as_str() {
        "create" => {
            if args.len() != 4 { return Err("usage: milkdrive create <image> <size_mib> <label>".into()); }
            let mib: u64 = args[2].parse().map_err(|_| "bad size_mib".to_string())?;
            let blocks = mib.checked_mul(256).ok_or("size overflow")?;
            let img = md::create(blocks, &args[3], &args[3], 256).map_err(|e| e.to_string())?;
            fs::write(&args[1], &img).map_err(|e| format!("{}: {}", args[1], e))?;
            println!("created MILKDRIVE {}: {} MiB payload, label {}", args[1], mib, args[3]);
        }
        "info" | "verify" => {
            if args.len() != 2 { return Err("usage: milkdrive info <image>".into()); }
            let img = read_img(&args[1])?;
            let i = md::info(&img).map_err(|e| e.to_string())?;
            println!("MILKDRIVE v{} label={} block_size={} blocks={} capacity_bytes={} payload_offset={}", i.version, i.label, i.block_size, i.payload_blocks, i.capacity_bytes(), i.payload_offset);
            if args[0] == "verify" {
                let rep = md::check(&img).map_err(|e| e.to_string())?;
                println!("fsck: ok={} files={} dirs={} errors={}", rep.ok, rep.files, rep.dirs, rep.errors.len());
                for e in &rep.errors { eprintln!("  error: {}", e); }
                if !rep.ok { return Err("drive filesystem check failed".into()); }
            }
        }
        "ls" => {
            if args.len() < 2 || args.len() > 3 { return Err("usage: milkdrive ls <image> [path]".into()); }
            let mut img = read_img(&args[1])?;
            let payload = md::fs_slice_mut(&mut img).map_err(|e| e.to_string())?;
            let vol = Volume::mount(payload).map_err(|e| e.to_string())?;
            let path = args.get(2).map(String::as_str).unwrap_or("/");
            for e in vol.list_path(path).map_err(|e| e.to_string())? {
                let kind = if e.kind == 2 { "d" } else { "-" };
                println!("{} {:>6} {}", kind, e.inode, e.name);
            }
        }
        "cat" => {
            if args.len() != 3 { return Err("usage: milkdrive cat <image> <path>".into()); }
            let mut img = read_img(&args[1])?;
            let payload = md::fs_slice_mut(&mut img).map_err(|e| e.to_string())?;
            let vol = Volume::mount(payload).map_err(|e| e.to_string())?;
            let data = vol.read_path(&args[2]).map_err(|e| e.to_string())?;
            print!("{}", String::from_utf8_lossy(&data));
        }
        "put" => {
            if args.len() != 4 { return Err("usage: milkdrive put <image> <local_file> <dest_path>".into()); }
            let mut img = read_img(&args[1])?;
            let data = fs::read(&args[2]).map_err(|e| format!("{}: {}", args[2], e))?;
            {
                let payload = md::fs_slice_mut(&mut img).map_err(|e| e.to_string())?;
                let mut vol = Volume::mount(payload).map_err(|e| e.to_string())?;
                vol.write_path(&args[3], &data).map_err(|e| e.to_string())?;
            }
            fs::write(&args[1], &img).map_err(|e| format!("{}: {}", args[1], e))?;
            println!("wrote {} bytes to {}", data.len(), args[3]);
        }
        "fsck" => {
            if args.len() != 2 { return Err("usage: milkdrive fsck <image>".into()); }
            let img = read_img(&args[1])?;
            let rep = md::check(&img).map_err(|e| e.to_string())?;
            println!("fsck: ok={} files={} dirs={} used_blocks={} free_blocks={} errors={}", rep.ok, rep.files, rep.dirs, rep.used_blocks, rep.free_blocks, rep.errors.len());
            for e in &rep.errors { eprintln!("  error: {}", e); }
            if !rep.ok { return Err("drive filesystem check failed".into()); }
        }
        "dup" | "snapshot" => {
            if args.len() != 3 { return Err(format!("usage: milkdrive {} <image> <out>", args[0])); }
            let img = read_img(&args[1])?;
            let copy = if args[0] == "dup" { md::duplicate(&img) } else { md::snapshot(&img) }.map_err(|e| e.to_string())?;
            fs::write(&args[2], &copy).map_err(|e| format!("{}: {}", args[2], e))?;
            println!("{} -> {}", args[0], args[2]);
        }
        "resize" => {
            if args.len() != 3 { return Err("usage: milkdrive resize <image> <new_size_mib>".into()); }
            let mut img = read_img(&args[1])?;
            let mib: u64 = args[2].parse().map_err(|_| "bad new_size_mib".to_string())?;
            let blocks = mib.checked_mul(256).ok_or("size overflow")?;
            let info = md::resize_grow(&mut img, blocks).map_err(|e| e.to_string())?;
            fs::write(&args[1], &img).map_err(|e| format!("{}: {}", args[1], e))?;
            println!("resized {}: {} MiB payload", args[1], info.payload_blocks / 256);
        }
        other => return Err(format!("unknown command {}", other)),
    }
    Ok(())
}
