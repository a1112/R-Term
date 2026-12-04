#!/usr/bin/env python3
"""R-Term Arcade — play console games or verify them through a real PTY."""

import argparse
import os
from pathlib import Path
from secrets import randbits
import subprocess
import sys
from time import monotonic

from catalog import BUILTINS, CATALOG, EXTERNAL, LANTERN, binary, launch, prepare_games
from render import Renderer, default_color


MENU_TITLE = "R-TERM ARCADE"
KEYMAP = {
    ord(key): event for key, event in {
        "w": "up", "a": "left", "s": "down", "d": "right",
        " ": "action", "\r": "action", "\n": "action", "f": "flag",
        "b": "back", "q": "quit", "\x03": "quit", "r": "restart",
        "p": "pause", "g": "demo", "\x1a": "suspend",
    }.items()
}


def write_view(terminal, renderer, lines, width, height, reset):
    cols, rows = terminal.size()
    fits = cols >= width and rows >= height
    if not fits:
        lines = (f"Resize to {width}x{height}   Q Quit"[:cols],) if rows else ()
    column = (cols - width) // 2 + 1 if fits else 1
    data = renderer.frame(lines, column, reset)
    if data:
        terminal.write(data)
    return fits


def menu(terminal, renderer, index, notice):
    entries = tuple(CATALOG.values())
    missing = {name for name in EXTERNAL if not binary(name).is_file()}
    repaint = True
    while True:
        lines = [MENU_TITLE, ""]
        for i, entry in enumerate(entries):
            ready = entry.name not in missing
            detail = entry.description if ready else f"Build with --prepare {entry.name}"
            label = f"{'>' if i == index else ' '} {entry.title:17} {detail}"
            lines.append(renderer.style(label, "aqua" if i == index else "muted", i == index))
        lines.extend(("", "Arrows Select   Enter Play   Q Quit"))
        if notice:
            lines.append(renderer.style(notice[:62], "amber"))
        fits = write_view(terminal, renderer, lines, 62, 16, repaint)
        repaint = False
        for key in terminal.read(3600):
            if key == "quit":
                return None, index
            if key == "resize":
                repaint = True
            elif fits and key in ("up", "down"):
                index = (index + (1 if key == "down" else -1)) % len(entries)
            elif fits and key == "action":
                name = entries[index].name
                if name in missing:
                    notice = f"Run arcade.py --prepare {name} from your shell."
                else:
                    return name, index


def play(terminal, renderer, entry, seed, demo):
    game = entry.game(seed)
    paused = False
    deadline = None
    repaint = True
    while True:
        mode = "   [PAUSED]" if paused else "   [DEMO]" if demo else ""
        fits = write_view(terminal, renderer, renderer.game_lines(entry.title, game, mode),
                          62, game.height + 7, repaint)
        repaint = False
        interval = None
        if fits and not paused:
            interval = game.demo_interval if demo else game.interval if not game.status else None
        if interval is None:
            deadline = None
        elif deadline is None:
            deadline = monotonic() + interval
        events = terminal.read(3600 if deadline is None else deadline - monotonic())
        for key in events:
            if key in ("quit", "back"):
                return key
            if key == "resize":
                repaint = True
                deadline = None
            elif key == "restart":
                game = entry.game(seed)
                paused = False
                deadline = None
            elif key == "pause":
                paused = not paused
                deadline = None
            elif key == "demo":
                demo = not demo
                deadline = None
            elif fits and not repaint and not (paused or demo or game.status):
                game.press(key)
        if deadline is not None and monotonic() >= deadline:
            if demo and game.status:
                game = entry.game(seed)
            elif demo:
                game.demo()
            elif not game.status:
                game.tick()
            deadline = None


def interactive(args):
    if os.name != "posix" or not (sys.stdin.isatty() and sys.stdout.isatty()):
        raise RuntimeError("R-Term Arcade needs an interactive POSIX terminal")
    sys.path.insert(0, str(LANTERN))
    try:
        from console import Terminal
    finally:
        sys.path.pop(0)
    name, index, notice = args.game, 0, ""
    seed = args.seed if args.seed is not None else randbits(32)
    while True:
        if name is None or name in BUILTINS:
            renderer = Renderer(args.color, args.redraw, args.sync, args.ascii)
            with Terminal(keymap=KEYMAP) as terminal:
                if name is None:
                    name, index = menu(terminal, renderer, index, notice)
                    if name is None:
                        return 0
                if name in BUILTINS:
                    if play(terminal, renderer, CATALOG[name], seed, args.demo) == "quit":
                        return 0
                    index = tuple(CATALOG).index(name)
                    name, notice = None, ""
                    continue
        try:
            code = launch(name, demo=args.demo, seed=args.seed)
            notice = f"{CATALOG[name].title} exited with status {code}" if code else ""
        except (OSError, RuntimeError) as error:
            if args.game == name:
                raise
            notice = str(error)
            code = 1
        if args.game == name:
            return code if code >= 0 else 128 - code
        name = None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("game", nargs="?", choices=tuple(CATALOG))
    command = parser.add_mutually_exclusive_group()
    command.add_argument("--list", action="store_true", help="show all games")
    command.add_argument("--prepare", metavar="GAME", choices=(*EXTERNAL, "all"),
                         help="build a pinned upstream game, or all three")
    command.add_argument("--smoke", action="store_true", help="run PTY gameplay and cleanup checks")
    parser.add_argument("--report", type=Path, help="save --smoke results to a new JSON file")
    parser.add_argument("--demo", action="store_true", help="enable autoplay where supported")
    parser.add_argument("--seed", type=int, help="layout seed from 0 through 4294967295")
    parser.add_argument("--color", choices=("auto", "16", "256", "truecolor", "mono"), default="auto")
    parser.add_argument("--redraw", choices=("delta", "full"), default="delta")
    parser.add_argument("--sync", action=argparse.BooleanOptionalAction, default=True)
    parser.add_argument("--ascii", action="store_true", help="use ASCII borders")
    args = parser.parse_args()
    if args.seed is not None and not 0 <= args.seed <= 0xFFFFFFFF:
        parser.error("--seed must be in the range 0 through 4294967295")
    if args.report and not args.smoke:
        parser.error("--report requires --smoke")
    if args.game and (args.list or args.prepare):
        parser.error("give a positional game only when playing or running --smoke")
    if args.smoke and args.game and args.game not in BUILTINS:
        parser.error("--smoke accepts one of the seven built-in games")
    if args.list:
        for name, entry in CATALOG.items():
            print(f"{name:12} {entry.title:16} {entry.description}")
        return 0
    if args.color == "auto":
        args.color = default_color()
    try:
        if args.prepare:
            prepare_games(EXTERNAL if args.prepare == "all" else (args.prepare,))
            return 0
        if args.smoke:
            if os.name != "posix":
                raise RuntimeError("the smoke test requires a POSIX PTY")
            from smoke import run
            return run((args.game,) if args.game else BUILTINS, args.report)
        return interactive(args)
    except (OSError, RuntimeError, subprocess.SubprocessError) as error:
        print(f"R-Term Arcade: {error}", file=sys.stderr)
        return 1
    except KeyboardInterrupt:
        return 130


if __name__ == "__main__":
    raise SystemExit(main())
