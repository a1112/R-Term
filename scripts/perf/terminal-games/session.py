"""PTY-side workload driver, launched as the shell in a dedicated R-Term process."""

import ctypes
from concurrent.futures import ThreadPoolExecutor
import errno
import json
import os
from pathlib import Path
import pty
import re
import select
import signal
import subprocess
import sys
import termios
import time
import tty

from flythrough import MODES as FLYTHROUGH_MODES, source_metrics


# Each cycle starts at measurement time zero, after the startup screen and warmup.
GAMES = {
    "raycaster": (["--demo", "--fps", "60", "--seed", "42", "--size", "63x63", "--truecolor"],
                  b"RAYCASTER", 0, []),
    "moon-buggy": (["--no-title"], b"jump", 1.0,
                   [(0.10, b" "), (0.35, b"a"), (0.72, b"a")]),
    "vitetris": (["-nomenu", "-mode", "1", "-level", "0", "-color"], b"Score", 1.8,
                 [(0.10, b"\x1b[D"), (0.25, b"\x1b[A"), (0.40, b"\x1b[D"), (0.60, b" "),
                  (0.95, b"\x1b[C"), (1.10, b"\x1b[C"), (1.25, b"\x1b[A"), (1.50, b" ")]),
}


LANTERN_MODES = {"lantern-full": "full", "lantern-delta": "delta"}
ARCADE = Path(__file__).resolve().parents[3] / "examples" / "terminal-arcade"


def arcade_games():
    sys.path.insert(0, str(ARCADE))
    try:
        from catalog import BUILTINS, CATALOG
    finally:
        sys.path.pop(0)
    return {f"arcade-{name}": CATALOG[name].title.encode() for name in BUILTINS}


ARCADE_GAMES = arcade_games()


def webkit_processes(app_pid):
    # WebKit's XPC helpers are parented by launchd. Exclude helpers owned by other apps.
    lib = ctypes.CDLL("/usr/lib/libSystem.B.dylib")
    responsible = getattr(lib, "responsibility_get_pid_responsible_for_pid", None)
    if responsible is None:
        return {}
    responsible.argtypes = [ctypes.c_int]
    responsible.restype = ctypes.c_int
    result = {}
    for row in subprocess.check_output(["ps", "-axo", "pid=,comm="], text=True).splitlines():
        pid, path = row.strip().split(maxsplit=1)
        name = Path(path).name
        if name.startswith("com.apple.WebKit.") and responsible(int(pid)) == app_pid:
            result[int(pid)] = name
    return result


def cpu_times(pids):
    rows = subprocess.check_output(["ps", "-p", ",".join(map(str, pids)), "-o", "pid=,time="],
                                   text=True)
    result = {}
    for row in rows.splitlines():
        pid, elapsed = row.split()
        seconds = 0.0
        for part in elapsed.split(":"):
            seconds = seconds * 60 + float(part)
        result[int(pid)] = seconds
    return result


def write_all(fd, data):
    view = memoryview(data)
    while view:
        view = view[os.write(fd, view):]


class RenderProbes:
    """Measure a frame from PTY emission through xterm's next render callback."""

    RESPONSE = re.compile(rb"\x1b\]9999;rterm-perf;(\d+)\x07")
    START = b"\x1b[H"
    END = b"\x1b]9999;rterm-frame-end\x07"

    def __init__(self, repeat):
        self.next_id = repeat * 1_000_000
        self.sent = {}
        self.latencies = []
        self.tail = b""
        self.responses = b""
        self.frame_start = None
        self.enabled = True

    def write(self, data, final=False):
        if not self.enabled:
            write_all(1, data)
            return
        chunk = self.tail + data
        offset = 0
        safe = len(chunk) if final else max(0, len(chunk) - len(self.END) + 1)
        while True:
            starts = [(index, marker) for marker in (self.START, self.END)
                      if (index := chunk.find(marker, offset)) >= 0 and index < safe]
            if not starts:
                break
            index, marker = min(starts, key=lambda item: item[0])
            write_all(1, chunk[offset:index])
            if marker == self.START:
                self.frame_start = time.monotonic()
                write_all(1, marker)
            elif self.frame_start is not None:
                marker_id = self.next_id
                self.next_id += 1
                self.sent[marker_id] = self.frame_start
                write_all(1, f"\x1b]9999;rterm-perf;{marker_id}\x07".encode())
                self.frame_start = None
            offset = index + len(marker)
        if safe < offset:
            safe = offset
        write_all(1, chunk[offset:safe])
        self.tail = chunk[safe:]

    def receive(self):
        data = os.read(0, 65536)
        now = time.monotonic()
        self.responses += data
        for match in self.RESPONSE.finditer(self.responses):
            sent = self.sent.pop(int(match.group(1)), None)
            if sent is not None:
                self.latencies.append(1000 * (now - sent))
        if len(self.responses) > 512:
            self.responses = self.responses[-128:]

    def finish(self):
        self.write(b"", final=True)
        self.enabled = False


