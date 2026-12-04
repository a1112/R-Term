"""Deterministic platform-game simulation used by the terminal renderer.

Positions are in tile units. The origin is the top-left of the level. The
simulation advances exactly one 1/120-second tick per call to ``Game.step``.
"""

from dataclasses import dataclass
import math

TICK_RATE = 120
DT = 1.0 / TICK_RATE
GRAVITY = 25.0
RUN_SPEED = 5.0
ACCELERATION = 35.0
JUMP_SPEED = 10.2
GROUND_Y = 10
EPSILON = 1e-7


@dataclass(frozen=True)
class Level:
    name: str
    tiles: tuple[str, ...]
    spawn: tuple[int, int]
    checkpoint: tuple[int, int]
    goal: tuple[int, int]
    initial_coins: tuple[tuple[int, int], ...]
    enemy_spawns: tuple[int, ...]

    @property
    def width(self) -> int:
        return len(self.tiles[0])

    @property
    def height(self) -> int:
        return len(self.tiles)

    def solid(self, x: int, y: int) -> bool:
        if x < 0 or x >= self.width:
            return True
        if y < 0 or y >= self.height:
            return False
        return self.tiles[y][x] in '#='


@dataclass
class Player:
    x: float
    y: float
    w: float = 0.8
    h: float = 0.9
    vx: float = 0.0
    vy: float = 0.0
    alive: bool = True
    grounded: bool = False


@dataclass
class Enemy:
    x: float
    y: float
    w: float = 0.8
    h: float = 0.8
    vx: float = -1.25
    alive: bool = True
    patrol_left: float = 0.0
    patrol_right: float = float('inf')


def make_level(name: str, width: int, pits: tuple[tuple[int, int], ...],
               platforms: tuple[tuple[int, int, int], ...],
               coins: tuple[tuple[int, int], ...], enemies: tuple[int, ...],
               checkpoint_x: int) -> Level:
    """Build an authored layout; pit and platform ranges are half-open."""
    height = 12
    rows = [[' ' for _ in range(width)] for _ in range(height)]
    for x in range(width):
        if not any(start <= x < end for start, end in pits):
            rows[GROUND_Y][x] = '#'
            rows[GROUND_Y + 1][x] = '#'
    for start, end, y in platforms:
        for x in range(start, end):
            rows[y][x] = '='
    return Level(name=name, tiles=tuple(''.join(row) for row in rows),
                 spawn=(2, GROUND_Y - 1), checkpoint=(checkpoint_x, GROUND_Y - 1),
                 goal=(width - 3, GROUND_Y - 1), initial_coins=coins,
                 enemy_spawns=enemies)


LEVELS = (
    make_level('Meadow Trail', 105,
               ((21, 23), (51, 53), (81, 83)),
               ((5, 9, 8), (35, 39, 8), (66, 70, 8), (91, 95, 8)),
               ((5, 9), (6, 7), (7, 7), (17, 9), (27, 9), (36, 7),
                (37, 7), (44, 9), (56, 9), (67, 7), (68, 7), (75, 9),
                (87, 9), (92, 7), (93, 7), (98, 9)),
               (16, 34, 63, 89), 57),
    make_level('Copper Causeway', 120,
               ((19, 21), (42, 44), (70, 72), (101, 103)),
               ((5, 9, 8), (25, 28, 8), (51, 54, 8), (86, 90, 8), (108, 112, 8)),
               ((6, 9), (6, 7), (7, 7), (25, 9), (26, 7), (27, 7),
                (37, 9), (48, 9), (52, 7), (53, 7), (65, 9), (77, 9),
                (87, 7), (88, 7), (95, 9), (107, 9), (109, 7), (110, 7)),
               (15, 34, 60, 85, 107), 76),
    make_level('Starlight Ridge', 132,
               ((20, 22), (45, 47), (75, 77), (106, 108)),
               ((5, 9, 8), (27, 30, 8), (54, 57, 8), (96, 99, 8), (120, 123, 8)),
               ((6, 9), (6, 7), (7, 7), (26, 9), (28, 7), (29, 7),
                (40, 9), (51, 9), (55, 7), (56, 7), (69, 9), (82, 9),
                (97, 7), (98, 7), (101, 9), (112, 9), (121, 7), (122, 7), (126, 9)),
               (15, 37, 65, 91, 114), 82),
)


def overlap(a, b) -> bool:
    return (a.x < b.x + b.w and a.x + a.w > b.x and
            a.y < b.y + b.h and a.y + a.h > b.y)


