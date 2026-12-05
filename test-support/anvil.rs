//! Start `anvil` on a port the OS assigns, for integration tests in any crate.
//!
//! Shared by `#[path = ".../test-support/anvil.rs"] mod anvil_support;`, so there is
//! one copy, no extra crate, and no new dependency (std only).
//!
//! Why not pick the port first? Both old patterns raced:
//! - "bind `127.0.0.1:0`, read the port, drop the listener, pass it to anvil" leaves
//!   a window where a parallel test is handed the same port. The second anvil exits
//!   with `Address already in use`, but that test's readiness probe still succeeds,
//!   against the *other* test's chain, so it silently runs on shared state.
//! - Hardcoded ports collide with anything else on the machine (a developer's own
//!   anvil, a second `cargo test` in another checkout).
//!
//! `--port 0` makes anvil bind a free port itself, atomically, and the port is read
//! back from its `Listening on 127.0.0.1:<port>` line, which anvil prints only once
//! the socket is bound. Requires the pinned anvil v1.2.1 (`scripts/audit.sh`).

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

/// Spawn `cmd` (an `anvil` invocation **without** `--port`/`-p` or `--silent`) on an
/// OS-assigned port. Returns the running child and its port.
///
/// `timeout` bounds the wait for the port line; forks need longer than a local node.
/// On timeout or early exit the child is killed and reaped, and the error says why.
pub fn spawn_on_free_port(mut cmd: Command, timeout: Duration) -> Result<(Child, u16), String> {
    cmd.args(["--port", "0"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to spawn anvil (is foundry on PATH?): {e}"))?;
    let stdout = child.stdout.take().expect("anvil stdout is piped");
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut tx = Some(tx);
        let mut reader = BufReader::new(stdout);
        let mut line = Vec::new();
        // Keep draining after the port is found: without `--silent` anvil logs every
        // request to stdout, and a full pipe would block it mid-test.
        while matches!(reader.read_until(b'\n', &mut line), Ok(n) if n > 0) {
            if let Some(port) = listening_port(&line) {
                if let Some(tx) = tx.take() {
                    let _ = tx.send(port);
                }
            }
            line.clear();
        }
    });
    match rx.recv_timeout(timeout) {
        Ok(port) => Ok((child, port)),
        Err(e) => {
            let _ = child.kill();
            let status = child.wait();
            Err(format!(
                "anvil never reported a listening port ({e}); exit status: {status:?}"
            ))
        }
    }
}

/// Port from anvil's `Listening on 127.0.0.1:<port>` banner line, if this is it.
fn listening_port(line: &[u8]) -> Option<u16> {
    let line = std::str::from_utf8(line).ok()?.trim();
    line.strip_prefix("Listening on ")?
        .rsplit(':')
        .next()?
        .parse()
        .ok()
}
