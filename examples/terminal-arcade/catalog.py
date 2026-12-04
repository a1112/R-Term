"""Catalog and launch commands for the arcade."""

from dataclasses import dataclass
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

from action_games import Blocks, Snake
from board_games import Gomoku, MatchThree, Maze, Mines, NumberMerge


ROOT = Path(__file__).resolve().parents[2]
LANTERN = ROOT / "examples" / "lantern-run"
BENCHMARK = ROOT / "scripts" / "perf" / "terminal-games"


@dataclass(frozen=True)
class Entry:
    name: str
    title: str
    description: str
    game: type | None = None


CATALOG = {entry.name: entry for entry in (
    Entry("mines", "Minesweeper", "Reveal cells and flag mines", Mines),
    Entry("blocks", "Falling Blocks", "Rotate pieces and clear rows", Blocks),
    Entry("gomoku", "Gomoku", "Connect five with a local opponent", Gomoku),
    Entry("snake", "Snake", "Eat apples and grow", Snake),
    Entry("match3", "Match Three", "Swap tiles and clear cascades", MatchThree),
    Entry("merge", "Number Merge", "Slide tiles to reach 512", NumberMerge),
    Entry("maze", "Maze", "Find a route to the exit", Maze),
    Entry("lantern", "Lantern Run", "Scroll through three platforming levels"),
    Entry("raycaster", "Raycaster", "Explore a first-person ANSI maze"),
    Entry("moon-buggy", "Moon Buggy", "Jump craters and shoot obstacles"),
    Entry("vitetris", "vitetris", "Play the upstream ncurses block game"),
)}
BUILTINS = tuple(entry.name for entry in CATALOG.values() if entry.game)
EXTERNAL = ("raycaster", "moon-buggy", "vitetris")


def fixtures():
    sys.path.insert(0, str(BENCHMARK))
    try:
        import prepare
        return prepare
    finally:
        sys.path.pop(0)


def binary(name):
    return fixtures().fixture_dir(game=name) / name


def prepare_games(names):
    for name in names:
        print(f"Preparing {CATALOG[name].title}", flush=True)
        fixtures().prepare(game=name)
        print(binary(name), flush=True)


def launch(name, *, demo=False, seed=None):
    if name == "lantern":
        command = [sys.executable, str(LANTERN / "play.py")]
        if demo:
            command.append("--demo")
        return subprocess.run(command).returncode
    executable = binary(name)
    if not executable.is_file():
        raise RuntimeError(f"Run arcade.py --prepare {name} to build this game")
    command = [str(executable)]
    if name == "raycaster":
        command.extend(("--seed", str(seed if seed is not None else 42)))
        if demo:
            command.append("--demo")
    with TemporaryDirectory(prefix="rterm-arcade-") as work:
        return subprocess.run(command, cwd=work).returncode