class RafProbe:
    """Request benchmark-only rAF intervals immediately after a complete frame."""

    END = b"\x1b[?2026l"
    PREFIX = b"\x1b]9999;rterm-"

    def __init__(self, probe_id, count=240):
        self.probe_id = probe_id
        self.count = count
        self.tail = b""
        self.responses = b""
        self.injected = False
        self.intervals_us = None
        self.draw_times = None
        self.duration_us = None

    def write(self, data):
        if self.injected:
            write_all(1, data)
            return
        chunk = self.tail + data
        index = chunk.find(self.END)
        if index >= 0:
            end = index + len(self.END)
            write_all(1, chunk[:end])
            write_all(1, f"\x1b]9999;rterm-raf;{self.probe_id};{self.count}\x07".encode())
            write_all(1, chunk[end:])
            self.tail = b""
            self.injected = True
        else:
            safe = max(0, len(chunk) - len(self.END) + 1)
            write_all(1, chunk[:safe])
            self.tail = chunk[safe:]

    def receive(self):
        self.responses += os.read(0, 65536)
        while True:
            start = self.responses.find(self.PREFIX)
            if start < 0:
                self.responses = self.responses[-(len(self.PREFIX) - 1):]
                return
            end = self.responses.find(b"\x07", start)
            if end < 0:
                self.responses = self.responses[start:]
                if len(self.responses) > 65536:
                    raise RuntimeError("rAF response exceeded its maximum size")
                return
            response = self.responses[start + len(self.PREFIX):end]
            self.responses = self.responses[end + 1:]
            render = re.fullmatch(rb"render;(\d+);(\d+);(-|\d+(?:,\d+)*)", response)
            if render and int(render[1]) == self.probe_id:
                duration = int(render[2])
                draws = [] if render[3] == b"-" else list(map(int, render[3].split(b",")))
                if duration <= 0 or draws != sorted(draws) or (draws and draws[-1] > duration):
                    raise RuntimeError("invalid xterm render timing")
                self.duration_us, self.draw_times = duration, draws
            match = re.fullmatch(rb"raf;(\d+);(\d+(?:,\d+)*)", response)
            if match and int(match.group(1)) == self.probe_id:
                intervals = [int(value) for value in match.group(2).split(b",")]
                if len(intervals) != self.count or any(value <= 0 for value in intervals):
                    raise RuntimeError("invalid or incomplete rAF interval response")
                self.intervals_us = intervals

    def finish(self):
        if self.tail:
            write_all(1, self.tail)
            self.tail = b""


def read_game(master, wait, probes=None):
    ready = select.select([master, 0] if probes else [master], [], [], max(0.0, wait))[0]
    if probes and 0 in ready:
        probes.receive()
    if master not in ready:
        return b""
    try:
        data = os.read(master, 65536)
    except OSError as error:
        if error.errno != errno.EIO:
            raise
        data = b""
    if not data:
        raise RuntimeError("game exited during its workload")
    if probes:
        probes.write(data)
    else:
        write_all(1, data)
    return data


def query_while_forwarding(master, query, *args, probes=None):
    """Keep the game PTY draining while process statistics are collected."""
    with ThreadPoolExecutor(max_workers=1) as executor:
        future = executor.submit(query, *args)
        while not future.done():
            read_game(master, 0.005, probes)
        return future.result()


def scheduled_keys(seconds, period, keys):
    if not keys:
        return []
    events = []
    for cycle in range(int(seconds / period) + 1):
        for offset, key in keys:
            when = cycle * period + offset
            if when < seconds:
                events.append((when, key))
    return events


