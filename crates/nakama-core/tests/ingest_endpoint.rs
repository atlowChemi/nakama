//! PRD 03 AC-1: the ingest server's socket is its only endpoint, with no TCP port.
//!
//! In a test binary of its own, because it spawns `lsof`. While any thread spawns a process, the
//! child briefly holds a copy of every open file until its close-on-exec files are closed, so a
//! server in another test that releases its single-instance lock at that moment would still look
//! locked for a few microseconds.

#![cfg(target_os = "macos")]

mod common;

use tempfile::TempDir;

use common::{config, event, line, send, start};

// AC-1: the server opens no TCP port; the socket is its only endpoint.
#[test]
fn server_listens_on_no_tcp_port() {
    let dir = TempDir::new().unwrap();
    let server = start(&config(dir.path()));
    send(&server.socket, &line(event("s1", "e1", 1)));
    let output = std::process::Command::new("lsof")
        .args(["-a", "-n", "-P", "-iTCP", "-sTCP:LISTEN", "-p"])
        .arg(std::process::id().to_string())
        .output()
        .expect("run lsof");
    server.stop();
    assert!(
        output.stdout.is_empty(),
        "the test process listens on TCP:\n{}",
        String::from_utf8_lossy(&output.stdout)
    );
}
