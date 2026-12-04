#!/usr/bin/env python3
"""Lantern Run, an original scrolling platformer and ANSI rendering workload."""
import argparse
import json
import math
import os
from collections import deque
from dataclasses import dataclass
from time import monotonic, perf_counter_ns

from console import Terminal
from features import feature_page
from game import Game, TICK_RATE
from scene import Renderer


COLORS = ("truecolor", "256", "16", "mono")
RATES = (15, 30, 60, 90, 120, 144, 240)
HELP = (
    "CONTROLS",
    "A/D   or Left/Right   Run left/right",
    "S     or Down         Stop running",
    "W     or Up/Space     Jump",
    "P     Pause           R  Restart",
    "G     Autoplay        I  Timing",
    "C     Color depth     X  ASCII graphics",
    "F     Full/delta      Y  Sync output",
    "M     Mouse jump      ,/.  Frame cap",
    "V     Terminal feature tests",
    "H/?   Close help      Q  Quit",
)


def default_color():
    term = os.environ.get("TERM", "")
    if "NO_COLOR" in os.environ or term == "dumb":
        return "mono"
    if os.environ.get("COLORTERM", "").lower() in ("truecolor", "24bit") or "direct" in term:
        return "truecolor"
    return "256" if "256color" in term else "16"


def p95(values):
    return sorted(values)[math.ceil(0.95 * len(values)) - 1] if values else 0


def next_deadline(previous, now, fps):
    """Advance along the existing cadence, skipping any expired frame slots."""
    interval = 1 / fps
    periods = max(1, math.floor((now - previous) / interval) + 1)
    deadline = previous + periods * interval
    if deadline <= now:
        deadline += interval
    return deadline


@dataclass
class Controls:
    fps: int
    color: str
    full: bool
    sync: bool
    ascii: bool
    mouse: bool
    paused: bool = False
    focused: bool = True
    help: bool = False
    features: bool = False
    stats: bool = False
    motion: str = ""
    jumping: bool = False

    def handle(self, key, game, renderer, terminal):
        if key == "color":
            self.color = COLORS[(COLORS.index(self.color) + 1) % len(COLORS)]
            renderer.configure(self.color, self.ascii)
        elif key == "ascii":
            self.ascii = not self.ascii
            renderer.configure(self.color, self.ascii)
        elif key == "diff":
            self.full = not self.full
        elif key == "sync":
            self.sync = not self.sync
        elif key == "mouse":
            self.mouse = not self.mouse
            terminal.set_mouse(self.mouse)
        elif key in ("faster", "slower"):
            if key == "faster":
                self.fps = next((hz for hz in RATES if hz > self.fps), RATES[-1])
            else:
                self.fps = next((hz for hz in reversed(RATES) if hz < self.fps), RATES[0])
        elif key == "stats":
            self.stats = not self.stats
        elif key == "demo":
            game.demo = not game.demo
        elif key == "restart":
            game.step({"restart"})
            self.paused = self.help = self.features = False
        elif key == "help":
            self.help = not self.help
            self.features = False
        elif key == "features":
            self.features = not self.features
            self.help = False
        elif key == "pause":
            self.paused = not self.paused
        elif key in ("focus_in", "focus_out"):
            self.focused = key == "focus_in"
        elif self.focused and not self.paused and not self.help and not self.features:
            if key in ("left", "right"):
                self.motion = key
            elif key == "down":
                self.motion = ""
            elif key in ("up", "jump"):
                self.jumping = True
        if key in ("pause", "help", "features", "restart", "demo", "focus_out"):
            self.motion = ""
            self.jumping = False

    def advance(self, game):
        actions = {self.motion} if self.motion else set()
        if self.jumping:
            actions.add("jump")
            self.jumping = False
        game.step(actions)

    def panel(self, game):
        if self.help:
            return HELP
        if self.paused:
            return ("PAUSED", "P  Resume    H  Controls")
        if not self.focused:
            return ("PAUSED", "Focus the terminal to resume")
        if game.status == "won":
            return ("ALL LANTERNS LIT", f"Final score  {game.score}", "R  Play again    Q  Quit")
        if game.status == "game_over":
            return ("GAME OVER", f"Final score  {game.score}", "R  Try again    Q  Quit")
        return ()

    def footer(self, demo, timing):
        mode = "FULL" if self.full else "DELTA"
        text = f"H Help  V Features  {self.fps} Hz  {self.color}  {mode}  Sync {'on' if self.sync else 'off'}"
        if self.mouse:
            text += "  Mouse"
        if demo:
            text += "  AUTO"
        if self.stats:
            text = f"H Help  {self.fps} Hz  {mode}  {timing}"
        return text


