#!/usr/bin/env python3
"""Wallet-mutex discipline ratchet: keep RPC and signing off the wallet lock.

`vaughan-tui/src/app.rs`'s `spawn_job` states the rule this enforces:

    Never hold the wallet mutex across RPC / signing awaits — that freezes the
    TUI on `[busy]` / `(busy)`.

It was prose, and six jobs violated it without anything noticing. This turns it
into a check. Existing violations are frozen in scripts/lock-budget.txt; a new
one fails the gate. Same shape as scripts/size_budget.py: the baseline may
shrink, never grow.

Two violation shapes, because they read differently and only one is lintable:

  A  a guard is bound (`let w = wallet.lock()...`) and is still in scope at a
     `block_on` call. Clippy cannot see this one — `block_on` is not `.await`.

  B  the lock is taken *inside* an `async` block that then `.await`s. This is
     what `clippy::await_holding_lock` catches, so these carry an explicit
     `#[allow(...)]` and are visible in review.

  C  the guard is a *temporary* (never bound by `let g = wallet.lock()..;`), and
     its statement reaches a `block_on`. A temporary lives to the end of its
     statement, and a `match`/`if let` is one statement, so both of these hold
     the lock across the RPC even though no guard variable exists:
         handle.block_on(wallet.lock().unwrap().estimate_fee(tx))
         match wallet.lock().unwrap().snapshot() { Ok(s) => handle.block_on(..), .. }
     (edition 2021 semantics; `let s = wallet.lock().unwrap().snapshot();` is
     fine — that temporary dies at the `;`).

The detector checks itself against built-in fixtures on every run (SELF_TEST),
so a regression in the detector fails the gate instead of passing vacuously.

Scope is deliberately the *wallet* mutex (a `.lock()` whose receiver mentions
`wallet`), not every mutex: the invariant is about wallet contention freezing
the UI, and widening it would drown the signal in unrelated locks.

Usage: scripts/lock_discipline.py [--update] [--root DIR]
Exit 0 = within budget, 1 = violation, 2 = tool error (never a silent pass).
"""
import argparse
import re
import subprocess
import sys
from pathlib import Path

BASELINE = "scripts/lock-budget.txt"
FN_SIG = re.compile(
    r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:const\s+)?(?:async\s+)?(?:unsafe\s+)?fn\s+(\w+)"
)
# `let <name> = <something mentioning wallet>.lock()`
GUARD = re.compile(r"\blet\s+(?:mut\s+)?\w+\s*=\s*[^;]*\bwallet\b[^;]*\.\s*lock\s*\(")
BLOCK_ON = re.compile(r"\bblock_on\s*\(")
ASYNC_BLOCK = re.compile(r"\bblock_on\s*\(\s*async\s*(?:move\s*)?\{")


def tracked_rs(root: Path):
    out = subprocess.run(
        ["git", "ls-files", "*.rs"], cwd=root, capture_output=True, text=True
    )
    if out.returncode != 0 or not out.stdout.strip():
        print("lock-discipline: git ls-files failed or returned nothing", file=sys.stderr)
        sys.exit(2)
    return [
        p for p in out.stdout.split("\n") if p and "/src/" in p and "/tests/" not in p
    ]


def functions(lines):
    """Yield (name, start, end_exclusive) for each brace-matched fn."""
    i = 0
    while i < len(lines):
        m = FN_SIG.match(lines[i])
        if not m:
            i += 1
            continue
        depth, started, j = 0, False, i
        while j < len(lines):
            depth += lines[j].count("{") - lines[j].count("}")
            if "{" in lines[j]:
                started = True
            if started and depth <= 0:
                break
            if not started and lines[j].rstrip().endswith(";"):
                break  # trait method declaration, no body
            j += 1
        if started:
            yield m.group(1), i, j + 1
            i = j + 1
        else:
            i += 1


def shape_a(body):
    """Guard bound, then block_on reached while its enclosing scope is open."""
    depth, guard_depth = 0, None
    for raw in body:
        s = raw.strip()
        before = depth
        depth += s.count("{") - s.count("}")
        if GUARD.search(s) and _binds_guard(s):
            guard_depth = before
        elif guard_depth is not None and before < guard_depth:
            guard_depth = None
        if guard_depth is not None and BLOCK_ON.search(s):
            return True
    return False


def shape_b(body):
    """Lock taken inside a block_on(async { .. }) that also awaits."""
    joined = " ".join(l.strip() for l in body)
    for m in ASYNC_BLOCK.finditer(joined):
        seg, depth, i = joined[m.end():], 1, 0
        while i < len(seg) and depth > 0:
            if seg[i] == "{":
                depth += 1
            elif seg[i] == "}":
                depth -= 1
            i += 1
        inner = seg[:i]
        if GUARD.search(inner) and ".await" in inner:
            return True
    return False


