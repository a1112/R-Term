"""Drive a fresh real PTY for each game and verify observable gameplay."""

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
from time import monotonic

from catalog import BUILTINS, CATALOG
from model import route
from render import SYNC_START


PLAY = Path(__file__).with_name("arcade.py")
SEED = 42
NORMAL = (26, 80)
ARROWS = {"up": b"\x1b[A", "down": b"\x1b[B", "right": b"\x1b[C", "left": b"\x1b[D"}


class Session:
    def __init__(self, master, slave, process, saved):
        self.master, self.slave, self.process = master, slave, process
        self.saved = saved
        self.stream = bytearray()
        self.cursor = 0

    def read(self, timeout):
        if not select.select([self.master], [], [], timeout)[0]:
            return
        try:
            self.stream.extend(os.read(self.master, 65536))
        except OSError as error:
            if error.errno != errno.EIO:
                raise

    def expect(self, pattern, timeout=4):
        deadline = monotonic() + timeout
        regex = re.compile(pattern)
        exited = False
        while True:
            match = regex.search(self.stream, self.cursor)
            if match:
                self.cursor = match.end()
                return
            wait = deadline - monotonic()
            if exited or wait <= 0:
                break
            exited = self.process.poll() is not None
            self.read(0 if exited else min(0.1, wait))
        tail = re.sub(rb"\x1b\[[?;\d]*[A-Za-z]", b"", self.stream[-1500:]).decode("utf-8", "replace")
        raise RuntimeError(f"expected {pattern!r}, got {tail.strip()[-350:]!r}")

    def send(self, data):
        os.write(self.master, data)

    def resize(self, size):
        termios.tcsetwinsize(self.slave, size)
        self.process.send_signal(signal.SIGWINCH)

    def finish(self):
        self.send(b"q")
        self.expect(rb"\x1b\[\?1049l")
        if self.process.wait(timeout=4):
            raise RuntimeError(f"arcade exited with status {self.process.returncode}")
        if self.saved != tty_mode(self.slave):
            raise RuntimeError("arcade did not restore the TTY mode")
        for marker in (b"\x1b[?1049h", b"\x1b[?25l", b"\x1b[?25h", b"\x1b[?2004l"):
            if marker not in self.stream:
                raise RuntimeError(f"missing terminal transition {marker!r}")


def exercise(name, session):
    if name == "mines":
        session.send(b"f")
        session.expect(rb"Flags 1")
        session.send(b"f ")
        session.expect(rb"Flags 0   Revealed [1-9]\d*")
        session.send(b"r")
        session.expect(rb"Flags 0   Revealed 0")
    elif name == "blocks":
        session.send(b"\x1b[C\x1b[A ")
        session.expect(rb"Placed 1")
    elif name == "gomoku":
        session.send(b" ")
        session.expect(rb"Turn O   Stones 1")
        session.send(b"\x1b[")
        session.read(0.04)
        session.send(b"C ")
        session.expect(rb"Turn X   Stones 2")
    elif name == "snake":
        session.send(b"g")
        session.expect(rb"Apples [1-9]\d*", timeout=7)
        session.send(b"p")
        session.expect(rb"\[PAUSED\]")
    elif name == "match3":
        game = CATALOG[name].game(SEED)
        first, second = next(game.legal_swaps())
        x, y = first
        move = ARROWS["right"] if second[0] > x else ARROWS["down"]
        session.send(ARROWS["right"] * x + ARROWS["down"] * y + b" " + move + b" ")
        session.expect(rb"Moves 19   Match")
        session.expect(rb"Score [1-9]\d*/450")
    elif name == "merge":
        session.send(b"g")
        session.expect(rb"Score [1-9]\d*\s+Largest")
    elif name == "maze":
        game = CATALOG[name].game(SEED)
        session.send(ARROWS[route(game.player, game.exit, game.floor.__contains__)])
        session.expect(rb"Steps 1")
    else:
        session.send(ARROWS["down"] + b"\r")
        session.expect(rb"\x1b\[1;\d+HFalling Blocks")
        session.send(b"b")
        session.expect(rb"\x1b\[1;\d+HR-TERM ARCADE")


def tty_mode(fd):
    mode = termios.tcgetattr(fd)
    # macOS may transiently set PENDIN when restoring canonical input.
    mode[3] &= ~getattr(termios, "PENDIN", 0)
    return mode


def check(name):
    master, slave = pty.openpty()
    start = monotonic()
    process = None
    try:
        termios.tcsetwinsize(slave, NORMAL)
        saved = tty_mode(slave)
        command = [sys.executable, str(PLAY), "--seed", str(SEED), "--color", "truecolor"]
        if name in CATALOG:
            command.append(name)
        process = subprocess.Popen(command, stdin=slave, stdout=slave, stderr=slave,
                                   start_new_session=True)
        session = Session(master, slave, process, saved)
        title = CATALOG[name].title if name in CATALOG else "R-TERM ARCADE"
        session.expect(title.encode())
        if session.saved == tty_mode(slave):
            raise RuntimeError("arcade did not enter raw mode")
        if name != "menu":
            session.resize((8, 36))
            session.expect(b"Resize to 62x")
            session.resize(NORMAL)
            session.expect(title.encode())
        exercise(name, session)
        session.finish()
        return {"game": name, "passed": True, "seconds": round(monotonic() - start, 3),
                "pty_bytes": len(session.stream), "sync_frames": session.stream.count(SYNC_START)}
    except (OSError, RuntimeError, subprocess.SubprocessError) as error:
        return {"game": name, "passed": False, "error": str(error)}
    finally:
        if process is not None and process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=1)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
        os.close(master)
        os.close(slave)


def run(names, report):
    cases = ("menu", *names) if names == BUILTINS else names
    stream = report.open("x", encoding="utf-8") if report else None
    try:
        results = []
        for name in cases:
            row = check(name)
            results.append(row)
            detail = f"{row['sync_frames']} frames, {row['pty_bytes']} bytes" if row["passed"] else row["error"]
            print(f"{'PASS' if row['passed'] else 'FAIL'} {name:7} {detail}", flush=True)
        passed = all(row["passed"] for row in results)
        if stream:
            json.dump({"schema": 1, "seed": SEED, "passed": passed, "results": results}, stream, indent=2)
            stream.write("\n")
        return 0 if passed else 1
    finally:
        if stream:
            stream.close()
