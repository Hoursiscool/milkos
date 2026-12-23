//! MILKOS init: PID 1 for the MILKOS beta.
//! Runs on the real Linux kernel and starts MILKOS userland from the initramfs.
//! Modes (kernel command line milkos.mode=): test | shell | desktop (default) | client (MILKOS Cloud).

use milkos_sys as sys;
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;

const VERSION: &str = "0.1.0";

fn log(msg: &str) {
    let mut out = std::io::stdout();
    let _ = writeln!(out, "{}", msg);
    let _ = out.flush();
}

fn arg_value(cmdline: &str, key: &str) -> Option<String> {
    for tok in cmdline.split_whitespace() {
        if let Some(v) = tok.strip_prefix(&format!("{}=", key)) {
            return Some(v.to_string());
        }
    }
    None
}

fn try_mount(src: &str, dst: &str, fstype: &str, flags: u64, data: Option<&str>) {
    if !Path::new(dst).exists() {
        let _ = fs::create_dir_all(dst);
    }
    match sys::mount_fs(src, dst, fstype, flags, data) {
        Ok(()) => {}
        Err(e) => {
            if e.raw_os_error() != Some(16) {
                log(&format!("[init] mount {} on {} failed: {}", fstype, dst, e));
            }
        }
    }
}

fn mount_all() {
    try_mount("devtmpfs", "/dev", "devtmpfs", 0, Some("mode=0755"));
    try_mount("proc", "/proc", "proc", 0, None);
    try_mount("sysfs", "/sys", "sysfs", 0, None);
    let _ = fs::create_dir_all("/dev/pts");
    try_mount("devpts", "/dev/pts", "devpts", 0, None);
    try_mount("tmpfs", "/tmp", "tmpfs", 0, Some("mode=1777"));
    try_mount("tmpfs", "/var", "tmpfs", 0, Some("mode=0755"));
    let _ = fs::create_dir_all("/var/milkdrive");
    let _ = sys::set_hostname("milkos");
}

fn load_modules() -> u32 {
    let mut loaded = 0u32;
    let list = match fs::read_to_string("/etc/milkos/modules.load") {
        Ok(s) => s,
        Err(_) => return 0,
    };
    for line in list.lines() {
        let p = line.trim();
        if p.is_empty() || p.starts_with('#') { continue; }
        match sys::load_module(p) {
            Ok(()) => {
                loaded += 1;
                log(&format!("[init] module loaded: {}", p));
            }
            Err(e) => {
                if e.raw_os_error() != Some(17) {
                    log(&format!("[init] module {} not loaded: {}", p, e));
                }
            }
        }
    }
    loaded
}

fn redact_cmdline(cmdline: &str) -> String {
    cmdline
        .split_whitespace()
        .map(|t| if t.starts_with("milkos.token=") { "milkos.token=***" } else { t })
        .collect::<Vec<_>>()
        .join(" ")
}

fn main() {
    log(&format!("MILKOS beta {} | Linux kernel + Rust userland", VERSION));
    mount_all();
    // /proc must be mounted before /proc/cmdline can be read.
    let cmdline = fs::read_to_string("/proc/cmdline").unwrap_or_default();
    let mode = arg_value(&cmdline, "milkos.mode").unwrap_or_else(|| "desktop".into());
    let disk = arg_value(&cmdline, "milkos.disk").unwrap_or_else(|| "/dev/vda".into());
    log(&format!("[init] cmdline: {}", redact_cmdline(&cmdline)));
    let loaded = load_modules();
    log(&format!("[init] kernel modules loaded: {}", loaded));
    match mode.as_str() {
        "test" => test_mode(&disk),
        "shell" => run_shell(),
        "client" => cloud_client(&cmdline),
        "desktop" => {
            if Path::new("/dev/fb0").exists() && Path::new("/bin/milkdesk").exists() {
                log("[init] starting milkdesk on /dev/fb0");
                let status = std::process::Command::new("/bin/milkdesk").status();
                log(&format!("[init] milkdesk exited: {:?}", status.map(|s| s.code())));
            } else {
                log(&format!("[init] /dev/fb0={} /bin/milkdesk={}; using text shell", Path::new("/dev/fb0").exists(), Path::new("/bin/milkdesk").exists()));
            }
            run_shell();
        }
        other => {
            log(&format!("[init] unknown mode {}; using text shell", other));
            run_shell();
        }
    }
}

fn run_shell() -> ! {
    if Path::new("/bin/milk-shell").exists() {
        let _ = std::process::Command::new("/bin/milk-shell").status();
    } else {
        log("[init] /bin/milk-shell is missing");
    }
    log("[init] powering off");
    sys::power_off()
}