def sample_game(master, game, name, app_pid, seconds, repeat, render_probes, kind, raf_probes):
    if name in LANTERN_MODES:
        marker, period, keys = b"LANTERN RUN", 0, []
    elif name == "sequence":
        marker, period, keys = b"RTERM SEQUENCE", 0, []
    elif name in FLYTHROUGH_MODES:
        marker, period, keys = b"R-TERM FLYTHROUGH", 0, []
    elif name in ARCADE_GAMES:
        marker, period, keys = ARCADE_GAMES[name], 0, []
    else:
        _, marker, period, keys = GAMES[name]
    tail = b""
    deadline = time.monotonic() + 6
    while marker not in tail:
        if time.monotonic() >= deadline:
            raise RuntimeError(f"{name} did not draw its expected startup screen {marker!r}")
        tail = tail[-len(marker):] + read_game(master, 0.1)
    warmup = time.monotonic() + 1
    while time.monotonic() < warmup:
        read_game(master, warmup - time.monotonic())

    helpers = query_while_forwarding(master, webkit_processes, app_pid) if kind == "web" else {}
    pids = [app_pid, game.pid, *helpers]
    cpu_before_start = time.monotonic()
    before = query_while_forwarding(master, cpu_times, pids)
    cpu_before_end = time.monotonic()
    events = scheduled_keys(seconds, period, keys)
    start = time.monotonic()
    end = start + seconds
    count = 0
    byte_count = 0
    frame_starts = 0
    synced = name in LANTERN_MODES or name in ARCADE_GAMES or name in FLYTHROUGH_MODES or name == "sequence"
    frame_boundary = b"\x1b[?2026l" if synced else b"\x1b[H" if name == "raycaster" else None
    tail = b""
    probes = (RenderProbes(repeat) if name == "raycaster" and render_probes else
              RafProbe(repeat * 10 + (1 if name == "lantern-delta" else 0)) if raf_probes else None)
    while (now := time.monotonic()) < end:
        if count < len(events) and start + events[count][0] <= now:
            write_all(master, events[count][1])
            count += 1
            continue
        next_event = start + events[count][0] if count < len(events) else end
        data = read_game(master, min(end, next_event) - now, probes)
        byte_count += len(data)
        chunk = tail + data
        if frame_boundary:
            # A frame boundary can span two PTY reads.
            frame_starts += chunk.count(frame_boundary)
            tail = chunk[-(len(frame_boundary) - 1):]
        else:
            if b"GAME OVER" in chunk or b"enter your name" in chunk or b"Play again" in chunk:
                raise RuntimeError(f"{name} left gameplay during the sample; use shorter rounds")
            tail = chunk[-20:]
    observed_end = time.monotonic()
    cpu_after_start = time.monotonic()
    after = query_while_forwarding(master, cpu_times, pids, probes=probes)
    cpu_after_end = time.monotonic()
    if isinstance(probes, RenderProbes):
        probes.finish()
        deadline = time.monotonic() + 2
        while probes.sent and time.monotonic() < deadline:
            read_game(master, min(0.05, deadline - time.monotonic()), probes)
        if not probes.latencies:
            raise RuntimeError("no render acknowledgements; use an app built with Vite benchmark mode")
    elif isinstance(probes, RafProbe):
        probes.finish()
        deadline = time.monotonic() + 3
        while (probes.intervals_us is None or probes.draw_times is None) and time.monotonic() < deadline:
            read_game(master, min(0.05, deadline - time.monotonic()), probes)
        if probes.intervals_us is None:
            raise RuntimeError("no complete rAF response; use an app built with Vite benchmark mode")
    # Frame timestamps are filtered against the requested measurement
    # window. The final PTY read may return slightly after its deadline.
    duration = end - start

    cpu_interval = ((cpu_after_start + cpu_after_end) - (cpu_before_start + cpu_before_end)) / 2

    def cpu(pid):
        return round(100 * (after[pid] - before[pid]) / cpu_interval, 2)

    stable = kind == "native" or (any("WebContent" in role for role in helpers.values()) and
                                  helpers == query_while_forwarding(
                                      master, webkit_processes, app_pid, probes=probes) and
                                  all(pid in before and pid in after for pid in helpers))
    web_cpu = round(sum(cpu(pid) for pid in helpers), 2) if stable and kind == "web" else None
    if count != len(events) or byte_count == 0 or game.poll() is not None:
        raise RuntimeError(f"{name} workload incomplete: {count}/{len(events)} keys, {byte_count} bytes")
    if frame_boundary and not frame_starts:
        raise RuntimeError(f"{name} did not emit any frame boundaries")
    result = {"game": name, "start": start, "stop": end, "seconds": duration,
            "observation_overshoot_us": round((observed_end - end) * 1_000_000), "bytes": byte_count,
            "source_frames": frame_starts if frame_boundary else None,
            "keys": count, "host_cpu_pct": cpu(app_pid), "game_cpu_pct": cpu(game.pid),
            "webkit_cpu_pct": web_cpu, "webkit_processes": helpers,
            "rterm_cpu_pct": round(cpu(app_pid) + (web_cpu or 0), 2) if stable else None}
    if isinstance(probes, RenderProbes):
        result["render_probe_sent"] = len(probes.latencies) + len(probes.sent)
        result["render_probe_ms"] = probes.latencies
    elif isinstance(probes, RafProbe):
        result["raf_requested"] = probes.count
        result["raf_intervals_us"] = probes.intervals_us
        if probes.draw_times is not None:
            result["xterm_sample_us"] = probes.duration_us
            result["xterm_render_times_us"] = probes.draw_times
    return result