def interactive(args):
    if args.progress_log is None:
        return run_interactive(args, None)
    with open(args.progress_log, "x", encoding="utf-8", buffering=1) as progress:
        return run_interactive(args, progress)


def run_interactive(args, progress):
    controls = Controls(args.fps, args.color, args.redraw == "full", args.sync, args.ascii, args.mouse)
    game = Game(demo=args.demo or args.loop_demo)

    def record_progress(event):
        if progress is not None:
            progress.write(json.dumps({"time": monotonic(), "level": game.level.name,
                                       "index": game.level_index, "event": event}) + "\n")

    record_progress("start")
    with Terminal() as terminal:
        cols, rows = terminal.size()
        renderer = Renderer(max(1, cols), max(1, rows), color=args.color, ascii=args.ascii)
        terminal.set_mouse(args.mouse)
        deadline = last = monotonic()
        accumulator = 0.0
        timings = deque(maxlen=240)
        timing_text = ""
        next_stats = last
        repaint = True
        waiting = False
        while True:
            events = terminal.read(3600 if waiting else max(0, deadline - monotonic()))
            if waiting:
                if not events:
                    continue
                # Leave the frozen scene without advancing through time spent paused.
                last = deadline = monotonic()
                waiting = False
            for event in events:
                if event == "quit":
                    return
                if event == "resize":
                    cols, rows = terminal.size()
                    renderer.resize(max(1, cols), max(1, rows))
                    # Resuming from shell job control re-enters an empty alternate screen,
                    # even if its dimensions have stayed the same.
                    repaint = True
                    deadline = monotonic()
                else:
                    was_features = controls.features
                    old_fps = controls.fps
                    controls.handle(event, game, renderer, terminal)
                    if event == "restart":
                        record_progress("restart")
                    if was_features != controls.features:
                        repaint = True
                        deadline = monotonic()
                    elif controls.fps != old_fps:
                        # Start the new cadence immediately, retaining simulation time.
                        deadline = monotonic()
            now = monotonic()
            if now < deadline:
                continue
            small = cols < 48 or rows < 16
            elapsed = min(now - last, 0.1)
            last = now
            panel = controls.panel(game)
            if small:
                panel = ("Resize to 48 x 16", "Q  Quit")
            if panel or controls.features:
                accumulator = 0
                waiting = True
            else:
                accumulator += elapsed * TICK_RATE
                for _ in range(int(accumulator)):
                    level_index = game.level_index
                    controls.advance(game)
                    if game.level_index != level_index:
                        record_progress("level")
                accumulator %= 1
                if args.loop_demo and game.demo and game.status in ("won", "game_over"):
                    game.reset()
                    record_progress("loop")
            if now >= next_stats and controls.stats and timings:
                build, write, size = zip(*timings)
                timing_text = (f"P95 build {p95(build)/1e6:.1f} ms  write {p95(write)/1e6:.1f} ms"
                               f"  {sum(size)/len(size)/1024:.1f} KiB/frame")
                next_stats = now + 0.5
            begin = perf_counter_ns()
            if controls.features:
                frame = feature_page(max(1, cols), max(1, rows), controls.color, controls.ascii, controls.sync)
            else:
                frame = renderer.render(game, full=controls.full or repaint, synchronized=controls.sync,
                                        panel=panel, status_line=controls.footer(game.demo, timing_text))
            built = perf_counter_ns()
            if frame:
                terminal.write(frame)
            repaint = False
            timings.append((built - begin, perf_counter_ns() - built, len(frame)))
            deadline = next_deadline(deadline, monotonic(), controls.fps)


