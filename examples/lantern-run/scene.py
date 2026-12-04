"""Draw Lantern Run into a terminal using a compact, retained cell buffer.

The renderer owns no terminal modes. The caller controls the alternate screen,
cursor visibility and terminal size, and writes the bytes returned by render().
"""

from __future__ import annotations

import math
from typing import Any


# The palette is shared by all color modes so the scene has the same structure
# on terminals with fewer colors. Index zero is also the HUD background.
PALETTE = (
    (14, 20, 34),    # ink
    (24, 34, 52),    # HUD and panels
    (35, 48, 68),    # panel border
    (228, 232, 220), # text
    (142, 157, 166), # muted text
    (36, 47, 71),    # sky 1
    (43, 53, 77),    # sky 2
    (55, 61, 82),    # sky 3
    (72, 70, 88),    # sky 4
    (126, 93, 100),  # dusk
    (249, 180, 105), # sun
    (231, 138, 95),  # sun shadow
    (64, 72, 91),    # far mountains
    (49, 66, 78),    # near mountains
    (39, 71, 73),    # forest
    (36, 83, 74),    # tree tops
    (53, 99, 78),    # grass
    (104, 146, 105), # grass highlight
    (67, 62, 66),    # earth
    (88, 76, 72),    # earth light
    (47, 47, 55),    # earth shadow
    (170, 136, 108), # platform
    (117, 89, 77),   # platform underside
    (254, 207, 120), # lantern glow
    (255, 234, 171), # lantern center
    (186, 92, 72),   # lantern frame / enemy
    (113, 61, 69),   # enemy shade
    (247, 233, 196), # player face
    (70, 107, 118),  # player coat
    (116, 164, 166), # player highlight
    (220, 116, 84),  # scarf
    (39, 53, 65),    # boots
    (255, 240, 206), # stars / highlights
    (215, 167, 102), # metal
    (35, 28, 48), (53, 38, 58), (77, 48, 63), (103, 59, 66), (144, 80, 70),
    (91, 61, 71), (71, 52, 62), (78, 57, 59), (100, 68, 60),
    (155, 103, 66), (213, 156, 96), (97, 61, 54), (131, 80, 58), (72, 48, 51),
    (214, 153, 104), (142, 94, 75), # copper causeway
    (15, 24, 46), (22, 35, 59), (28, 45, 71), (40, 57, 79), (57, 72, 91),
    (60, 74, 101), (42, 66, 87), (32, 68, 80), (39, 86, 91),
    (84, 132, 126), (151, 190, 173), (54, 65, 76), (80, 91, 99), (37, 47, 61),
    (143, 171, 176), (89, 117, 127), # starlight ridge
)

# Sky, two mountain layers, trees, grass, earth, and platform colors per level.
LEVEL_STYLES = (
    ((5, 6, 7, 8, 9), 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22),
    ((34, 35, 36, 37, 38), 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49),
    ((50, 51, 52, 53, 54), 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65),
)

HERO_BODY = (
    '   DDDDDD    ',
    '  DDFFFFDD   ',
    '  DFFEEFFD   ',
    '  DFFFFFFD   ',
    '  RRRRRRRR   ',
    ' RRCCCCCR M  ',
    '  CHCCCCCMGM ',
    '  CCCCCCCMYM ',
    '  CCCCCCCMMM ',
)
HERO_IDLE = HERO_BODY + ('   BBDDBB    ', '   BB  BB    ')
HERO_RUN_A = HERO_BODY + ('   BBDDBB    ', '  BBB   BB   ')
HERO_RUN_B = HERO_BODY + ('   BBDDBB    ', '    BB BBB   ')
HERO_JUMP = HERO_BODY + ('  BBBDDBBB   ', '  BB     BB  ')
HERO_COLORS = {'D': 31, 'F': 27, 'E': 0, 'R': 30, 'C': 28,
               'H': 29, 'B': 31, 'M': 33, 'G': 23, 'Y': 24}

