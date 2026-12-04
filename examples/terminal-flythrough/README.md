# R-Term 伪 3D 压力场景

**Orbital Station** 从第一人称穿过空间站。场景使用逐列光线投射、带透视的地板和天花板、墙面纹理、动态照明及有遮挡关系的无人机。

**Night Circuit** 沿夜间赛道行进。它用逐行透视投影绘制弯道和起伏，用不同速度的远近建筑及遮挡车流产生视差。

两种场景都用 Unicode 半块在每个终端单元格内编码上下两个像素。画面覆盖整个终端内容区，保留一行标题、一行控制说明和最后一列。默认使用 24 位色、ANSI 同步帧，以及固定种子 42 的自动视角。可以换用 256 色，比较全量重绘和只发送变更单元格的差量重绘。

## 启动

从仓库根目录运行，需要 Python 3.11+ 和 POSIX 平台上的 C 编译器。首次运行会编译本仓库的源码，构建缓存位于 `target/terminal-game-bench/flythrough/`。终端尺寸支持 60×20 到 400×160。方向键左右调整视角，`R` 回到自动视角，`Q` 退出。

```sh
python3 scripts/perf/terminal-games/flythrough.py --scene station --fps 120
python3 scripts/perf/terminal-games/flythrough.py --scene circuit --fps 120 --redraw full
python3 scripts/perf/terminal-games/flythrough.py --scene station --color 256 --no-sync
```

`--headless` 可固定尺寸和输出帧数，在没有终端窗口的环境中测量生成和编码。它输出 ANSI 字节数和校验值，便于核对重复运行。`--metrics` 将逐帧计时写入新 JSONL 文件。窗口采样中的 PTY 写入时间来自交互运行。

```sh
python3 scripts/perf/terminal-games/flythrough.py --headless --scene station \
  --cols 160 --rows 50 --redraw full --frames 480 --metrics /tmp/rterm-station.jsonl
```

## macOS 真窗口测试

对同一个应用包运行四组负载。可分别传入原生和 WebKit 应用包做对比。使用 macOS 屏幕录制权限，采样来自 ScreenCaptureKit。

```sh
python3 scripts/perf/terminal-games/run.py --app /path/to/R-Term.app \
  --suite flythrough --flythrough-fps 120 --capture-hz 240 --capture-source display \
  --rounds 1 --seconds 8
```

用 `--flythrough-mode station-full` 选择单组，也可重复选用 `station-delta`、`circuit-full`、`circuit-delta`。使用 `--flythrough-color 256` 比较 256 色路径。可加 `--require-120fps` 或 `--max-visible-p95-ms` 设置验收门槛，门槛未达到时仍保留报告并返回状态 2。

如果 ScreenCaptureKit 中断采样，可改用 `--capture-hz 120 --capture-scale logical`。跨版本或渲染后端对比时，报告会记录应用包校验值、网格尺寸和采样配置。

报告包含各轮截图、PTY 吞吐、源端跳过的时隙、场景生成、ANSI 编码和 PTY 写入 P95，以及窗口实际可见更新率和更新间隔 P95。源端写入统计包含内层 PTY 背压。上面使用显示流，只采集指定窗口所在的区域及其内容。需要逐帧确认序号时可配合使用现有的 `--suite sequence` 场景。