fn run_cmd(prog: &str, args: &[&str]) -> bool {
    match std::process::Command::new(prog).args(args).status() {
        Ok(s) => s.success(),
        Err(e) => {
            log(&format!("[init] run {} failed: {}", prog, e));
            false
        }
    }
}

fn setup_network(cmdline: &str) {
    let bb = "/bin/busybox";
    if !Path::new(bb).exists() {
        log("[init] busybox is missing: cannot configure the network");
        return;
    }
    let _ = run_cmd(bb, &["ip", "link", "set", "lo", "up"]);
    let _ = run_cmd(bb, &["ip", "link", "set", "eth0", "up"]);
    if arg_value(cmdline, "milkos.dhcp").as_deref() == Some("1") {
        // BusyBox udhcpc needs a script to apply the lease to the interface.
        let script = "/tmp/udhcpc.sh";
        let body = "#!/bin/busybox sh\ncase \"$1\" in\n  deconfig)\n    /bin/busybox ip addr flush dev \"$interface\"\n    ;;\n  bound|renew)\n    /bin/busybox ip addr add \"$ip/${mask:-24}\" dev \"$interface\"\n    if [ -n \"$router\" ]; then /bin/busybox ip route add default via \"$router\"; fi\n    ;;\nesac\n";
        let wrote = fs::write(script, body).is_ok()
            && fs::set_permissions(script, fs::Permissions::from_mode(0o755)).is_ok();
        if !wrote {
            log("[init] cannot write the DHCP script /tmp/udhcpc.sh");
        }
        let ok = wrote && run_cmd(bb, &["udhcpc", "-i", "eth0", "-q", "-n", "-t", "6", "-s", script]);
        log(&format!("[init] network mode=dhcp eth0 lease_ok={} script_ok={}", ok, wrote));
        if ok {
            let _ = run_cmd(bb, &["ip", "addr", "show", "dev", "eth0"]);
            let _ = run_cmd(bb, &["ip", "route", "show"]);
        }
    } else {
        let ip = arg_value(cmdline, "milkos.ip").unwrap_or_else(|| "10.0.2.15".into());
        let prefix = arg_value(cmdline, "milkos.prefix").unwrap_or_else(|| "24".into());
        let gw = arg_value(cmdline, "milkos.gw").unwrap_or_else(|| "10.0.2.2".into());
        let cidr = format!("{}/{}", ip, prefix);
        let _ = run_cmd(bb, &["ip", "addr", "flush", "dev", "eth0"]);
        let a = run_cmd(bb, &["ip", "addr", "add", &cidr, "dev", "eth0"]);
        let r = run_cmd(bb, &["ip", "route", "add", "default", "via", &gw]);
        log(&format!("[init] network mode=static eth0={} gw={} addr_ok={} route_ok={}", cidr, gw, a, r));
    }
}

fn cloud_client(cmdline: &str) -> ! {
    setup_network(cmdline);
    if !Path::new("/bin/milkclient").exists() {
        log("[init] /bin/milkclient is missing");
        sys::power_off();
    }
    let mut args: Vec<String> = Vec::new();
    if let Some(v) = arg_value(cmdline, "milkos.server") {
        args.push("--server".into());
        args.push(v);
    }
    if let Some(v) = arg_value(cmdline, "milkos.token") {
        args.push("--token".into());
        args.push(v);
    }
    if let Some(v) = arg_value(cmdline, "milkos.name") {
        args.push("--name".into());
        args.push(v);
    }
    log("[init] starting MILKOS Cloud client /bin/milkclient");
    let status = std::process::Command::new("/bin/milkclient").args(&args).status();
    log(&format!("[init] milkclient exited: {:?}", status.map(|s| s.code())));
    log("[init] powering off");
    sys::power_off()
}

fn test_mode(disk: &str) -> ! {
    let mut failures: Vec<String> = Vec::new();
    let osrel = fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    log(&format!("[test] kernel={} arch={}", osrel.trim(), std::env::consts::ARCH));
    if let Ok(mi) = fs::read_to_string("/proc/meminfo") {
        for line in mi.lines().take(3) { log(&format!("[test] meminfo: {}", line)); }
    }
    match storage_test(disk) {
        Ok(s) => log(&s),
        Err(e) => failures.push(format!("storage: {}", e)),
    }
    match torrent_test() {
        Ok(s) => log(&s),
        Err(e) => failures.push(format!("torrent: {}", e)),
    }
    if Path::new("/proc/self").exists() { log("[test] PROC-OK"); } else { failures.push("proc is not mounted".into()); }
    if failures.is_empty() {
        log("MILKOS-TEST-PASS");
    } else {
        for f in &failures { log(&format!("MILKOS-TEST-FAIL: {}", f)); }
    }
    std::thread::sleep(Duration::from_millis(200));
    sys::power_off()
}