ENEMY_BODY = (
    ' DD      DD ',
    ' DDDDDDDDDD ',
    ' DRRRRRRRRD ',
    ' RRWWRRWWRR ',
    ' RRWDRRWDRR ',
    ' RRRRRRRRRR ',
    '  DRRRRRRD  ',
)
ENEMY_A = ENEMY_BODY + ('  DD    DD  ', ' DDD    DDD ')
ENEMY_B = ENEMY_BODY + ('   DD  DD   ', '   DDD DDD  ')
ENEMY_COLORS = {'R': 25, 'D': 26, 'W': 32}

HALF_BLOCK = '▀'.encode()
LEFT_HALF_BLOCK = '▌'.encode()
LEFT_HALF_GLYPH = 128

_ANSI16 = (
    (0, 0, 0), (205, 49, 49), (13, 188, 121), (229, 229, 16),
    (36, 114, 200), (188, 63, 188), (17, 168, 205), (229, 229, 229),
    (102, 102, 102), (241, 76, 76), (35, 209, 139), (245, 245, 67),
    (59, 142, 234), (214, 112, 214), (41, 184, 219), (255, 255, 255),
)
_ANSI256 = tuple(
    (r, g, b)
    for r in (0, 95, 135, 175, 215, 255)
    for g in (0, 95, 135, 175, 215, 255)
    for b in (0, 95, 135, 175, 215, 255)
) + tuple((v, v, v) for v in range(8, 239, 10))


def _closest(color: tuple[int, int, int], colors: tuple[tuple[int, int, int], ...]) -> int:
    red, green, blue = color
    return min(range(len(colors)), key=lambda index: (
        (red - colors[index][0]) ** 2
        + (green - colors[index][1]) ** 2
        + (blue - colors[index][2]) ** 2
    ))


def _color_sequences(mode: str) -> tuple[tuple[bytes, ...], tuple[bytes, ...]]:
    foreground = []
    background = []
    for color in PALETTE:
        if mode == 'truecolor':
            r, g, b = color
            foreground.append(f'\x1b[38;2;{r};{g};{b}m'.encode())
            background.append(f'\x1b[48;2;{r};{g};{b}m'.encode())
        elif mode == '256':
            code = _closest(color, _ANSI256) + 16
            foreground.append(f'\x1b[38;5;{code}m'.encode())
            background.append(f'\x1b[48;5;{code}m'.encode())
        elif mode == '16':
            code = _closest(color, _ANSI16)
            foreground.append(f'\x1b[{30 + code if code < 8 else 90 + code - 8}m'.encode())
            background.append(f'\x1b[{40 + code if code < 8 else 100 + code - 8}m'.encode())
    return tuple(foreground), tuple(background)


