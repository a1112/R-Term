"""Games driven by a real-time clock."""

from model import COLORS, DIRECTIONS, Cell, Game, add, route


class Snake(Game):
    width, height = 26, 13
    interval = demo_interval = 0.13
    controls = "Arrows Steer   Eat apples and avoid collisions"

    def __init__(self, seed):
        super().__init__(seed)
        self.body = [(8, 6), (7, 6), (6, 6)]
        self.direction = self.next_direction = DIRECTIONS["right"]
        self.score = 0
        self.place_food()

    @property
    def info(self):
        return f"Apples {self.score}   Length {len(self.body)}"

    def place_food(self):
        occupied = set(self.body)
        free = [p for p in self.points() if p not in occupied]
        self.food = self.rng.choice(free) if free else None
        if not free:
            self.status = "Board filled"

    def press(self, key):
        if key in DIRECTIONS:
            candidate = DIRECTIONS[key]
            if add(candidate, self.direction) != (0, 0):
                self.next_direction = candidate

    def tick(self):
        self.direction = self.next_direction
        point = add(self.body[0], self.direction)
        eats = point == self.food
        blocked = self.body if eats else self.body[:-1]
        if not self.inside(point) or point in blocked:
            self.status = "Collision"
            return
        self.body.insert(0, point)
        if eats:
            self.score += 1
            self.place_food()
        else:
            self.body.pop()

    def demo(self):
        head = self.body[0]
        blocked = {*self.body[:-1], add(head, (-self.direction[0], -self.direction[1]))}

        def free(point):
            return self.inside(point) and point not in blocked

        key = route(head, self.food, free)
        if key is None:
            key = next((k for k, d in DIRECTIONS.items() if free(add(head, d))), None)
        self.press(key)
        self.tick()

    def cell(self, point):
        if point == self.body[0]:
            return Cell("@", "lime", True)
        if point == self.food:
            return Cell("*", "rose", True)
        if point in self.body:
            return Cell("o", "lime")
        return Cell(".")


class Blocks(Game):
    width, height = 10, 16
    interval = 0.60
    controls = "Left/Right Move   Up Rotate   Down Lower   Space Drop"
    shapes = (
        ((0, 0), (1, 0), (2, 0)),
        ((0, 0), (0, 1), (1, 1)),
        ((0, 0), (1, 0), (0, 1), (1, 1)),
        ((0, 0), (1, 0), (2, 0), (1, 1)),
        ((0, 0), (0, 1), (0, 2), (1, 2)),
        ((0, 0), (1, 0), (1, 1), (2, 1)),
        ((0, 0), (2, 0), (0, 1), (1, 1), (2, 1)),
    )
    shape_names = ("bar", "corner", "square", "tee", "boot", "zig", "cup")

    def __init__(self, seed):
        super().__init__(seed)
        self.fixed = {}
        self.bag = []
        self.lines = self.score = self.placed = 0
        self.next_piece = self.draw_piece()
        self.spawn()

    @property
    def info(self):
        next_shape = self.shape_names[self.next_piece]
        return f"Score {self.score}   Lines {self.lines}   Placed {self.placed}   Next {next_shape}"

    def draw_piece(self):
        if not self.bag:
            self.bag = list(range(len(self.shapes)))
            self.rng.shuffle(self.bag)
        return self.bag.pop()

    def spawn(self):
        self.piece = self.next_piece
        self.next_piece = self.draw_piece()
        self.shape = self.shapes[self.piece]
        self.origin = (self.width // 2 - 1, 0)
        if not self.fits(self.shape, self.origin):
            self.status = "Stack reached the top"

    def fits(self, shape, origin):
        return all(self.inside(p) and p not in self.fixed for p in (add(origin, cell) for cell in shape))

    @staticmethod
    def rotate(shape):
        height = max(y for _, y in shape) + 1
        return tuple((height - 1 - y, x) for x, y in shape)

    def landing(self, shape, origin):
        while self.fits(shape, add(origin, (0, 1))):
            origin = add(origin, (0, 1))
        return origin

    def lock(self):
        for cell in self.shape:
            self.fixed[add(self.origin, cell)] = self.piece
        full = {y for y in range(self.height) if all((x, y) in self.fixed for x in range(self.width))}
        self.fixed = {(x, y + sum(row > y for row in full)): value
                      for (x, y), value in self.fixed.items() if y not in full}
        self.lines += len(full)
        self.placed += 1
        self.score += 10 + 100 * len(full) ** 2
        self.interval = max(0.12, 0.60 - 0.035 * self.lines)
        self.spawn()

    def tick(self):
        target = add(self.origin, (0, 1))
        if self.fits(self.shape, target):
            self.origin = target
        else:
            self.lock()

    def press(self, key):
        if key in ("left", "right"):
            target = add(self.origin, DIRECTIONS[key])
            if self.fits(self.shape, target):
                self.origin = target
        elif key == "up":
            shape = self.rotate(self.shape)
            for dx, dy in ((0, 0), (-1, 0), (1, 0), (-2, 0), (2, 0), (0, -1)):
                target = add(self.origin, (dx, dy))
                if self.fits(shape, target):
                    self.origin, self.shape = target, shape
                    break
        elif key == "down":
            self.tick()
        elif key == "action":
            self.origin = self.landing(self.shape, self.origin)
            self.lock()

    def demo(self):
        choices = []
        shape = self.shape
        for _ in range(4):
            for x in range(self.width):
                if not self.fits(shape, (x, 0)):
                    continue
                landing = self.landing(shape, (x, 0))
                occupied = self.fixed.keys() | {add(landing, p) for p in shape}
                full = sum(all((x, y) in occupied for x in range(self.width)) for y in range(self.height))
                heights = [self.height - min((y for col, y in occupied if col == x), default=self.height)
                           for x in range(self.width)]
                holes = sum(heights) - len(occupied)
                uneven = sum(abs(a - b) for a, b in zip(heights, heights[1:]))
                value = 30 * full - sum(heights) - 6 * holes - uneven
                choices.append((value, self.rng.random(), shape, landing))
            shape = self.rotate(shape)
        if choices:
            _, _, self.shape, self.origin = max(choices)
            self.lock()
        else:
            self.status = "Stack reached the top"

    def board(self):
        tiles = {point: Cell("#", COLORS[value]) for point, value in self.fixed.items()}
        if not self.status:
            ghost = self.landing(self.shape, self.origin)
            tiles.update((add(ghost, point), Cell(":")) for point in self.shape)
            tiles.update((add(self.origin, point), Cell("O", COLORS[self.piece], True)) for point in self.shape)
        empty = Cell(".")
        return [[tiles.get((x, y), empty) for x in range(self.width)] for y in range(self.height)]
