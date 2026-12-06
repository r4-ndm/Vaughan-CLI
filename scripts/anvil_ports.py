#!/usr/bin/env python3
"""Anvil port discipline: every test anvil binds an OS-assigned port.

Fixed ports and "bind :0, read the port, drop it, pass it to anvil" both raced
under parallel `cargo test` (docs/audit-findings.md §10.2 #2). The second anvil
exits with `Address already in use`, but the test's readiness probe still passes
against the *other* test's chain, so the test silently runs on shared state.
`98ef7f22` moved every harness onto `test-support/anvil.rs::spawn_on_free_port`
(`--port 0`, port read back from anvil's `Listening on` line). This check makes
that a rule instead of a convention.

For every tracked `.rs` file except `test-support/anvil.rs` itself:

  1  each `Command::new(..anvil..)` is matched by a `spawn_on_free_port(` call
     in the same file (no anvil started by hand with `.spawn()`);
  2  a file that starts anvil passes no `--port` / `-p` argument (the helper
     adds `--port 0`; a second one would override it).

Rule 2 also covers the old "bind :0, read the port, drop it" race: a picked
port can only reach anvil through a `--port` argument. Binding a `TcpListener`
for other reasons (e.g. to get a closed port for a dead-RPC test) is fine.

No baseline: there are zero violations today, so any hit fails. The detector
checks itself against built-in fixtures on every run, so a regression in the
detector fails the gate instead of passing vacuously.

Usage: scripts/anvil_ports.py [--root DIR]
Exit 0 = clean, 1 = violation, 2 = tool error (never a silent pass).
"""

import argparse
import re
import subprocess
import sys
from pathlib import Path

HELPER = "test-support/anvil.rs"

ANVIL_CMD = re.compile(r"Command::new\(\s*[^)]*anvil[^)]*\)", re.IGNORECASE)
HELPER_CALL = re.compile(r"\bspawn_on_free_port\s*\(")
PORT_ARG = re.compile(r'"(--port\b[^"]*|-p)"')

SELF_TEST = [
    # (source, expected rule numbers)
    ('let (c, p) = anvil_support::spawn_on_free_port(Command::new("anvil"), t)?;', ""),
    ('let mut cmd = Command::new("anvil");\ncmd.args(["--chain-id", "369"]);\n'
     "let (c, p) = anvil_support::spawn_on_free_port(cmd, t)?;", ""),
    ('let c = Command::new("anvil").args(["--port", "8545"]).spawn()?;', "12"),
    ('let mut cmd = Command::new(\n    "anvil",\n);\ncmd.arg("-p").arg(port);\n'
     "spawn_on_free_port(cmd, t)?;", "2"),
    ('let l = TcpListener::bind("127.0.0.1:0")?;\nlet port = l.local_addr()?.port();\n'
     'drop(l);\nlet c = Command::new("anvil").arg(format!("--port={port}")).spawn()?;', "12"),
    ('let c = Command::new("anvil").arg(format!("--port {p}")).spawn()?;', "12"),
    ('let a = Command::new("anvil").spawn()?;\nlet b = Command::new("anvil");\n'
     "spawn_on_free_port(b, t)?;", "1"),
    # A closed port for a dead-RPC test, beside a correctly started anvil.
    ('let dead = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();\n'
     'spawn_on_free_port(Command::new("anvil"), t)?;', ""),
    # Not an anvil test: its own TcpListener and `-p` are none of our business.
    ('let l = TcpListener::bind("127.0.0.1:0")?;\nCommand::new("ssh").arg("-p");', ""),
]


def classify(text: str) -> str:
    starts = len(ANVIL_CMD.findall(text))
    if starts == 0:
        return ""
    rules = ""
    if starts > len(HELPER_CALL.findall(text)):
        rules += "1"
    if PORT_ARG.search(text):
        rules += "2"
    return rules


MESSAGES = {
    "1": "starts anvil without test-support/anvil.rs::spawn_on_free_port",
    "2": "passes --port/-p to anvil (the helper binds --port 0 itself)",
}


def self_test():
    bad = []
    for src, want in SELF_TEST:
        got = classify(src)
        if got != want:
            bad.append(f"expected {want or '-'!r} got {got or '-'!r}: {src!r}")
    if bad:
        for b in bad:
            print(f"anvil-ports: SELF-TEST FAILED: {b}", file=sys.stderr)
        sys.exit(2)


def tracked_rs(root: Path):
    try:
        out = subprocess.run(
            ["git", "ls-files", "*.rs"], cwd=root, capture_output=True, text=True, check=True
        ).stdout
    except (OSError, subprocess.CalledProcessError) as e:
        print(f"anvil-ports: git ls-files failed: {e}", file=sys.stderr)
        sys.exit(2)
    files = [f for f in out.split("\n") if f and f != HELPER]
    if not files:
        print("anvil-ports: no tracked .rs files found (wrong --root?)", file=sys.stderr)
        sys.exit(2)
    return files


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", default=".")
    a = ap.parse_args()
    root = Path(a.root).resolve()
    self_test()
    bad, scanned = [], 0
    for rel in tracked_rs(root):
        try:
            text = (root / rel).read_text(encoding="utf-8")
        except (OSError, UnicodeDecodeError) as e:
            print(f"anvil-ports: cannot read {rel}: {e}", file=sys.stderr)
            sys.exit(2)
        if ANVIL_CMD.search(text):
            scanned += 1
        for rule in classify(text):
            bad.append(f"{rel}: {MESSAGES[rule]}")
    if scanned == 0:
        # Every anvil suite vanishing at once is far likelier a broken regex.
        print("anvil-ports: found no file that starts anvil; detector is broken", file=sys.stderr)
        return 2
    for b in bad:
        print(f"  FAIL  {b}")
    print(f"anvil-ports: {scanned} file(s) start anvil, {len(bad)} violation(s)")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