class Renderer:
    """Render a game snapshot with full or differential ANSI updates."""

    def __init__(self, cols: int, rows: int, color: str = 'truecolor', ascii: bool = False):
        self._previous: list[int] | None = None
        self.cols = 0
        self.rows = 0
        self.color = ''
        self.ascii = False
        self._fg: tuple[bytes, ...] = ()
        self._bg: tuple[bytes, ...] = ()
        self.resize(cols, rows)
        self.configure(color, ascii)

    def resize(self, cols: int, rows: int) -> None:
        if not isinstance(cols, int) or not isinstance(rows, int) or cols < 1 or rows < 1:
            raise ValueError('terminal dimensions must be positive integers')
        if (cols, rows) != (self.cols, self.rows):
            self.cols, self.rows = cols, rows
            self._previous = None

    def configure(self, color: str, ascii: bool) -> None:
        if color not in ('truecolor', '256', '16', 'mono'):
            raise ValueError('color must be truecolor, 256, 16, or mono')
        if (color, ascii) != (self.color, self.ascii):
            self.color, self.ascii = color, bool(ascii)
            self._fg, self._bg = _color_sequences(color)
            self._previous = None

    def render(
        self,
        game: Any,
        *,
        full: bool = False,
        synchronized: bool = False,
        panel: tuple[str, ...] = (),
        status_line: str = '',
    ) -> bytes:
        cells = self._scene(game, panel, status_line)
        previous = None if full else self._previous
        if previous == cells:
            return b''

        result = bytearray(b'\x1b[?2026h' if synchronized else b'')
        if self.color == 'mono':
            result.extend(b'\x1b[0m')
        foreground = background = -1
        cols = self.cols
        for row in range(self.rows):
            start = row * cols
            if previous is not None and cells[start:start + cols] == previous[start:start + cols]:
                continue
            col = 0
            while col < cols:
                if previous is not None and cells[start + col] == previous[start + col]:
                    col += 1
                    continue
                result.extend(f'\x1b[{row + 1};{col + 1}H'.encode())
                while col < cols:
                    cell = cells[start + col]
                    if previous is not None and cell == previous[start + col]:
                        break
                    fg, bg, glyph = cell & 255, (cell >> 8) & 255, cell >> 16
                    if self.color != 'mono':
                        if fg != foreground:
                            result.extend(self._fg[fg])
                            foreground = fg
                        if bg != background:
                            result.extend(self._bg[bg])
                            background = bg
                    if glyph:
                        if glyph == LEFT_HALF_GLYPH:
                            result.extend(LEFT_HALF_BLOCK)
                        else:
                            result.append(glyph)
                    elif fg == bg:
                        # Both halves already have the background color.
                        result.append(32)
                    elif self.ascii:
                        result.append(35)
                    else:
                        result.extend(HALF_BLOCK)
                    col += 1
        result.extend(b'\x1b[0m')
        if synchronized:
            result.extend(b'\x1b[?2026l')
        self._previous = cells
        return bytes(result)

    def _scene(self, game: Any, panel: tuple[str, ...], status_line: str) -> list[int]:
        cols, rows = self.cols, self.rows
        # Keep one row each for the title and controls even for tiny terminals.
        top = 1 if rows >= 3 else 0
        bottom = 1 if rows >= 4 else 0
        height = max(0, (rows - top - bottom) * 2)
        width = cols
        level = game.level
        player = game.player
        if cols >= 100 and rows >= 28:
            tile_width, tile_height = 12, 12
        elif cols >= 70 and rows >= 20:
            tile_width, tile_height = 9, 10
        elif cols >= 40 and rows >= 12:
            tile_width, tile_height = 7, 8
        else:
            tile_width, tile_height = 5, 6
        style_index = getattr(game, 'level_index', 0) % len(LEVEL_STYLES)
        (sky, far_color, near_color, tree_dark, tree_light, grass, grass_light,
         earth, earth_light, earth_dark, platform, platform_dark) = LEVEL_STYLES[style_index]
        view_width = width / tile_width
        view_height = height / tile_height
        camera_x = max(0.0, min(float(level.width) - view_width, player.x + player.w / 2 - view_width * .42))
        camera_y = max(0.0, min(float(level.height) - view_height, player.y + player.h - view_height * .70))
        # A half-cell position lets a scrolling vertical edge move smoothly at
        # twice the horizontal resolution of an ordinary terminal character.
        half_offset_x = round(camera_x * tile_width * 2)
        offset_x = half_offset_x // 2
        half_pixel = bool(half_offset_x % 2) and self.color != 'mono' and not self.ascii
        offset_y = round(camera_y * tile_height)

        pixels = bytearray(width * height)
        for y in range(height):
            fraction = y / max(1, height)
            index = 0 if fraction < .18 else 1 if fraction < .36 else 2 if fraction < .55 else 3 if fraction < .76 else 4
            color = sky[index]
            pixels[y * width:(y + 1) * width] = bytes((color,)) * width

        def box(x: int, y: int, w: int, h: int, color: int) -> None:
            left, right = max(0, x), min(width, x + w)
            upper, lower = max(0, y), min(height, y + h)
            if left >= right or upper >= lower:
                return
            if right == left + 1:
                # Mountain and tree silhouettes are vertical runs. Assign the
                # column in one operation, preserving the clipped endpoints.
                pixels[upper * width + left:lower * width + left:width] = bytes((color,)) * (lower - upper)
                return
            span = bytes((color,)) * (right - left)
            for py in range(upper, lower):
                start = py * width + left
                pixels[start:start + right - left] = span

        def dot(x: int, y: int, color: int) -> None:
            if 0 <= x < width and 0 <= y < height:
                pixels[y * width + x] = color

        # Distant stars and a setting sun scroll more slowly than the terrain.
        sun_x = width * 3 // 4 - (offset_x // 12) % max(1, width * 2)
        sun_y = max(4, height // 3)
        radius = max(3, min(8, height // 8))
        for py in range(-radius, radius + 1):
            span = int(math.sqrt(max(0, radius * radius - py * py)))
            sun_color = (32 if py < radius // 2 else 33) if style_index == 2 else (10 if py < radius // 2 else 11)
            box(sun_x - span, sun_y + py, span * 2 + 1, 1, sun_color)
        for x in range(3, width, 19):
            star_x = (x - offset_x // 8) % max(1, width)
            dot(star_x, 2 + (x * 13 % max(1, height // 3)), 32)

        # Two mountain layers and tree silhouettes provide depth during scrolling.
        for x in range(width):
            world_far = x + offset_x // 4
            world_near = x + offset_x // 2
            far = int(height * .58 + 5 * math.sin(world_far / 15) + 3 * math.sin(world_far / 7))
            near = int(height * .75 + 4 * math.sin(world_near / 13) + 2 * math.sin(world_near / 5))
            if style_index == 1:
                far -= (world_far // 11 % 4) * 3
            elif style_index == 2:
                far -= abs((world_far % 36) - 18) // 2
            box(x, far, 1, height - far, far_color)
            box(x, near, 1, height - near, near_color)
            tree = (world_near // 3 * 17 + world_near // 11 * 7) % 9
            tree_top = int(height * .86) - tree
            if world_near % 7 < 3:
                box(x, tree_top, 1, height - tree_top, tree_dark if tree % 2 else tree_light)

        tile_x0 = max(0, offset_x // tile_width)
        tile_x1 = min(level.width, (offset_x + width + tile_width - 1) // tile_width)
        tile_y0 = max(0, offset_y // tile_height)
        tile_y1 = min(level.height, (offset_y + height + tile_height - 1) // tile_height)
        for ty in range(tile_y0, tile_y1):
            for tx in range(tile_x0, tile_x1):
                tile = level.tiles[ty][tx]
                if tile not in ('#', '='):
                    continue
                x = tx * tile_width - offset_x
                y = ty * tile_height - offset_y
                if tile == '=':
                    box(x, y, tile_width, 2, platform)
                    box(x, y + 2, tile_width, 1, platform_dark)
                else:
                    box(x, y, tile_width, tile_height, earth)
                    if ty == 0 or level.tiles[ty - 1][tx] == ' ':
                        box(x, y, tile_width, 1, grass_light)
                        box(x, y + 1, tile_width, 2, grass)
                    dot(x + (tx + ty) % tile_width, y + 3, earth_light)
                    dot(x + (tx * 3 + ty + 2) % tile_width, y + 4, earth_dark)

        def point(position: tuple[int, int]) -> tuple[int, int]:
            return position[0] * tile_width - offset_x, position[1] * tile_height - offset_y

        for coin in game.coins:
            x, y = point(coin)
            center = tile_width // 2
            box(x + center - 1, y + 1, 2, 3, 23)
            dot(x + center - 1, y + 2, 24)

        for marker, color in ((level.checkpoint, 29), (level.goal, 23)):
            x, y = point(marker)
            box(x + 1, y - 5, 1, 10, 33)
            box(x + 2, y - 5, 3, 3, color)
            dot(x + 2, y - 4, 24)

        def sprite(entity: Any, pattern: tuple[str, ...], colors: dict[str, int],
                   extra_width: int = 0, reverse: bool = False) -> None:
            if not entity.alive:
                return
            x = round(entity.x * tile_width) - offset_x - extra_width // 3
            y = round(entity.y * tile_height) - offset_y
            w = max(2, round(entity.w * tile_width) + extra_width)
            h = max(3, round(entity.h * tile_height))
            if x + w <= 0 or x >= width or y + h <= 0 or y >= height:
                return
            for py in range(h):
                source_row = pattern[min(len(pattern) - 1, py * len(pattern) // h)]
                for px in range(w):
                    source_x = min(len(source_row) - 1, px * len(source_row) // w)
                    if reverse:
                        source_x = len(source_row) - 1 - source_x
                    color = colors.get(source_row[source_x])
                    if color is not None:
                        dot(x + px, y + py, color)

        for enemy in game.enemies:
            pattern = ENEMY_A if game.tick // 16 % 2 else ENEMY_B
            sprite(enemy, pattern, ENEMY_COLORS, extra_width=max(1, tile_width // 6),
                   reverse=enemy.vx > 0)
        if not player.grounded:
            hero = HERO_JUMP
        elif abs(player.vx) > 0.5:
            hero = HERO_RUN_A if game.tick // 12 % 2 else HERO_RUN_B
        else:
            hero = HERO_IDLE
        sprite(player, hero, HERO_COLORS, extra_width=max(1, tile_width // 3), reverse=player.vx < -0.1)

        cells = [0] * (cols * rows)
        for row in range(rows - top - bottom):
            upper = row * 2 * width
            lower = upper + width
            cell_row = (row + top) * cols
            for col in range(cols):
                fg, bg = pixels[upper + col], pixels[lower + col]
                if self.color == 'mono':
                    luma_top = _LUMA[fg]
                    luma_bottom = _LUMA[bg]
                    if self.ascii:
                        glyph = ord(' .:-=+*#%@'[min(9, (luma_top + luma_bottom) * 10 // 512)])
                    else:
                        # Encode monochrome scene using the same ASCII shades.
                        glyph = ord(' .:-=+*#%@'[min(9, (luma_top + luma_bottom) * 10 // 512)])
                    cells[cell_row + col] = (glyph << 16) | (3 | (0 << 8))
                else:
                    if half_pixel and col + 1 < cols:
                        top_right = pixels[upper + col + 1]
                        bottom_right = pixels[lower + col + 1]
                        # The left-block glyph represents the edge exactly when
                        # each half of the cell has a single color.
                        if fg == bg and top_right == bottom_right and fg != top_right:
                            cells[cell_row + col] = fg | (top_right << 8) | (LEFT_HALF_GLYPH << 16)
                            continue
                    cells[cell_row + col] = fg | (bg << 8)

        def text(row: int, col: int, value: str, fg: int = 3, bg: int = 1, limit: int | None = None) -> None:
            if row < 0 or row >= rows:
                return
            available = cols - max(0, col)
            if limit is not None:
                available = min(available, limit)
            for index, char in enumerate(str(value)[:max(0, available)]):
                x = col + index
                if 0 <= x < cols:
                    code = ord(char)
                    if code < 32 or code > 126:
                        code = ord('?')
                    cells[row * cols + x] = (code << 16) | fg | (bg << 8)

        if top:
            text(0, 0, ' ' * cols)
            title = f' LANTERN RUN  /  {level.name}'
            stats = f' {game.score:04d}  * {game.lives} '
            text(0, 0, title, 23, 1, max(0, cols - len(stats)))
            text(0, max(0, cols - len(stats)), stats, 3, 1)
        if bottom:
            text(rows - 1, 0, ' ' * cols, 4, 1)
            text(rows - 1, 0, status_line or ' ARROWS MOVE   SPACE JUMP   H HELP   Q QUIT', 4, 1)

        if panel:
            panel_width = min(cols, max((len(line) for line in panel), default=0) + 4)
            panel_height = min(rows, len(panel) + 2)
            left = (cols - panel_width) // 2
            upper = (rows - panel_height) // 2
            for row in range(upper, upper + panel_height):
                text(row, left, ' ' * panel_width, 3, 1)
            if panel_height > 1:
                text(upper, left, '-' * panel_width, 23, 1)
                text(upper + panel_height - 1, left, '-' * panel_width, 23, 1)
            for index, line in enumerate(panel[:max(0, panel_height - 2)]):
                text(upper + index + 1, left + min(2, panel_width), line, 3, 1, max(0, panel_width - 4))
        return cells


_LUMA = tuple((r * 54 + g * 183 + b * 19) // 256 for r, g, b in PALETTE)