def capture_window(master, config, name):
    # All screenshot work is outside the timed sample.
    request = Path(config["scratch"]) / f"{name}.capture"
    request.touch()
    deadline = time.monotonic() + 15
    while request.exists():
        if time.monotonic() > deadline:
            raise RuntimeError(f"screenshot timed out for {name}")
        read_game(master, 0.025)


def capture_feature_page(master, config):
    write_all(master, b"v")
    marker = b"Return to game"
    tail = b""
    deadline = time.monotonic() + 3
    while marker not in tail:
        if time.monotonic() >= deadline:
            raise RuntimeError("game did not open its terminal feature page")
        tail = tail[-len(marker):] + read_game(master, 0.05)
    # Give the compositor time to present this static page after PTY delivery.
    settle = time.monotonic() + 0.25
    while time.monotonic() < settle:
        read_game(master, settle - time.monotonic())
    capture_window(master, config, "lantern-features")


def trial(name, repeat, grid, config, app_pid):
    work = Path(config["scratch"]) / f"{name}-{repeat}"
    work.mkdir()
    master, slave = pty.openpty()
    try:
        termios.tcsetwinsize(slave, grid)
        write_all(1, f"\x1bc\x1b]2;{name} · {repeat}/{config['rounds']}\x07".encode())
        if name == "sequence":
            sequence_log = work / "sequence-source.jsonl"
            command = [sys.executable, Path(__file__).resolve().with_name("sequence.py"),
                       "--fps", str(config["lantern_fps"]), "--log", str(sequence_log)]
            if clock := config.get("sequence_clock"):
                command.extend(("--clock", clock))
        elif name in FLYTHROUGH_MODES:
            scene, redraw = FLYTHROUGH_MODES[name]
            flythrough_log = work / "flythrough-source.jsonl"
            settings = config["flythrough"]
            command = [settings["binary"], "--scene", scene, "--redraw", redraw, "--fps", str(settings["fps"]),
                       "--seed", "42", "--color", settings["color"], "--metrics", flythrough_log]
        elif name in LANTERN_MODES:
            play = Path(__file__).resolve().parents[3] / "examples/lantern-run/play.py"
            progress = work / "progress.jsonl"
            command = [sys.executable, play, "--loop-demo", "--color", "truecolor", "--sync",
                       "--fps", str(config["lantern_fps"]), "--redraw", LANTERN_MODES[name],
                       "--progress-log", str(progress)]
        elif name in ARCADE_GAMES:
            command = [sys.executable, ARCADE / "arcade.py", name.removeprefix("arcade-"),
                       "--demo", "--seed", "42", "--color", "truecolor"]
        else:
            args = GAMES[name][0].copy()
            if name == "raycaster":
                args[args.index("--fps") + 1] = str(config["raycaster_fps"])
            binary = "raycaster-probe" if name == "raycaster" and config.get("render_probes") else name
            command = [Path(config["tools"]) / binary, *args]
        with subprocess.Popen(command, cwd=work,
                              stdin=slave, stdout=slave, stderr=slave, start_new_session=True) as game:
            os.close(slave)
            slave = -1
            try:
                row = sample_game(master, game, name, app_pid, config["seconds"], repeat,
                                  config.get("render_probes", False), config.get("app_kind", "web"),
                                  config.get("raf_probes", False))
                if repeat == 1:
                    capture_window(master, config, name)
                    if name == "lantern-delta":
                        capture_feature_page(master, config)
            finally:
                if game.poll() is None:
                    game.terminate()
                if name in FLYTHROUGH_MODES:
                    # Let the child finish a blocked PTY write and save its metrics.
                    deadline = time.monotonic() + 0.5
                    while game.poll() is None and time.monotonic() < deadline:
                        if select.select([master], [], [], 0.025)[0]:
                            try:
                                os.read(master, 65536)
                            except OSError as error:
                                if error.errno != errno.EIO:
                                    raise
                                break
                try:
                    game.wait(timeout=0.5)
                except subprocess.TimeoutExpired:
                    game.kill()
                    game.wait()
        if name == "sequence":
            if not sequence_log.is_file():
                raise RuntimeError("sequence generator did not save its source timings")
            records = [json.loads(line) for line in sequence_log.read_text().splitlines()]
            if not records or any(record["started"] > record["finished"] for record in records):
                raise RuntimeError("sequence source timings are missing or invalid")
            output_log = Path(config["output"]) / f"sequence-source-{repeat}.jsonl"
            output_log.write_text(sequence_log.read_text())
            measured = [record for record in records if row["start"] <= record["started"] < row["stop"]]
            row["source_timing_frames"] = len(measured)
            row["source_timing_file"] = output_log.name
        if name in FLYTHROUGH_MODES:
            row.update(source_metrics(flythrough_log, row["start"], row["stop"]))
            log_name = f"{name}-source-{repeat}.jsonl"
            (Path(config["output"]) / log_name).write_bytes(flythrough_log.read_bytes())
            row["source_timing_file"] = log_name
        if name in LANTERN_MODES:
            lines = progress.read_text(encoding="utf-8").splitlines(keepends=True)
            records = [json.loads(line) for line in lines if line.endswith("\n")]
            before = [entry for entry in records if entry["time"] <= row["start"]]
            during = [entry for entry in records if row["start"] < entry["time"] <= row["stop"]]
            if not before:
                raise RuntimeError("no Lantern Run level recorded before measurement")
            row["level_progress"] = [before[-1], *during]
            row["levels"] = [entry["level"] for entry in row["level_progress"]]
        if termios.tcgetwinsize(1) != grid:
            raise RuntimeError("R-Term viewport resized during the measurement")
        return dict(row, round=repeat)
    finally:
        if slave != -1:
            os.close(slave)
        os.close(master)


