"""Exercise the playable entry point using a real POSIX PTY."""
import os
from pathlib import Path
import pty
import select
import signal
import subprocess
import sys
import termios
import time
import unittest

from play import next_deadline


PLAY = Path(__file__).with_name("play.py")


class PlayTests(unittest.TestCase):
    def test_deadlines_skip_missed_slots_without_drifting_or_bursting(self):
        origin = 1000.0
        interval = 1 / 120
        deadline = origin
        for work_time in (.002, .0085, .003, .026, .004) * 100:
            finished = deadline + work_time
            deadline = next_deadline(deadline, finished, 120)
            self.assertGreater(deadline, finished)
            self.assertLessEqual(deadline - finished, interval + 1e-10)
            frame_slot = (deadline - origin) / interval
            self.assertAlmostEqual(frame_slot, round(frame_slot), places=6)

    def test_deadline_rebases_cleanly_at_a_new_rate(self):
        start = 20.0
        first = next_deadline(start, start + .002, 120)
        self.assertAlmostEqual(first, start + 1 / 120)
        switched_at = 20.25
        after_switch = next_deadline(switched_at, switched_at + .002, 30)
        self.assertAlmostEqual(after_switch, switched_at + 1 / 30)

    def test_controls_pause_resize_resume_and_exit(self):
        master, slave = pty.openpty()
        proc = None
        try:
            termios.tcsetwinsize(slave, (32, 121))
            before = termios.tcgetattr(slave)
            proc = subprocess.Popen([sys.executable, PLAY, "--fps", "30", "--redraw", "full"],
                                    stdin=slave, stdout=slave, stderr=slave, start_new_session=True)

            def until(marker):
                output = bytearray()
                deadline = time.monotonic() + 4
                while marker not in output:
                    left = deadline - time.monotonic()
                    self.assertGreater(left, 0, msg=f"never received {marker!r}")
                    if select.select([master], [], [], left)[0]:
                        output.extend(os.read(master, 65536))
                return bytes(output)

            until(b"LANTERN RUN")
            os.write(master, b"v")
            until(b"TERMINAL FEATURES")
            os.write(master, b"x")
            until(b"Text: ASCII")
            os.write(master, b"vx")
            until(b"LANTERN RUN")
            os.write(master, b"h")
            until(b"CONTROLS")
            # Finish the help frame. With no input the paused game makes no more writes.
            drain_deadline = time.monotonic() + 2
            while select.select([master], [], [], .08)[0]:
                self.assertLess(time.monotonic(), drain_deadline, "paused game continued writing frames")
                os.read(master, 65536)
            self.assertFalse(select.select([master], [], [], .08)[0])
            os.write(master, b"\x1b[200~q\x1b[201~h")
            until(b"LANTERN RUN")
            os.write(master, b"\x1b[O")
            until(b"Focus the terminal to resume")
            os.write(master, b"\x1b[I")
            until(b"LANTERN RUN")
            termios.tcsetwinsize(slave, (10, 38))
            proc.send_signal(signal.SIGWINCH)
            until(b"Resize to 48 x 16")
            termios.tcsetwinsize(slave, (32, 121))
            proc.send_signal(signal.SIGWINCH)
            until(b"LANTERN RUN")
            os.write(master, b"d p")
            until(b"PAUSED")
            os.write(master, b"q")
            until(b"\x1b[?1049l")
            self.assertEqual(proc.wait(timeout=4), 0)
            restored = termios.tcgetattr(slave)
            self.assertEqual(before[:3], restored[:3])
            self.assertEqual(before[3] & (termios.ECHO | termios.ICANON),
                             restored[3] & (termios.ECHO | termios.ICANON))
        finally:
            if proc is not None and proc.poll() is None:
                proc.kill()
                proc.wait()
            os.close(master)
            os.close(slave)


if __name__ == "__main__":
    unittest.main()
