use milkcloud::{auth_digest, read_msg, write_msg, Hello, Message, Welcome, PROTOCOL_VERSION};
use std::collections::VecDeque;
use std::fs;
use std::io::{BufRead, BufReader};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

struct ServerGuard {
    child: Child,
}

impl Drop for ServerGuard {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn wait_for<F: Fn() -> bool>(what: &str, timeout: Duration, f: F) {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if f() {
            return;
        }
        thread::sleep(Duration::from_millis(50));
    }
    panic!("timeout waiting for {}", what);
}

fn handshake(addr: &str, token: &str, client: &str, session: &str) -> Result<(Welcome, TcpStream), String> {
    let mut stream = TcpStream::connect(addr).map_err(|e| e.to_string())?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
    let nonce = match read_msg(&mut stream).map_err(|e| e.to_string())? {
        Message::Challenge(n) => n,
        other => return Err(format!("expected challenge, got {:?}", other)),
    };
    let hello = Message::Hello(Hello {
        version: PROTOCOL_VERSION,
        auth: auth_digest(&nonce, token.as_bytes()),
        client: client.into(),
        session: session.into(),
    });
    write_msg(&mut stream, &hello).map_err(|e| e.to_string())?;
    match read_msg(&mut stream).map_err(|e| e.to_string())? {
        Message::Welcome(w) => Ok((w, stream)),
        Message::Error(e) => Err(format!("error: {}", e)),
        other => Err(format!("unexpected {:?}", other)),
    }
}

fn next_frame(stream: &mut TcpStream) -> milkcloud::rle::Frame {
    loop {
        match read_msg(stream).expect("read frame message") {
            Message::Frame(f) => return f,
            Message::Ping(_) | Message::Pong(_) => continue,
            other => panic!("unexpected message while waiting for frame: {:?}", other),
        }
    }
}

fn send_key(stream: &mut TcpStream, code: u16) {
    for (down, flag) in [(true, 1u8), (false, 0u8)] {
        let _ = flag;
        let _ = down;
        let _ = ();
        break;
    }
    write_msg(stream, &Message::Key { code, down: true }).unwrap();
    write_msg(stream, &Message::Key { code, down: false }).unwrap();
}

#[test]
fn cloud_session_auth_input_and_resume() {
    let data = std::env::temp_dir().join(format!("milkos-cloud-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&data);
    let exe = env!("CARGO_BIN_EXE_milkserv");
    let mut child = Command::new(exe)
        .args([
            "--listen", "127.0.0.1:0",
            "--data-dir", data.to_str().unwrap(),
            "--token", "unit-test-token",
            "--width", "640",
            "--height", "480",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("spawn milkserv");
    let stdout = child.stdout.take().unwrap();
    let logs = Arc::new(Mutex::new(VecDeque::<String>::new()));
    let logs_reader = Arc::clone(&logs);
    thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let mut l = logs_reader.lock().unwrap();
            if l.len() > 500 {
                l.pop_front();
            }
            l.push_back(line);
        }
    });
    let _guard = ServerGuard { child };
    let has_log = |needle: &str| logs.lock().unwrap().iter().any(|l| l.contains(needle));
    wait_for("MILKSERV-LISTEN", Duration::from_secs(30), || has_log("MILKSERV-LISTEN"));
    let listen_line = logs
        .lock()
        .unwrap()
        .iter()
        .find(|l| l.contains("MILKSERV-LISTEN"))
        .cloned()
        .unwrap();
    let addr = listen_line.split_whitespace().nth(1).expect("listen address").to_string();

    // A wrong token must be rejected.
    let err = handshake(&addr, "wrong-token", "intruder", "").expect_err("wrong token must fail");
    assert!(err.contains("AUTH FAILED"), "unexpected error: {}", err);
    wait_for("auth=fail", Duration::from_secs(5), || has_log("auth=fail"));

    // First client gets a new session and a desktop frame.
    let (welcome, mut c1) = handshake(&addr, "unit-test-token", "test-client", "").expect("handshake");
    assert_eq!(welcome.width, 640);
    assert_eq!(welcome.height, 480);
    assert!(!welcome.resumed);
    assert!(!welcome.session.is_empty());
    let session = welcome.session.clone();
    let frame = next_frame(&mut c1);
    assert_eq!((frame.width, frame.height), (640, 480));
    let pixels = milkcloud::rle::decode_frame(&frame).expect("decode frame");
    assert_eq!(pixels.len(), 640 * 480);
    let first = pixels[0];
    assert!(pixels.iter().any(|p| *p != first), "desktop frame should not be blank");

    // Input forwarding: F3 opens Terminal on the server.
    send_key(&mut c1, 61);
    wait_for("MILKDESK-OPEN TERMINAL", Duration::from_secs(15), || has_log("MILKDESK-OPEN TERMINAL"));
    let _ = next_frame(&mut c1);
    drop(c1);

    // Reconnect with the saved session id: the desktop session is restored.
    thread::sleep(Duration::from_millis(300));
    let (welcome2, mut c2) = handshake(&addr, "unit-test-token", "test-client", &session).expect("reconnect");
    assert!(welcome2.resumed, "reconnect should resume the session");
    assert_eq!(welcome2.session, session);
    send_key(&mut c2, 62);
    wait_for("MILKDESK-OPEN CALCULATOR", Duration::from_secs(15), || has_log("MILKDESK-OPEN CALCULATOR"));
    write_msg(&mut c2, &Message::Ping(7)).unwrap();
    let pong = loop {
        match read_msg(&mut c2).unwrap() {
            Message::Pong(seq) => break seq,
            _ => continue,
        }
    };
    assert_eq!(pong, 7);
    drop(c2);

    // Cloud storage stays in the server data directory.
    let drive = data.join("drives/system.milkdrive");
    assert!(drive.exists(), "system drive missing in data dir");
    for sub in ["winenvs", "backups", "downloads", "logs"] {
        assert!(data.join(sub).is_dir(), "missing data subdirectory {}", sub);
    }
    let img = fs::read(&drive).unwrap();
    let info = milkdrive::info(&img).expect("MILKDRIVE header");
    assert_eq!(info.label, "MILKCLOUD");
    let rep = milkdrive::check(&img).expect("milkdrive check");
    assert!(rep.ok, "cloud drive fsck failed: {:?}", rep.errors);
    let _ = fs::remove_dir_all(&data);
}