LOCK_CALL = re.compile(r"\.\s*lock\s*\(")
GUARD_TAIL_OK = {"unwrap", "expect", "unwrap_or_else", "map_err"}
OPEN, CLOSE = "([{", ")]}"


def _strip_line_comments(text):
    return "\n".join(re.sub(r"//.*$", "", l) for l in text.split("\n"))


def _match_paren(text, i):
    """Index just past the bracket that closes the one opening at text[i]."""
    depth = 0
    while i < len(text):
        if text[i] in OPEN:
            depth += 1
        elif text[i] in CLOSE:
            depth -= 1
            if depth == 0:
                return i + 1
        i += 1
    return len(text)


def _statement(text, pos):
    """[start, end) of the innermost statement containing pos."""
    i, depth = pos - 1, 0
    while i >= 0:
        c = text[i]
        if c in ")]":
            depth += 1
        elif c in "([":
            depth = max(depth - 1, 0)  # leaving an enclosing call: keep going out
        elif c == "}":
            if depth == 0:
                break
            depth += 1
        elif c == "{":
            if depth == 0:
                break
            depth -= 1
        elif c == ";" and depth == 0:
            break
        i -= 1
    start = i + 1
    i, depth = pos, 0
    while i < len(text):
        c = text[i]
        if c in OPEN:
            depth += 1
        elif c in CLOSE:
            depth -= 1
            if depth < 0:
                break  # enclosing block closed: statement was its tail expression
        elif c == ";" and depth == 0:
            break
        i += 1
    return start, i


def _is_named_guard(stmt, lock_end):
    """`let g = <..wallet..>.lock(..)[.unwrap()|.expect(..)|..|?]*` — a bound guard."""
    if not re.match(r"\s*let\s+(?:mut\s+)?\w+\s*(?::[^=]+)?=", stmt):
        return False
    rest = stmt[lock_end:]
    while True:
        rest = rest.lstrip()
        if not rest:
            return True
        if rest[0] == "?":
            rest = rest[1:]
            continue
        m = re.match(r"\.\s*(\w+)\s*\(", rest)
        if not m or m.group(1) not in GUARD_TAIL_OK:
            return False
        rest = rest[_match_paren(rest, m.end() - 1):]


def _binds_guard(line):
    """True unless `line` is `let x = <..wallet..>.lock()..<more calls>;` — there the
    guard is a temporary that dies at the `;` and only `x` (no guard) survives."""
    m = LOCK_CALL.search(line)
    let = re.search(r"\blet\s", line)
    if not m or not let:
        return True  # can't tell on one line: stay conservative
    lock_end = _match_paren(line, m.end() - 1)
    semi = line.find(";", lock_end)
    stmt = line[let.start() : semi if semi != -1 else len(line)]
    return _is_named_guard(stmt, lock_end - let.start())


def shape_c(body):
    """A temporary wallet guard whose statement reaches block_on."""
    text = _strip_line_comments("\n".join(body))
    for m in LOCK_CALL.finditer(text):
        start, end = _statement(text, m.start())
        stmt = text[start:end]
        rel = m.start() - start
        if not re.search(r"\bwallet\b", stmt[:rel]):
            continue  # some other mutex
        lock_end = rel + (_match_paren(text, m.end() - 1) - m.start())
        if _is_named_guard(stmt, lock_end):
            continue  # shapes A/B track bound guards
        if BLOCK_ON.search(stmt):
            return True
    return False


def classify(body):
    return (
        ("A" if shape_a(body) else "")
        + ("B" if shape_b(body) else "")
        + ("C" if shape_c(body) else "")
    )


