"""Small POSIX terminal interface for Lantern Run.

The game writes terminal control sequences as bytes. Input is returned as named
events so an incomplete escape sequence can safely span multiple reads.
"""

from __future__ import annotations

import os
import re
import select
import signal
import sys
import termios
import tty


_PASTE_START = b"\x1b[200~"
_PASTE_END = b"\x1b[201~"
_MOUSE = re.compile(rb"\x1b\[<(\d+);(\d+);(\d+)([Mm])\Z")
_ARROW = re.compile(rb"\x1b\[[0-9;]*([ABCD])\Z")
_DIRECTIONS = {ord("A"): "up", ord("B"): "down", ord("C"): "right", ord("D"): "left"}
_KEYS = {
    ord("w"): "up",
    ord("s"): "down",
    ord("a"): "left",
    ord("d"): "right",
    ord(" "): "jump",
    ord("p"): "pause",
    ord("r"): "restart",
    ord("q"): "quit",
    3: "quit",
    ord("c"): "color",
    ord("f"): "diff",
    ord("y"): "sync",
    ord("m"): "mouse",
    ord("i"): "stats",
    ord("h"): "help",
    ord("v"): "features",
    ord("?"): "help",
    ord("x"): "ascii",
    ord(","): "slower",
    ord("."): "faster",
    ord("g"): "demo",
    26: "suspend",
}

_ENTER = b"\x1b[?1049h\x1b[?25l\x1b[?7l\x1b[?1004h\x1b[?2004h"
_LEAVE = (
    b"\x1b[?2026l\x1b[?1000l\x1b[?1006l\x1b[?1004l\x1b[?2004l"
    b"\x1b[?7h\x1b[?25h\x1b[0m\x1b[?1049l"
)
_MOUSE_ON = b"\x1b[?1000h\x1b[?1006h"
_MOUSE_OFF = b"\x1b[?1000l\x1b[?1006l"


class _InputDecoder:
    def __init__(self, keymap: dict[int, str] | None = None) -> None:
        self.keymap = _KEYS if keymap is None else keymap
        self.pending = bytearray()
        self.pasting = False

    def feed(self, data: bytes) -> list[str]:
        self.pending.extend(data)
        events: list[str] = []
        while self.pending:
            if self.pasting:
                end = self.pending.find(_PASTE_END)
                if end < 0:
                    # Retain enough bytes to recognize an end marker split
                    # across reads, without buffering an arbitrarily large paste.
                    del self.pending[: max(0, len(self.pending) - len(_PASTE_END) + 1)]
                    break
                del self.pending[: end + len(_PASTE_END)]
                self.pasting = False
                continue

            if self.pending[0] != 0x1B:
                key = self.pending.pop(0)
                if ord("A") <= key <= ord("Z"):
                    key += ord("a") - ord("A")
                event = self.keymap.get(key)
                if event:
                    events.append(event)
                continue

            if len(self.pending) == 1:
                break
            if self.pending[1] == ord("O"):
                if len(self.pending) < 3:
                    break
                event = _DIRECTIONS.get(self.pending[2])
                del self.pending[:3]
                if event:
                    events.append(event)
                continue
            if self.pending[1] != ord("["):
                # A standalone Escape must not consume a following letter.
                del self.pending[0]
                continue

            end = next(
                (i for i in range(2, len(self.pending)) if 0x40 <= self.pending[i] <= 0x7E),
                None,
            )
            if end is None:
                # A malformed or incomplete control sequence should not grow
                # the buffer without limit.
                if len(self.pending) > 128:
                    self.pending.clear()
                break
            sequence = bytes(self.pending[: end + 1])
            del self.pending[: end + 1]
            if sequence == _PASTE_START:
                self.pasting = True
            elif sequence == b"\x1b[I":
                events.append("focus_in")
            elif sequence == b"\x1b[O":
                events.append("focus_out")
            elif arrow := _ARROW.fullmatch(sequence):
                events.append(_DIRECTIONS[arrow.group(1)[0]])
            elif mouse := _MOUSE.fullmatch(sequence):
                button = int(mouse.group(1))
                if mouse.group(4) == b"M" and button & 0x63 == 0:
                    events.append("jump")
        return events


