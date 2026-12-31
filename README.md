# R-Term

R-Term is an independent graphical terminal with local PTY sessions, terminal
emulation, CPU/GPU rendering, fonts, clipboard/input, a Web UI and a Tauri app.
The executable is `rterm`; all workspace packages and runtime identifiers belong
to R-Term. Building any feature requires no R-SSH checkout, binary, Git source
or service.

## Local terminal

```sh
cargo build --locked
cargo run --locked
cargo run --locked -- local
cargo run --locked -- window --cwd /path/to/project
cargo install --locked --path crates/rterm-app --bin rterm
```

Running `rterm` without arguments opens the graphical terminal. `rterm local`
or `rterm console` runs the local shell in the current console. `--cwd` and
`-- <program> [args...]` select a directory and command, for example
`rterm local -- powershell.exe` on Windows or `rterm local -- /bin/zsh` on macOS.

Default and `--no-default-features` production builds exclude the native SSH
backend and password-input library. `rterm version --json` reports the compiled
capabilities. Remote commands and profiles fail before starting a transport
when SSH is disabled.

### Built-in Zsh syntax highlighting

New local interactive Zsh panes in the graphical terminal, Web UI, and Tauri
highlight commands as you type at the shell prompt. R-Term bundles
[zsh-syntax-highlighting 0.8.0](https://github.com/zsh-users/zsh-syntax-highlighting/tree/0.8.0)
and loads it after your shell startup configuration. Existing Zsh syntax
highlighters take precedence. Set `RTERM_ZSH_SYNTAX_HIGHLIGHT=0` in the
environment used to launch R-Term to turn off its bundled highlighter.

## Windows native desktop

In the dual-executable Windows package, double-click `R-Term.exe` for the
native Rust window. Use `rterm.exe` in a shell for CLI output and scripting.
Both use ConPTY and the same native renderer. The desktop build needs no
Node.js, Tauri or WebView runtime.

The default window opens with a 120 × 30 terminal, a single title and tab
strip, and a scroll thumb that appears in the right gutter. At 100% display
scale the default client area is 1113 × 626 pixels. Changes to font size
keep the window bounds by default. The first session upgrade recognizes the
old 828 × 587 default at 100% scale. Custom sizes, explicit rows and columns
and custom tab layouts keep their existing behavior.

| Action | Default Windows controls |
| --- | --- |
| New tab or window | Click **+** or press **Ctrl+Shift+T**. Shift-click **+** for a new window. |
| Choose shell or action | Open **⌄** next to **+**. Use arrows, Enter and Esc in the menu. |
| Manage tabs | Drag to reorder. Right-click for rename, duplicate or detach. Middle-click to close. |
| Split and navigate | **Alt+Shift+Plus** splits right. **Alt+Shift+Minus** splits down. **Alt+Arrow** moves focus between panes. |
| Zoom or close a pane | **Ctrl+Shift+Z** toggles pane zoom. **Ctrl+Shift+W** closes the active pane or its tab when only one pane remains. |
| Find | **Ctrl+Shift+F** opens Find. Enter and Shift+Enter step through results. **Ctrl+R** cycles case and regex modes. |
| Copy and paste | **Ctrl+C** copies a selection. With no selection it still reaches the program. Right-click copies or pastes when the program does not own mouse input. |
| Font and display | **Ctrl+wheel**, **Ctrl+=**, **Ctrl+-** and **Ctrl+0** adjust or reset text size. **Ctrl+,** opens settings. **F11** or **Alt+Enter** toggles full screen. |

Press **Ctrl+Shift+J** or choose **Edit command** in the dropdown to draft a
line for the current pane. Edit with the arrow keys, Home, End, Backspace and Delete. Ctrl+V
and Ctrl+Shift+V paste as a single line. Enter sends the text and a carriage
return to the pane. Esc or Ctrl+C discards it. The editor sends keystrokes to
the running program, so use it at a shell prompt to run a command.

To build both entry points on Windows, run these commands from the repository
root in PowerShell. Cargo uses the same output name for both builds.

```powershell
cargo build --locked --release -p rterm-app --bin rterm --features windows-desktop
Copy-Item -LiteralPath target/release/rterm.exe -Destination target/release/R-Term.exe
cargo build --locked --release -p rterm-app --bin rterm
```

Pass `-DesktopBinary target/release/R-Term.exe` alongside
`-Binary target/release/rterm.exe` to `scripts/ci/package-native.ps1` to include
both builds in the manifest, checksums and ZIP.

## Optional SSH

```sh
cargo build --locked --features ssh
cargo run --locked --features ssh -- ssh --native user@host
cargo run --locked --features ssh -- ssh --gui user@host
```

`--features transfer-tools` adds SCP/SFTP; `--features developer-full` adds SSH,
transfers, diagnostics and extended image decoders. The optional `rterm-ssh`
crate is maintained here and uses upstream `russh` directly. System OpenSSH
commands use the installed `ssh`/`scp`/`sftp` tools. Neither backend calls R-SSH.
`rterm-types` has no dependencies or transport features.

Use `-p rterm-app --bin rterm` for explicit application selection. The default
workspace member is the application; `--workspace` also builds auxiliary
packages including the optional backend and Tauri.

GUI SSH supports `--renderer auto`, `--renderer cpu` and `--renderer gpu`.
Use `--benchmark-startup` to report startup metrics. A remote profile can set:

```toml
[profiles.remote]
kind = "ssh"
target = "user@host"
gui = true
renderer = "auto"
host_key_policy = "prompt"
```

GUI SSH does not support forwarding. GUI SSH does not support `--no-shell`.
GUI SSH does not support OpenSSH passthrough options.

## Package ownership

`rterm-types` owns neutral values; `rterm-domain` owns application state;
`rterm-terminal` owns emulation; `rterm-fonts` owns font resources. The
rterm-core compatibility facade re-exports these boundaries for existing
internal consumers.

`rterm-runtime` is transport-neutral. The `runtime-adapter` interfaces in
`rterm-pty` and `rterm-ssh` connect local and remote sessions to that runtime.
`rterm-render-core`, `rterm-render-cpu` and `rterm-render-wgpu` own rendering;
the rterm-renderer compatibility facade remains available to existing consumers.

## Web and Tauri

```sh
npm --prefix web ci
# Start the Rust backend and Vite in separate terminals:
cargo run --locked -p rterm-web
npm --prefix web run dev
# Or build the Tauri application:
npm --prefix tauri ci
npm --prefix tauri run build
```

The Web page and Tauri bundle use the R-Term identity and isolated browser
storage/cookies. Before a Rust workspace-wide check, run
`npm --prefix web run build`; Tauri embeds `web/dist`.
The Windows Tauri app uses the same single title strip and default 120 × 30
grid as the native Windows desktop. The **⌄** menu opens Command Prompt,
Windows PowerShell, split panes, Find, Edit command and Settings. Right-click
a tab to rename or duplicate it. Drag to reorder tabs. **Ctrl+Shift+J** opens
the command editor, **Ctrl+Shift+F** opens Find and **Ctrl+,** opens settings.
Use **Ctrl+Shift+P** for more actions including the three-pane layout. The
standalone browser, Linux and macOS retain the session rail.

For a portable copy of the Windows Tauri app keep the generated `web/dist`
and `licenses` directories next to `rterm-tauri.exe`. The installed package
includes those resources. Windows requires the WebView2 runtime.
See the [Windows Tauri performance measurements](docs/performance/2026-12-13-windows-tauri.md)
for the local ConPTY, WebView2, Find and tab-switch comparisons.

Local programs can also use the [authenticated Terminal WebSocket v1](docs/terminal-websocket-v1.md).
Use the local assembly and smoke-test scripts to create and check unsigned
native archives. See the [native packaging guide](docs/release-console.md).

## Desktop windows

Use `Cmd+N` on macOS or `Ctrl+Shift+N` on Windows and Linux to open another
terminal window. Each window keeps its own tabs, splits, and terminal sessions.
On a normal app quit, R-Term remembers its open windows, tabs and split layouts.
The saved layout includes the last active window and its selected pane.
Reopening starts a fresh local PTY in each pane. Windows Tauri tabs remember an
explicitly selected shell profile, otherwise the current default applies.
Windows closed individually are removed from the saved session. The desktop app
fits saved window bounds to the available display area. On Wayland, the compositor
controls window placement. On macOS, `Cmd+Shift+W` closes the current window.

- **Native `rterm`** uses `Cmd+Backtick` on macOS or `Ctrl+Shift+Backtick` on
  Windows and Linux to switch windows. Use `Alt+Enter` to toggle full screen.
- **Tauri** provides window actions in the Settings panel for opening,
  switching, and entering or exiting full screen. The title bar provides close,
  minimize, and maximize/restore controls. Closing a window ends its own sessions.
  Use `Ctrl+Cmd+F` on macOS or `F11` on Windows and Linux to toggle full screen.
  On macOS, clicking the Dock icon after closing all windows opens a fresh window.

## Validation

```sh
python3 scripts/ci/test_rterm_independence.py
python3 scripts/ci/check-rterm-feature-boundary.py
cargo fmt --all --check
cargo test --locked -p rterm-app --test feature_boundary --test local_pty --test native_window_e2e
cargo test --locked -p rterm-app --features developer-full --test feature_boundary --test openssh_loopback --test transfer_loopback
cargo test --locked -p rterm-ssh
```

The boundary check covers every local manifest, both lockfiles, outside-checkout
paths, dependency-free terminal types and four production feature graphs.
CI runs repository, local PTY, SSH and package contract checks on Windows,
macOS and Linux. The separate Ubuntu job runs Web lint, tests and build. See the
[R-Term independence workflow](.github/workflows/windows.yml).
Historical split and performance records and frozen test fixtures retain their
original provenance. See [repository independence](docs/formal-split.md) and
[source provenance](SOURCE-PROVENANCE.json).

Developer diagnostics can be collected with `scripts/ci/run-stage0-diagnostics.sh`
or `scripts/ci/run-stage0-diagnostics.ps1`. Their metric definitions and historical
gates are documented in [Stage 0 metric schema](docs/benchmarks/stage0-schema-v2.md).

### R-Term Arcade

Open the [terminal game launcher](examples/terminal-arcade/README.md) inside
R-Term to play seven built-in games, Lantern Run, and three optional upstream
games. The built-in games support deterministic demos and PTY smoke tests.

```sh
python3 examples/terminal-arcade/arcade.py
python3 examples/terminal-arcade/arcade.py --smoke
```

On macOS, add `--suite arcade` to the window benchmark below to capture all
seven built-in demos. Use `--arcade-game snake` to select individual games.

### Pseudo-3D terminal stress test

The [flythrough workload](examples/terminal-flythrough/README.md) exercises a
raycast orbital station and a parallax night circuit. Each scene runs in both
full and differential redraw modes. The report tracks source rendering, ANSI
encoding and PTY writes alongside visible window updates.

```sh
python3 scripts/perf/terminal-games/run.py --app target/release/bundle/macos/R-Term.app \
  --suite flythrough --flythrough-fps 120 --capture-hz 240 --capture-source display \
  --rounds 1 --seconds 8
```

### macOS terminal game benchmark

Run the three games against a local production Tauri bundle in a dedicated window.

```sh
python3 scripts/perf/terminal-games/run.py --app target/release/bundle/macos/R-Term.app
```

The runner uses Python 3.11+, the Apple command line tools, Autoconf and Automake.
The invoking terminal needs macOS screen recording access. The first run builds
checksum-pinned copies of Raycaster, Moon Buggy and vitetris. Each uses seed 42.
Raycaster tours the maze continuously. The runner drives jumps and shots in Moon
Buggy, and moves, rotates and drops pieces in vitetris. Scores use scratch storage.

By default each game runs three eight-second measurements with a one-second warmup.
Use `--rounds` and `--seconds` to change the sample. A PTY relay counts the bytes
forwarded into R-Term. ScreenCaptureKit samples the game region at up to 60 Hz.
The Markdown and JSON reports, frame timestamps and game screenshots are saved
under `target/terminal-game-bench/runs/`.

For a high-refresh run, add `--capture-hz 120 --raycaster-fps 120 --max-visible-p95-ms 15`.
The gate checks the 95th percentile of intervals between visible changes for each
game. Use `--max-raycaster-p95-ms 15` to gate only the continuous full-screen workload. Exit code 2 indicates that the threshold was exceeded. Reports
include the actual capture and game output rates. Moon Buggy and vitetris keep
their original input and physics timing.

To measure Raycaster from the start of PTY frame output through an xterm render
callback and acknowledgement, build a separate test bundle from the repository root.

```sh
CARGO_TARGET_DIR="$PWD/target/render-probe" npm --prefix tauri run build -- --bundles app \
  --config '{"build":{"beforeBuildCommand":"npm --prefix ../web run build -- --mode benchmark"}}'
python3 scripts/perf/terminal-games/run.py \
  --app target/render-probe/release/bundle/macos/R-Term.app --render-probes
```

A render callback can acknowledge several frames. ScreenCaptureKit measures
visible updates independently of these acknowledgements.

### macOS high-refresh build

Build the direct-distribution macOS app with `npm --prefix tauri run build:macos-120`.
The local bundle is ad-hoc signed and named `R-Term 120.app`. It uses a per-WebView WebKit feature
preference to opt in to the display's cadence. This preference uses private
WebKit API and may be unavailable on some versions. Use the ordinary Tauri
build for Mac App Store distribution.

To test actual window updates on a 120 Hz display, point the benchmark at the
built app and run a sustained workload:

```sh
python3 scripts/perf/terminal-games/run.py --app "target/release/bundle/macos/R-Term 120.app" \
  --suite lantern --lantern-fps 120 --capture-hz 240 --require-120fps
```

The report includes source updates, captured pixel changes, and visible frame
interval P95. The strict test requires at least 120 visible changes in each
complete second and P95 at or below 8.34 ms. The game's independent fixed-step
simulation also runs at 120 Hz. A stationary scene can emit fewer distinct frames.

[Lantern Run](examples/lantern-run/README.md) is an original three-level terminal
platformer. Run `python3 examples/lantern-run/play.py` to play, or add `--demo`
for autoplay. Press H for controls or V for a terminal feature test page. The macOS benchmark accepts `--suite lantern`
to compare full and differential ANSI updates in a real R-Term window.
