"""Rules with edge cases that the PTY gameplay smoke does not cover."""

import unittest

from action_games import Blocks, Snake
from board_games import Gomoku, MatchThree, Maze, Mines, NumberMerge
from render import Renderer, SYNC_END, SYNC_START


class ClassicRulesTests(unittest.TestCase):
    def test_first_reveal_reserves_neighbors(self):
        game = Mines(42)
        game.cursor = (0, 0)
        game.press("action")
        self.assertEqual(len(game.mines), 16)
        self.assertEqual(game.opened[0, 0], 0)
        self.assertTrue({(0, 0), (1, 0), (1, 1), (0, 1)} <= game.opened.keys())
        self.assertTrue(game.mines.isdisjoint(game.opened))

    def test_gomoku_recognizes_diagonal_overline(self):
        game = Gomoku(42)
        game.stones = {(i, 14 - i): "X" for i in (0, 1, 2, 4, 5)}
        game.cursor = (3, 11)
        game.press("action")
        self.assertEqual(game.status, "X wins")
        self.assertEqual(game.winning, {(i, 14 - i) for i in range(6)})

    def test_blocks_clears_two_rows_and_lowers_remaining_tiles(self):
        game = Blocks(42)
        game.fixed = {(x, y): 1 for x in range(8) for y in (14, 15)}
        game.fixed[(0, 13)] = 3
        game.shape = Blocks.shapes[2]
        game.origin = (8, 0)
        game.press("action")
        self.assertEqual(game.lines, 2)
        self.assertEqual(game.score, 410)
        self.assertEqual(game.fixed, {(0, 15): 3})

    def test_snake_can_enter_its_vacating_tail(self):
        game = Snake(42)
        game.body = [(2, 2), (1, 2), (1, 1), (2, 1)]
        game.food = (0, 0)
        game.press("left")
        self.assertEqual(game.next_direction, (1, 0))
        game.press("up")
        game.tick()
        self.assertEqual(game.body, [(2, 1), (2, 2), (1, 2), (1, 1)])
        self.assertEqual(game.status, "")

    def test_cross_match_clears_center_once(self):
        game = MatchThree(42)
        game.tiles = {(x, y): (x + y) % 5 for x, y in game.points()}
        cross = {(4, 4), (3, 4), (5, 4), (4, 3), (4, 5)}
        game.tiles.update((p, 3) for p in cross)
        matched = game.matches()
        self.assertEqual(matched, cross)
        game.clearing, game.chain = matched, 1
        game.tick()
        self.assertEqual(game.score, 50)

    def test_merge_combines_each_tile_once_from_leading_edge(self):
        game = NumberMerge(42)
        game.tiles = dict(zip(((x, 0) for x in range(4)), (2, 2, 4, 4)))
        self.assertEqual(game.slide("left"), ({(0, 0): 4, (1, 0): 8}, 12))
        self.assertEqual(game.slide("right"), ({(2, 0): 4, (3, 0): 8}, 12))

    def test_seeded_maze_can_be_completed(self):
        for seed in (0, 42, 0xFFFFFFFF):
            with self.subTest(seed=seed):
                game = Maze(seed)
                for _ in range(len(game.floor)):
                    game.demo()
                    if game.status:
                        break
                self.assertEqual(game.player, game.exit)
                self.assertEqual(game.status, "Exit found")


class RendererTests(unittest.TestCase):
    def test_clear_removed_line_and_recenter_after_resize(self):
        renderer = Renderer("mono", "delta", True, False)
        renderer.frame(("title", "score"), 1)
        frame = renderer.frame(("title",), 1)
        self.assertEqual(frame, SYNC_START + b"\x1b[2;1H\x1b[K" + SYNC_END)
        moved = renderer.frame(("title",), 3)
        self.assertEqual(moved, SYNC_START + b"\x1b[2J\x1b[1;3Htitle\x1b[K" + SYNC_END)


if __name__ == "__main__":
    unittest.main()