class Game:
    def __init__(self, demo: bool = False):
        self.demo = demo
        self.reset()

    def reset(self) -> None:
        self.level_index = 0
        self.score = 0
        self.lives = 3
        self.status = 'playing'
        self.tick = 0
        self._load_level()

    def _load_level(self) -> None:
        self.level = LEVELS[self.level_index]
        self.coins = set(self.level.initial_coins)
        self.enemies = [Enemy(float(x), GROUND_Y - 0.8, patrol_left=x - 1.0, patrol_right=x + 1.0)
                        for x in self.level.enemy_spawns]
        self.checkpoint_reached = False
        self._respawn_x = self.level.spawn[0]
        self._death_ticks = 0
        self._invulnerable_ticks = 0
        self._jump_held = False
        self._spawn_player()

    def _spawn_player(self) -> None:
        self.player = Player(float(self._respawn_x), GROUND_Y - 0.9, grounded=True)
        self._jump_held = False

    def _solid_rows(self, top: float, bottom: float):
        return range(math.floor(top + EPSILON), math.floor(bottom - EPSILON) + 1)

    def _move_player(self) -> float:
        player = self.player
        old_bottom = player.y + player.h
        new_x = player.x + player.vx * DT
        if player.vx > 0:
            col = math.floor(new_x + player.w - EPSILON)
            if any(self.level.solid(col, row) for row in self._solid_rows(player.y, player.y + player.h)):
                new_x = col - player.w
                player.vx = 0.0
        elif player.vx < 0:
            col = math.floor(new_x + EPSILON)
            if any(self.level.solid(col, row) for row in self._solid_rows(player.y, player.y + player.h)):
                new_x = col + 1.0
                player.vx = 0.0
        player.x = new_x

        player.vy = min(player.vy + GRAVITY * DT, 16.0)
        new_y = player.y + player.vy * DT
        player.grounded = False
        columns = self._solid_rows(player.x, player.x + player.w)
        if player.vy >= 0:
            row = math.floor(new_y + player.h - EPSILON)
            if any(self.level.solid(col, row) for col in columns):
                new_y = row - player.h
                player.vy = 0.0
                player.grounded = True
        else:
            row = math.floor(new_y + EPSILON)
            if any(self.level.solid(col, row) for col in columns):
                new_y = row + 1.0
                player.vy = 0.0
        player.y = new_y
        return old_bottom

    def _move_enemies(self) -> None:
        for enemy in self.enemies:
            if not enemy.alive:
                continue
            next_x = enemy.x + enemy.vx * DT
            forward_x = next_x + (enemy.w + 0.05 if enemy.vx > 0 else -0.05)
            column = math.floor(forward_x)
            foot = math.floor(enemy.y + enemy.h + EPSILON)
            if (next_x < enemy.patrol_left or next_x > enemy.patrol_right or
                    not self.level.solid(column, foot) or
                    self.level.solid(column, math.floor(enemy.y + enemy.h / 2))):
                enemy.vx = -enemy.vx
            else:
                enemy.x = next_x

    def _kill_player(self) -> None:
        if not self.player.alive:
            return
        self.player.alive = False
        self.lives -= 1
        self._death_ticks = TICK_RATE
        if self.lives <= 0:
            self.status = 'game_over'

    def _demo_actions(self) -> set[str]:
        player = self.player
        actions = {'right'}
        if not player.grounded:
            return actions
        # Look far enough ahead to clear a two-tile gap at running speed.
        front = player.x + player.w
        check_start = math.floor(front + 0.35)
        check_end = math.floor(front + 1.35)
        gap_ahead = any(not self.level.solid(x, GROUND_Y)
                        for x in range(check_start, check_end + 1))
        enemy_ahead = any(enemy.alive and -0.1 < enemy.x - front < 2.0 and
                          abs((player.y + player.h) - (enemy.y + enemy.h)) < 1.5
                          for enemy in self.enemies)
        if gap_ahead or enemy_ahead:
            actions.add('jump')
        return actions

    def step(self, actions=None) -> None:
        actions = set(actions or ())
        if 'restart' in actions:
            self.reset()
            return
        if self.status != 'playing':
            return
        self.tick += 1
        if not self.player.alive:
            self._death_ticks -= 1
            if self._death_ticks <= 0:
                self._spawn_player()
                self._invulnerable_ticks = TICK_RATE
            return
        if self.demo:
            actions = self._demo_actions()
        player = self.player
        direction = int('right' in actions) - int('left' in actions)
        target = direction * RUN_SPEED
        delta = ACCELERATION * DT
        player.vx += max(-delta, min(delta, target - player.vx))
        jumping = 'jump' in actions
        if jumping and not self._jump_held and player.grounded:
            player.vy = -JUMP_SPEED
            player.grounded = False
        self._jump_held = jumping
        old_bottom = self._move_player()
        self._move_enemies()
        if self._invulnerable_ticks:
            self._invulnerable_ticks -= 1
        for enemy in self.enemies:
            if not enemy.alive or not overlap(player, enemy):
                continue
            if player.vy > 0 and old_bottom <= enemy.y + 0.12:
                enemy.alive = False
                player.y = enemy.y - player.h
                player.vy = -JUMP_SPEED * 0.7
                player.grounded = False
                self.score += 100
            elif not self._invulnerable_ticks:
                self._kill_player()
                return
        if player.y > self.level.height:
            self._kill_player()
            return
        for x, y in tuple(self.coins):
            if player.x < x + 0.8 and player.x + player.w > x + 0.2 and \
                    player.y < y + 0.8 and player.y + player.h > y + 0.2:
                self.coins.remove((x, y))
                self.score += 10
        if not self.checkpoint_reached and player.x + player.w >= self.level.checkpoint[0]:
            self.checkpoint_reached = True
            self._respawn_x = self.level.checkpoint[0]
        if player.x + player.w >= self.level.goal[0]:
            if self.level_index + 1 == len(LEVELS):
                self.status = 'won'
            else:
                self.level_index += 1
                self._load_level()