class Terminal:
    """Own the terminal until the context exits.

    ``size()`` returns ``(columns, rows)``. ``read(timeout)`` returns named
    input events and ``write(bytes)`` sends an entire buffer. Mouse reporting is
    initially disabled and can be changed with ``set_mouse(bool)``.
    """

    def __init__(self, input_fd: int | None = None, output_fd: int | None = None,
                 *, keymap: dict[int, str] | None = None) -> None:
        self.input_fd = sys.stdin.fileno() if input_fd is None else input_fd
        self.output_fd = sys.stdout.fileno() if output_fd is None else output_fd
        self.mouse_enabled = False
        self._decoder = _InputDecoder(keymap)
        self._saved_mode: list | None = None
        self._saved_handlers: dict[int, object] = {}
        self._wake_read: int | None = None
        self._wake_write: int | None = None
        self._active = False
        self._resize_pending = False

    def __enter__(self) -> Terminal:
        if not os.isatty(self.input_fd) or not os.isatty(self.output_fd):
            raise RuntimeError("Lantern Run requires an interactive POSIX terminal")
        self._saved_mode = termios.tcgetattr(self.input_fd)
        try:
            self._wake_read, self._wake_write = os.pipe()
            os.set_blocking(self._wake_read, False)
            os.set_blocking(self._wake_write, False)
            for name, handler in (
                ("SIGINT", self._terminate),
                ("SIGTERM", self._terminate),
                ("SIGHUP", self._terminate),
                ("SIGWINCH", self._resize),
                ("SIGTSTP", self._suspend),
                ("SIGCONT", self._resume),
            ):
                sig = getattr(signal, name, None)
                if sig is not None:
                    self._saved_handlers[sig] = signal.getsignal(sig)
                    signal.signal(sig, handler)
            self._activate()
        except BaseException:
            self._restore()
            raise
        return self

    def __exit__(self, exc_type: object, exc: object, traceback: object) -> None:
        self._restore()

    def _activate(self) -> None:
        if self._active:
            return
        tty.setraw(self.input_fd, termios.TCSANOW)
        self._active = True
        self.write(_ENTER + (_MOUSE_ON if self.mouse_enabled else b""))

    def _deactivate(self) -> None:
        if not self._active:
            return
        self._active = False
        try:
            self.write(_LEAVE)
        except OSError:
            pass
        finally:
            if self._saved_mode is not None:
                try:
                    termios.tcsetattr(self.input_fd, termios.TCSANOW, self._saved_mode)
                except OSError:
                    # A hangup can close the terminal before cleanup runs.
                    pass

    def _restore(self) -> None:
        for sig, old_handler in self._saved_handlers.items():
            signal.signal(sig, old_handler)
        self._saved_handlers.clear()
        try:
            self._deactivate()
        finally:
            for fd in (self._wake_read, self._wake_write):
                if fd is not None:
                    os.close(fd)
            self._wake_read = self._wake_write = None

    def _wake(self) -> None:
        if self._wake_write is not None:
            try:
                os.write(self._wake_write, b"\0")
            except (BlockingIOError, OSError):
                pass

    def _terminate(self, signum: int, _frame: object) -> None:
        if signum == signal.SIGINT:
            raise KeyboardInterrupt
        raise SystemExit(128 + signum)

    def _resize(self, _signum: int, _frame: object) -> None:
        self._resize_pending = True
        self._wake()

    def _suspend(self, _signum: int, _frame: object) -> None:
        self._deactivate()
        signal.signal(signal.SIGTSTP, signal.SIG_DFL)
        try:
            os.kill(os.getpid(), signal.SIGTSTP)
        finally:
            signal.signal(signal.SIGTSTP, self._suspend)
            self._resume(signal.SIGCONT, None)

    def _resume(self, _signum: int, _frame: object) -> None:
        self._activate()
        self._resize_pending = True
        self._wake()

    def size(self) -> tuple[int, int]:
        dimensions = os.get_terminal_size(self.output_fd)
        return dimensions.columns, dimensions.lines

    def read(self, timeout: float = 0.0) -> list[str]:
        if self._wake_read is None:
            raise RuntimeError("terminal is not active")
        readable, _, _ = select.select([self.input_fd, self._wake_read], [], [], max(timeout, 0.0))
        if self._wake_read in readable:
            try:
                while os.read(self._wake_read, 1024):
                    pass
            except BlockingIOError:
                pass
        events = []
        if self.input_fd in readable:
            data = os.read(self.input_fd, 4096)
            events = self._decoder.feed(data) if data else ["quit"]
        if "suspend" in events:
            events = [event for event in events if event != "suspend"]
            self._suspend(signal.SIGTSTP, None)
        if self._resize_pending:
            self._resize_pending = False
            events.append("resize")
        return events

    def write(self, data: bytes) -> None:
        remaining = memoryview(data)
        while remaining:
            written = os.write(self.output_fd, remaining)
            if written == 0:
                raise OSError("terminal write returned zero bytes")
            remaining = remaining[written:]

    def set_mouse(self, enabled: bool) -> None:
        enabled = bool(enabled)
        if enabled != self.mouse_enabled:
            self.mouse_enabled = enabled
            if self._active:
                self.write(_MOUSE_ON if enabled else _MOUSE_OFF)
