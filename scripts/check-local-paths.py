#!/usr/bin/env python3
"""Scan tracked or staged repository files for hardcoded machine-local home paths.

Adapted cleanly from Forma reference `scripts/check_local_paths.py` as a pure-stdlib
dev hygiene check (never imported by runtime/browser builds).
"""
from __future__ import annotations

import argparse
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

PATTERNS = [
    ("macOS local user path", re.compile(r"/Users/[A-Za-z0-9._-]+/")),
    ("Windows local user path", re.compile(r"[A-Za-z]:\\Users\\[A-Za-z0-9._-]+\\")),
    ("Windows slash user path", re.compile(r"[A-Za-z]:/Users/[A-Za-z0-9._-]+/")),
    ("Linux home path", re.compile(r"/home/[A-Za-z0-9._-]+/")),
]

TEXT_EXTS = {
    ".rs", ".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs",
    ".py", ".json", ".toml", ".yaml", ".yml", ".md", ".html", ".css",
}


def list_files(staged: bool) -> list[Path]:
    cmd = (
        ["git", "diff", "--cached", "--name-only", "-z"]
        if staged
        else ["git", "ls-files", "-z"]
    )
    out = subprocess.check_output(cmd, cwd=ROOT)
    items = [p for p in out.decode("utf-8", errors="ignore").split("\0") if p]
    return [ROOT / p for p in items]


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--staged", action="store_true", help="Only scan staged files")
    args = ap.parse_args()

    findings: list[tuple[str, int, str, str]] = []
    for p in list_files(args.staged):
        if p.suffix.lower() not in TEXT_EXTS or not p.is_file():
            continue
        if p.name == "check-local-paths.py":
            continue
        try:
            text = p.read_text(encoding="utf-8", errors="ignore")
        except OSError:
            continue
        for lineno, line in enumerate(text.splitlines(), 1):
            for label, pat in PATTERNS:
                if pat.search(line):
                    rel = p.relative_to(ROOT).as_posix()
                    findings.append((rel, lineno, label, line.strip()[:120]))
                    break

    for rel, lineno, label, snippet in findings:
        print(f"[LOCAL_PATH] {rel}:{lineno} ({label}): {snippet}")
    print(f"Scanned tracked={not args.staged}: {len(findings)} finding(s).")
    return 1 if findings else 0


if __name__ == "__main__":
    sys.exit(main())
