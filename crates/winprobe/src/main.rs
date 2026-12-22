//! MILKOS Windows compatibility probe.
//! Builds for Windows and Linux (for CI) and tests basic Win32 API behavior:
//! environment variables, temp directory, file I/O and process exit codes.
//! Used by the cloud Windows and Wine compatibility jobs.

use std::fs;
use std::path::PathBuf;

fn main() {
    let mut failures: Vec<String> = Vec::new();
    println!("MILKOS-WINPROBE 0.1.0");
    println!("os={}", std::env::consts::OS);
    println!("arch={}", std::env::consts::ARCH);
    let var = std::env::var("MILKOS_WINPROBE_MARKER").unwrap_or_else(|_| "<unset>".into());
    println!("marker={}", var);
    if var == "present" { println!("ENV-OK"); } else { println!("ENV-SKIP"); }
    let dir: PathBuf = std::env::temp_dir().join("milkos-winprobe");
    if let Err(e) = fs::create_dir_all(&dir) {
        failures.push(format!("create temp dir: {}", e));
    }
    let file = dir.join("probe.txt");
    let payload = b"MILKOS windows compatibility probe\n";
    if let Err(e) = fs::write(&file, payload) {
        failures.push(format!("write probe file: {}", e));
    }
    match fs::read(&file) {
        Ok(data) if data == payload => println!("FILE-IO-OK"),
        Ok(_) => failures.push("probe file content mismatch".into()),
        Err(e) => failures.push(format!("read probe file: {}", e)),
    }
    // Simple arithmetic and formatting sanity check.
    let sum: u64 = (1..=1000u64).sum();
    if sum != 500_500 { failures.push("arithmetic check failed".into()); }
    if failures.is_empty() {
        println!("WINPROBE-PASS");
    } else {
        for f in &failures { eprintln!("failure: {}", f); }
        println!("WINPROBE-FAIL");
        std::process::exit(2);
    }
}
