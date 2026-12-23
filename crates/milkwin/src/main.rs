//! milkwin: MILKOS Cloud Windows application environment manager (beta, version 0.2.0).
//!
//! Server-side tool that manages independent Wine prefixes ("virtual C: environments") inside
//! the cloud data directory. Wine prefixes are not genuine Windows installations.
//! Downloaded installers are never executed automatically: every install and run is an explicit
//! command from the operator. In this beta only console/unattended programs are supported on a
//! headless server; remote graphical app streaming, DXVK, VKD3D-Proton, Proton, ASIO and hardware
//! drivers are not built.

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

const VERSION: &str = "0.2.0";

fn log(msg: &str) {
    println!("{}", msg);
    let _ = io::stdout().flush();
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

fn find_wine() -> Option<String> {
    if let Ok(w) = env::var("MILKWIN_WINE") {
        if !w.trim().is_empty() {
            return Some(w.trim().to_string());
        }
    }
    for c in ["wine64", "wine", "/usr/lib/wine/wine64", "/usr/lib/wine/wine", "/usr/bin/wine64", "/usr/bin/wine"] {
        let ok = Command::new(c)
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            return Some(c.to_string());
        }
    }
    None
}

struct Ctx {
    root: PathBuf,
    wine: Option<String>,
}

impl Ctx {
    fn winenvs(&self) -> PathBuf {
        self.root.join("winenvs")
    }
    fn backups(&self) -> PathBuf {
        self.root.join("backups")
    }
    fn env_dir(&self, name: &str) -> PathBuf {
        self.winenvs().join(name)
    }
    fn wine_bin(&self) -> Result<String, String> {
        self.wine.clone().ok_or_else(|| {
            "Wine was not found. Install Wine on the cloud server (for example: apt-get install wine64) or pass --wine PATH.".to_string()
        })
    }
    fn wine_cmd(&self, env: &str, wine: &str, args: &[&str]) -> Command {
        let mut c = Command::new(wine);
        c.args(args);
        c.env("WINEPREFIX", self.env_dir(env));
        c.env("WINEDEBUG", "-all");
        c.env("WINEDLLOVERRIDES", "mscoree=d;mshtml=d");
        c.stdin(Stdio::null());
        c
    }
}

fn write_meta(dir: &Path, name: &str, alloc_mb: u64) -> io::Result<()> {
    fs::write(
        dir.join("env.json"),
        format!("name={}\nallocation_mb={}\ncreated={}\n", name, alloc_mb, now_secs()),
    )
}

fn meta_value(dir: &Path, key: &str) -> Option<String> {
    let text = fs::read_to_string(dir.join("env.json")).ok()?;
    for line in text.lines() {
        if let Some((k, v)) = line.split_once('=') {
            if k.trim() == key {
                return Some(v.trim().to_string());
            }
        }
    }
    None
}

fn alloc_mb(dir: &Path) -> u64 {
    meta_value(dir, "allocation_mb").and_then(|v| v.parse().ok()).unwrap_or(0)
}

fn used_bytes(dir: &Path) -> u64 {
    let mut total = 0u64;
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            let ft = match e.file_type() {
                Ok(t) => t,
                Err(_) => continue,
            };
            if ft.is_dir() {
                total += used_bytes(&p);
            } else if ft.is_file() {
                total += e.metadata().map(|m| m.len()).unwrap_or(0);
            }
        }
    }
    total
}

fn copy_dir(src: &Path, dst: &Path) -> io::Result<u64> {
    fs::create_dir_all(dst)?;
    let mut bytes = 0u64;
    for e in fs::read_dir(src)? {
        let e = e?;
        let from = e.path();
        let to = dst.join(e.file_name());
        let ft = e.file_type()?;
        if ft.is_dir() {
            bytes += copy_dir(&from, &to)?;
        } else if ft.is_symlink() {
            let target = fs::read_link(&from)?;
            #[cfg(unix)]
            std::os::unix::fs::symlink(&target, &to)?;
        } else if ft.is_file() {
            bytes += fs::copy(&from, &to)?;
        }
    }
    Ok(bytes)
}

fn collect_exes(dir: &Path, base: &Path, out: &mut Vec<String>) {
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            let ft = match e.file_type() {
                Ok(t) => t,
                Err(_) => continue,
            };
            if ft.is_dir() {
                if let Ok(rel) = p.strip_prefix(base) {
                    let rel_s = rel.to_string_lossy().to_ascii_lowercase();
                    if rel_s == "windows" || rel_s.starts_with("windows/") || rel_s.starts_with("windows\\") {
                        continue;
                    }
                }
                collect_exes(&p, base, out);
            } else if ft.is_file() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.to_ascii_lowercase().ends_with(".exe") {
                    let rel = p.strip_prefix(base).unwrap_or(&p).to_string_lossy().to_string();
                    out.push(rel);
                }
            }
        }
    }
}

