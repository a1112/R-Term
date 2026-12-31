# R-Term 原生 Windows 窗口验证

本轮基于 `origin/main` 的 `09cb2381` 和同日的[终端性能优化](2026-12-12-windows-native.md)。本文记录新版窗口的实测结果。旧报告中的 828 × 587 尺寸、旧包校验值和底栏入口属于先前构建。

## 窗口与输入

- 默认标题栏占 40 个逻辑像素。单个活动标签最长 240 个逻辑像素。标签、加号、下拉菜单、窗口控制键共用一行。全屏时释放标题栏高度。
- 单窗口和分屏都保留全部终端行。分屏用 2 个逻辑像素的连续分隔线，保留一格宽的拖动区域。右侧滚动条在滚动或指针进入时显现。
- 新建标签、切换、关闭和拖动按实际标签身份处理。新标签在子进程输出前清空旧画面。Ctrl+C 有选区时复制，无选区时送入程序。鼠标上报和自定义绑定优先。
- 查找框显示匹配数、匹配模式、前后项与关闭按钮。活动结果位于右上方时，查找框移到底部。Ctrl+Shift+J 打开单行命令编辑器。
- 首次恢复会话时，只迁移比例为 100% 且尺寸恰好为 828 × 587 的旧默认窗口。保留原位置与自定义尺寸。用户显式配置标签栏布局时继续走兼容布局。

## 真实 ConPTY 与 GPU 呈现

本机为 Windows x64，显卡为 NVIDIA GeForce RTX 5060 Ti，使用 Vulkan。调试版通过 `RTERM_TEST_WINDOW_SCALE_FACTOR` 指定缩放比例，分别创建真实窗口并运行多语言 ConPTY 子进程。每组都核验了 PTY 输出、终端解析和 GPU 文字呈现标记。此项模拟缩放比例，未物理拖动窗口跨显示器。

| 缩放 | GPU 表面尺寸 | 呈现帧数 |
| --- | --- | ---: |
| 100% | 1113 × 626 | 10 |
| 125% | 1361 × 790 | 10 |
| 150% | 1730 × 954 | 10 |
| 200% | 2226 × 1252 | 10 |

在安装后的桌面入口上清除测试环境变量，跳过个人配置，令子进程启动时和 210 毫秒后调用 `os.get_terminal_size()`。两个时间点读取的网格均与预期一致。

| 配置 | 子进程读取的列 × 行 | 窗口像素 | GPU 呈现 |
| --- | --- | --- | ---: |
| 默认 | 120 × 30 | 1113 × 626 | 45 帧 |
| `initial_cols=98` 与 `initial_rows=26` | 98 × 26 | 915 × 550 | 45 帧 |

上述测试的兼容路径整帧上传、GPU 设备丢失、未捕获 GPU 错误、退出时运行时存活线程均为 0。45 帧短测用于检查呈现路径和网格，不代表持续帧率。

## 画面回归

在仓库根目录的 PowerShell 中可复现回读结果。测试使用固定终端输入、实际字体目录、GPU 文字准备和窗口绘图路径。生成的 PNG 不含 Windows 合成器提供的阴影或系统贴靠面板。

```powershell
$env:RTERM_WINDOWS_FRAME_OUTPUT = Join-Path $env:TEMP 'rterm-window-frames'
New-Item -ItemType Directory -Force -Path $env:RTERM_WINDOWS_FRAME_OUTPUT | Out-Null
cargo test --locked -p rterm-app --features windows-desktop --bin rterm windows_native_frame -- --test-threads=1
```

- `single.png` 与 `selection.png` 检查弱化文字和选区空格。线性 UNORM 输出避免再次转换 sRGB 字节。默认灰度 204 的半亮文字，测试断言在 92 至 104 之间。
- `menu.png`、`find.png`、`confirm.png` 展示菜单、查找和关闭确认。
- `tabs.png`、`split.png`、`editor.png`、`zoom.png` 覆盖跨标签、分屏、命令编辑和字号缩放。
- `compact.png` 展示宽度 480 像素、7 个标签的溢出处理。`hidpi.png` 展示 125% 下的中文标题与正文。
- CPU 与 GPU 的标题栏逐通道误差不超过 1。最大化按钮的 Win32 命中范围与实际绘制矩形按四档 DPI 验证。系统贴靠面板是否弹出、实体输入法候选窗位置仍需桌面交互验证。

## 发布包

`R-Term-windows-x64-unsigned.zip` 为未签名的本地版，未启用可选 SSH 功能。SHA-256 为 `b953182b8f275556fd54c217cc6d976a5af35b19b253a359c362b99560d0bae9`。

解压校验了 15 个载荷文件、清单、SHA256SUMS 和两个可执行文件的图标、版本资源与子系统。桌面入口 `R-Term.exe` 使用 Windows GUI 子系统，命令行入口 `rterm.exe` 使用控制台子系统。两者均通过仓库 `package-smoke.ps1` 和独立的多语言十帧测试。20 次 `cmd.exe` 短命令均读到各自的输出并正常退出，中位耗时 141 毫秒。

本地验证日志在 `D:\Build\R-Term\window`。其中 `package-verify.log`、`smoke.log`、`grid-test.log`、`dpi-final.log` 和 `last-frames.log` 分别记录包内容、发布冒烟、实际控制台尺寸、缩放和回读测试。

## 测试范围

| 范围 | 通过 | 按设置忽略 | 结果来源 |
| --- | ---: | ---: | --- |
| 应用单元测试 | 3,986 | 4 | `default-final.log` |
| 功能边界、本地 PTY、包契约、测试清单 | 18 | 0 | `default-final.log` |
| 终端、原生平台、GPU 渲染 | 605 | 0 | `core-tests.log` |
| 原生窗口端到端 | 15 | 6 | `e2e.log` 的 `native_window_e2e` 部分 |
| 合计 | 4,624 | 10 | 重复运行的测试只计一次 |

并行编译和测试期间，部分 PowerShell 子进程启动或清理超过时限。旧的 `e2e.log` 同时包含两项本地 PTY 失败，串行重跑结果见 `default-final.log`。查询单个后代进程是否退出时改用原生进程快照，并在同一份快照里核实调用者存在。保留了原有的进程树清理、子进程计时和超时断言。

额外使用 `windows-desktop` 特性复查 GPU 启停测试。该组第一次复查有 21 项通过、1 项超时、1 项仅由父进程启动的子测试被忽略。发生超时时，InstanceSurface 子进程用时 5.17 秒，外层含 PowerShell 共 20.46 秒。随后仅重跑该失败项，8 个阶段均通过，耗时 125.90 秒。结果分别见 `desktop-stage-final.log` 与 `desktop-owner-final.log`，外层启动时间仍有波动。

仓库结构检查覆盖 170 个 Rust 文件，未发现违规。`git diff --check` 通过。Clippy 检查的应用、原生窗口和 GPU 渲染目标没有新增警告。依赖模块 `rterm-domain` 与 `rterm-runtime` 仍有 3 条既有提示。
