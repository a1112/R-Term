"""Turn-based arcade games."""

from model import COLORS, DIRECTIONS, Cell, CursorGame, Game, add, route


class Mines(CursorGame):
    width, height, count = 12, 9, 16
    controls = "Arrows Move   Space Reveal   F Flag"

    def __init__(self, seed):
        super().__init__(seed)
        self.cursor = (self.width // 2, self.height // 2)
        self.mines = set()
        self.opened = {}
        self.flags = set()

    def neighbors(self, point):
        for dy in (-1, 0, 1):
            for dx in (-1, 0, 1):
                neighbor = add(point, (dx, dy))
                if (dx or dy) and self.inside(neighbor):
                    yield neighbor

    @property
    def info(self):
        return f"Mines {self.count}   Flags {len(self.flags)}   Revealed {len(self.opened)}"

    def press(self, key):
        if self.move(key):
            return
        point = self.cursor
        if point in self.opened:
            return
        if key == "flag":
            if point in self.flags:
                self.flags.remove(point)
            else:
                self.flags.add(point)
        elif key == "action" and point not in self.flags:
            self.reveal(point)

    def reveal(self, point):
        if not self.mines:
            safe = {point, *self.neighbors(point)}
            self.mines = set(self.rng.sample([p for p in self.points() if p not in safe], self.count))
        if point in self.mines:
            self.status = "Mine hit"
            return
        pending = [point]
        while pending:
            target = pending.pop()
            if target in self.opened or target in self.flags:
                continue
            neighbors = list(self.neighbors(target))
            number = sum(neighbor in self.mines for neighbor in neighbors)
            self.opened[target] = number
            if number == 0:
                pending.extend(neighbors)
        if len(self.opened) + self.count == self.width * self.height:
            self.status = "Minefield cleared"

    def demo(self):
        if self.mines:
            pending = [p for p in self.points() if p not in self.mines and p not in self.opened]
            self.cursor = min(pending, key=lambda p: abs(p[0] - self.cursor[0]) + abs(p[1] - self.cursor[1]))
            self.flags.discard(self.cursor)
        self.reveal(self.cursor)

    def cell(self, point):
        marked = point == self.cursor
        if point in self.opened:
            value = self.opened[point]
            return Cell(str(value) if value else " ", COLORS[(value - 1) % len(COLORS)], marked)
        if self.status and point in self.mines:
            return Cell("*", "rose", marked)
        if point in self.flags:
            return Cell("F", "amber", marked)
        return Cell("#", "muted", marked)


class Gomoku(CursorGame):
    width = height = 15
    controls = "Arrows Move   Space Place   Local two players"
    axes = ((1, 0), (0, 1), (1, 1), (1, -1))

    def __init__(self, seed):
        super().__init__(seed)
        self.cursor = (7, 7)
        self.stones = {}
        self.player = "X"
        self.winning = set()

    @property
    def info(self):
        return f"Turn {self.player}   Stones {len(self.stones)}   Five or more in a line"

    def runs(self, point, player):
        for dx, dy in self.axes:
            run = [point]
            for step in ((dx, dy), (-dx, -dy)):
                neighbor = add(point, step)
                while self.stones.get(neighbor) == player:
                    run.append(neighbor)
                    neighbor = add(neighbor, step)
            yield run

    def press(self, key):
        if self.move(key) or key != "action" or self.cursor in self.stones:
            return
        self.stones[self.cursor] = self.player
        self.winning = {p for run in self.runs(self.cursor, self.player) if len(run) >= 5 for p in run}
        if self.winning:
            self.status = f"{self.player} wins"
        elif len(self.stones) == self.width * self.height:
            self.status = "Draw"
        else:
            self.player = "O" if self.player == "X" else "X"

    def demo(self):
        if self.stones:
            opponent = "O" if self.player == "X" else "X"

            def priority(point):
                attack = max(map(len, self.runs(point, self.player)))
                defend = max(map(len, self.runs(point, opponent)))
                return attack >= 5, defend >= 5, 2 * max(attack, defend) + attack, self.rng.random()

            self.cursor = max((p for p in self.points() if p not in self.stones), key=priority)
        self.press("action")

    def cell(self, point):
        stone = self.stones.get(point, ".")
        color = "aqua" if stone == "X" else "rose" if stone == "O" else "muted"
        return Cell(stone, color, point == self.cursor or point in self.winning)


class MatchThree(CursorGame):
    width, height = 9, 8
    controls = "Arrows Move   Space Select / Swap   F Clear selection"
    target = 450

    def __init__(self, seed):
        super().__init__(seed)
        self.cursor = (0, 0)
        self.selected = None
        self.moves = 20
        self.score = 0
        self.chain = 0
        self.clearing = set()
        self.notice = ""
        self.fill_board()

    def fill_board(self):
        while True:
            self.tiles = {}
            for x, y in self.points():
                allowed = set(range(5))
                for dx, dy in ((-1, 0), (0, -1)):
                    prior = self.tiles.get((x + dx, y + dy))
                    if prior == self.tiles.get((x + 2 * dx, y + 2 * dy)):
                        allowed.discard(prior)
                self.tiles[x, y] = self.rng.choice(sorted(allowed))
            if next(self.legal_swaps(), None):
                return

    def matches(self):
        matched = set()
        for point, value in self.tiles.items():
            for offset in ((1, 0), (0, 1)):
                middle = add(point, offset)
                end = add(middle, offset)
                if value == self.tiles.get(middle) == self.tiles.get(end):
                    matched.update((point, middle, end))
        return matched

    def swap(self, first, second):
        self.tiles[first], self.tiles[second] = self.tiles[second], self.tiles[first]

    def legal_swaps(self):
        for point in self.points():
            for offset in ((1, 0), (0, 1)):
                other = add(point, offset)
                if not self.inside(other) or self.tiles[point] == self.tiles[other]:
                    continue
                self.swap(point, other)
                matched = self.matches()
                self.swap(point, other)
                if matched:
                    yield point, other

    @property
    def info(self):
        return f"Score {self.score}/{self.target}   Moves {self.moves}   {self.notice}".rstrip()

    @property
    def interval(self):
        return 0.20 if self.clearing else None

    def press(self, key):
        if self.clearing or self.move(key):
            return
        if key == "flag":
            self.selected = None
        elif key == "action":
            first, second = self.selected, self.cursor
            if first == second:
                self.selected = None
            elif first is None or sum(abs(a - b) for a, b in zip(first, second)) != 1:
                self.selected = second
            else:
                self.selected = None
                self.swap(first, second)
                self.clearing = self.matches()
                if self.clearing:
                    self.moves -= 1
                    self.chain = 1
                    self.notice = f"Match {len(self.clearing)}"
                else:
                    self.swap(first, second)
                    self.notice = "Make a line of 3"

    def tick(self):
        if not self.clearing:
            return
        self.score += 10 * self.chain * len(self.clearing)
        for x in range(self.width):
            remaining = [self.tiles[x, y] for y in range(self.height) if (x, y) not in self.clearing]
            column = [self.rng.randrange(5) for _ in range(self.height - len(remaining))] + remaining
            for y, value in enumerate(column):
                self.tiles[x, y] = value
        self.clearing = self.matches()
        if self.clearing:
            self.chain += 1
            self.notice = f"Cascade x{self.chain}"
        elif self.score >= self.target:
            self.status = "Target reached"
        elif not self.moves:
            self.status = "Out of moves"
        elif next(self.legal_swaps(), None) is None:
            self.fill_board()
            self.notice = "Board reshuffled"

    def demo(self):
        if self.clearing:
            self.tick()
        else:
            self.selected, self.cursor = next(self.legal_swaps())
            self.press("action")

    def cell(self, point):
        value = self.tiles[point]
        if point in self.clearing:
            return Cell("*", COLORS[value], True)
        return Cell("ABCDE"[value], COLORS[value], point in (self.selected, self.cursor))


class NumberMerge(Game):
    width = height = 4
    cell_width = 5
    controls = "Arrows Slide   Pair equal numbers to reach 512"
    target = 512

    def __init__(self, seed):
        super().__init__(seed)
        self.tiles = {}
        self.score = 0
        self.spawn()
        self.spawn()

    @property
    def info(self):
        return f"Score {self.score}   Largest {max(self.tiles.values())}"

    def spawn(self):
        point = self.rng.choice([p for p in self.points() if p not in self.tiles])
        self.tiles[point] = 4 if self.rng.randrange(10) == 0 else 2

    def slide(self, key):
        board = {}
        score = 0
        horizontal = key in ("left", "right")
        order = range(3, -1, -1) if key in ("right", "down") else range(4)
        for line in range(4):
            points = [(i, line) if horizontal else (line, i) for i in order]
            values = [self.tiles[p] for p in points if p in self.tiles]
            merged = []
            index = 0
            while index < len(values):
                value = values[index]
                index += 1
                if index < len(values) and values[index] == value:
                    value *= 2
                    score += value
                    index += 1
                merged.append(value)
            board.update(zip(points, merged))
        return board, score

    def press(self, key):
        if key not in DIRECTIONS:
            return
        board, score = self.slide(key)
        if board != self.tiles:
            self.tiles = board
            self.score += score
            self.spawn()
        if self.target in self.tiles.values():
            self.status = "512 reached"
        elif len(self.tiles) == 16 and all(self.slide(k)[0] == self.tiles for k in DIRECTIONS):
            self.status = "No moves left"

    def demo(self):
        choices = []
        for key in DIRECTIONS:
            board, score = self.slide(key)
            if board != self.tiles:
                corner = max(board.get(p, 0) for p in ((0, 0), (0, 3), (3, 0), (3, 3)))
                choices.append((score + corner + 8 * (16 - len(board)), self.rng.random(), key))
        if choices:
            self.press(max(choices)[2])
        else:
            self.status = "No moves left"

    def cell(self, point):
        value = self.tiles.get(point)
        return Cell(str(value).center(5), COLORS[(value.bit_length() - 2) % len(COLORS)], True) if value else Cell("  .")


class Maze(Game):
    width, height = 25, 13
    cell_width = 1
    demo_interval = 0.07
    controls = "Arrows Walk   Reach E"
    exit = (23, 11)

    def __init__(self, seed):
        super().__init__(seed)
        self.player = (1, 1)
        self.floor = {self.player}
        self.trail = {self.player}
        self.steps = 0
        stack = [self.player]
        while stack:
            here = stack[-1]
            options = []
            for direction in DIRECTIONS.values():
                between = add(here, direction)
                x, y = target = add(between, direction)
                if 0 < x < self.width - 1 and 0 < y < self.height - 1 and target not in self.floor:
                    options.append((between, target))
            if options:
                between, target = self.rng.choice(options)
                self.floor.update((between, target))
                stack.append(target)
            else:
                stack.pop()

    @property
    def info(self):
        return f"Steps {self.steps}"

    def press(self, key):
        if key in DIRECTIONS:
            point = add(self.player, DIRECTIONS[key])
            if point in self.floor:
                self.player = point
                self.trail.add(point)
                self.steps += 1
                if point == self.exit:
                    self.status = "Exit found"

    def demo(self):
        self.press(route(self.player, self.exit, self.floor.__contains__))

    def cell(self, point):
        if point == self.player:
            return Cell("@", "aqua", True)
        if point == self.exit:
            return Cell("E", "lime", True)
        if point not in self.floor:
            return Cell("#", "blue")
        return Cell("." if point in self.trail else " ")
