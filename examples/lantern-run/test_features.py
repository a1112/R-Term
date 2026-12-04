import re
import unicodedata
import unittest

from features import feature_page


class Screen:
    """Model the commands used by the page and reject out-of-bounds writes."""

    def __init__(self, cols, rows):
        self.cols, self.rows = cols, rows
        self.cells = [[" "] * cols for _ in range(rows)]
        self.row = self.column = 0
        self.top, self.bottom = 0, rows - 1
        self.style = "0"
        self.synchronized = False
        self.scroll_count = 0

    def feed(self, frame):
        text = frame.decode("utf-8")
        position = 0
        while position < len(text):
            if text.startswith("\x1bD", position):
                if self.row == self.bottom:
                    self.cells.pop(self.top)
                    self.cells.insert(self.bottom, [" "] * self.cols)
                    self.scroll_count += 1
                else:
                    self.row += 1
                position += 2
                continue
            if text[position] == "\x1b":
                match = re.match(r"\x1b\[([?\d;]*)([A-Za-z])", text[position:])
                if not match:
                    raise AssertionError(f"unexpected escape sequence at {text[position:position + 20]!r}")
                parameters, command = match.groups()
                if command == "H":
                    row, column = (int(value) for value in parameters.split(";"))
                    self.row, self.column = row - 1, column - 1
                    assert 0 <= self.row < self.rows and 0 <= self.column < self.cols
                elif command == "J" and parameters == "2":
                    self.cells = [[" "] * self.cols for _ in range(self.rows)]
                elif command == "K" and parameters == "0":
                    for column in range(self.column, self.cols):
                        self.cells[self.row][column] = " "
                elif command == "r":
                    if parameters:
                        top, bottom = (int(value) for value in parameters.split(";"))
                        self.top, self.bottom = top - 1, bottom - 1
                    else:
                        self.top, self.bottom = 0, self.rows - 1
                    assert 0 <= self.top <= self.bottom < self.rows
                    self.row = self.column = 0
                elif command == "m":
                    self.style = parameters
                elif parameters == "?2026" and command in ("h", "l"):
                    self.synchronized = command == "h"
                else:
                    raise AssertionError(f"unexpected command {parameters}{command}")
                position += match.end()
                continue

            character = text[position]
            if unicodedata.category(character).startswith("M"):
                assert self.column > 0
                self.cells[self.row][self.column - 1] += character
            else:
                width = 2 if unicodedata.east_asian_width(character) in ("W", "F") else 1
                assert 0 <= self.row < self.rows
                # The page reserves the last column, including on the bottom row.
                assert 0 <= self.column and self.column + width <= self.cols - 1
                self.cells[self.row][self.column] = character
                if width == 2:
                    self.cells[self.row][self.column + 1] = ""
                self.column += width
            position += 1

    def line(self, row):
        return "".join(self.cells[row - 1])


class FeaturePageTests(unittest.TestCase):
    def test_real_scroll_and_erase_at_minimum_size(self):
        screen = Screen(48, 16)
        screen.feed(feature_page(48, 16, "truecolor", False, False))
        self.assertEqual(screen.scroll_count, 1)
        self.assertIn("01 ALPHA", screen.line(10)[:24])
        self.assertIn("02 BETA", screen.line(10)[24:])
        self.assertIn("02 BETA", screen.line(11)[:24])
        self.assertIn("03 GAMMA", screen.line(11)[24:])
        self.assertIn("03 GAMMA", screen.line(12)[:24])
        self.assertEqual(screen.line(12)[24:].strip(), "")
        self.assertIn("CLEARED", screen.line(7))
        self.assertNotIn("STALE", screen.line(7))
        self.assertIn("V  Return to game", screen.line(16))
        self.assertEqual((screen.top, screen.bottom, screen.style), (0, 15, "0"))

    def test_color_depth_unicode_and_synchronized_output(self):
        expected = {
            "truecolor": b"\x1b[38;2;255;130;109m",
            "256": b"\x1b[38;5;209m",
            "16": b"\x1b[91m",
        }
        for color in ("truecolor", "256", "16", "mono"):
            for ascii_graphics in (False, True):
                with self.subTest(color=color, ascii=ascii_graphics):
                    frame = feature_page(80, 24, color, ascii_graphics, True)
                    self.assertEqual(frame, feature_page(80, 24, color, ascii_graphics, True))
                    self.assertTrue(frame.startswith(b"\x1b[?2026h"))
                    self.assertTrue(frame.endswith(b"\x1b[?2026l"))
                    self.assertNotIn(b"\x1b]", frame)
                    if color in expected:
                        self.assertIn(expected[color], frame)
                    else:
                        self.assertNotIn(b"\x1b[38;", frame)
                    screen = Screen(80, 24)
                    screen.feed(frame)
                    self.assertFalse(screen.synchronized)
                    self.assertEqual((screen.top, screen.bottom, screen.style), (0, 23, "0"))
                    self.assertIn("V  Return to game", screen.line(24))
                    if ascii_graphics:
                        self.assertTrue(frame.isascii())
                        self.assertIn("ASCII", screen.line(5))
                    else:
                        self.assertIn("中", screen.line(5))
                        self.assertIn("e\u0301", screen.line(5))

    def test_small_and_narrow_viewports_do_not_wrap(self):
        for cols in (1, 2, 8, 16, 32, 47, 48, 80):
            for rows in (1, 2, 8, 15, 16, 24):
                with self.subTest(cols=cols, rows=rows):
                    screen = Screen(cols, rows)
                    screen.feed(feature_page(cols, rows, "16", False, False))
                    self.assertEqual((screen.top, screen.bottom, screen.style), (0, rows - 1, "0"))
                    if cols >= 20:
                        self.assertIn("V  Return to game", screen.line(rows))

    def test_invalid_arguments_are_rejected(self):
        for cols, rows, color in ((0, 16, "mono"), (48, 0, "mono"), (48, 16, "invalid")):
            with self.subTest(cols=cols, rows=rows, color=color):
                with self.assertRaises(ValueError):
                    feature_page(cols, rows, color, False, False)


if __name__ == "__main__":
    unittest.main()
