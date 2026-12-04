#!/usr/bin/env python3
"""Build and run the original terminal flythrough scenes."""

import hashlib
import json
import math
import os
from pathlib import Path
import platform
import shlex
import subprocess
import sys
import tempfile

from prepare import CACHE, ROOT


SOURCE = ROOT / "examples" / "terminal-flythrough"
MODES = {f"{scene}-{redraw}": (scene, redraw)
         for scene in ("station", "circuit") for redraw in ("full", "delta")}
SOURCE_FILES = ("flythrough.c", "scenes.c", "scenes.h")
FLAGS = ("-std=c11", "-O3", "-Wall", "-Wextra", "-Wpedantic")


def build():
    compiler = shlex.split(os.environ.get("CC", "cc"))
    if not compiler:
        raise ValueError("CC must name a C compiler")
    digest = hashlib.sha256(repr((compiler, FLAGS, platform.platform())).encode())
    for name in SOURCE_FILES:
        digest.update((SOURCE / name).read_bytes())
    destination = CACHE / "flythrough" / digest.hexdigest()[:16]
    destination.mkdir(parents=True, exist_ok=True)
    binary = destination / "flythrough"
    if not binary.is_file():
        with tempfile.TemporaryDirectory(dir=destination) as scratch:
            pending = Path(scratch) / "flythrough"
            subprocess.run([*compiler, *FLAGS, SOURCE / "flythrough.c", SOURCE / "scenes.c",
                            "-lm", "-o", pending], check=True)
            pending.replace(binary)
    return binary


def source_metrics(path, start, stop):
    records = [json.loads(line) for line in path.read_text().splitlines()]
    if any(not (0 <= item["started"] <= item["finished"] and item["bytes"] >= 0 and
                item["render_ms"] >= 0 and item["encode_ms"] >= 0)
           for item in records) or any(b["slot"] <= a["slot"] or b["started"] < a["finished"]
                                     for a, b in zip(records, records[1:])):
        raise RuntimeError("invalid flythrough source timing")
    measured = [item for item in records if start <= item["started"] < stop]
    if not measured:
        raise RuntimeError("no flythrough source timing in the measurement window")

    def p95(values):
        return sorted(values)[math.ceil(len(values) * .95) - 1]

    return {
        "generated_frames": len(measured),
        "encoded_frames": sum(item["bytes"] > 0 for item in measured),
        "skipped_source_slots": measured[-1]["slot"] - measured[0]["slot"] + 1 - len(measured),
        "render_p95_ms": p95([item["render_ms"] for item in measured]),
        "encode_p95_ms": p95([item["encode_ms"] for item in measured]),
        "write_p95_ms": p95([1000 * (item["finished"] - item["started"]) for item in measured]),
    }


if __name__ == "__main__":
    try:
        binary = build()
        os.execv(binary, [str(binary), *sys.argv[1:]])
    except (OSError, subprocess.SubprocessError, ValueError) as error:
        print(f"Flythrough: {error}", file=sys.stderr)
        raise SystemExit(1)
