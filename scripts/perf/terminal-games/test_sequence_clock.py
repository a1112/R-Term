import json
import os
from pathlib import Path
import pty
import select
import subprocess
import sys
import tempfile
import termios
import time
import tty
import unittest

import sequence


class SequenceClockTests(unittest.TestCase):
    def exercise_generator(self, clock):
        master, slave = pty.openpty()
        tty.setraw(slave)
        termios.tcsetwinsize(slave, (24, 80))
        process = None
        try:
            with tempfile.TemporaryDirectory() as directory:
                log = Path(directory) / "source.jsonl"
                command = [sys.executable, Path(sequence.__file__), "--fps", "120", "--log", log]
                if clock is not None:
                    command.extend(["--clock", clock])
                process = subprocess.Popen(command, stdin=slave, stdout=slave, stderr=subprocess.PIPE)
                os.close(slave)
                slave = None
                data = bytearray()
                deadline = time.monotonic() + 4
                end = b"\x1b[?2026l"
                while data.count(end) < 8 and process.poll() is None and time.monotonic() < deadline:
                    if select.select([master], [], [], 0.05)[0]:
                        data.extend(os.read(master, 65536))
                self.assertGreaterEqual(data.count(end), 8, "generator did not emit enough frames")
                process.terminate()
                while process.poll() is None and time.monotonic() < deadline:
                    if select.select([master], [], [], 0.05)[0]:
                        try:
                            chunk = os.read(master, 65536)
                        except OSError:
                            break
                        if not chunk:
                            break
                        data.extend(chunk)
                self.assertEqual(process.wait(timeout=2), 0, process.stderr.read().decode())
                while select.select([master], [], [], 0)[0]:
                    try:
                        chunk = os.read(master, 65536)
                    except OSError:
                        break
                    if not chunk:
                        break
                    data.extend(chunk)
                records = [json.loads(line) for line in log.read_text().splitlines()]
                self.assertGreaterEqual(len(records), 8)
                self.assertEqual(set(records[0]), {"id", "number", "started", "finished"})
                parts = bytes(data).split(b"\x1b[?2026h")
                for index, record in enumerate(records[:8], start=1):
                    observed = b"\x1b[?2026h" + parts[index].split(end, 1)[0] + end
                    self.assertEqual(observed, sequence.frame(record["id"], 24, 80))
                    self.assertEqual(record["id"], record["number"] % sequence.MODULUS)
                    self.assertLessEqual(record["started"], record["finished"])
                self.assertTrue(all(a["number"] < b["number"] for a, b in zip(records, records[1:])))
        finally:
            if slave is not None:
                os.close(slave)
            if process is not None:
                if process.poll() is None:
                    process.kill()
                    process.wait()
                process.stderr.close()
            os.close(master)

    def test_default_clock_keeps_original_frame_and_log_format(self):
        self.exercise_generator(None)

    @unittest.skipUnless(sys.platform == "darwin", "strict dispatch timer requires macOS")
    def test_precise_clock_keeps_original_frame_and_log_format(self):
        self.exercise_generator("precise")

    @unittest.skipUnless(sys.platform == "darwin", "strict dispatch timer requires macOS")
    def test_precise_clock_counts_slots_while_consumer_is_delayed(self):
        clock = sequence.PreciseClock(120)
        try:
            clock.start()
            first = clock.wait()
            time.sleep(0.08)
            later = clock.wait()
            self.assertGreaterEqual(later - first, 4)
        finally:
            clock.close()


if __name__ == "__main__":
    unittest.main()
