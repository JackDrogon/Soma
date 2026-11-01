# 冻结 Soma 基线差分工具

这些入口对照显式提供的冻结 baseline 与 candidate，保留迁移前工具的案例、生成器、
比较字段和归一化规则。基线是 **Rust 构建的冻结 Soma**，不是固定 C tmux；用途是守护后续重构不改变行为，
与固定 C 的兼容性由上游回归（`tests/upstream/`）单独验证。当前基线是上游同步到 `95c1c3d7` 后的源码快照
`_ref/tmp/p3-w1-base/` 加用户授权的两项输出修复（2026-10-15 SGR58 下划线色、2026-10-23 OSC 8 边框超链接）构建，
保存于 `_ref/baseline/sync-95c1c3d7-sgr58-osc8/tmux`
（SHA-256 `4694f4baf06cad2e8469c6f502fb5a533858a4a3ca4c8c5b27f6d9cf5f2b1d00`）；构建来源与产品补丁见该目录的
`README.md`、`product.patch`。只含 SGR58 修复的上一版基线 `_ref/baseline/sync-95c1c3d7-sgr58/tmux`
（SHA-256 `db3da5a9…`）保持不变、仅用于追溯。2026-10-13 同步验收时的旧基线 `_ref/baseline/sync-95c1c3d7/tmux`
（SHA-256 `7dda042f5841eebec436919e37e441cc9d3d9be041ad6ec4314f46d48df60a0a`）保持不变、仅用于追溯；原惯用化前基线
`_ref/baseline/pre-idiom/tmux`（SHA-256 `b70634f8…`）仍保留，但 popup 改浮动 pane、damage rectangles、默认按键
绑定等上游改动使它与现行行为按设计不同，只用于追溯。
测试源码留在本目录，只有每次运行的产物写入 `_ref/tmp/`。通过不表示完整 tmux 兼容性。

同步验收时还用目标 C 二进制（经一个设置库路径后 `exec` 的 wrapper 作为 baseline，harness 不需要改动）做过一次性
对照：format、cmd、smoke、list-order、preview-format 全部 SAME，screenwriter-golden 11/11 SAME，terminal-diff quick
149/150；唯一不一致是固定 C 在 `SGR 58;5;N`（下划线色）写入后 resize + copy-mode 时在状态行多输出一个残留的
下划线色序列，用旧 C 对照同步前的 Soma 也有同样差异，属于下文已描述的 C 端 `tty_colours_us()` 状态脱节。
这是修复前的历史观察；Soma 现已显式跟踪 palette/RGB us，复位与行合批也纳入 us，授权边界见 `DIFF.md`。

## 统一 CLI 与结果

七个工具都接受：

| 参数 | 规则 |
| --- | --- |
| `--binary PATH` | candidate；默认 `<repo>/target/debug/tmux`，也可指定冻结候选副本 |
| `--baseline PATH` | **必填**，没有默认；必须是可执行普通文件 |
| `--run-root ABS_PATH` | 可选；必须是绝对路径，位于 `<repo>/_ref/tmp/` 下且尚不存在，父目录须已存在 |

未指定 run root 时，新建 `<repo>/_ref/tmp/soma-diff-<tool>-XXXXXXXX`；不复用历史目录。
Python 入口用 `python3`，shell 入口用 `bash`，例如：

```bash
timeout 235 python3 tests/diff/terminal-diff.py \
  --binary "$PWD/target/debug/tmux" --baseline "$PWD/_ref/baseline/sync-95c1c3d7-sgr58-osc8/tmux"
timeout 215 bash tests/diff/cmd-compare.sh \
  --binary "$PWD/target/debug/tmux" --baseline "$PWD/_ref/baseline/sync-95c1c3d7-sgr58-osc8/tmux" --group all
```

公开调用的最后一行 stdout 固定为：

```text
RESULT SAME|DIFF|UNSTABLE|ERROR <tool> <short detail> run_root=<path>
```

| 退出码 | 含义 |
| --- | --- |
| 0 / `SAME` | 已完成的比较没有行为差异 |
| 1 / `DIFF` | 有行为差异，证据保存在 run root |
| 2 / `ERROR` | 参数、路径、依赖、sandbox、超时或观察过程出错；不是一致 |
| 3 / `UNSTABLE` | `screenwriter-golden` 的 baseline 自比不一致，不能裁定 candidate |

参数错误在创建目录前发生时，`run_root` 为 `-` 或请求的无效路径。`--help` 只显示用法。
`--inner` 和 shell worker 是内部重入入口，不是供宿主执行 tmux 的替代路径。

