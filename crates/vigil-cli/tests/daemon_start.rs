//! One damaged reading must not take the whole console down with it.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use vigil_core::ForgeStore;

struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start(dir: &Path, port: u16) -> Daemon {
    let child = Command::new(env!("CARGO_BIN_EXE_vigil-cli"))
        .current_dir(dir)
        .args(["--db-path", "sled", "--incident-db", "vigil.db", "daemon"])
        .args(["--port", &port.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    Daemon(child)
}

fn get(port: u16, path: &str) -> Option<String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).ok()?;
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n"
    )
    .ok()?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer).ok()?;
    Some(answer)
}

/// The answer once the daemon listens, or None when it exits first.
fn wait_for(daemon: &mut Daemon, port: u16, path: &str) -> Option<String> {
    let deadline = Instant::now() + Duration::from_secs(60);
    while Instant::now() < deadline {
        if let Some(answer) = get(port, path) {
            return Some(answer);
        }
        if daemon.0.try_wait().unwrap().is_some() {
            return None;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    None
}

#[test]
fn the_daemon_still_serves_when_one_reading_is_damaged() {
    let dir = tempfile::tempdir().unwrap();
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();

    let mut daemon = start(dir.path(), port);
    let healthy = wait_for(&mut daemon, port, "/api/status").expect("a clean start");
    assert!(healthy.starts_with("HTTP/1.1 200"), "{healthy}");
    drop(daemon);

    // Flip one bit of one stored reading, as a bad disk block would.
    {
        let store = ForgeStore::new(dir.path().join("sled")).unwrap();
        let (key, value) = store.get_db().scan_prefix("data:").next().unwrap().unwrap();
        let mut bytes = value.to_vec();
        bytes[0] ^= 1;
        store.get_db().insert(key, bytes).unwrap();
        store.get_db().flush().unwrap();
    }

    let mut daemon = start(dir.path(), port);
    let incidents = wait_for(&mut daemon, port, "/api/incidents").expect("the daemon exited");
    assert!(incidents.starts_with("HTTP/1.1 200"), "{incidents}");
    // It serves, and it still says that the telemetry cannot be trusted.
    let status = get(port, "/api/status").unwrap();
    assert!(status.starts_with("HTTP/1.1 500"), "{status}");
    assert!(status.contains("telemetry_unreadable"), "{status}");
}
