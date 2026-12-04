# 灯火跑者 · Lantern Run

在终端里操控提灯人，跨过沟壑、收集灯火、踩掉巡逻敌人，抵达每关的终点。三个原创关卡有独立布局和途中检查点。运行环境为 macOS 或 Linux、Python 3.10 及以上，无需安装第三方包。交互窗口至少需要 48 列、16 行。

在仓库根目录运行游戏。

```sh
python3 examples/lantern-run/play.py
```

| 按键 | 操作 |
| --- | --- |
| ← / → 或 A / D | 向左或向右持续跑动 |
| ↓ 或 S | 刹车 |
| ↑、W 或空格 | 跳跃，从敌人上方落下可将其踩掉 |
| P、R、Q | 暂停、从第一关重开、退出 |
| G、H 或 ? | G 切换自动游戏，H 或 ? 显示全部按键 |
| V | 打开或关闭终端特性页。可在页内用 C 切换色深、X 切换字符集，观察字形、字宽、擦行和局部滚动效果 |
| C、X | C 循环切换真彩色、256 色、16 色、单色，X 切换 ASCII 图形 |
| F、Y | F 切换差量和整屏重绘，Y 切换 DEC 同步输出 |
| M | 切换鼠标，开启后左键跳跃 |
| I、逗号、句点 | I 查看编码和写入 P95，逗号降帧率上限，句点提高上限 |
| Ctrl-Z、shell 中的 `fg` | 挂起到 shell，随后回到游戏 |

支持焦点上报的终端切走时会暂停。游戏使用备用屏幕、原始输入和随窗口调整的网格。粘贴的文字会整体忽略。退出或挂起时恢复光标和终端输入模式。

**比较绘制方式**。在相同游戏状态下，差量模式只发送变化的字符区段，整屏模式发送整个场景。下面两条命令分别启动自动游戏和可重复的离屏测试。

```sh
python3 examples/lantern-run/play.py --demo --fps 120 --color truecolor
python3 examples/lantern-run/play.py --benchmark 8 --fps 120 --size 121x32 --color truecolor
```

离屏结果统计场景生成和 ANSI 编码耗时及输出字节数。macOS 桌面测试会在独立的 R-Term 窗口顺序运行两种模式，采集可见变化间隔、CPU、终端吞吐和截图。添加 `--max-visible-p95-ms 15` 可验收 15 ms 门限。

游戏默认上限为 120 FPS。按逗号或句点可在运行时调整。要验收 120 FPS，使用 `--require-120fps --capture-hz 240`；报告会逐秒统计游戏区域的真实画面变化，并检查各轮可见帧间隔 P95 是否在 8.34 ms 以内。

桌面测试默认每轮采样 8 秒，主要覆盖第一关。加上 `--seconds 90` 可覆盖全部三关，通关后自动从第一关继续。直接运行游戏时也可以用 `--loop-demo` 开启循环演示。

```sh
python3 scripts/perf/terminal-games/run.py --suite lantern --lantern-fps 120 --capture-hz 120
python3 -m unittest discover -s examples/lantern-run
```