## 前提、隔离与时间上限

- Linux，Python 3、`/usr/bin/bwrap`、`/usr/bin/timeout`、`/usr/bin/prlimit`、基本 shell 工具，
  以及相应 `screen`、`xterm`、`tmux-256color`、`xterm-256color` terminfo 可用。
- 所有 server 和 client 都在 bwrap 内：`--unshare-all --die-with-parent --new-session --ro-bind / /`、
  私有 `/tmp`、`--clearenv`，本次目录绑定到 `/tmp/work`。
  `HOME=/tmp/work/home`、`TMPDIR=/tmp/work/tmp`、`TMUX_TMPDIR=/tmp/work/sockets`；
  `PATH=/bin:/usr/bin`、`LC_CTYPE=C.UTF-8`，不继承宿主 `TMUX` 或库路径。
- shell 工具直接复用 `../lib/sandbox.sh` 的四个 helper；Python 的 `diff_common.py` 用同一
  `sandbox_build_bwrap` 构造命令，并实现相同的 run-root 校验。
  各工具保留原场景的固定 `TERM`、`LC_ALL`、`TZ` 等设置：terminal/format 为 `tmux-256color`，
  golden 为 `xterm-256color`，smoke/list-order 为 `xterm`，cmd/preview 为 `screen`。
- 两边、各组或各 seed 使用独立工作目录与显式 `-S` socket；只清理自己创建的 server，
  绝不连接默认 socket。sandbox 失败不回退到宿主。
- Python 工具运行前复制两边 binary 并记录 SHA-256，防止并发重链接中途替换；成功时按原规则
  清理 terminal/format 副本，golden 保留副本和采集。shell 工具使用给定的 binary，集成调用方
  应提供已冻结的副本。stdout/stderr、trace、差异和退出记录均保存在 run root。
- shell 整体上限：smoke/list-order 90 秒、preview 100 秒、cmd 210 秒，终止后最多 2 秒强杀宽限。
  每边原有或新增的 sandbox 上限分别为 40、40、45、90 秒。Python 上限见各工具选项；
  外层运行也应明确 `timeout`，不超过 240 秒。

## terminal-diff.py：终端核心与渲染

为 `screen_write`、`grid_view`、`grid`、`screen`、`tty`、`tty_draw`、`screen_redraw`、
popup/menu/status 偏移等改写提供差分门禁。每个 seed 决定输入流、布局、client 尺寸与命令，
两边同时回放；外层观察 server **始终用 baseline**，使 candidate 的渲染通过固定观察者采集。

| 额外参数 | 默认 | 说明 |
| --- | --- | --- |
| `--seeds N` / `--start-seed S` | 400 / 0 | 用例数与首个 seed；quick 默认 150 |
| `--jobs J` | 32 | 每个用例占两个 worker |
| `--quick` | 关 | 150 seeds，60 秒启动预算 |
| `--no-render` | 关 | 只比较 server 状态，不挂接 client |
| `--budget S` | 180；quick 60 | 到期不再启动新用例；skipped 不算通过 |
| `--deadline S` | 220 | sandbox 墙钟预算，宿主另给 10 秒强杀；范围 5–220 |
| `--minimize-budget S` / `--minimize-max N` | 30 / 2 | 最小化预算与最多处理的不一致数 |
| `--replay FILE` | 无 | 回放原始或最小化 `case.json` |
| `--save-all` | 关 | 连一致用例也保存到 `cases/<seed>/` |
| `--keep-work` | 关 | 保留每个 seed 的 FIFO/socket 工作目录 |

每个用例包含 8–16 个 feed 块，约 35% 的块后插入 server 命令与 checkpoint；其余每四块
采一次。窗口包括 1×1、7×2；history-limit、内层尺寸与 client 尺寸均由 seed 决定。

- 字节 token：ASCII、多行、宽 CJK、emoji（ZWJ/国旗/肤色）、组合字符、非法 UTF-8 片段、C0、
  `ESC D/E/M/H`、字符集切换；光标与滚动区、边距、编辑、tab、保存恢复、DECOM/DECAWM/IRM 等
  模式、47/1047/1049 备用屏、DECALN、RIS、SGR 属性及 16/256/RGB 色、下划线样式/颜色、OSC 8。
  参数覆盖缺省、0、1、尺寸边界、65535/65536、2^31/2^32 邻域和 99999999999，以及倒置/越界区域。