def benchmark(args):
    """Compare wire formats on precisely the same simulation ticks without terminal I/O."""
    game = Game(demo=True)
    cols, rows = args.size
    modes = ("full", "delta")
    renderers = {m: Renderer(cols, rows, color=args.color, ascii=args.ascii) for m in modes}
    samples = {m: [] for m in modes}
    counts = dict.fromkeys(modes, 0)
    changed = dict.fromkeys(modes, 0)
    frames = round(args.benchmark * args.fps)
    warmup = min(args.fps, frames)
    for i in range(warmup + frames):
        for _ in range((i + 1) * TICK_RATE // args.fps - i * TICK_RATE // args.fps):
            game.step(set())
        # Alternate the first encoder to share warm CPU and cache effects.
        for mode in (modes if i % 2 == 0 else reversed(modes)):
            start = perf_counter_ns()
            packet = renderers[mode].render(game, full=mode == "full", synchronized=args.sync,
                                            status_line="H Help  AUTO")
            elapsed = perf_counter_ns() - start
            if i >= warmup:
                samples[mode].append(elapsed)
                counts[mode] += len(packet)
                changed[mode] += bool(packet)
        if game.status in ("won", "game_over"):
            game.step({"restart"})
    report = {
        "measurement": "Scene construction and ANSI encoding; no PTY, compositor or display",
        "cols": cols, "rows": rows, "fps": args.fps, "color": args.color, "ascii": args.ascii,
        "sync": args.sync, "simulation_hz": TICK_RATE, "warmup_frames": warmup, "sample_frames": frames,
        "modes": {m: {"build_p95_ms": round(p95(samples[m]) / 1e6, 3),
                      "encoded_bytes": counts[m], "nonempty_frames": changed[m],
                      "kib_per_simulated_second": round(counts[m] * args.fps / frames / 1024, 2)}
                  for m in modes},
    }
    print(json.dumps(report, indent=2))


def grid(text):
    try:
        cols, rows = map(int, text.lower().split("x"))
    except ValueError:
        raise argparse.ArgumentTypeError("use COLSxROWS") from None
    if not (48 <= cols <= 512 and 16 <= rows <= 200):
        raise argparse.ArgumentTypeError("use 48–512 columns and 16–200 rows")
    return cols, rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--demo", action="store_true", help="play the levels automatically")
    parser.add_argument("--loop-demo", action="store_true", help="repeat the automatic campaign for sustained load")
    parser.add_argument("--progress-log", metavar="PATH", help="write level transitions to a new JSONL file")
    parser.add_argument("--fps", type=int, default=120, metavar="HZ")
    parser.add_argument("--color", choices=COLORS, default=default_color())
    parser.add_argument("--ascii", action="store_true", help="use ASCII graphics")
    parser.add_argument("--redraw", choices=("delta", "full"), default="delta")
    parser.add_argument("--sync", action=argparse.BooleanOptionalAction, default=True,
                        help="bracket frames with DEC synchronized output")
    parser.add_argument("--mouse", action="store_true", help="enable click to jump")
    parser.add_argument("--benchmark", type=float, metavar="SECONDS",
                        help="run a deterministic full/delta comparison and print JSON")
    parser.add_argument("--size", type=grid, metavar="COLSxROWS", help="benchmark dimensions (default 121x32)")
    args = parser.parse_args()
    if not 1 <= args.fps <= 240:
        parser.error("--fps must be between 1 and 240")
    if args.benchmark is not None:
        if args.progress_log is not None:
            parser.error("--progress-log is for interactive mode")
        if not math.isfinite(args.benchmark) or not 1 <= args.benchmark <= 300:
            parser.error("--benchmark must be between 1 and 300 simulated seconds")
        args.size = args.size or (121, 32)
        benchmark(args)
    else:
        if args.size is not None:
            parser.error("--size is for --benchmark; interactive mode follows the terminal size")
        if not os.isatty(0) or not os.isatty(1):
            parser.error("open a terminal for interactive play, or use --benchmark SECONDS")
        try:
            interactive(args)
        except KeyboardInterrupt:
            raise SystemExit(130) from None


if __name__ == "__main__":
    main()