def descends_from(pid, ancestor):
    for _ in range(32):
        if pid == ancestor:
            return True
        if pid <= 1:
            return False
        parent = subprocess.run(["ps", "-p", str(pid), "-o", "ppid="], capture_output=True, text=True)
        if parent.returncode != 0 or not parent.stdout.strip().isdigit():
            return False
        pid = int(parent.stdout.strip())
    return False


def run(config):
    out = Path(config["output"])
    display_file = Path(config["scratch"]) / "display.json"
    deadline = time.monotonic() + 25
    while not display_file.is_file():
        if time.monotonic() >= deadline:
            raise RuntimeError("external window capture did not start")
        time.sleep(0.05)
    window = json.loads(display_file.read_text())
    app_pid = window["app_pid"]
    if not descends_from(os.getpid(), app_pid):
        raise RuntimeError("benchmark PTY belongs to a different R-Term process")
    grid = termios.tcgetwinsize(1)
    if grid[0] < 24 or grid[1] < 80:
        raise RuntimeError(f"window needs at least 80 columns and 24 rows, got {grid[::-1]}")
    mode = termios.tcgetattr(1)
    try:
        (out / "window.json").write_text(json.dumps(dict(window, cols=grid[1], rows=grid[0])))
        tty.setraw(1)
        with (out / "trials.jsonl").open("w", buffering=1) as results:
            for repeat in range(1, config["rounds"] + 1):
                for name in config.get("workloads", GAMES):
                    row = trial(name, repeat, grid, config, app_pid)
                    results.write(json.dumps(row) + "\n")
    finally:
        termios.tcsetattr(1, termios.TCSANOW, mode)
        write_all(1, b"\x1bc")


if __name__ == "__main__":
    config = json.loads(Path(os.environ["RTERM_GAME_BENCH_CONFIG"]).read_text())
    scratch = Path(config["scratch"])
    # Only the first pane belongs to the benchmark.
    with (scratch / "session.lock").open("x") as lock:
        lock.write(str(os.getpid()))
    def stop(signum, frame):
        raise SystemExit(f"test session received signal {signum}")
    signal.signal(signal.SIGHUP, stop)
    signal.signal(signal.SIGTERM, stop)
    try:
        run(config)
        outcome = {"ok": True}
    except BaseException as error:
        import traceback
        outcome = {"ok": False, "error": str(error), "traceback": traceback.format_exc()}
    pending = scratch / "done.tmp"
    pending.write_text(json.dumps(outcome))
    pending.replace(scratch / "done.json")
    if outcome["ok"]:
        # Keep the native window alive while ScreenCaptureKit stops and checks
        # its final geometry. The launch helper terminates the window next.
        time.sleep(30)