/// Wine maps the Unix root directory to drive Z:. Convert a host path for wine msiexec.
fn wine_path(p: &Path) -> String {
    let abs = fs::canonicalize(p).unwrap_or_else(|_| {
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            env::current_dir().unwrap_or_default().join(p)
        }
    });
    format!("Z:{}", abs.to_string_lossy().replace('/', "\\"))
}

fn run_exe(ctx: &Ctx, env_name: &str, exe: &str, extra: &[String]) -> Result<i32, String> {
    let dir = ctx.env_dir(env_name);
    if !dir.join("drive_c").is_dir() {
        return Err(format!("environment {} does not exist", env_name));
    }
    let abs = fs::canonicalize(Path::new(exe)).map_err(|e| format!("exe {}: {}", exe, e))?;
    let wine = ctx.wine_bin()?;
    let mut c = ctx.wine_cmd(env_name, &wine, &[]);
    c.arg(&abs);
    for a in extra {
        c.arg(a);
    }
    log(&format!("MILKWIN-WINE env={} exe={}", env_name, abs.display()));
    let status = c.status().map_err(|e| format!("cannot run wine: {}", e))?;
    Ok(status.code().unwrap_or(1))
}

fn run_msi(ctx: &Ctx, env_name: &str, msi: &str, uninstall: bool) -> Result<i32, String> {
    let dir = ctx.env_dir(env_name);
    if !dir.join("drive_c").is_dir() {
        return Err(format!("environment {} does not exist", env_name));
    }
    let msi_path = Path::new(msi);
    if !msi_path.is_file() {
        return Err(format!("MSI file {} not found", msi));
    }
    let wine = ctx.wine_bin()?;
    let wp = wine_path(msi_path);
    let verb = if uninstall { "/x" } else { "/i" };
    let args = ["msiexec", verb, wp.as_str(), "/qn"];
    log(&format!("MILKWIN-WINE env={} msiexec {} {}", env_name, verb, wp));
    let status = ctx
        .wine_cmd(env_name, &wine, &args)
        .status()
        .map_err(|e| format!("cannot run wine msiexec: {}", e))?;
    Ok(status.code().unwrap_or(1))
}

fn cmd_env_create(ctx: &Ctx, args: &[String]) -> i32 {
    if args.is_empty() {
        log("MILKWIN-ERROR usage: milkwin env-create <name> [--mb N]");
        return 2;
    }
    let name = &args[0];
    if !valid_name(name) {
        log("MILKWIN-ERROR env name must be 1-32 chars: a-z 0-9 - _");
        return 2;
    }
    let mut mb: u64 = 256;
    if args.len() >= 3 && args[1] == "--mb" {
        match args[2].parse::<u64>() {
            Ok(v) if (16..=65536).contains(&v) => mb = v,
            _ => {
                log("MILKWIN-ERROR --mb must be 16..65536");
                return 2;
            }
        }
    }
    let dir = ctx.env_dir(name);
    if dir.exists() {
        log(&format!("MILKWIN-ERROR environment {} already exists", name));
        return 1;
    }
    let wine = match ctx.wine_bin() {
        Ok(w) => w,
        Err(e) => {
            log(&format!("MILKWIN-ERROR {}", e));
            return 1;
        }
    };
    if let Err(e) = fs::create_dir_all(&dir) {
        log(&format!("MILKWIN-ERROR {}", e));
        return 1;
    }
    log(&format!("MILKWIN-ENV-CREATE name={} wine={} prefix={}", name, wine, dir.display()));
    let status = ctx.wine_cmd(name, &wine, &["wineboot", "--init"]).env("WINEARCH", "win64").status();
    match status {
        Ok(s) if s.success() => {}
        Ok(s) => {
            log(&format!("MILKWIN-ERROR wineboot exited with {:?}", s.code()));
            let _ = fs::remove_dir_all(&dir);
            return 1;
        }
        Err(e) => {
            log(&format!("MILKWIN-ERROR cannot run wineboot: {}", e));
            let _ = fs::remove_dir_all(&dir);
            return 1;
        }
    }
    let drive_c = dir.join("drive_c");
    let has_reg = dir.join("system.reg").exists() || dir.join("user.reg").exists();
    if !drive_c.is_dir() {
        log("MILKWIN-ERROR wineboot did not create drive_c");
        let _ = fs::remove_dir_all(&dir);
        return 1;
    }
    if let Err(e) = write_meta(&dir, name, mb) {
        log(&format!("MILKWIN-ERROR {}", e));
        return 1;
    }
    log(&format!(
        "MILKWIN-ENV-CREATED name={} drive_c=yes registry={} alloc_mb={} used_kb={}",
        name,
        if has_reg { "yes" } else { "no" },
        mb,
        used_bytes(&dir) / 1024
    ));
    0
}

