#!/usr/bin/env python3
"""Run playable terminal rendering workloads in a separate production R-Term window."""

import argparse
import bisect
from collections import Counter
from contextlib import contextmanager
from datetime import datetime
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import plistlib
import select
import shlex
import signal
import subprocess
import sys
import tempfile
import time

from prepare import CACHE, ROOT, SOURCES, prepare
from flythrough import MODES as FLYTHROUGH_MODES, build as build_flythrough
from session import ARCADE_GAMES, LANTERN_MODES
from sequence_slots import analyze_sequence_slots


STRICT_FPS = 120
# 8.34 ms is 8.333... ms rounded upward to 0.01 ms. The independent per-second
# 120-update requirement remains exact, so this only accommodates timestamps.
STRICT_P95_MS = 8.34


def web_assets_digest(app):
    root = app / "Contents/Resources/web/dist"
    if not (root / "index.html").is_file():
        return None
    digest = hashlib.sha256()
    for asset in sorted(path for path in root.rglob("*") if path.is_file()):
        digest.update(asset.relative_to(root).as_posix().encode() + b"\0")
        digest.update(hashlib.sha256(asset.read_bytes()).digest())
    return digest.hexdigest()


def app_kind(app):
    info = plistlib.loads((app / "Contents/Info.plist").read_bytes())
    if (app / "Contents/Resources/web/dist/index.html").is_file():
        return "web"
    if info.get("CFBundleExecutable") == "rterm":
        return "native"
    raise RuntimeError("app is neither the native rterm bundle nor a packaged WebKit bundle")


def built_app():
    candidates = [ROOT / "target/release/bundle/macos/R-Term.app",
                  *(ROOT / "target").glob("*/release/bundle/macos/R-Term.app")]
    return max((p for p in candidates if p.is_dir()), key=lambda p: p.stat().st_mtime, default=None)


@contextmanager
def native_helper(command, log, *, env=None):
    process = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log, text=True, env=env)
    try:
        if not select.select([process.stdout], [], [], 20)[0]:
            raise RuntimeError(f"native helper timed out, see {log.name}")
        ready = process.stdout.readline().split()
        if not ready:
            raise RuntimeError(f"native helper failed to start, see {log.name}")
        yield process, list(map(int, ready))
    finally:
        process.stdin.close()
        try:
            process.wait(timeout=12)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()
            raise RuntimeError(f"native helper shutdown timed out, see {log.name}")
    if process.returncode:
        raise RuntimeError(f"native helper exited with {process.returncode}, see {log.name}")


def capture_still(window, path):
    try:
        subprocess.run(["/usr/sbin/screencapture", "-x", "-o", f"-l{window}", path],
                       check=True, timeout=8)
    except subprocess.TimeoutExpired:
        # Some macOS releases finish writing a static window before the utility exits.
        # The path is new for each run. Only accept a completed PNG.
        png = path.read_bytes() if path.is_file() else b""
        if not (png.startswith(b"\x89PNG\r\n\x1a\n") and
                png.endswith(b"\0\0\0\0IEND\xaeB\x60\x82")):
            raise


def wait_for_trials(scratch, output, rounds, seconds, window, helpers, workloads):
    deadline = time.monotonic() + 30 + rounds * len(workloads) * (seconds + 10)
    done = scratch / "done.json"
    log_path = output / "trials.jsonl"
    shown = 0
    captures = [*workloads, "lantern-features"] if "lantern-delta" in workloads else workloads
    shell_pid = None
    while True:
        for name in captures:
            request = scratch / f"{name}.capture"
            if request.is_file():
                capture_still(window, output / f"{name}.png")
                request.unlink()
        if log_path.is_file():
            for line in log_path.read_text().splitlines(keepends=True)[shown:]:
                if line.endswith("\n"):
                    row = json.loads(line)
                    print(f"Round {row['round']}/{rounds} {row['game']}: "
                          f"{row['bytes']:,} bytes, {row['keys']} keys", flush=True)
                    shown += 1
        if done.is_file():
            outcome = json.loads(done.read_text())
            if not outcome["ok"]:
                raise RuntimeError(outcome["traceback"])
            return
        if shell_pid is None:
            lock = scratch / "session.lock"
            if lock.exists() and (pid := lock.read_text().strip()).isdigit():
                shell_pid = int(pid)
        if shell_pid is not None:
            try:
                os.kill(shell_pid, 0)
            except ProcessLookupError:
                # Check again in case the shell published its result and exited
                # between the done-file check and the process check.
                if done.is_file():
                    continue
                raise RuntimeError(f"benchmark PTY exited without a trial result, see {output}") from None
        if any(p.poll() is not None for p in helpers) or time.monotonic() > deadline:
            raise RuntimeError(f"benchmark window/capture exited or timed out, see {output}")
        time.sleep(0.1)