- 命令：极小窗口后恢复、放大/缩小、`resize-window -A/-a`，pane resize/zoom/split/kill，
  clear-history、copy-mode 与 18 个移动/选区命令，popup/menu 的负/极大坐标、符号/format 坐标、
  百分比/极端大小与多种边框、overlay 关闭、status 行数/位置及 pane-border-status。
- 状态采集：`capture-pane -epJ/-epN/-epM`、备用屏 `-epaq`，光标、滚动区、history、备用屏保存的
  光标、尺寸/位置、cursor/insert/wrap/origin flags、pane mode、copy 光标/滚动/选区、zoom、
  window 尺寸与 pane 布局；命令退出码/stdout/stderr 也参与比较。
- 渲染采集：外层 `capture-pane -ep`、光标与可见性，内层 client 的尺寸、window_bigger、偏移、
  termtype/termfeatures。只归一化工作目录、binary 路径、`/dev/pts/N`，不改屏幕内容。

### 同步、抖动与最小化

pane 以 `stty raw -echo; exec cat <>FIFO` 接收输入。每个 token 后追加 OSC 2 标记，轮询
`pane_title` 确认解析完成；token 之间不插 CAN，UTF-8 片段由下一标记的 ESC 结束。
隐藏窗口的独立 pane 发送 DCS passthrough OSC 2 标记，以避免 copy-mode 吞掉标记；外层连续两次
标记后的捕获一致才算静止。被 client 丢弃的标记在 0.5 秒后换新标记，仍受截止时间约束。
popup 命令先发 `wait-for -S`，确认 overlay 已安装才继续；显示失败的退出码/错误仍比较。

每个 checkpoint 同时保留静止后的增量渲染与 `refresh-client` 后的完整重绘。状态严格比较；
**只有渲染不同**时原样重跑最多两次，任一次一致就列为 `render-flaky`、保留首轮证据但不计
mismatch。两次均不同才计 mismatch；不新增基线抖动过滤。
固定 tmux 的 tty 属性/超链接状态与实际终端可能脱节：`tty_hyperlink()` 在无 hyperlinks 上下文
只改状态不输出，`tty_colours_us()` 的调色板下划线色输出不记录状态。Soma 已按授权修复两者（2026-10-15 跟踪 us，
复位、行合批与空白 erase 边界检查 us；2026-10-23 无 hyperlinks 上下文时关闭已打开的链接，边框与窗口外填充不再
并入前一格的超链接），现行冻结基线包含同样两项修复，边界见 `DIFF.md`。折行仍取决于之前 tty 光标是否停在右边缘，因此稳定输入
仍可能有时序相关渲染差异；不能用完整重绘替换增量比较来掩盖它。

`failures/<seed>/` 保存 `case.json`、转义 `stream.txt`、`stream.hex`、双方文本、`diff.txt` 和复现
命令。前两个失败在 `min/` 依次截断到首处差异、ddmin 删步骤/删 token、缩 CSI 参数到 0/1/2。
最小化前整例重跑不复现记为 `FLAKY`，**仍计不一致**。两边同样出错写入 `errors/<seed>/`；
`run.log` 记录阶段、seed、binary、耗时与 server 存活状态，`summary.json` 汇总结果。
`stream.*` 不含 token 间的同步标记，精确复现应使用 `--replay`。

限制：比较观察者模拟后的屏幕而非原始 client 字节；不比较 `client_discarded`，不刻意拆分完整
转义 token。鼠标、更多状态栏格式、多 client、detach/reattach、真实 resize signal 不在范围内。
baseline 同时充当观察者，baseline 崩溃/卡住也不算一致；最小化受数量与时间预算限制。

## format-diff.py 与 format_corpus.py：原始格式展开

固定 corpus 79 例加默认 2400 个按序号独立定种的组合，共 **2479 例**。
`--generated N` 调整组合数（默认 2400），`--jobs J` 默认 16，`--deadline S` 默认 115 秒
（5–220），宿主另给 5 秒终止。比较每条命令 `[退出码, stdout, stderr]` 的**原始字节**：
不解码、不删行尾、不归一化。

固定例覆盖 `b d e f l m n p q r s t w C E I N R S T U W X x = / ! < > && || == != <= >=`、
条件/嵌套/转义、`S:/W:/P:/L:` 循环、三种 list 的 `-F`、固定 epoch 的 `t/f`、`T` 与 `#()`。
组合例交叉宽度、补齐/截断、正则替换、模糊匹配、整数/浮点运算、比较、循环与缺省变量，
包含大/负/百分号宽度、CJK、畸形或未闭合表达式与非法 UTF-8。

