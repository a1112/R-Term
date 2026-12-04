import unittest

from game import Game, LEVELS, TICK_RATE


class GameplayTests(unittest.TestCase):
    def test_demo_completes_every_level_deterministically(self):
        first = Game(demo=True)
        second = Game(demo=True)
        visited = {first.level_index}
        for _ in range(100 * TICK_RATE):
            first.step()
            second.step()
            visited.add(first.level_index)
            self.assertEqual(first.level_index, second.level_index)
            self.assertEqual(first.player.x, second.player.x)
            self.assertEqual(first.player.y, second.player.y)
            self.assertEqual(first.score, second.score)
            self.assertEqual(first.lives, second.lives)
            self.assertEqual(first.status, second.status)
            if first.status != 'playing':
                break
        self.assertEqual(first.status, 'won')
        self.assertEqual(visited, set(range(len(LEVELS))))
        self.assertGreater(first.score, 0)
        self.assertEqual(first.lives, 3)

    def test_coins_are_collected_once(self):
        game = Game()
        game.player.x = 5.1
        game.step()
        self.assertNotIn((5, 9), game.coins)
        self.assertEqual(game.score, 10)
        game.step()
        self.assertEqual(game.score, 10)

    def test_jump_and_release_prevent_repeated_jumping(self):
        game = Game()
        game.step({'jump'})
        self.assertLess(game.player.vy, 0)
        for _ in range(2 * TICK_RATE):
            game.step({'jump'})
        self.assertTrue(game.player.grounded)
        game.step(set())
        game.step({'jump'})
        self.assertLess(game.player.vy, 0)

    def test_stomp_removes_enemy_and_bounces_player(self):
        game = Game()
        enemy = game.enemies[0]
        game.player.x = enemy.x
        game.player.y = enemy.y - game.player.h - 0.03
        game.player.vy = 5.0
        game.player.grounded = False
        for _ in range(12):
            game.step()
            if not enemy.alive:
                break
        self.assertFalse(enemy.alive)
        self.assertTrue(game.player.alive)
        self.assertLess(game.player.vy, 0)
        self.assertEqual(game.score, 100)

    def test_side_collision_costs_a_life(self):
        game = Game()
        enemy = game.enemies[0]
        game.player.x = enemy.x - game.player.w + 0.05
        game.step()
        self.assertFalse(game.player.alive)
        self.assertEqual(game.lives, 2)
        self.assertEqual(game.status, 'playing')

    def test_checkpoint_respawn_and_restart(self):
        game = Game()
        game.player.x = game.level.checkpoint[0]
        game.step()
        self.assertTrue(game.checkpoint_reached)
        game.player.y = game.level.height + 1
        game.step()
        self.assertFalse(game.player.alive)
        self.assertEqual(game.lives, 2)
        for _ in range(TICK_RATE):
            game.step()
        self.assertTrue(game.player.alive)
        self.assertEqual(game.player.x, game.level.checkpoint[0])
        game.demo = True
        game.step({'restart'})
        self.assertTrue(game.demo)
        self.assertEqual(game.lives, 3)
        self.assertEqual(game.level_index, 0)
        self.assertEqual(game.score, 0)
        self.assertFalse(game.checkpoint_reached)

    def test_game_over_requires_restart(self):
        game = Game()
        for life in range(3):
            game.player.y = game.level.height + 1
            game.step()
            if life < 2:
                for _ in range(TICK_RATE):
                    game.step()
        self.assertEqual(game.status, 'game_over')
        game.step({'right'})
        self.assertEqual(game.status, 'game_over')
        game.step({'restart'})
        self.assertEqual(game.status, 'playing')
        self.assertEqual(game.lives, 3)

    def test_demo_can_be_toggled_without_restarting(self):
        game = Game()
        for _ in range(TICK_RATE):
            game.step({'right'})
        before = game.player.x
        game.demo = True
        for _ in range(TICK_RATE):
            game.step()
        self.assertGreater(game.player.x, before)
        self.assertEqual(game.tick, 2 * TICK_RATE)


if __name__ == '__main__':
    unittest.main()
