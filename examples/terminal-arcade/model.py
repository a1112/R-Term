"""Shared game rules and board primitives."""

from collections import deque
from dataclasses import dataclass
from random import Random


DIRECTIONS = {"up": (0, -1), "down": (0, 1), "left": (-1, 0), "right": (1, 0)}
COLORS = ("rose", "amber", "lime", "aqua", "blue", "violet", "white")


def add(point, offset):
    return point[0] + offset[0], point[1] + offset[1]


def route(start, goal, allowed):
    """Return the first move of a shortest path, or None if unreachable."""
    visited = {start}
    queue = deque([(start, None)])
    while queue:
        point, first = queue.popleft()
        if point == goal:
            return first
        for key, offset in DIRECTIONS.items():
            target = add(point, offset)
            if target not in visited and allowed(target):
                visited.add(target)
                queue.append((target, first or key))
    return None


@dataclass(frozen=True)
class Cell:
    text: str
    color: str = "muted"
    marked: bool = False


class Game:
    cell_width = 2
    interval = None
    demo_interval = 0.22
    status = ""

    def __init__(self, seed):
        self.rng = Random(seed)

    def inside(self, point):
        x, y = point
        return 0 <= x < self.width and 0 <= y < self.height

    def points(self):
        return ((x, y) for y in range(self.height) for x in range(self.width))

    def board(self):
        return [[self.cell((x, y)) for x in range(self.width)] for y in range(self.height)]

    def tick(self):
        pass


class CursorGame(Game):
    def move(self, key):
        if key in DIRECTIONS:
            target = add(self.cursor, DIRECTIONS[key])
            if self.inside(target):
                self.cursor = target
            return True
        return False
