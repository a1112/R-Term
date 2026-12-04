"""Emit numbered synchronized terminal frames for the visible-frame benchmark.

Twenty contrasting bands encode ten bits. Each bit is followed by its inverse,
so the capture process can reject damaged or partially updated codes.
"""
import argparse
import ctypes
import json
import math
import os
import signal
import sys
import termios
import threading
import time

BITS = 10
BANDS = BITS * 2
MODULUS = 1 << BITS
DARK = b"\x1b[48;2;16;16;16m"
LIGHT = b"\x1b[48;2;240;240;240m"


class PreciseClock:
    """A strict macOS dispatch timer that drops queued, expired ticks."""

    def __init__(self, fps):
        if sys.platform != "darwin":
            raise RuntimeError("--clock precise requires macOS")
        self._dispatch = ctypes.CDLL("/usr/lib/system/libdispatch.dylib")
        dispatch = self._dispatch
        dispatch.dispatch_queue_create.argtypes = [ctypes.c_char_p, ctypes.c_void_p]
        dispatch.dispatch_queue_create.restype = ctypes.c_void_p
        dispatch.dispatch_source_create.argtypes = [
            ctypes.c_void_p, ctypes.c_size_t, ctypes.c_ulong, ctypes.c_void_p,
        ]
        dispatch.dispatch_source_create.restype = ctypes.c_void_p
        dispatch.dispatch_source_set_event_handler_f.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
        dispatch.dispatch_source_set_cancel_handler_f.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
        dispatch.dispatch_set_context.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
        dispatch.dispatch_source_get_data.argtypes = [ctypes.c_void_p]
        dispatch.dispatch_source_get_data.restype = ctypes.c_ulong
        dispatch.dispatch_source_set_timer.argtypes = [
            ctypes.c_void_p, ctypes.c_uint64, ctypes.c_uint64, ctypes.c_uint64,
        ]
        dispatch.dispatch_time.argtypes = [ctypes.c_uint64, ctypes.c_int64]
        dispatch.dispatch_time.restype = ctypes.c_uint64
        for name in ("dispatch_source_set_event_handler_f", "dispatch_source_set_cancel_handler_f",
                     "dispatch_set_context", "dispatch_source_set_timer"):
            getattr(dispatch, name).restype = None
        for name in ("dispatch_resume", "dispatch_source_cancel", "dispatch_release"):
            getattr(dispatch, name).argtypes = [ctypes.c_void_p]
            getattr(dispatch, name).restype = None

        self._tick_signal = threading.Event()
        self._tick_lock = threading.Lock()
        self._tick_count = [0]
        self._cancelled = threading.Event()
        callback_type = ctypes.CFUNCTYPE(None, ctypes.c_void_p)
        tick_signal, tick_lock, tick_count = self._tick_signal, self._tick_lock, self._tick_count
        cancelled = self._cancelled

        def on_tick(context):
            # GCD reports how many timer slots elapsed, even when callbacks
            # coalesce while the sender is blocked on the PTY.
            count = dispatch.dispatch_source_get_data(context)
            with tick_lock:
                tick_count[0] += count
                tick_signal.set()

        def on_cancel(_context):
            cancelled.set()

        self._on_tick = callback_type(on_tick)
        self._on_cancel = callback_type(on_cancel)
        self._queue = dispatch.dispatch_queue_create(b"org.rterm.sequence.timer", None)
        if not self._queue:
            raise RuntimeError("could not create dispatch timer queue")
        timer_type = ctypes.addressof(ctypes.c_byte.in_dll(dispatch, "_dispatch_source_type_timer"))
        self._timer = dispatch.dispatch_source_create(timer_type, 0, 1, self._queue)
        if not self._timer:
            dispatch.dispatch_release(self._queue)
            raise RuntimeError("could not create dispatch timer")
        dispatch.dispatch_set_context(self._timer, self._timer)
        dispatch.dispatch_source_set_event_handler_f(self._timer, self._on_tick)
        dispatch.dispatch_source_set_cancel_handler_f(self._timer, self._on_cancel)
        self._interval_ns = round(1_000_000_000 / fps)

    def start(self):
        epoch = time.monotonic()
        self._dispatch.dispatch_source_set_timer(
            self._timer, self._dispatch.dispatch_time(0, 0), self._interval_ns, 0,
        )
        self._dispatch.dispatch_resume(self._timer)
        return epoch

    def wait(self):
        self._tick_signal.wait()
        with self._tick_lock:
            tick_number = self._tick_count[0] - 1
            self._tick_signal.clear()
        return tick_number

    def close(self):
        self._dispatch.dispatch_source_cancel(self._timer)
        # The cancellation handler runs only after the last timer callback, so
        # its Python callback remains alive until the native queue is quiescent.
        self._cancelled.wait()
        self._dispatch.dispatch_release(self._timer)
        self._dispatch.dispatch_release(self._queue)


def frame(sequence, rows, columns):
    value = sequence % MODULUS
    bands = []
    for bit in range(BITS):
        enabled = (value >> bit) & 1
        bands.extend((enabled, 1 - enabled))
    # Do not write the final column, which can cause terminal auto-wrap.
    cell_count = columns - 1
    spans = []
    for index, enabled in enumerate(bands):
        start = math.ceil(index * columns / BANDS)
        end = min(cell_count, math.ceil((index + 1) * columns / BANDS))
        spans.append((LIGHT if enabled else DARK) + b" " * max(0, end - start))
    line = b"".join(spans)
    content = b"".join(f"\x1b[{row};1H".encode() + line for row in range(1, rows + 1))
    return b"\x1b[?2026h" + content + b"\x1b[0m\x1b[?2026l"


def write_all(fd, data):
    pending = memoryview(data)
    while pending:
        pending = pending[os.write(fd, pending):]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--fps", type=int, required=True)
    parser.add_argument("--log", required=True)
    parser.add_argument("--clock", choices=("sleep", "precise"), default="sleep",
                        help="precise selects the macOS strict dispatch timer")
    args = parser.parse_args()
    rows, columns = termios.tcgetwinsize(1)
    if rows < 24 or columns < 80 or not 1 <= args.fps <= 240:
        raise RuntimeError("sequence benchmark requires at least 80x24 cells and 1–240 FPS")

    # The frames are generated before warmup and timing.
    frames = [frame(index, rows, columns) for index in range(MODULUS)]
    recorded = []
    def stop(_signum, _frame):
        raise SystemExit(0)
    signal.signal(signal.SIGTERM, stop)
    signal.signal(signal.SIGHUP, stop)
    write_all(1, b"\x1b]2;RTERM SEQUENCE\x07\x1b[?1049h\x1b[?25l")
    clock = PreciseClock(args.fps) if args.clock == "precise" else None
    epoch = clock.start() if clock else time.monotonic()
    frame_number = 0
    interval = 1 / args.fps
    try:
        while True:
            if clock:
                tick_number = clock.wait()
                if tick_number < frame_number:
                    continue
                frame_number = tick_number
            else:
                deadline = epoch + frame_number * interval
                delay = deadline - time.monotonic()
                if delay > 0:
                    time.sleep(delay)
            started = time.monotonic()
            write_all(1, frames[frame_number % MODULUS])
            finished = time.monotonic()
            recorded.append({"id": frame_number % MODULUS, "number": frame_number,
                             "started": started, "finished": finished})
            frame_number = max(frame_number + 1, math.floor((finished - epoch) / interval) + 1)
    finally:
        if clock:
            clock.close()
        with open(args.log, "w", encoding="utf-8") as output:
            for item in recorded:
                output.write(json.dumps(item) + "\n")


if __name__ == "__main__":
    main()