fn cmd_env_list(ctx: &Ctx) -> i32 {
    let mut names: Vec<String> = Vec::new();
    if let Ok(rd) = fs::read_dir(ctx.winenvs()) {
        for e in rd.flatten() {
            if e.path().is_dir() {
                names.push(e.file_name().to_string_lossy().to_string());
            }
        }
    }
    names.sort();
    for n in &names {
        let dir = ctx.env_dir(n);
        log(&format!(
            "ENV name={} alloc_mb={} used_kb={} drive_c={}",
            n,
            alloc_mb(&dir),
            used_bytes(&dir) / 1024,
            if dir.join("drive_c").is_dir() { "yes" } else { "no" }
        ));
    }
    log(&format!("MILKWIN-ENV-LIST count={}", names.len()));
    0
}

fn cmd_env_info(ctx: &Ctx, args: &[String]) -> i32 {
    if args.is_empty() {
        log("MILKWIN-ERROR usage: milkwin env-info <name>");
        return 2;
    }
    let name = &args[0];
    let dir = ctx.env_dir(name);
    if !dir.is_dir() {
        log(&format!("MILKWIN-ERROR environment {} does not exist", name));
        return 1;
    }
    let drive_c = dir.join("drive_c");
    let mut exes = Vec::new();
    collect_exes(&drive_c, &drive_c, &mut exes);
    let alloc = alloc_mb(&dir);
    let used_kb = used_bytes(&dir) / 1024;
    log(&format!(
        "MILKWIN-ENV-INFO name={} alloc_mb={} used_kb={} drive_c={} registry={} apps={} quota_exceeded={}",
        name,
        alloc,
        used_kb,
        if drive_c.is_dir() { "yes" } else { "no" },
        if dir.join("system.reg").exists() || dir.join("user.reg").exists() { "yes" } else { "no" },
        exes.len(),
        if alloc > 0 && used_kb > alloc.saturating_mul(1024) { "yes" } else { "no" }
    ));
    log("MILKWIN-INFO-NOTE wine prefixes are not genuine Windows installations; allocation is stored metadata and is not a hard quota in this beta");
    0
}

fn cmd_env_duplicate(ctx: &Ctx, args: &[String]) -> i32 {
    if args.len() != 2 {
        log("MILKWIN-ERROR usage: milkwin env-duplicate <name> <new-name>");
        return 2;
    }
    let (name, new_name) = (&args[0], &args[1]);
    if !valid_name(new_name) {
        log("MILKWIN-ERROR new env name must be 1-32 chars: a-z 0-9 - _");
        return 2;
    }
    let src = ctx.env_dir(name);
    let dst = ctx.env_dir(new_name);
    if !src.join("drive_c").is_dir() {
        log(&format!("MILKWIN-ERROR environment {} does not exist", name));
        return 1;
    }
    if dst.exists() {
        log(&format!("MILKWIN-ERROR environment {} already exists", new_name));
        return 1;
    }
    match copy_dir(&src, &dst) {
        Ok(bytes) => {
            let _ = write_meta(&dst, new_name, alloc_mb(&src));
            log(&format!("MILKWIN-ENV-DUPLICATED from={} to={} bytes={}", name, new_name, bytes));
            0
        }
        Err(e) => {
            log(&format!("MILKWIN-ERROR {}", e));
            1
        }
    }
}

fn cmd_env_delete(ctx: &Ctx, args: &[String]) -> i32 {
    if args.is_empty() {
        log("MILKWIN-ERROR usage: milkwin env-delete <name> --yes");
        return 2;
    }
    let name = &args[0];
    if !args.iter().skip(1).any(|a| a == "--yes") {
        log("MILKWIN-ERROR refusing destructive delete without --yes");
        return 2;
    }
    let dir = ctx.env_dir(name);
    if !dir.is_dir() {
        log(&format!("MILKWIN-ERROR environment {} does not exist", name));
        return 1;
    }
    match fs::remove_dir_all(&dir) {
        Ok(()) => {
            log(&format!("MILKWIN-ENV-DELETED name={}", name));
            0
        }
        Err(e) => {
            log(&format!("MILKWIN-ERROR {}", e));
            1
        }
    }
}

