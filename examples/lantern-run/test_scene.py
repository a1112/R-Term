import re
import unittest

from game import Game
from scene import Renderer


class Screen:
    """Small ANSI screen model for verifying the bytes sent to a terminal."""

    def __init__(self, cols, rows):
        self.cols = cols
        self.rows = rows
        self.cells = [[None] * cols for _ in range(rows)]
        self.x = self.y = 0
        self.fg = self.bg = None

    def feed(self, data):
        source = data.decode('utf-8')
        position = 0
        while position < len(source):
            if source[position] == '\x1b':
                match = re.match(r'\x1b\[([?\d;]*)([A-Za-z])', source[position:])
                if not match:
                    raise AssertionError(f'unexpected escape at {source[position:position + 30]!r}')
                params, command = match.groups()
                if command == 'H':
                    row, col = (int(part) for part in params.split(';'))
                    self.y, self.x = row - 1, col - 1
                elif command == 'm':
                    values = [int(part) for part in params.split(';')]
                    if values == [0]:
                        self.fg = self.bg = None
                    elif values[:2] in ([38, 2], [48, 2]):
                        color = tuple(values[2:5])
                        if values[0] == 38:
                            self.fg = color
                        else:
                            self.bg = color
                    elif values[:2] in ([38, 5], [48, 5]):
                        if values[0] == 38:
                            self.fg = values[2]
                        else:
                            self.bg = values[2]
                    elif 30 <= values[0] <= 37 or 90 <= values[0] <= 97:
                        self.fg = values[0]
                    elif 40 <= values[0] <= 47 or 100 <= values[0] <= 107:
                        self.bg = values[0]
                    else:
                        raise AssertionError(f'unexpected style {values!r}')
                elif not (params == '?2026' and command in ('h', 'l')):
                    raise AssertionError(f'unexpected ANSI command {params}{command}')
                position += match.end()
            else:
                if not (0 <= self.x < self.cols and 0 <= self.y < self.rows):
                    raise AssertionError(f'paint outside screen at {self.x}, {self.y}')
                self.cells[self.y][self.x] = (source[position], self.fg, self.bg)
                self.x += 1
                position += 1


class SceneTests(unittest.TestCase):
    def assert_matches_full(self, game, renderer, screen, **options):
        screen.feed(renderer.render(game, **options))
        reference = Renderer(renderer.cols, renderer.rows, renderer.color, renderer.ascii)
        complete = Screen(renderer.cols, renderer.rows)
        complete.feed(reference.render(game, full=True, **options))
        self.assertEqual(screen.cells, complete.cells)

    def test_differential_output_matches_full_for_each_color_mode(self):
        for color in ('truecolor', '256', '16', 'mono'):
            for ascii_mode in (False, True):
                with self.subTest(color=color, ascii=ascii_mode):
                    game = Game()
                    renderer = Renderer(80, 24, color, ascii_mode)
                    screen = Screen(80, 24)
                    self.assert_matches_full(game, renderer, screen)
                    self.assertEqual(renderer.render(game), b'')
                    game.player.x += 2
                    game.enemies[0].x += .5
                    game.score += 10
                    game.coins.pop()
                    self.assert_matches_full(game, renderer, screen)
                    for player_x in (13.4, 50.0, game.level.width - 2.0):
                        game.player.x = player_x
                        self.assert_matches_full(game, renderer, screen)
                    self.assert_matches_full(game, renderer, screen, panel=('PAUSED', 'H resume'))
                    self.assert_matches_full(game, renderer, screen, status_line=' H HELP  Q QUIT')

    def test_resize_and_reconfigure_force_a_fresh_complete_frame(self):
        game = Game()
        renderer = Renderer(80, 24)
        renderer.render(game)
        renderer.resize(51, 17)
        screen = Screen(51, 17)
        self.assert_matches_full(game, renderer, screen)
        renderer.configure('16', True)
        screen = Screen(51, 17)
        self.assert_matches_full(game, renderer, screen)
        self.assertEqual(renderer.render(game), b'')

    def test_half_cell_camera_movement_matches_full_and_static_frame_is_empty(self):
        for color in ('truecolor', '256', '16'):
            with self.subTest(color=color):
                game = Game()
                game.player.x = 10.0
                renderer = Renderer(116, 31, color)
                screen = Screen(116, 31)
                screen.feed(renderer.render(game))

                # 12 columns per tile, so this is half of a character cell.
                game.player.x += 1 / 24
                delta = renderer.render(game)
                self.assertIn('▌'.encode(), delta)
                screen.feed(delta)
                reference = Screen(116, 31)
                reference.feed(Renderer(116, 31, color).render(game, full=True))
                self.assertEqual(screen.cells, reference.cells)
                self.assertEqual(renderer.render(game), b'')

        # ASCII and monochrome retain their original character repertoire.
        for color, ascii_mode in (('truecolor', True), ('mono', False)):
            game = Game()
            game.player.x = 10 + 1 / 24
            frame = Renderer(116, 31, color, ascii_mode).render(game, full=True)
            self.assertNotIn('▌'.encode(), frame)

    def test_sync_markers_wrap_output_and_noop_frames_emit_nothing(self):
        game = Game()
        renderer = Renderer(80, 24)
        frame = renderer.render(game, synchronized=True)
        self.assertTrue(frame.startswith(b'\x1b[?2026h'))
        self.assertTrue(frame.endswith(b'\x1b[?2026l'))
        self.assertIn(b'LANTERN RUN', frame)
        self.assertEqual(renderer.render(game, synchronized=True), b'')

    def test_small_viewports_and_unsafe_panel_text_are_clipped(self):
        game = Game()
        for cols, rows in ((1, 1), (2, 2), (8, 4), (48, 16)):
            renderer = Renderer(cols, rows, 'mono', True)
            screen = Screen(cols, rows)
            frame = renderer.render(game, panel=('X\x1b[2J', 'A' * 200))
            self.assertNotIn(b'\x1b[2J', frame)
            screen.feed(frame)
            self.assertTrue(all(cell is not None for row in screen.cells for cell in row))

    def test_invalid_configuration_is_rejected_without_changing_mode(self):
        renderer = Renderer(80, 24)
        with self.assertRaises(ValueError):
            renderer.configure('unsupported', False)
        self.assertEqual(renderer.color, 'truecolor')
        with self.assertRaises(ValueError):
            renderer.resize(0, 24)
        self.assertEqual((renderer.cols, renderer.rows), (80, 24))


if __name__ == '__main__':
    unittest.main()
