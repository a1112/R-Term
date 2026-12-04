# R-Term Arcade

在 R-Term 中打开一个本地终端，从仓库根目录运行。内置游戏只依赖 macOS、Linux 或 WSL 上的 Python 3.11+ 标准库和支持 ANSI 转义序列的终端。建议窗格至少 62 列 × 23 行，可以容纳全部游戏。

```sh
python3 examples/terminal-arcade/arcade.py
python3 examples/terminal-arcade/arcade.py --list
python3 examples/terminal-arcade/arcade.py snake --demo --seed 42
```

菜单用方向键或 WASD 选择，回车启动。内置游戏支持 `G` 自动演示、`P` 暂停、`R` 按本局种子重开、`B` 返回菜单、`Q` 退出。空格和回车均可执行当前动作。

| 命令名 | 游戏 | 操作 |
| --- | --- | --- |
| `mines` | 扫雷 | 方向键移动，空格翻开，`F` 插旗。首步和周围格安全。 |
| `blocks` | 落块 | 左右移动，上键旋转，下键降一格，空格硬降。 |
| `gomoku` | 五子棋 | 本地双人交替落子。方向键选择，空格落子，连成五颗或更多获胜。 |
| `snake` | 贪吃蛇 | 方向键转向，吃苹果增长，避开边界和蛇身。 |
| `match3` | 三消 | 空格选格，移动到相邻格再按空格交换，`F` 取消选择。20 步内通过消除和连锁达到 450 分。 |
| `merge` | 数字合并 | 用方向键滑动，同值数字两两合并，目标是 512。 |
| `maze` | 迷宫 | 从 `@` 走到 `E`。 |
| `lantern` | [Lantern Run](../lantern-run/README.md) | 仓库原有平台跳跃游戏，`H` 查看键位。 |

菜单也集成了 [Raycaster](https://github.com/911hash/raycaster)、[Moon Buggy](https://github.com/seehuhn/moon-buggy) 和 [vitetris](https://github.com/vicgeralds/vitetris)。在 macOS 上用命令行开发工具、Autoconf 和 Automake 构建。首次构建需要联网获取校验和锁定的源码，已有缓存可以离线复用。第三方游戏保留自己的操作键位和菜单，运行期间的分数及本地配置保存在临时目录。

```sh
python3 examples/terminal-arcade/arcade.py --prepare all
python3 examples/terminal-arcade/arcade.py raycaster
```

`--prepare` 也接受单个游戏名。直接启动时，Lantern Run 和 Raycaster 支持 `--demo`，Raycaster 支持 `--seed`。内置游戏默认按变化行重绘并使用 ANSI 同步输出。可以用下列命令检查全量重绘、纯文本边框和无彩色输出。

```sh
python3 examples/terminal-arcade/arcade.py blocks --redraw full --no-sync --ascii --color mono
```

## 自动验证

PTY 测试在独立伪终端中运行菜单和七款内置游戏，使用固定种子 42 检查实际输入后的棋盘或分数变化、缩放后的恢复、退出时的光标和 TTY 模式。报告包含 PTY 输出字节和同步帧数量。命令失败时返回非零，`--report` 写入新文件。

```sh
python3 examples/terminal-arcade/arcade.py --smoke
python3 examples/terminal-arcade/arcade.py match3 --smoke --report /tmp/rterm-match3.json
python3 -m unittest discover -s examples/terminal-arcade
```

macOS 真窗口测试使用现有 R-Term 应用包和 ScreenCaptureKit，需要屏幕录制权限。它自动回放七款内置游戏，输出截图、可见更新间隔、PTY 吞吐和 CPU 数据。每款游戏按自身规则推进；报告同时记录游戏输出帧率和窗口可见更新率。

```sh
python3 scripts/perf/terminal-games/run.py \
  --app target/release/bundle/macos/R-Term.app --suite arcade --rounds 1 --seconds 3
```

用 `--arcade-game snake` 选择单款游戏，该参数可重复。用 `--suite classic` 测量三个第三方游戏，用 `--suite lantern` 比较 Lantern Run 的全量和差量重绘。报告默认保存到 `target/terminal-game-bench/runs/`。