每个 worker 两边各有新 server：`main` 两个窗口（首窗口两个 pane）、`aux` 一个窗口，80×24，
`exec cat` 保活，关闭自动改名与状态刷新，固定全局输入选项、`TZ=UTC`、`-f /dev/null`。
不使用 PID/socket/TTY/当前时间等动态字段，不比较包含大量动态值的 `display-message -a`。
`config.json` 记录冻结副本哈希；`run.log`、`summary.json` 与 `mismatches.json` 保存阶段、数量、
格式十六进制及双方 `[exit, stdout_hex, stderr_hex]`。失败保留 `bin/`，成功删除副本。

`#()` 只覆盖固定 `printf` 的首次异步展开，不覆盖 job 完成后的缓存；没有真实 attach client，
`L:`/`I:` 只覆盖无 client 分支，不替代交互回归。

## screenwriter-golden.py：原始 TTY 与 pane 回复

真实 PTY，固定 `xterm-256color` terminfo（记录文件哈希）、20×5、status off、automatic-rename off。
关闭自动改名是因为：pane 第一次输出时 shell 已 `exec cat`，窗口会改名为 `cat`；改名带来一次只有光标隐藏/显示的空
status/border redraw（18 字节），而改名受 500 ms 检查间隔约束、redraw 要等下一轮事件循环，主机负载决定它落在采集窗口内
还是之后。固定 C 与 Soma 都如此（2026-10-22 在喂入前延迟 0.6 s 可两边稳定复现 30 字节），不是产品差异；证据见
`_ref/progress/screenwriter-flake/`。
11 个场景覆盖回复顺序、sync query/分块/备用屏顺序、备用屏分块、OSC 4 重绘、备用屏与滚动条、
滚动条滚屏、颜色/主题查询、OSC 52 及 copy-mode 下 OSC 52。采集前要求 300 ms 安静，观察窗口
最多 5 秒；只丢弃 attach 初始绘制，不归一化被比较的 TTY bytes 或 pane replies。

先对**所有**场景各跑三次 baseline 自比，再执行 candidate；任一自比不同打印
`UNSTABLE <case>: baseline self-run differs`，退出 3。整体 sandbox 上限 120 秒。
每个 case/side 保存 `initial.bin`、`tty.bin`、`replies.bin` 与 FIFO；`config.json` 保存输入和
binary/terminfo 身份，`run.log` 保存完整 trace。

## smoke-compare.sh：固定命令序列

31 条命令覆盖新 session/window、split/layout、关联 session、hook、copy/choose/customize mode、
run-shell、wait-for、格式、swap/kill/rename 与 list/buffer 输出。保留原 runner 的有意空白分词，
并以 `-D` foreground server 保存 panic/backtrace。原 server runner 已内联到入口，两边各自
运行在私有 bwrap 中；保留原 trace 排除规则、前 6000 字节 server stderr 及 panic 判据。
每条 client 与 server 仍有原 10 秒限制，整体 90 秒。证据包括两边文本、`server.out/err`、
`runner.log` 与 `diff.txt`；不连接宿主 server。

创建 session/window/split 后，在后续 layout/resize/mode 操作前等待新 active pane 的 shell command
与自动窗口名均为 `sh`，且屏幕已出现 `$` prompt；关联 session 不创建 pane，因此不等待。
原因是冻结 baseline 的五次自比较已有窗口名 3/5、pane history 1/5 不一致，仅等 socket 就绪
不能确定 shell 初始输出与几何变化的顺序。同步最多轮询 50 次、间隔 50 ms，仍受原有时间上限约束，
失败返回 ERROR/2，原始状态保存于 `evidence/readiness.log`；比较命令、字段、归一化及错误输出均不变，
不重试到绿。第二个同步点仅在第 29 条 `list-windows -a` 前，以相同的有界轮询等待 `a:1` 的
`#{pane_in_mode}|#{window_name}` 为 `1|[tmux]`：第 25 条 `swap-window` 后该窗口仍处于 `options-mode`，
旧名称 `sh` 与 500 ms 自动改名间隔存在两份 binary 共有的采样竞态。此同步不改变被比较的命令、字段或归一化规则。

## cmd-compare.sh：命令目标与错误输出

额外参数 `--group NAME|all`，默认 `all`；可选 `targets`、`float`、`layout`、`spawn`、`session`、
`capture`。六组共 57 条命令，保留命令文本及空白分词（关闭 glob）。覆盖方向 pane target、
无效 target、浮动 pane 与 break/join、layout 切换及错误、spawn/send 命令、session group/attach
错误和 capture flags。比较每条命令的退出码、stdout、stderr，不抹掉预期错误。

