use milkfs::Volume;
use std::env;
use std::fs;

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if let Err(e) = run(&args) {
        eprintln!("milkfs: {}", e);
        std::process::exit(1);
    }
}

fn split_path(path: &str) -> Result<(&str, &str), String> {
    let t = path.trim_end_matches('/');
    let idx = t.rfind('/').ok_or_else(|| "path must be absolute".to_string())?;
    if idx == 0 {
        if t.len() <= 1 { return Err("invalid path".into()); }
        Ok(("/", &t[1..]))
    } else {
        Ok((&t[..idx], &t[idx + 1..]))
    }
}

fn run(args: &[String]) -> Result<(), String> {
    if args.is_empty() { return Err("usage: milkfs <mkvol|info|ls|cat|put|get|mkdir|rm|fsck> ...".into()); }
    match args[0].as_str() {
        "mkvol" => {
            if args.len() != 4 { return Err("usage: milkfs mkvol <image> <size_mib> <label>".into()); }
            let mib: u64 = args[2].parse().map_err(|_| "bad size_mib".to_string())?;
            let bytes = mib.checked_mul(1024 * 1024).ok_or("size overflow")?;
            let mut img = vec![0u8; bytes as usize];
            let vol = Volume::format(&mut img, &args[3], 256).map_err(|e| e.to_string())?;
            let sb = vol.superblock().clone();
            fs::write(&args[1], &img).map_err(|e| format!("{}: {}", args[1], e))?;
            println!("formatted {}: {} blocks, {} inodes, label {}", args[1], sb.total_blocks, sb.inode_count, sb.label);
        }
        "info" => {
            if args.len() != 2 { return Err("usage: milkfs info <image>".into()); }
            let mut img = fs::read(&args[1]).map_err(|e| format!("{}: {}", args[1], e))?;
            let vol = Volume::mount(&mut img).map_err(|e| e.to_string())?;
            let sb = vol.superblock();
            println!("MilkFS v{} label={} block_size={} blocks={} free_blocks={} inodes={} free_inodes={}", sb.version, sb.label, sb.block_size, sb.total_blocks, sb.free_blocks, sb.inode_count, sb.free_inodes);
        }
        "ls" => {
            if args.len() < 2 || args.len() > 3 { return Err("usage: milkfs ls <image> [path]".into()); }
            let mut img = fs::read(&args[1]).map_err(|e| format!("{}: {}", args[1], e))?;
            let vol = Volume::mount(&mut img).map_err(|e| e.to_string())?;
            let path = args.get(2).map(String::as_str).unwrap_or("/");
            for e in vol.list_path(path).map_err(|e| e.to_string())? {
                let kind = if e.kind == 2 { "d" } else { "-" };
                println!("{} {:>6} {}", kind, e.inode, e.name);
            }
        }
        "cat" => {
            if args.len() != 3 { return Err("usage: milkfs cat <image> <path>".into()); }
            let mut img = fs::read(&args[1]).map_err(|e| format!("{}: {}", args[1], e))?;
            let vol = Volume::mount(&mut img).map_err(|e| e.to_string())?;
            let data = vol.read_path(&args[2]).map_err(|e| e.to_string())?;
            print!("{}", String::from_utf8_lossy(&data));
        }
        "put" => {
            if args.len() != 4 { return Err("usage: milkfs put <image> <local_file> <dest_path>".into()); }
            let mut img = fs::read(&args[1]).map_err(|e| format!("{}: {}", args[1], e))?;
            let data = fs::read(&args[2]).map_err(|e| format!("{}: {}", args[2], e))?;
            {
                let mut vol = Volume::mount(&mut img).map_err(|e| e.to_string())?;
                vol.write_path(&args[3], &data).map_err(|e| e.to_string())?;
            }
            fs::write(&args[1], &img).map_err(|e| format!("{}: {}", args[1], e))?;
            println!("wrote {} bytes to {}", data.len(), args[3]);
        }
        "get" => {
            if args.len() != 4 { return Err("usage: milkfs get <image> <path> <local_file>".into()); }
            let mut img = fs::read(&args[1]).map_err(|e| format!("{}: {}", args[1], e))?;
            let vol = Volume::mount(&mut img).map_err(|e| e.to_string())?;
            let data = vol.read_path(&args[2]).map_err(|e| e.to_string())?;
            fs::write(&args[3], &data).map_err(|e| format!("{}: {}", args[3], e))?;
            println!("read {} bytes to {}", data.len(), args[3]);
        }
        "mkdir" => {
            if args.len() != 3 { return Err("usage: milkfs mkdir <image> <path>".into()); }
            let mut img = fs::read(&args[1]).map_err(|e| format!("{}: {}", args[1], e))?;
            let (pp, name) = split_path(&args[2])?;
            {
                let mut vol = Volume::mount(&mut img).map_err(|e| e.to_string())?;
                let parent = vol.lookup(pp).map_err(|e| e.to_string())?;
                vol.mkdir_at(parent, name).map_err(|e| e.to_string())?;
            }
            fs::write(&args[1], &img).map_err(|e| format!("{}: {}", args[1], e))?;
            println!("created directory {}", args[2]);
        }
        "rm" => {
            if args.len() != 3 { return Err("usage: milkfs rm <image> <path>".into()); }
            let mut img = fs::read(&args[1]).map_err(|e| format!("{}: {}", args[1], e))?;
            let (pp, name) = split_path(&args[2])?;
            {
                let mut vol = Volume::mount(&mut img).map_err(|e| e.to_string())?;
                let parent = vol.lookup(pp).map_err(|e| e.to_string())?;
                vol.remove_at(parent, name).map_err(|e| e.to_string())?;
            }
            fs::write(&args[1], &img).map_err(|e| format!("{}: {}", args[1], e))?;
            println!("removed {}", args[2]);
        }
        "fsck" => {
            if args.len() != 2 { return Err("usage: milkfs fsck <image>".into()); }
            let mut img = fs::read(&args[1]).map_err(|e| format!("{}: {}", args[1], e))?;
            let vol = Volume::mount(&mut img).map_err(|e| e.to_string())?;
            let rep = vol.fsck();
            println!("fsck: ok={} files={} dirs={} used_blocks={} free_blocks={} errors={}", rep.ok, rep.files, rep.dirs, rep.used_blocks, rep.free_blocks, rep.errors.len());
            for e in &rep.errors { eprintln!("  error: {}", e); }
            if !rep.ok { return Err(format!("filesystem check failed with {} error(s)", rep.errors.len())); }
        }
        other => return Err(format!("unknown command {}", other)),
    }
    Ok(())
}