fn cmd_env_backup(ctx: &Ctx, args: &[String]) -> i32 {
    if args.len() != 1 {
        log("MILKWIN-ERROR usage: milkwin env-backup <name>");
        return 2;
    }
    let name = &args[0];
    let src = ctx.env_dir(name);
    if !src.join("drive_c").is_dir() {
        log(&format!("MILKWIN-ERROR environment {} does not exist", name));
        return 1;
    }
    if let Err(e) = fs::create_dir_all(ctx.backups()) {
        log(&format!("MILKWIN-ERROR {}", e));
        return 1;
    }
    let base = format!("winenv-{}-{}", name, now_secs());
    let mut dst = ctx.backups().join(&base);
    let mut n = 1;
    while dst.exists() {
        dst = ctx.backups().join(format!("{}-{}", base, n));
        n += 1;
    }
    match copy_dir(&src, &dst) {
        Ok(bytes) => {
            log(&format!("MILKWIN-ENV-BACKUP name={} path={} bytes={}", name, dst.display(), bytes));
            0
        }
        Err(e) => {
            log(&format!("MILKWIN-ERROR {}", e));
            1
        }
    }
}

fn cmd_env_restore(ctx: &Ctx, args: &[String]) -> i32 {
    if args.len() != 2 {
        log("MILKWIN-ERROR usage: milkwin env-restore <backup-name-or-path> <new-name>");
        return 2;
    }
    let (backup, new_name) = (&args[0], &args[1]);
    if !valid_name(new_name) {
        log("MILKWIN-ERROR new env name must be 1-32 chars: a-z 0-9 - _");
        return 2;
    }
    let given = PathBuf::from(backup);
    let src = if given.is_dir() { given } else { ctx.backups().join(backup) };
    if !src.is_dir() {
        log(&format!("MILKWIN-ERROR backup {} not found", backup));
        return 1;
    }
    let dst = ctx.env_dir(new_name);
    if dst.exists() {
        log(&format!("MILKWIN-ERROR environment {} already exists", new_name));
        return 1;
    }
    match copy_dir(&src, &dst) {
        Ok(bytes) => {
            let _ = write_meta(&dst, new_name, alloc_mb(&src));
            log(&format!("MILKWIN-ENV-RESTORED backup={} name={} bytes={}", backup, new_name, bytes));
            0
        }
        Err(e) => {
            log(&format!("MILKWIN-ERROR {}", e));
            1
        }
    }
}

fn cmd_run_exe(ctx: &Ctx, args: &[String], label: &str) -> i32 {
    if args.len() < 2 {
        log(&format!("MILKWIN-ERROR usage: milkwin {} <env> <file.exe> [args...]", label));
        return 2;
    }
    let env_name = &args[0];
    let exe = &args[1];
    let extra = &args[2..];
    match run_exe(ctx, env_name, exe, extra) {
        Ok(code) => {
            log(&format!("{} env={} exe={} exit={}", label, env_name, exe, code));
            if code == 0 { 0 } else { 1 }
        }
        Err(e) => {
            log(&format!("MILKWIN-ERROR {}", e));
            1
        }
    }
}

fn cmd_msi(ctx: &Ctx, args: &[String], uninstall: bool) -> i32 {
    let (label, usage_cmd) = if uninstall {
        ("MILKWIN-UNINSTALL-MSI", "uninstall-msi")
    } else {
        ("MILKWIN-INSTALL-MSI", "install-msi")
    };
    if args.len() != 2 {
        log(&format!("MILKWIN-ERROR usage: milkwin {} <env> <file.msi>", usage_cmd));
        return 2;
    }
    let env_name = &args[0];
    let msi = &args[1];
    match run_msi(ctx, env_name, msi, uninstall) {
        Ok(code) => {
            log(&format!("{} env={} file={} exit={}", label, env_name, msi, code));
            if code == 0 { 0 } else { 1 }
        }
        Err(e) => {
            log(&format!("MILKWIN-ERROR {}", e));
            1
        }
    }
}

fn cmd_apps(ctx: &Ctx, args: &[String]) -> i32 {
    if args.len() != 1 {
        log("MILKWIN-ERROR usage: milkwin apps <env>");
        return 2;
    }
    let name = &args[0];
    let drive_c = ctx.env_dir(name).join("drive_c");
    if !drive_c.is_dir() {
        log(&format!("MILKWIN-ERROR environment {} does not exist", name));
        return 1;
    }
    let mut exes = Vec::new();
    collect_exes(&drive_c, &drive_c, &mut exes);
    exes.sort();
    for e in &exes {
        log(&format!("APP env={} exe={}", name, e));
    }
    log(&format!("MILKWIN-APPS env={} count={}", name, exes.len()));
    0
}

