#!/usr/bin/env python3
"""Lossless ("normal" mode) size proxy over bench/fixtures.

For each fixture prints tokens (cl100k_base via tiktoken) for:
  raw        the fixture as captured
  current    `squeez filter <hint>` output today (default config, no intensity
             scaling; includes the one-line `# squeez` header that filter mode
             prints)
  normal     a lossless proxy: strip ANSI and CR, rstrip lines, and collapse a
             run of >=3 identical consecutive lines to `line  [×N]` only when
             the tag is cheaper than the run
  +spaces    normal, plus runs of 2+ spaces collapsed to one (column-aligned
             tables; lossless only when no column is empty)

Usage: python3 bench/normal_proxy.py   (needs tiktoken and target/debug/squeez)
"""
import os
import re
import subprocess
import sys

import tiktoken

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
FIX = os.path.join(ROOT, "bench", "fixtures")
SQ = os.path.join(ROOT, "target", "debug", "squeez")
ENC = tiktoken.get_encoding("cl100k_base")
ANSI = re.compile(r"\x1b\[[0-9;?]*[A-Za-z]")
SPACES = re.compile(r" {2,}")
HINTS = {
    "pip_install.txt": "pip install",
    "bundle_install.txt": "bundle install",
    "systemctl_status.txt": "systemctl status",
    "rsync_transfer.txt": "rsync -av src/ dst/",
    "shellcheck_findings.txt": "shellcheck deploy.sh",
    "mypy_errors.txt": "mypy src/",
}


def tok(s):
    return len(ENC.encode(s))


def normal(text):
    out = []

    def emit(line, n):
        if line is None:
            return
        if n >= 3 and line.strip():
            marker = f"{line}  [×{n}]"
            if tok(marker) < tok("\n".join([line] * n)):
                out.append(marker)
                return
        out.extend([line] * n)

    prev, n = None, 0
    for raw in text.replace("\r", "").split("\n"):
        line = ANSI.sub("", raw).rstrip()
        if line == prev:
            n += 1
            continue
        emit(prev, n)
        prev, n = line, 1
    emit(prev, n)
    return "\n".join(out)


def main():
    if not os.path.exists(SQ):
        sys.exit("build first: cargo build (target/debug/squeez missing)")
    for name in sorted(os.listdir(FIX)):
        if name.startswith("mdcompress"):
            continue
        text = open(os.path.join(FIX, name), errors="replace").read()
        hint = HINTS.get(name, name.split("_")[0])
        raw = tok(text)
        cur = subprocess.run([SQ, "filter", hint], input=text, capture_output=True, text=True).stdout
        norm = normal(text)
        spaced = "\n".join(SPACES.sub(" ", l) for l in norm.split("\n"))

        def pct(t):
            return 100 - t * 100 // max(raw, 1)

        print(
            f"{name:28s} raw={raw:6d} current={tok(cur):6d} ({pct(tok(cur)):3d}%) "
            f"normal={tok(norm):6d} ({pct(tok(norm)):3d}%) "
            f"+spaces={tok(spaced):6d} ({pct(tok(spaced)):3d}%)"
        )


if __name__ == "__main__":
    main()