# (fixture, expected shapes). Run on every invocation: the gate is only as good
# as the detector, so the detector is tested where the gate runs.
SELF_TEST = [
    # A: bound guard still in scope at block_on.
    ("""fn f() {
    let w = wallet.lock().unwrap();
    handle.block_on(w.fee(tx))
}""", "A"),
    # C: temporary guard as block_on's argument.
    ("""fn f() {
    handle.block_on(wallet.lock().unwrap().fee(tx))
}""", "C"),
    ("""fn f() {
    let fee = handle.block_on(
        wallet.lock().unwrap_or_else(|e| e.into_inner()).fee(tx),
    );
}""", "C"),
    # C: temporary in a match / if-let scrutinee lives through the arms.
    ("""fn f() {
    match wallet.lock().unwrap().snap() {
        Ok(s) => handle.block_on(s.go()),
        Err(e) => Err(e),
    }
}""", "C"),
    ("""fn f() {
    if let Ok(s) = wallet.lock().unwrap().snap() {
        handle.block_on(s.go());
    }
}""", "C"),
    # Clean: the temporary dies at the `;`, only the snapshot survives.
    ("""fn f() {
    let s = wallet.lock().unwrap().snap();
    handle.block_on(s.go())
}""", ""),
    # Clean: the repo's standard snapshot pattern.
    ("""fn f() {
    let s = {
        let w = wallet.lock().unwrap_or_else(|e| e.into_inner());
        w.snap()
    };
    handle.block_on(s.go())
}""", ""),
    # B: lock inside an async block that awaits.
    ("""fn f() {
    handle.block_on(async {
        let mut w = wallet.lock().unwrap();
        w.go().await
    })
}""", "B"),
    # Clean: not the wallet mutex; and a commented-out violation.
    ("""fn f() {
    handle.block_on(other.lock().unwrap().go())
}""", ""),
    ("""fn f() {
    // handle.block_on(wallet.lock().unwrap().go())
    x()
}""", ""),
]


def self_test():
    bad = []
    for src, want in SELF_TEST:
        lines = src.split("\n")
        got = "".join(classify(lines[s:e]) for _, s, e in functions(lines))
        if got != want:
            bad.append(f"expected {want or '-'!r} got {got or '-'!r}: {src}")
    if bad:
        for b in bad:
            print(f"lock-discipline: SELF-TEST FAILED: {b}", file=sys.stderr)
        sys.exit(2)


def measure(root: Path):
    found = {}
    for rel in tracked_rs(root):
        try:
            text = (root / rel).read_text(encoding="utf-8")
        except (OSError, UnicodeDecodeError) as e:
            print(f"lock-discipline: cannot read {rel}: {e}", file=sys.stderr)
            sys.exit(2)
        lines = text.split("\n")
        for name, start, end in functions(lines):
            body = lines[start:end]
            shapes = classify(body)
            if shapes:
                found[f"{rel}::{name}"] = shapes
    return found


def read_baseline(root: Path):
    path = root / BASELINE
    if not path.exists():
        print(f"lock-discipline: baseline {BASELINE} missing (run --update)", file=sys.stderr)
        sys.exit(2)
    out = {}
    for raw in path.read_text().split("\n"):
        s = raw.strip()
        if not s or s.startswith("#"):
            continue
        parts = s.split(None, 1)
        if len(parts) != 2 or not set(parts[0]) <= {"A", "B", "C"}:
            print(f"lock-discipline: malformed baseline line: {raw!r}", file=sys.stderr)
            sys.exit(2)
        out[parts[1]] = parts[0]
    return out


def write_baseline(root: Path, found):
    head = (
        "# Wallet-mutex discipline baseline (see scripts/lock_discipline.py).\n"
        "# Existing violations only: entries may be REMOVED, never added without a\n"
        "# reason in the PR. `A` = guard held across block_on; `B` = lock taken inside\n"
        "# an async block that awaits (clippy::await_holding_lock); `C` = temporary\n"
        "# guard whose statement (incl. a whole match / if let) reaches block_on.\n"
        "# The rule being frozen here is stated in vaughan-tui/src/app.rs's spawn_job:\n"
        "# never hold the wallet mutex across RPC / signing awaits.\n"
    )
    body = "".join(f"{s} {k}\n" for k, s in sorted(found.items()))
    (root / BASELINE).write_text(head + body)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--update", action="store_true")
    ap.add_argument("--root", default=".")
    a = ap.parse_args()
    root = Path(a.root).resolve()
    self_test()
    found = measure(root)
    if a.update:
        write_baseline(root, found)
        print(f"lock-discipline: baseline written ({len(found)} held-lock site(s))")
        return 0
    base = read_baseline(root)
    bad, notes = [], []
    for k, shapes in sorted(found.items()):
        if k not in base:
            bad.append(
                f"NEW held-lock site (shape {shapes}): {k}; snapshot what you need "
                f"and drop the guard before the await"
            )
        elif shapes != base[k]:
            bad.append(f"CHANGED shape: {k} {base[k]} -> {shapes}; re-check it by hand")
    for k in sorted(set(base) - set(found)):
        notes.append(f"fixed: {k} no longer holds the lock (run --update to drop it)")
    for n in notes:
        print(f"  ..    {n}")
    for b in bad:
        print(f"  FAIL  {b}")
    print(f"lock-discipline: {len(found)} held-lock site(s), {len(bad)} violation(s)")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