fn wait_for(path: &str) -> bool {
    for _ in 0..40 {
        if Path::new(path).exists() { return true; }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

fn storage_test(disk: &str) -> Result<String, String> {
    if !wait_for(disk) {
        return Err(format!("block device {} did not appear", disk));
    }
    let mut img = fs::read(disk).map_err(|e| format!("read {}: {}", disk, e))?;
    let info = milkdrive::info(&img).map_err(|e| format!("MILKDRIVE header: {}", e))?;
    log(&format!("[test] MILKDRIVE-OK label={} version={} payload_blocks={} capacity_bytes={}", info.label, info.version, info.payload_blocks, info.capacity_bytes()));
    {
        let payload = milkdrive::fs_slice_mut(&mut img).map_err(|e| e.to_string())?;
        let mut vol = milkfs::Volume::mount(payload).map_err(|e| format!("MILKFS mount: {}", e))?;
        let sb = vol.superblock().clone();
        let rep = vol.fsck();
        if !rep.ok { return Err(format!("MilkFS fsck before write failed: {:?}", rep.errors)); }
        log(&format!("[test] MILKFS-OK label={} blocks={} free_blocks={} files={} dirs={}", sb.label, sb.total_blocks, rep.free_blocks, rep.files, rep.dirs));
        for e in vol.list_dir_inode(sb.root_inode).map_err(|e| e.to_string())? {
            log(&format!("[test] milkfs-entry: {} inode={} kind={}", e.name, e.inode, e.kind));
        }
        let motd = vol.read_path("/etc/motd").map_err(|e| format!("read /etc/motd: {}", e))?;
        log(&format!("[test] MILKFS-READ-OK bytes={} first_line={}", motd.len(), String::from_utf8_lossy(&motd).lines().next().unwrap_or("")));
        let body = format!("Written by MILKOS beta {} during boot.\n", VERSION);
        vol.write_path("/hello-from-boot.txt", body.as_bytes()).map_err(|e| format!("write /hello-from-boot.txt: {}", e))?;
        if vol.read_path("/hello-from-boot.txt").map_err(|e| e.to_string())? != body.as_bytes() {
            return Err("MilkFS read-back mismatch".into());
        }
        let rep2 = vol.fsck();
        if !rep2.ok { return Err(format!("MilkFS fsck after write failed: {:?}", rep2.errors)); }
        log(&format!("[test] MILKFS-WRITE-OK files={} free_blocks={}", rep2.files, rep2.free_blocks));
    }
    {
        let mut f = fs::OpenOptions::new().write(true).open(disk).map_err(|e| format!("open {} for write: {}", disk, e))?;
        f.write_all(&img).map_err(|e| format!("write back {}: {}", disk, e))?;
        let _ = f.flush();
    }
    Ok(String::from("[test] STORAGE-OK"))
}

fn torrent_test() -> Result<String, String> {
    let motd = fs::read("/etc/motd").map_err(|e| format!("read /etc/motd: {}", e))?;
    let meta = milktorrent::metainfo::TorrentMeta::create_single("motd", &motd, 2048, "http://127.0.0.1:6969/announce").map_err(|e| e.to_string())?;
    let torrent_bytes = meta.to_torrent_bytes();
    let back = milktorrent::metainfo::TorrentMeta::from_torrent_bytes(&torrent_bytes).map_err(|e| e.to_string())?;
    if back.info_hash_hex() != meta.info_hash_hex() { return Err("info hash changed after roundtrip".into()); }
    let rep = back.verify_data(&motd);
    if !rep.ok { return Err(format!("piece verification failed: {:?}", rep.messages)); }
    let magnet = back.magnet_uri();
    let parsed = milktorrent::parse_magnet(&magnet).map_err(|e| e.to_string())?;
    if parsed.info_hash != back.info_hash { return Err("magnet info hash mismatch".into()); }
    let mut corrupted = motd.clone();
    if !corrupted.is_empty() { corrupted[0] ^= 0xff; }
    if back.verify_data(&corrupted).ok { return Err("corrupted data passed verification".into()); }
    Ok(format!("[test] TORRENT-OK pieces={} info_hash={}", back.piece_count(), back.info_hash_hex()))
}