每组两边分别用 foreground server 与私有 socket；每条 client 上限 10 秒，每边 90 秒、全组
整体 210 秒。`<group>/<side>/evidence/<index>.{command,stdout,stderr,exit}` 保存逐条证据；
同时保留 server 与 runner stdout/stderr。环境错误优先于差异，all 模式仍遍历所有组。

`spawn` 组最后一条 `list-windows` 输出自动窗口名，而自动改名取 pane 前台进程名：shell 尚未 exec
时该进程就是 server 二进制本身，采样过早会读到 `tmux` 而不是 `sh`，冻结 baseline 自比也会出现
（2026-10-09 三次自比两次不一致）。因此第 11 条命令前以同一 `list-windows -a -F
'#{window_name}|#{pane_current_command}'` 有界轮询（最多 50 次、间隔 50 ms），等到每个 pane 的
当前命令为 `sh`、自动窗口名追上（`sh|sh`、`w1|sh`）再执行；超时返回 ERROR/2，轮询记录在
`evidence/readiness.log`。被比较的命令、字段与归一化规则不变，与 smoke-compare 的同步同一口径。

## preview-format.sh：渲染预览

100×40 的内外两层 server，实际 attach client。覆盖 choose-client 的 client-info 预览，
以及 customize-mode 的 `@x` option-value format 展开。保留原 marker 等待、按键、捕获及
归一化：仅 client 的 PTY/PID/时间/年龄/字节计数替换为占位符，SGR 原样比较；option-value
不归一化。两种 raw/txt 与各自 `.diff`、side trace/stderr 留在 run root。
每个 client 3 秒、每边 45 秒、整体 100 秒；不会因为没有捕获到预览就报一致。

## list-order.sh：排序输出矩阵

保留三个 session、window/pane 尺寸变化、三种 buffer、prefix/root 自定义 keys 的输入。
`list-keys` 的四种排序 × 正反序 × 默认/prefix/root/copy-mode table 共 32 份输出；
sessions/windows/panes/buffers/clients 的六种排序 × 正反序共 60 份，共 **92 份**。
逐文件原始比较（stdout/stderr 合并，包含不支持的排序产生的错误），不新增归一化。

从原比较脚本复制后仅增加统一 CLI、bwrap、trace、真正的差异退出码与整体上限。
两边独立 sandbox，client 上限 10 秒、每边 40 秒、整体 90 秒；`base/`、`cur/` 保留原始输出，
`evidence/*.diff` 保存差异。临时来源脚本仍保留，不清理它的目录。

## 合并保留的历史自测证据

以下是旧文档中的历史观察，不代替对当前 binary 的验收，也不是本工具的内建 mutation 模式：

- 2026-09-26 terminal baseline 自比两次 400/400（约 120 秒），quick 150/150（约 46 秒），
  quick/no-render 约 29 秒。早期只按块同步约 1/200 自比不一致，是改为逐 token 同步的原因。
  独立临时副本变异：`grid_view_clear` 少清一列检出 114/150；`tty_cursor` 少一列检出 150/150、
  最小化到空流。另暴露了当时 candidate 的 popup `-x R` 崩溃，未掩盖为渲染抖动。
- 2026-09-27 seed 336 原同步 20 次有 4 次渲染不同，额外 50 ms/第三标记仍不同；逐 token
  完整同步 10/10 一致但单例变为约 13.5 秒。每 feed 强制刷新虽 40/40 一致，却会丢掉增量
  渲染覆盖，因此未保留。两份渲染方案 seed 336/511 完整重绘及状态 24/24 一致、增量两次
  不同；默认 baseline 自比 400/400（138.1 秒），当时 candidate 的 seed 400–799 400/400
  （137.1 秒）。seed 1156 自比五次中三次渲染不同，促使渲染重跑窗口保留两次。
- format 默认档 baseline 自比两次 2479/2479（约 3.57/3.58 秒），当时 candidate 2479/2479；
  关闭字节码写入后的复验约 3.07/3.04 秒。独立临时副本把 `=5` 左截断改为四列，检出
  112/2479 不一致（包括固定 `#{=5:@s}`），其余 2367 匹配。实验没有修改产品源码。

七个入口没有独立的 `--mutation`/`--self-check` 参数；golden 正常运行本身包含三次基线稳定性
自检。没有内建负控的入口，应在验收报告明确写“no negative control”，不能把历史变异当成本次运行。
