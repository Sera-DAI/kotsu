"""Kotsu's checker, in two levels.

    python tools/check.py --quick   format, lint and the tests of rules and storage
    python tools/check.py           everything

Run it before every commit; the full one before every PR. A full run that passes on a clean,
committed HEAD stamps it for the push gate (`tools/pre_push_gate.py`).
Needs Rust (rustup) and Python with `ruff` and `pytest`.
"""

from __future__ import annotations

import argparse
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def _step(name: str, command: list[str]) -> bool:
    start = time.perf_counter()
    try:
        code = subprocess.run(command, cwd=ROOT).returncode
    except FileNotFoundError:
        print(f"{command[0]} is not installed")
        code = 1
    duration = time.perf_counter() - start
    state = "ok" if code == 0 else "FAILED"
    print(f"--> {name}: {state} ({duration:.1f} s)\n", flush=True)
    return code == 0


def _stamp_head(root: Path = ROOT, expected_head: str = "") -> bool:
    """Records that the full check passed on the current, committed HEAD (read by the push gate)."""

    def git(*args: str) -> str | None:
        done = subprocess.run(["git", *args], cwd=root, capture_output=True, text=True)
        return done.stdout.strip() if done.returncode == 0 else None

    head = git("rev-parse", "HEAD")
    stamp = git("rev-parse", "--git-path", "verify-stamp")
    if not head or not stamp:
        return False  # not a git checkout
    if expected_head and head != expected_head:
        print("not stamped: HEAD moved while the checks were running")
        return False
    status = git("status", "--porcelain")
    if status is None:
        print("not stamped: git status failed")
        return False
    if status:
        print("not stamped: the working tree has uncommitted changes")
        return False
    (root / stamp).write_text(head)
    return True


def _head(root: Path = ROOT) -> str:
    done = subprocess.run(["git", "rev-parse", "HEAD"], cwd=root, capture_output=True, text=True)
    return done.stdout.strip() if done.returncode == 0 else ""


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--quick", action="store_true", help="only the fast tests")
    args = parser.parse_args(argv)

    py = sys.executable
    head = _head()
    rust = ["--manifest-path", "rust/Cargo.toml"]
    tests = ["-p", "kotsu-domain", "-p", "kotsu-storage"] if args.quick else ["--workspace"]
    steps = [
        ("ruff (lint)", [py, "-m", "ruff", "check", "."]),
        ("ruff (format)", [py, "-m", "ruff", "format", "--check", "."]),
        ("tests", [py, "-m", "pytest"]),
        ("rust (format)", ["cargo", "fmt", *rust, "--all", "--check"]),
        (
            "rust (lint)",
            ["cargo", "clippy", *rust, "--locked", "--all-targets", "--", "-D", "warnings"],
        ),
        ("rust (tests)", ["cargo", "test", *rust, "--locked", "--quiet", *tests]),
    ]
    failures = [name for name, command in steps if not _step(name, command)]
    level = "quick" if args.quick else "full"
    if failures:
        print(f"Checker ({level}): FAILED in {', '.join(failures)}")
        return 1
    print(f"Checker ({level}): all ok")
    if not args.quick and head:
        _stamp_head(expected_head=head)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
