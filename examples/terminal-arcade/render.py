"""ANSI rendering for a terminal cell grid."""

import os


PALETTE = {
    "muted": (90, 245, (135, 151, 170)),
    "rose": (91, 204, (255, 102, 141)),
    "amber": (93, 221, (255, 201, 101)),
    "lime": (92, 113, (156, 220, 112)),
    "aqua": (96, 80, (99, 223, 211)),
    "blue": (94, 75, (111, 160, 255)),
    "violet": (95, 177, (210, 145, 255)),
    "white": (97, 255, (241, 245, 251)),
}
SYNC_START = b"\x1b[?2026h"
SYNC_END = b"\x1b[?2026l"


def default_color():
    term = os.environ.get("TERM", "")
    if "NO_COLOR" in os.environ or term == "dumb":
        return "mono"
    if os.environ.get("COLORTERM", "").lower() in ("truecolor", "24bit") or "direct" in term:
        return "truecolor"
    return "256" if "256color" in term else "16"


class Renderer:
    def __init__(self, color, redraw, sync, ascii_only):
        self.redraw, self.sync = redraw, sync
        self.previous = ()
        self.column = 1
        self.styles = {}
        self.border = ("+", "-", "+", "|", "+", "+") if ascii_only else ("┌", "─", "┐", "│", "└", "┘")
        for name, (ansi, index, rgb) in PALETTE.items():
            if color == "truecolor":
                self.styles[name] = "38;2;" + ";".join(map(str, rgb))
            elif color == "256":
                self.styles[name] = f"38;5;{index}"
            elif color == "16":
                self.styles[name] = str(ansi)

    def style(self, value, color, marked=False):
        codes = [self.styles[color]] if color in self.styles else []
        if marked:
            codes.append("7")
        return f"\x1b[{';'.join(codes)}m{value}\x1b[0m" if codes else value

    def game_lines(self, title, game, mode):
        top_left, horizontal, top_right, vertical, bottom_left, bottom_right = self.border
        rule = horizontal * (game.width * game.cell_width)
        edge = self.style(vertical, "blue")
        grid = []
        for row in game.board():
            cells = (self.style(cell.text.ljust(game.cell_width), cell.color, cell.marked) for cell in row)
            grid.append(edge + "".join(cells) + edge)
        return (
            title + self.style(mode, "aqua"),
            self.style(top_left + rule + top_right, "blue"),
            *grid,
            self.style(bottom_left + rule + bottom_right, "blue"),
            self.style(game.info, "white"),
            self.style(game.status, "amber") if game.status else "",
            game.controls,
            self.style("G Demo   P Pause   R Restart   B Menu   Q Quit", "muted"),
        )

    def frame(self, lines, column, reset=False):
        lines = tuple(lines)
        reset = reset or column != self.column
        if not reset and lines == self.previous:
            return b""
        chunks = ["\x1b[2J"] if reset else []
        for index in range(max(len(lines), 0 if reset else len(self.previous))):
            line = lines[index] if index < len(lines) else ""
            old = self.previous[index] if index < len(self.previous) else None
            if reset or self.redraw == "full" or line != old:
                chunks.append(f"\x1b[{index + 1};{column}H{line}\x1b[K")
        self.previous = lines
        self.column = column
        data = "".join(chunks).encode()
        return SYNC_START + data + SYNC_END if self.sync else data
