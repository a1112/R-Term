"""A deterministic ANSI feature page for the interactive game."""

from __future__ import annotations

import unicodedata


_RESET = b"\x1b[0m"
_COLORS = {
    "truecolor": ("38;2;255;130;109", "38;2;113;218;186", "38;2;121;179;255", "38;2;244;209;114"),
    "256": ("38;5;209", "38;5;79", "38;5;111", "38;5;221"),
    "16": ("91", "92", "94", "93"),
    "mono": ("0", "0", "0", "0"),
}


def _clip(text: str, cells: int) -> tuple[str, int]:
    """Clip the page's single, wide, and combining characters by cell width."""
    result = []
    used = 0
    for character in text:
        if unicodedata.category(character).startswith("M"):
            width = 0
        elif unicodedata.east_asian_width(character) in ("W", "F"):
            width = 2
        else:
            width = 1
        if used + width > cells:
            break
        result.append(character)
        used += width
    return "".join(result), used


def feature_page(
    cols: int, rows: int, color: str, ascii_graphics: bool, synchronized: bool
) -> bytes:
    """Return a complete feature page, restoring SGR and scrolling margins.

    Small terminals receive a clipped notice and footer. The full display fits
    48 columns by 16 rows and reserves the last column to prevent wrapping.
    """
    if cols < 1 or rows < 1:
        raise ValueError("terminal dimensions must be positive")
    if color not in _COLORS:
        raise ValueError("color must be truecolor, 256, 16, or mono")

    frame = bytearray(b"\x1b[?2026h" if synchronized else b"")
    frame.extend(b"\x1b[0m\x1b[r\x1b[2J")

    def put(row: int, column: int, segments: tuple[tuple[str, str], ...]) -> None:
        available = cols - column  # Do not write into the last column.
        if row < 1 or row > rows or available <= 0:
            return
        frame.extend(f"\x1b[{row};{column}H".encode())
        for text, style in segments:
            clipped, used = _clip(text, available)
            if not clipped:
                break
            if style:
                frame.extend(f"\x1b[{style}m".encode())
            frame.extend(clipped.encode("utf-8"))
            if style:
                frame.extend(_RESET)
            available -= used
            if not available:
                break

    def line(row: int, text: str, style: str = "") -> None:
        put(row, 2, ((text, style),))

    if cols >= 48 and rows >= 16:
        line(1, "TERMINAL FEATURES", "1")
        line(2, f"Color: {color}    Text: {'ASCII' if ascii_graphics else 'UTF-8'}")
        put(3, 2, (
            ("SGR  ", ""), ("BOLD ", "1"), ("DIM ", "2"), ("ITALIC ", "3"),
            ("UNDER ", "4"), ("INVERSE", "7"),
        ))
        put(4, 2, (
            ("COLOR  ", ""), ("CORAL ", _COLORS[color][0]),
            ("MINT ", _COLORS[color][1]), ("BLUE ", _COLORS[color][2]),
            ("GOLD", _COLORS[color][3]),
        ))
        if ascii_graphics:
            line(5, "ASCII   A [1]   ## [2]   e' [2]")
            line(6, "CELLS   |A |##|e'|  two cells per box")
        else:
            line(5, "UTF-8   A [1]   中 [2]   e\u0301 [1]")
            line(6, "CELLS   |A |中|e\u0301 |  two cells per box")

        line(7, "CUP / EL")
        put(7, 14, (("STALE-TEXT-TO-ERASE", ""),))
        frame.extend(b"\x1b[7;14H\x1b[0K")
        put(7, 14, (("CLEARED (EL 0)", ""),))

        right = cols // 2 + 3
        line(9, "SCROLL  BEFORE", "1")
        put(9, right, (("AFTER", "1"),))
        for row, text in ((10, "01 ALPHA"), (11, "02 BETA"), (12, "03 GAMMA")):
            put(row, right, ((text, ""),))
        # Index at the bottom of this three-line region scrolls the actual
        # terminal cells. Restore the full viewport before painting labels.
        frame.extend(b"\x1b[10;12r\x1b[12;1H\x1bD\x1b[r")
        for row, text in ((10, "01 ALPHA"), (11, "02 BETA"), (12, "03 GAMMA")):
            line(row, text)
        line(13, "CSI 10;12 r + IND at bottom")
        line(14, "The last result line is blank.")
    elif rows > 1:
        line(1, "TERMINAL FEATURES", "1")
        if rows > 2:
            line(2, "Resize to 48 x 16 for the full page")

    # Keep the return control outside the scrolling region, even in a tiny
    # viewport. SGR and the default margins are restored before returning.
    frame.extend(b"\x1b[0m\x1b[r")
    put(rows, 1, ((" V  Return to game ", "7"),))
    frame.extend(_RESET)
    if synchronized:
        frame.extend(b"\x1b[?2026l")
    return bytes(frame)
