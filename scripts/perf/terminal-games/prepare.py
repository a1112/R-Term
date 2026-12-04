"""Build pinned game fixtures and the macOS window capture helper."""

import fcntl
import hashlib
import os
from pathlib import Path
import platform
import shutil
import subprocess
import tempfile


ROOT = Path(__file__).resolve().parents[3]
CACHE = ROOT / "target" / "terminal-game-bench"
SOURCES = {
    "raycaster": (
        "911hash/raycaster", "9f31efb7d8b9e3c3231b0cab0ab0ed4ceb7a24ec",
        "fa94f907564039239eb3fc47f3b978e6fb8323572899789757705bb19f37a457",
    ),
    "moon-buggy": (
        "seehuhn/moon-buggy", "5144d1092a39015cc49cb635004eebeba53912fe",
        "0ad6f85f91cbac06c511424b0eb565e26360589e1e395c55859b535c8a598e97",
    ),
    "vitetris": (
        "vicgeralds/vitetris", "refs/tags/v0.59.1",
        "699443df03c8d4bf2051838c1015da72039bbbdd0ab0eede891c59c840bdf58d",
    ),
}


def replace_once(path, old, new):
    source = path.read_text()
    if source.count(old) != 1:
        raise RuntimeError(f"unexpected upstream source in {path.name}")
    path.write_text(source.replace(old, new))


def fixture_dir(capture_only=False, game=None):
    variant = game.encode() if game else b"capture" if capture_only else b""
    capture_source = b"" if game else Path(__file__).with_name("capture.swift").read_bytes()
    key = hashlib.sha256(Path(__file__).read_bytes() + capture_source
                         + platform.platform().encode() + variant).hexdigest()[:16]
    return CACHE / key


def prepare(capture_only=False, game=None):
    if game is not None and (game not in SOURCES or capture_only):
        raise ValueError("select a game or the capture helper")
    swift = Path(__file__).with_name("capture.swift")
    tools = fixture_dir(capture_only, game)
    selected = {} if capture_only else {game: SOURCES[game]} if game else SOURCES
    build_capture = game is None
    archives = CACHE / "archives"
    archives.mkdir(parents=True, exist_ok=True)
    with (CACHE / "build.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        if tools.is_dir():
            return tools
        with tempfile.TemporaryDirectory(dir=CACHE) as tmp:
            temp = Path(tmp)
            binaries = temp / "bin"
            binaries.mkdir()
            for game, (repo, version, digest) in selected.items():
                archive = archives / f"{game}.tar.gz"
                existing = ROOT / "target" / "terminal-games" / "archives" / archive.name
                if not archive.exists() and existing.is_file():
                    shutil.copyfile(existing, archive)
                if not archive.exists() or hashlib.sha256(archive.read_bytes()).hexdigest() != digest:
                    download = temp / "download"
                    subprocess.run(["curl", "-fsSL", "--retry", "2", "--max-time", "90", "-o",
                                    download, f"https://codeload.github.com/{repo}/tar.gz/{version}"], check=True)
                    if hashlib.sha256(download.read_bytes()).hexdigest() != digest:
                        raise RuntimeError(f"archive checksum mismatch for {game}")
                    download.replace(archive)
                src = temp / game
                src.mkdir()
                subprocess.run(["tar", "-xzf", archive, "--strip-components", "1", "-C", src], check=True)
                log_path = CACHE / f"{game}.build.log"
                with log_path.open("w") as log:
                    def build(*args):
                        process = subprocess.run(args, cwd=src, stdout=log, stderr=subprocess.STDOUT)
                        if process.returncode:
                            raise RuntimeError(f"{args[0]} failed building {game}, see {log_path}")

                    if game == "raycaster":
                        replace_once(src / "raycaster.c", "if (o->won) o->demo = 0;",
                                     "if (o->won && o->demo) o->new_maze = 1;")
                        build("make", "CFLAGS=-O2 -std=c99 -D_DARWIN_C_SOURCE")
                        build("./raycaster", "--selftest")
                        shutil.copy2(src / game, binaries / game)
                        # A separate fixture marks the end of each completed ANSI frame.
                        # The relay replaces this sentinel with a numbered render probe.
                        replace_once(src / "raycaster.c",
                                     "    }\n}\n\n#ifdef __EMSCRIPTEN__\n/* ---- web present:",
                                     "    }\n    buf_puts(b, \"\\x1b]9999;rterm-frame-end\\x07\");\n}\n\n"
                                     "#ifdef __EMSCRIPTEN__\n/* ---- web present:")
                        build("make", "-B", "CFLAGS=-O2 -std=c99 -D_DARWIN_C_SOURCE")
                        shutil.copy2(src / game, binaries / "raycaster-probe")
                        continue
                    elif game == "moon-buggy":
                        replace_once(src / "random.c", "srand (time (0))", "srand (42)")
                        replace_once(src / "hpath.c", "= SCORE_DIR;", '= ".";')
                        build("autoreconf", "-if")
                        build("./configure", "--without-setgid")
                        build("make", "copying.h", "buggy.h")
                        build("make", "-j4", game)
                    else:
                        replace_once(src / "src/game/game.c", "srand(time(NULL))", "srand(42)")
                        replace_once(src / "src/cfgfile.c", 'getenv("HOME")', '"."')
                        replace_once(src / "src/config2.h", '"/var/games/vitetris-hiscores"',
                                     '"./vitetris-hiscores"')
                        build("./configure", "--disable-network", "--disable-joystick", "--disable-xlib")
                        build("make", "-j4", "CFLAGS=-O2 -std=gnu89")
                    shutil.copy2(src / ("tetris" if game == "vitetris" else game), binaries / game)
            if build_capture:
                subprocess.run(["swiftc", "-module-cache-path", CACHE / "swift-module-cache",
                                "-parse-as-library", "-O", swift, "-o", binaries / "capture"], check=True)
            os.rename(binaries, tools)
    return tools