def clock_offset():
    samples = []
    for _ in range(8):
        before = time.monotonic_ns()
        wall = time.time_ns()
        after = time.monotonic_ns()
        samples.append((after - before, wall - (before + after) // 2))
    return min(samples)[1]


def measure(app, tools, output, rounds, seconds, capture_hz, raycaster_fps, render_probes, workloads, lantern_fps,
            kind, raf_probes, capture_scale, capture_source, *, flythrough=None, native_max_fps=None,
            frame_trace=False, sequence_clock=None):
    info = plistlib.loads((app / "Contents/Info.plist").read_bytes())
    binary = app / "Contents/MacOS" / info["CFBundleExecutable"]
    digest = hashlib.sha256(binary.read_bytes()).hexdigest()
    with tempfile.TemporaryDirectory(prefix="rterm-game-bench-") as directory:
        scratch = Path(directory)
        config_path = scratch / "config.json"
        config_path.write_text(json.dumps({"scratch": directory, "output": str(output), "tools": str(tools),
                                           "rounds": rounds, "seconds": seconds,
                                           "raycaster_fps": raycaster_fps, "render_probes": render_probes,
                                           "workloads": workloads, "lantern_fps": lantern_fps,
                                           "sequence_clock": sequence_clock,
                                           "app_kind": kind, "raf_probes": raf_probes, "flythrough": flythrough}))
        shell = scratch / "game-bench"
        session = Path(__file__).resolve().with_name("session.py")
        shell.write_text(f"#!/bin/sh\nexec {shlex.quote(sys.executable)} {shlex.quote(str(session))}\n")
        shell.chmod(0o700)
        launch_args = [tools / "capture", "--launch", app, shell, config_path]
        if native_max_fps is not None:
            native_config = scratch / "native-render.lua"
            native_config.write_text(f"return {{ max_fps = {native_max_fps} }}\n")
            launch_args.append(native_config)
        launch_env = None
        if frame_trace:
            trace_path = output / "native-frame-trace.csv"
            launch_env = dict(os.environ, RTERM_SEQUENCE_TRACE=str(trace_path))
            trace_clock_start = clock_offset()
        with (output / "app.log").open("w") as log:
            # LaunchServices gives the new app its own responsible PID for WebKit CPU attribution.
            with native_helper(launch_args, log, env=launch_env) as (launcher, pids):
                app_pid, = pids
                capture_args = [tools / "capture", str(app_pid), output / "frames.csv", str(capture_hz),
                                capture_scale, capture_source]
                if workloads == ["sequence"]:
                    capture_args.append("sequence")
                with native_helper(capture_args, log) as (capture, display):
                    window, width, height = display
                    pending = scratch / "display.tmp"
                    pending.write_text(json.dumps(dict(id=window, width=width, height=height, app_pid=app_pid)))
                    pending.replace(scratch / "display.json")
                    wait_for_trials(scratch, output, rounds, seconds, window, (launcher, capture), workloads)
        if frame_trace:
            if not trace_path.is_file() or trace_path.stat().st_size == 0:
                raise RuntimeError("native sequence trace missing; build with --features native-frame-trace")
            (output / "native-frame-clock.json").write_text(json.dumps({
                "unix_minus_monotonic_start_ns": trace_clock_start,
                "unix_minus_monotonic_stop_ns": clock_offset(),
            }) + "\n")
    if hashlib.sha256(binary.read_bytes()).hexdigest() != digest:
        raise RuntimeError("the benchmark executable changed during capture")
    return digest


def percentile95(values):
    return sorted(values)[math.ceil(0.95 * len(values)) - 1]


def foreground_status(samples, times, start, stop):
    first = bisect.bisect_right(times, start) - 1
    if first < 0 or times[-1] < stop:
        return "unverified"
    end = bisect.bisect_left(times, stop)
    if any(not sample["target_active"] for sample in samples[first:end]):
        return "interrupted"
    return "continuous"


def summarize(output, metadata):
    trials = [json.loads(line) for line in (output / "trials.jsonl").read_text().splitlines()]
    capture_path = output / "capture-info.json"
    capture_info = json.loads(capture_path.read_text()) if capture_path.is_file() else None
    foreground_path = output / "foreground.json"
    foreground = json.loads(foreground_path.read_text()) if foreground_path.is_file() else []
    foreground_times = [sample["time"] for sample in foreground]
    if (any(not math.isfinite(t) for t in foreground_times) or
            any(a > b for a, b in zip(foreground_times, foreground_times[1:])) or
            any(type(sample["target_active"]) is not bool for sample in foreground)):
        raise RuntimeError("invalid foreground timeline")
    frames = []
    for line in (output / "frames.csv").read_text().splitlines():
        values = line.split(",")
        if len(values) == 2:
            timestamp, changed = values
            frames.append({"time": float(timestamp), "changed": bool(int(changed)), "status": "complete",
                           "width": None, "height": None, "comparison_us": None,
                           "clock": "display", "callback_delay_us": None})
        elif len(values) in (7, 8, 9):
            timestamp, changed, status, width, height, comparison_us, clock = values[:7]
            frames.append({"time": float(timestamp), "changed": bool(int(changed)), "status": status,
                           "width": int(width), "height": int(height),
                           "comparison_us": float(comparison_us), "clock": clock,
                           "callback_delay_us": float(values[7]) if len(values) >= 8 and values[7] else None,
                           "sequence": int(values[8]) if len(values) == 9 and values[8] else None})
        else:
            raise RuntimeError("unexpected capture sample format")
    workloads = metadata.get("workloads", list(SOURCES))
    expected = [(r, name) for r in range(1, metadata["rounds"] + 1) for name in workloads]
    if [(r["round"], r["game"]) for r in trials] != expected:
        raise RuntimeError("missing or out-of-order workload results")
    gaps = {game: [] for game in workloads}
    for row in trials:
        events = [frame for frame in frames if row["start"] <= frame["time"] < row["stop"]]
        captured = []
        invalid_timestamps = 0
        for frame in events:
            if frame["status"] != "complete" or frame["clock"] != "display":
                continue
            if captured and frame["time"] <= captured[-1]["time"]:
                invalid_timestamps += 1
            else:
                captured.append(frame)
        if row["game"] == "sequence":
            source_file = output / row["source_timing_file"]
            source = [json.loads(line) for line in source_file.read_text().splitlines()]
            source_times = [item["started"] for item in source]
            if source_times != sorted(source_times) or len(source_times) != len(set(source_times)):
                raise RuntimeError("sequence source timestamps are not strictly increasing")
            visible, displayed_numbers, latencies = [], [], []
            invalid_codes = unmatched_codes = repeated = reordered = missing = 0
            for frame in captured:
                code = frame.get("sequence")
                if code is None or code < 0:
                    invalid_codes += 1
                    continue
                # Restrict matches to the most recent second to avoid mistaking
                # a stale code for a later sequence cycle.
                index = bisect.bisect_right(source_times, frame["time"]) - 1
                while index >= 0 and source[index]["id"] != code and frame["time"] - source_times[index] < 1:
                    index -= 1
                if index < 0 or source[index]["id"] != code or frame["time"] - source_times[index] >= 1:
                    unmatched_codes += 1
                    continue
                item = source[index]
                number = item["number"]
                frame["source_number"] = number
                if displayed_numbers and number == displayed_numbers[-1]:
                    repeated += 1
                    continue
                if displayed_numbers and number < displayed_numbers[-1]:
                    reordered += 1
                    continue
                if displayed_numbers:
                    missing += max(0, number - displayed_numbers[-1] - 1)
                displayed_numbers.append(number)
                visible.append(frame["time"])
                latencies.append(1000 * (frame["time"] - item["started"]))
            source_in_sample = [item for item in source if row["start"] <= item["started"] < row["stop"]]
            source_intervals = [1000 * (b["started"] - a["started"])
                                for a, b in zip(source_in_sample, source_in_sample[1:])]
            row.update(sequence_invalid_codes=invalid_codes, sequence_unmatched_codes=unmatched_codes,
                       sequence_repeated=repeated, sequence_reordered=reordered, sequence_missing=missing,
                       sequence_first=displayed_numbers[0] if displayed_numbers else None,
                       sequence_last=displayed_numbers[-1] if displayed_numbers else None,
                       sequence_emit_p95_ms=percentile95(source_intervals) if source_intervals else None,
                       sequence_write_p95_ms=percentile95(
                           [1000 * (item["finished"] - item["started"]) for item in source_in_sample]
                       ) if source_in_sample else None,
                       sequence_visible_latency_p95_ms=percentile95(latencies) if latencies else None)
            row["sequence_slots"] = analyze_sequence_slots(
                events, source, capture_info, row["start"], row["stop"])
        else:
            visible = [frame["time"] for frame in captured if frame["changed"]]
        intervals = [1000 * (right - left) for left, right in zip(visible, visible[1:])]
        gaps[row["game"]].extend(intervals)
        sample_intervals = [1000 * (right["time"] - left["time"]) for left, right in zip(captured, captured[1:])]
        per_second = [sum(row["start"] + second <= timestamp < row["start"] + second + 1
                          for timestamp in visible) for second in range(math.floor(row["seconds"]))]
        shapes = sorted({(frame["width"], frame["height"]) for frame in captured
                         if frame["width"] and frame["height"]})
        costs = [frame["comparison_us"] for frame in captured if frame["comparison_us"] is not None]
        delays = [frame["callback_delay_us"] for frame in captured if frame["callback_delay_us"] is not None]
        row.update(samples=len(captured), capture_hz=len(captured) / row["seconds"],
                   p95_capture_gap_ms=percentile95(sample_intervals) if sample_intervals else None,
                   changes=len(visible), visible_hz=len(visible) / row["seconds"],
                   p95_gap_ms=percentile95(intervals) if intervals else None,
                   visible_per_second=per_second, duplicate_samples=len(captured) - len(visible),
                   status_counts=dict(Counter(event["status"] for event in events)), capture_pixels=shapes,
                   invalid_timestamps=invalid_timestamps,
                   comparison_p95_us=percentile95(costs) if costs else None,
                   comparison_max_us=max(costs) if costs else None,
                   callback_delay_p95_us=percentile95(delays) if delays else None,
                   foreground=foreground_status(foreground, foreground_times, row["start"], row["stop"]),
                   kib_s=row["bytes"] / 1024 / row["seconds"])
    summary = {}
    for game in workloads:
        rows = [r for r in trials if r["game"] == game]
        duration = sum(r["seconds"] for r in rows)
        def mean_cpu(key):
            if any(r[key] is None for r in rows):
                return None
            return round(sum(r[key] * r["seconds"] for r in rows) / duration, 2)
        summary[game] = {
            "capture_hz": round(sum(r["samples"] for r in rows) / duration, 2),
            "visible_hz": round(sum(r["changes"] for r in rows) / duration, 2),
            "p95_gap_ms": percentile95(gaps[game]) if gaps[game] else None,
            "complete_samples": sum(r["samples"] for r in rows),
            "duplicate_samples": sum(r["duplicate_samples"] for r in rows),
            "status_counts": dict(sum((Counter(r["status_counts"]) for r in rows), Counter())),
            "capture_pixels": sorted({tuple(shape) for r in rows for shape in r["capture_pixels"]}),
            "comparison_p95_us": percentile95([frame["comparison_us"] for frame in frames
                                                if frame["status"] == "complete" and
                                                frame["comparison_us"] is not None and
                                                any(r["start"] <= frame["time"] < r["stop"] for r in rows)])
                                  if any(r["comparison_p95_us"] is not None for r in rows) else None,
            "callback_delay_p95_us": percentile95([frame["callback_delay_us"] for frame in frames
                                                    if frame["status"] == "complete" and
                                                    frame["callback_delay_us"] is not None and
                                                    any(r["start"] <= frame["time"] < r["stop"] for r in rows)])
                                      if any(r["callback_delay_p95_us"] is not None for r in rows) else None,
            "kib_s": round(sum(r["bytes"] for r in rows) / 1024 / duration, 2),
            "rterm_cpu_pct": mean_cpu("rterm_cpu_pct"), "game_cpu_pct": mean_cpu("game_cpu_pct"),
        }
        if all(r["source_frames"] is not None for r in rows):
            summary[game]["source_fps"] = round(sum(r["source_frames"] for r in rows) / duration, 2)
        if all("render_probe_ms" in r for r in rows):
            latencies = [value for row in rows for value in row["render_probe_ms"]]
            summary[game]["render_probe_p95_ms"] = percentile95(latencies)
            summary[game]["render_probe_received"] = len(latencies)
            summary[game]["render_probe_sent"] = sum(row["render_probe_sent"] for row in rows)
        if all("raf_intervals_us" in r for r in rows):
            intervals = [value for row in rows for value in row["raf_intervals_us"]]
            summary[game]["raf_p95_ms"] = percentile95(intervals) / 1000 if intervals else None
            summary[game]["raf_received"] = len(intervals)
            summary[game]["raf_hz"] = 1_000_000 * len(intervals) / sum(intervals)
            summary[game]["raf_requested"] = sum(row["raf_requested"] for row in rows)
        if all("xterm_render_times_us" in row for row in rows):
            render_count = sum(len(row["xterm_render_times_us"]) for row in rows)
            render_time = sum(row["xterm_sample_us"] for row in rows)
            summary[game]["xterm_draw_hz"] = 1_000_000 * render_count / render_time
    window = json.loads((output / "window.json").read_text())
    threshold = metadata.get("max_visible_p95_ms")
    gated_games = workloads
    if threshold is None:
        threshold = metadata.get("max_raycaster_p95_ms")
        gated_games = ["raycaster"]
    gates = {game: summary[game]["p95_gap_ms"] is not None and summary[game]["p95_gap_ms"] <= threshold and
             all(row["invalid_timestamps"] == 0 for row in trials if row["game"] == game)
             for game in gated_games} if threshold is not None else {}
    strict_checks = {}
    if metadata.get("require_120fps"):
        for game in workloads:
            rows = [row for row in trials if row["game"] == game]
            displays = capture_info.get("displays", []) if capture_info else []
            expected_pixels = tuple(capture_info.get("configured_pixels", [])) if capture_info else ()
            strict_checks[game] = {
                "capture_configuration": metadata["capture_cap_hz"] >= STRICT_FPS and capture_info is not None and
                                         capture_info.get("point_pixel_scale_valid", False) and
                                         isinstance(capture_info.get("point_pixel_scale"), (int, float)) and
                                         capture_info.get("output_scale") == capture_info.get("point_pixel_scale"),
                "display_mode": bool(displays) and all(isinstance(display.get("mode_refresh_hz"), (float, int)) and
                                                       display["mode_refresh_hz"] >= STRICT_FPS for display in displays),
                "source_rate_each_round": all(row["source_frames"] is not None and
                                               row["source_frames"] / row["seconds"] >= STRICT_FPS for row in rows),
                "capture_rate_each_round": all(row["capture_hz"] >= STRICT_FPS for row in rows),
                "visible_updates_each_second": all(row["visible_per_second"] and
                                                   min(row["visible_per_second"]) >= STRICT_FPS for row in rows),
                "p95_each_round": all(row["p95_gap_ms"] is not None and row["p95_gap_ms"] <= STRICT_P95_MS
                                      for row in rows),
                "capture_integrity": all(row["capture_pixels"] == [expected_pixels] and row["invalid_timestamps"] == 0 and
                                         not any(row["status_counts"].get(status, 0) for status in
                                                 ("blank", "suspended", "unknown", "invalid", "no_display_time", "lock_failed"))
                                         for row in rows),
            }
            if game == "sequence":
                strict_checks[game]["source_timing_rate_each_round"] = all(
                    row["source_timing_frames"] / row["seconds"] >= STRICT_FPS for row in rows)
                strict_checks[game]["sequence_integrity"] = all(
                    row["sequence_invalid_codes"] == 0 and row["sequence_unmatched_codes"] == 0
                    and row["sequence_reordered"] == 0 and row["sequence_missing"] == 0 for row in rows)
    strict_gates = {game: all(checks.values()) for game, checks in strict_checks.items()}
    foreground_gate = all(row["foreground"] == "continuous" for row in trials)
    run_passed = (all(gates.values()) and all(strict_gates.values()) and
                  (not metadata.get("require_foreground") or foreground_gate))
    report = dict(metadata, window=window, capture_info=capture_info, summary=summary, trials=trials,
                  passed=run_passed, foreground_continuous=foreground_gate,
                  visible_p95_passed=gates, strict_120fps_checks=strict_checks,
                  strict_120fps_passed=strict_gates)
    (output / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    lantern = "lantern-full" in workloads
    if lantern:
        setup = f"灯火跑者自动演示，目标 {metadata.get('lantern_fps', 120)} FPS。"
    elif metadata.get("suite") == "sequence":
        setup = f"同步全屏序号帧，目标 {metadata.get('lantern_fps', 120)} FPS。"
        if clock := metadata.get("sequence_clock"):
            setup += f"来源计时器为 {clock}。"
    elif metadata.get("suite") == "arcade":
        setup = "Arcade 自动演示使用种子 42，各游戏按自身节奏更新。"
    elif metadata.get("suite") == "flythrough":
        settings = metadata["flythrough"]
        setup = f"伪 3D 场景使用种子 42、{settings['color']} 和同步输出，目标 {settings['fps']} FPS。"
    else:
        setup = f"随机种子为 42，Raycaster 目标为 {metadata.get('raycaster_fps', 60)} FPS。"
    if (native_max_fps := metadata.get("native_max_fps")) is not None:
        setup += f"独立配置的原生渲染提交上限为 {native_max_fps} FPS。"
    lines = ["# R-Term 终端游戏性能测试", "",
             f"macOS {metadata['macos']}，{metadata['cpu']}。窗口 {window['width']} × {window['height']}，"
             f"终端 {window['cols']} 列 × {window['rows']} 行。",
             f"每个场景测 {metadata['rounds']} 轮，每轮 {metadata['seconds']} 秒。{setup}"
             f"窗口采样上限为 {metadata['capture_cap_hz']} Hz。",
             "", "| 游戏 | 可见更新/秒 | P95 更新间隔（ms） | 终端输出（KiB/s） | R-Term CPU | 游戏 CPU |",
             "|---|---:|---:|---:|---:|---:|"]
    for game, s in summary.items():
        cpu = "未能归属" if s["rterm_cpu_pct"] is None else f"{s['rterm_cpu_pct']:.1f}%"
        p95 = "无足够变化" if s["p95_gap_ms"] is None else f"{s['p95_gap_ms']:.2f}"
        lines.append(f"| {game} | {s['visible_hz']:.2f} | {p95} | {s['kib_s']:.2f} "
                     f"| {cpu} | {s['game_cpu_pct']:.1f}% |")
    if "render_probe_p95_ms" in summary.get("raycaster", {}):
        ray = summary["raycaster"]
        lines += ["", f"Raycaster 渲染回执 P95 为 {ray['render_probe_p95_ms']:.2f} ms，"
                  f"收到 {ray['render_probe_received']} / {ray['render_probe_sent']} 个回执。"
                  "测量从完整帧开始写入 PTY 到 xterm 解析完整帧并执行绘制回调后的回执到达，包含回执传输时间。"
                  "同一次绘制可能合并确认多个帧，尚未确认的帧不计入 P95。"
                  "该值用于衡量处理与绘制提交，不包含屏幕合成显示耗时。"]
    for game, passed in gates.items():
        outcome = "通过" if passed else "未通过"
        lines += ["", f"{game} 可见更新间隔 P95 上限为 {threshold:.2f} ms，{outcome}。"]
    if foreground_path.is_file() or metadata.get("require_foreground"):
        foreground_names = {"continuous": "全程在前台", "interrupted": "未全程在前台", "unverified": "证据不完整"}
        rounds = "、".join(f"{row['game']} 第 {row['round']} 轮{foreground_names[row['foreground']]}" for row in trials)
        link = "见[激活时间线](foreground.json)。" if foreground_path.is_file() else ""
        lines += ["", f"应用前台状态为 {rounds}。{link}"]
    if "sequence" in workloads:
        lines += ["", "序号帧的十组互补明暗色条按整数编码；采样逐帧解码并与实际源帧时间匹配。"
                  "无效条纹或超过一秒无法匹配的序号不会计作可见更新。"]
        for row in (row for row in trials if row["game"] == "sequence"):
            slots = row["sequence_slots"]
            if slots["measured_period_ms"] is None:
                lines += ["", f"第 {row['round']} 轮刷新槽诊断无法判定（{slots['reason']}）。"]
            else:
                lines += ["", f"第 {row['round']} 轮刷新槽诊断 {slots['status']}。"
                          f"依据窗口服务器时间拟合的周期 {slots['measured_period_ms']:.6f} ms，"
                          f"{slots['measured_refresh_hz']:.6f} Hz。"
                          f"完整槽 {slots['complete_slots']}，idle 槽 {slots['idle_slots']}，"
                          f"无回调槽 {slots['unobserved_slots']}，"
                          f"相位中断 {slots['phase_discontinuities']}，"
                          f"相邻槽重复 {slots['adjacent_slot_repeats']}，"
                          f"相邻槽已发送但未观察到的序号 {slots['adjacent_slot_emitted_unobserved']}，"
                          f"试验期内源端缺失序号 {slots['source_missing_numbers_in_trial']}，"
                          f"记录源帧 {slots['source_frames_started_in_trial']}。"
                          f"首尾估计无采样槽分别为 {slots['unobserved_leading_slots']}、"
                          f"{slots['unobserved_trailing_slots']}。"
                          f"完整采样的连续 120 槽窗口 {slots['complete_120_slot_windows']}，"
                          f"其中序号逐槽正确的窗口 {slots['verified_120_slot_windows']}。"
                          "此诊断按窗口服务器时间逐槽核对，不代表物理屏幕扫描，独立于现有严格 120 FPS 验收。"]
            lines += ["", f"第 {row['round']} 轮可见序号 {row['sequence_first']}–{row['sequence_last']}，"
                      f"缺失 {row['sequence_missing']}，重复 {row['sequence_repeated']}，"
                      f"无效 {row['sequence_invalid_codes']}，无对应源帧 {row['sequence_unmatched_codes']}，"
                      f"乱序 {row['sequence_reordered']}。源帧写入 P95 为 {row['sequence_write_p95_ms']} ms，"
                      f"源帧写入开始至窗口服务器显示时间 P95 为 {row['sequence_visible_latency_p95_ms']} ms。"
                      f"源帧时间见 [{row['source_timing_file']}]({row['source_timing_file']})。"]
    for game, checks in strict_checks.items():
        failed = [name for name, passed in checks.items() if not passed]
        outcome = "通过" if not failed else "未通过（" + "、".join(failed) + "）"
        lines += ["", f"{game} 严格 120 FPS 验收{outcome}。"]
        for row in (row for row in trials if row["game"] == game):
            lines += [f"第 {row['round']} 轮每个完整 1 秒内的可见更新数为 " +
                      ", ".join(map(str, row["visible_per_second"])) + "。"]
    if strict_checks:
        lines += ["", f"严格验收要求每轮源帧率和完整采样率均达到 120 次/秒，每个完整 1 秒至少观察到 "
                  f"120 次可见更新，各轮 P95 不超过 {STRICT_P95_MS:.2f} ms。该阈值将 1000/120 ms "
                  "向上取整到 0.01 ms，单秒更新数要求保持 120。缺失采样或未知帧边界不会补帧。"]
    for name, values in summary.items():
        if "source_fps" in values:
            lines += ["", f"{name} 每秒向终端输出 {values['source_fps']:.2f} 个画面更新。"]
        if "xterm_draw_hz" in values:
            lines += ["", f"{name} 同时段 rAF 为 {values['raf_hz']:.2f} Hz，xterm 绘制回调为 {values['xterm_draw_hz']:.2f} 次/秒。"]
        if "raf_p95_ms" in values:
            lines += ["", f"{name} benchmark 前端 rAF 调度间隔 P95 为 {values['raf_p95_ms']:.2f} ms，"
                      f"收到 {values['raf_received']} / {values['raf_requested']} 个间隔。"
                      "这记录前端回调调度，不代表窗口内容变化或屏幕物理扫描。"]
    if metadata.get("suite") == "flythrough":
        lines += ["", "| 场景 | 轮次 | 生成帧 | 有输出的帧 | 源端跳过时隙 | 渲染 P95（ms） | ANSI 编码 P95（ms） | PTY 写入 P95（ms） |",
                  "|---|---:|---:|---:|---:|---:|---:|---:|"]
        for row in trials:
            lines.append(f"| [{row['game']}]({row['source_timing_file']}) | {row['round']} | "
                         f"{row['generated_frames']} | {row['encoded_frames']} | {row['skipped_source_slots']} | "
                         f"{row['render_p95_ms']:.3f} | {row['encode_p95_ms']:.3f} | {row['write_p95_ms']:.3f} |")
        lines += ["", "源端时隙按目标 FPS 计数。源端写入时间包含内层 PTY 背压。"
                  "窗口统计按采样中的像素变化计数，逐帧时序可用序号帧场景配合检查。"]
    if lantern:
        for name in workloads:
            routes = list(dict.fromkeys(" → ".join(row["levels"]) for row in trials
                                        if row["game"] == name and row.get("levels")))
            if routes:
                lines += ["", f"{name} 实际经过的关卡为 " + "；".join(routes) + "。"]
    lines += ["", "可见更新按游戏区域完整像素比较。P95 汇总各轮内部相邻两次变化的间隔。"
              "ScreenCaptureKit 的 complete 是交付的完整画面，重复是该区域与上一个完整画面相同，"
              "idle 是系统报告没有生成新画面，未收到的回调不会计作更新。"
              "采集过滤为测试窗口，结果受采样频率限制，displayTime 是窗口服务器事件时间，"
              "不能证明物理面板扫描时间或桌面遮挡状态。", "",
              "实际采样频率（次/秒）为 " + "，".join(f"{game} {s['capture_hz']:.2f}"
                                                           for game, s in summary.items()) + "。", "",
              "采样详情为 " + "；".join(f"{game} 完整 {s['complete_samples']}、区域重复 {s['duplicate_samples']}、"
                                        f"idle {s['status_counts'].get('idle', 0)}、实际像素 {s['capture_pixels']}、"
                                        f"像素比较 P95 {s['comparison_p95_us']} µs、"
                                        f"采集回调相对显示时间 P95 {s['callback_delay_p95_us']} µs"
                                        for game, s in summary.items()) + "。", "",
              "R-Term CPU 包含主进程和可归属的 WebKit 辅助进程，原生应用使用主进程，以一个逻辑核心为 100%。"
              "游戏进程单独计量。系统累计 CPU 时间的分辨率为 0.01 秒。", "",
              "各轮的测量时段、字节数、输入次数和进程占用见[原始结果](report.json)。"
              "各次窗口采样的单调时间戳与变化标记见[采样记录](frames.csv)。", "",
              "第一轮实机截图见 " + "、".join(f"[{name}]({name}.png)" for name in workloads) + "。"]
    if capture_info:
        lines += ["", f"采集规模 {capture_info.get('capture_scale_mode', '未知')}，"
                  f"配置像素 {capture_info.get('configured_pixels')}，屏幕模式与采样区域见"
                  "[采集信息](capture-info.json)。模式刷新率为系统报告的标称值。"]
    if (output / "lantern-features.png").is_file():
        lines += ["", "按 V 打开[终端特性实测页](lantern-features.png)。"]
    (output / "report.md").write_text("\n".join(lines) + "\n")
    print("\n".join(lines[:10]))
    return run_passed


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--app", type=Path, default=built_app(), help="production R-Term.app to benchmark")
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--seconds", type=int, default=8, help="measurement duration per game per round")
    parser.add_argument("--capture-hz", type=int, default=60, help="window capture upper limit in Hz")
    parser.add_argument("--capture-scale", choices=("logical", "native"), default="native",
                        help="compare every ROI pixel at logical or native window resolution")
    parser.add_argument("--capture-source", choices=("window", "display"), default="window",
                        help="independent window or display stream filtered to the benchmark window")
    parser.add_argument("--suite", choices=("classic", "lantern", "raycaster", "arcade", "sequence", "flythrough"), default="classic",
                        help="select the game workloads")
    parser.add_argument("--arcade-game", action="append", choices=[name.removeprefix("arcade-") for name in ARCADE_GAMES],
                        help="select a game in --suite arcade (repeatable, default all)")
    parser.add_argument("--flythrough-mode", choices=tuple(FLYTHROUGH_MODES), action="append",
                        help="select a scene and redraw mode (repeatable, default all four)")
    parser.add_argument("--flythrough-fps", type=int, help="pseudo-3D source rate from 1 to 240 (default 120)")
    parser.add_argument("--flythrough-color", choices=("truecolor", "256"), help="pseudo-3D ANSI color mode")
    parser.add_argument("--lantern-fps", type=int, default=120)
    parser.add_argument("--raycaster-fps", type=int, default=60, help="Raycaster frame rate limit")
    parser.add_argument("--native-max-fps", type=int,
                        help="override the native app submission limit using an isolated configuration")
    parser.add_argument("--native-frame-trace", action="store_true",
                        help="record numbered runtime and GPU stages from a native frame-trace build")
    parser.add_argument("--sequence-clock", choices=("sleep", "precise"),
                        help="choose the sequence workload's source clock (default: sleep)")
    parser.add_argument("--render-probes", action="store_true", help="measure frame render acknowledgements in a benchmark-mode app")
    parser.add_argument("--raf-probes", action="store_true",
                        help="measure WebKit rAF scheduling in a benchmark-mode app during Lantern workloads")
    parser.add_argument("--require-120fps", action="store_true",
                        help="require 120 visible changes in every full second and P95 <= 8.34 ms in every round")
    parser.add_argument("--require-foreground", action="store_true",
                        help="fail if the benchmark app was not verified frontmost throughout every trial")
    limits = parser.add_mutually_exclusive_group()
    limits.add_argument("--max-visible-p95-ms", type=float,
                        help="fail if any game exceeds the visible-update P95 limit")
    limits.add_argument("--max-raycaster-p95-ms", type=float,
                        help="fail if Raycaster visible-update P95 exceeds this limit")
    parser.add_argument("--output", type=Path, help="new directory for results")
    args = parser.parse_args()
    if sys.platform != "darwin" or sys.version_info < (3, 11):
        parser.error("macOS and Python 3.11 or newer are required")
    if not args.app or not (args.app / "Contents/Info.plist").is_file():
        parser.error("build the production macOS app or supply its bundle with --app")
    if args.rounds < 1 or args.seconds < 2:
        parser.error("use at least one round and two seconds per workload")
    if not 1 <= args.capture_hz <= 240 or not 1 <= args.raycaster_fps <= 240:
        parser.error("capture-hz and raycaster-fps must be between 1 and 240")
    for limit in (args.max_visible_p95_ms, args.max_raycaster_p95_ms):
        if limit is not None and (not math.isfinite(limit) or limit <= 0):
            parser.error("P95 limit must be a positive finite number")
    lantern = args.suite == "lantern"
    arcade = args.suite == "arcade"
    sequence = args.suite == "sequence"
    flythrough = args.suite == "flythrough"
    if not 1 <= args.lantern_fps <= 240:
        parser.error("--lantern-fps must be between 1 and 240")
    if args.arcade_game and not arcade:
        parser.error("--arcade-game requires --suite arcade")
    if not flythrough and any(value is not None for value in
                              (args.flythrough_mode, args.flythrough_fps, args.flythrough_color)):
        parser.error("--flythrough-* options require --suite flythrough")
    if args.flythrough_fps is not None and not 1 <= args.flythrough_fps <= 240:
        parser.error("--flythrough-fps must be between 1 and 240")
    if (lantern or arcade or sequence or flythrough) and (args.render_probes or args.max_raycaster_p95_ms is not None):
        parser.error("Raycaster-specific options require --suite classic or --suite raycaster")
    kind = app_kind(args.app)
    if args.native_max_fps is not None and (kind != "native" or not 1 <= args.native_max_fps <= 240):
        parser.error("--native-max-fps requires the native app and a value from 1 to 240")
    if args.raf_probes and (not lantern or kind != "web"):
        parser.error("--raf-probes requires Lantern workloads in a benchmark-mode WebKit app")
    if args.render_probes and kind != "web":
        parser.error("--render-probes requires a benchmark-mode WebKit app")
    if sequence and kind != "native":
        parser.error("--suite sequence requires the native R-Term app")
    if args.native_frame_trace and not sequence:
        parser.error("--native-frame-trace requires --suite sequence")
    if args.sequence_clock is not None and not sequence:
        parser.error("--sequence-clock requires --suite sequence")
    if args.require_120fps and args.capture_hz < STRICT_FPS:
        parser.error("--require-120fps requires --capture-hz of at least 120")
    sources = SOURCES
    flythrough_config = None
    if sequence:
        workloads = ["sequence"]
        sources = {"sequence": "scripts/perf/terminal-games/sequence.py"}
    elif flythrough:
        workloads = list(dict.fromkeys(args.flythrough_mode or FLYTHROUGH_MODES))
        binary = build_flythrough()
        sources = {"flythrough": "examples/terminal-flythrough"}
        flythrough_config = {"binary": str(binary), "sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
                             "fps": args.flythrough_fps or 120, "color": args.flythrough_color or "truecolor"}
    elif arcade:
        workloads = [f"arcade-{name}" for name in dict.fromkeys(args.arcade_game)] if args.arcade_game else list(ARCADE_GAMES)
        sources = {"arcade": "examples/terminal-arcade"}
    elif lantern:
        workloads = list(LANTERN_MODES)
        sources = {"lantern": "examples/lantern-run"}
    else:
        workloads = ["raycaster"] if args.suite == "raycaster" else list(SOURCES)
    tools = prepare(capture_only=lantern or arcade or sequence or flythrough)
    if args.output:
        output = args.output.resolve()
        output.mkdir(parents=True, exist_ok=False)
    else:
        runs = CACHE / "runs"
        runs.mkdir(exist_ok=True)
        output = Path(tempfile.mkdtemp(prefix=datetime.now().strftime("%Y%m%d-%H%M%S-"), dir=runs))
    print(f"Results: {output}", flush=True)
    try:
        app = args.app.resolve()
        cpu = subprocess.check_output(["sysctl", "-n", "machdep.cpu.brand_string"], text=True).strip()
        digest = measure(app, tools, output, args.rounds, args.seconds, args.capture_hz, args.raycaster_fps,
                         args.render_probes, workloads, args.lantern_fps, kind, args.raf_probes, args.capture_scale,
                         args.capture_source, flythrough=flythrough_config, native_max_fps=args.native_max_fps,
                         frame_trace=args.native_frame_trace, sequence_clock=args.sequence_clock)
        passed = summarize(output, {"app": str(app), "app_sha256": digest, "web_assets_sha256": web_assets_digest(app),
                           "capture_helper_sha256": hashlib.sha256((tools / "capture").read_bytes()).hexdigest(),
                           "capture_profile_requested": os.environ.get("RTERM_CAPTURE_PROFILE") == "1",
                           "macos_display_link_requested": os.environ.get("RTERM_MACOS_DISPLAY_LINK") == "1",
                           "macos_display_link_burst_requested": os.environ.get("RTERM_MACOS_DISPLAY_LINK_BURST") == "1",
                           "macos_display_link_late_requested": os.environ.get("RTERM_MACOS_DISPLAY_LINK_LATE") == "1",
                           "macos_redraw_tolerance_override": os.environ.get("RTERM_MACOS_REDRAW_TOLERANCE"),
                           "native_frame_trace": args.native_frame_trace,
                           "sequence_clock": (args.sequence_clock or "sleep") if sequence else None,
                           "native_max_fps": args.native_max_fps,
                           "app_kind": kind, "raf_probes": args.raf_probes, "require_120fps": args.require_120fps,
                           "require_foreground": args.require_foreground,
                           "capture_scale": args.capture_scale, "capture_source": args.capture_source,
                           "macos": platform.mac_ver()[0],
                           "machine": platform.machine(), "cpu": cpu, "rounds": args.rounds, "seconds": args.seconds,
                           "suite": args.suite, "workloads": workloads, "lantern_fps": args.lantern_fps if lantern or sequence else None,
                           "seed": None if lantern else 42, "capture_cap_hz": args.capture_hz,
                           **({"flythrough": flythrough_config} if flythrough else {}),
                           "raycaster_fps": args.raycaster_fps,
                           "render_probes": args.render_probes,
                           "max_visible_p95_ms": args.max_visible_p95_ms,
                           "max_raycaster_p95_ms": args.max_raycaster_p95_ms, "sources": sources})
    except Exception as error:
        (output / "failure.txt").write_text(str(error) + "\n")
        raise
    print(f"Report: {output / 'report.md'}", flush=True)
    if not passed:
        raise SystemExit(2)


if __name__ == "__main__":
    def terminate(signum, frame):
        raise SystemExit(128 + signum)
    signal.signal(signal.SIGTERM, terminate)
    main()