fn cmd_info(ctx: &Ctx) -> i32 {
    log(&format!("MILKWIN-INFO version={} root={}", VERSION, ctx.root.display()));
    match &ctx.wine {
        Some(w) => {
            let out = Command::new(w).arg("--version").stdout(Stdio::piped()).stderr(Stdio::null()).output();
            let ver = out
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .unwrap_or_else(|| "unknown".into());
            log(&format!("WINE binary={} version={}", w, ver));
            log("COMPAT wine64-prefixes=yes console-exe=yes msi-install=yes headless=yes");
        }
        None => log("WINE binary=not-found (install Wine on the cloud server to use Windows environments)"),
    }
    let count = fs::read_dir(ctx.winenvs())
        .map(|rd| rd.flatten().filter(|e| e.path().is_dir()).count())
        .unwrap_or(0);
    log(&format!("ENVS count={}", count));
    log("COMPAT graphical-apps=not-streamed-yet dxvk=not-installed vkd3d-proton=not-installed proton=not-installed");
    log("COMPAT asio=not-supported hardware-drivers=not-supported kernel-drivers=not-supported anti-cheat=not-supported");
    log("COMPAT NOTE: Wine prefixes are not genuine Windows installations; no universal Windows compatibility is promised.");
    log("MILKWIN-INFO-DONE");
    0
}

fn usage() {
    println!("milkwin {} - MILKOS Cloud Windows environment manager", VERSION);
    println!("usage: milkwin [--root DIR] [--wine PATH] <command> [args]");
    println!("commands:");
    println!("  info");
    println!("  env-create <name> [--mb N]");
    println!("  env-list");
    println!("  env-info <name>");
    println!("  env-duplicate <name> <new-name>");
    println!("  env-delete <name> --yes");
    println!("  env-backup <name>");
    println!("  env-restore <backup-name-or-path> <new-name>");
    println!("  install-exe <env> <file.exe> [args...]");
    println!("  install-msi <env> <file.msi>");
    println!("  uninstall-msi <env> <file.msi>");
    println!("  run <env> <file.exe> [args...]");
    println!("  apps <env>");
}

fn run() -> i32 {
    let argv: Vec<String> = env::args().skip(1).collect();
    let mut root = env::var("MILKOS_DATA_DIR")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "milkos-cloud-data".into());
    let mut wine_opt: Option<String> = None;
    let mut i = 0;
    while i < argv.len() {
        match argv[i].as_str() {
            "--root" => {
                i += 1;
                match argv.get(i) {
                    Some(v) => root = v.clone(),
                    None => {
                        log("MILKWIN-ERROR missing value for --root");
                        return 2;
                    }
                }
            }
            "--wine" => {
                i += 1;
                match argv.get(i) {
                    Some(v) => wine_opt = Some(v.clone()),
                    None => {
                        log("MILKWIN-ERROR missing value for --wine");
                        return 2;
                    }
                }
            }
            "--help" | "-h" => {
                usage();
                return 0;
            }
            "--version" => {
                log(&format!("milkwin {}", VERSION));
                return 0;
            }
            s if s.starts_with("--") => {
                log(&format!("MILKWIN-ERROR unknown option {}", s));
                return 2;
            }
            _ => break,
        }
        i += 1;
    }
    let rest = &argv[i..];
    if rest.is_empty() {
        usage();
        return 2;
    }
    let wine = wine_opt.or_else(find_wine);
    let ctx = Ctx { root: PathBuf::from(root), wine };
    let args = &rest[1..];
    match rest[0].as_str() {
        "info" => cmd_info(&ctx),
        "env-create" => cmd_env_create(&ctx, args),
        "env-list" => cmd_env_list(&ctx),
        "env-info" => cmd_env_info(&ctx, args),
        "env-duplicate" => cmd_env_duplicate(&ctx, args),
        "env-delete" => cmd_env_delete(&ctx, args),
        "env-backup" => cmd_env_backup(&ctx, args),
        "env-restore" => cmd_env_restore(&ctx, args),
        "install-exe" => cmd_run_exe(&ctx, args, "MILKWIN-INSTALL-EXE"),
        "run" => cmd_run_exe(&ctx, args, "MILKWIN-RUN"),
        "install-msi" => cmd_msi(&ctx, args, false),
        "uninstall-msi" => cmd_msi(&ctx, args, true),
        "apps" => cmd_apps(&ctx, args),
        other => {
            log(&format!("MILKWIN-ERROR unknown command {}", other));
            usage();
            2
        }
    }
}

fn main() {
    std::process::exit(run());
}
