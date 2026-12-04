import fcntl
import os
import pty
import select
import signal
import struct
import subprocess
import sys
import termios
import time
import unittest

from console import Terminal, _InputDecoder


def terminal_mode_without_pending_input(fd):
    mode = termios.tcgetattr(fd)
    # macOS may transiently set PENDIN when returning to canonical mode.
    mode[3] &= ~getattr(termios, "PENDIN", 0)
    return mode


class InputTests(unittest.TestCase):
    def test_keys_and_split_sequences(self):
        decoder = _InputDecoder()
        data = b"wasd PRQcfymih?x,.g\x03\x1b[A\x1bOB\x1b[1;5C\x1b[D\x1b[I\x1b[O"
        events = []
        for byte in data:
            events.extend(decoder.feed(bytes([byte])))
        self.assertEqual(
            events,
            ["up", "left", "down", "right", "jump", "pause", "restart", "quit",
             "color", "diff", "sync", "mouse", "stats", "help", "help", "ascii",
             "slower", "faster", "demo", "quit", "up", "down", "right", "left",
             "focus_in", "focus_out"],
        )

    def test_paste_is_ignored_even_when_markers_are_split(self):
        decoder = _InputDecoder()
        events = []
        data = b"w\x1b[200~q\x1b[A" + b"a" * 20000 + b"\x1b[201~d"
        for offset in range(0, len(data), 3):
            events.extend(decoder.feed(data[offset : offset + 3]))
        self.assertEqual(events, ["up", "right"])
        self.assertLessEqual(len(decoder.pending), len(b"\x1b[201~"))

    def test_only_mouse_press_jumps(self):
        decoder = _InputDecoder()
        self.assertEqual(
            decoder.feed(b"\x1b[<0;10;12M\x1b[<0;10;12m\x1b[<32;10;12M\x1b[<64;10;12M"),
            ["jump"],
        )


class TerminalTests(unittest.TestCase):
    def test_raw_mode_mouse_resize_and_exception_cleanup(self):
        master, slave = pty.openpty()
        saved = terminal_mode_without_pending_input(slave)
        os.set_blocking(master, False)
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 30, 100, 0, 0))
        try:
            with self.assertRaisesRegex(ValueError, "intentional"):
                with Terminal(slave, slave) as terminal:
                    self.assertNotEqual(termios.tcgetattr(slave), saved)
                    self.assertEqual(terminal.size(), (100, 30))
                    terminal.set_mouse(True)
                    os.write(master, b"\x1b[C \x1b[<0;8;9M")
                    self.assertEqual(terminal.read(1), ["right", "jump", "jump"])
                    os.kill(os.getpid(), signal.SIGWINCH)
                    self.assertEqual(terminal.read(1), ["resize"])
                    raise ValueError("intentional")
            self.assertEqual(terminal_mode_without_pending_input(slave), saved)
            output = os.read(master, 8192)
            for sequence in (b"\x1b[?1049h", b"\x1b[?1000h", b"\x1b[?1000l", b"\x1b[?1049l"):
                self.assertIn(sequence, output)
        finally:
            os.close(master)
            os.close(slave)

    def test_termination_signals_restore_terminal(self):
        for signum in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
            with self.subTest(signal=signum):
                self.check_signal_cleanup(signum)

    def check_signal_cleanup(self, signum):
        master, slave = pty.openpty()
        saved = terminal_mode_without_pending_input(slave)
        program = (
            "import os,time\nfrom console import Terminal\n"
            "with Terminal():\n os.write(1,b'READY')\n time.sleep(30)\n"
        )
        process = subprocess.Popen(
            [sys.executable, "-c", program], stdin=slave, stdout=slave, stderr=slave,
            cwd=os.path.dirname(__file__),
        )
        output = b""
        try:
            deadline = time.monotonic() + 5
            while b"READY" not in output and time.monotonic() < deadline:
                if select.select([master], [], [], 0.1)[0]:
                    output += os.read(master, 8192)
            self.assertIn(b"READY", output)
            process.send_signal(signum)
            self.assertNotEqual(process.wait(timeout=5), 0)
            self.assertEqual(terminal_mode_without_pending_input(slave), saved)
            while select.select([master], [], [], 0)[0]:
                output += os.read(master, 8192)
            self.assertIn(b"\x1b[?1049l", output)
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()
            os.close(master)
            os.close(slave)

    def test_suspend_restores_terminal_and_resume_reenters_raw_mode(self):
        master, slave = pty.openpty()
        saved = terminal_mode_without_pending_input(slave)
        game = (
            "import os\nfrom console import Terminal\n"
            "with Terminal() as terminal:\n"
            " os.write(1,b'GAME_READY')\n"
            " while True:\n"
            "  if 'resize' in terminal.read(0.25): os.write(1,b'GAME_RESUMED')\n"
        )
        # The helper acts as a shell in the same session but a different
        # process group, so SIGTSTP has real job-control semantics.
        shell = (
            "import os,subprocess,sys\n"
            f"child=subprocess.Popen([sys.executable,'-c',{game!r}], preexec_fn=os.setpgrp)\n"
            "os.write(1,('CHILD=%d\\n' % child.pid).encode())\n"
            "pid,status=os.waitpid(child.pid,os.WUNTRACED)\n"
            "os.write(1,b'GAME_STOPPED' if os.WIFSTOPPED(status) else b'GAME_EXITED')\n"
            "if os.WIFSTOPPED(status): os.waitpid(child.pid,0)\n"
        )
        process = subprocess.Popen(
            [sys.executable, "-c", shell], stdin=slave, stdout=slave, stderr=slave,
            cwd=os.path.dirname(__file__), start_new_session=True,
        )
        output = bytearray()
        child_pid = None

        def read_until(marker):
            deadline = time.monotonic() + 5
            while marker not in output and time.monotonic() < deadline:
                if select.select([master], [], [], 0.1)[0]:
                    output.extend(os.read(master, 8192))
            self.assertIn(marker, output)

        try:
            read_until(b"GAME_READY")
            read_until(b"CHILD=")
            read_until(b"\n")
            marker = bytes(output).split(b"CHILD=", 1)[1].splitlines()[0]
            child_pid = int(marker)
            os.kill(child_pid, signal.SIGTSTP)
            read_until(b"GAME_STOPPED")
            self.assertEqual(terminal_mode_without_pending_input(slave), saved)
            os.kill(child_pid, signal.SIGCONT)
            read_until(b"GAME_RESUMED")
            self.assertNotEqual(terminal_mode_without_pending_input(slave), saved)
            os.kill(child_pid, signal.SIGTERM)
            process.wait(timeout=5)
            child_pid = None
            self.assertEqual(terminal_mode_without_pending_input(slave), saved)
        finally:
            if child_pid is not None:
                try:
                    os.kill(child_pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
            if process.poll() is None:
                process.kill()
                process.wait()
            os.close(master)
            os.close(slave)


if __name__ == "__main__":
    unittest.main()
