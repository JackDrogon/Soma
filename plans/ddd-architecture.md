# Soma：按 DDD 重组 `src/` 的领域划分与架构

> **状态：已完成（2026-10-20 P4 验收，P0–P4 全部通过；证据见 `_ref/progress/ddd-architecture/README.md`）。** 2026-10-08 批准执行。 2026-10-03 起草，2026-10-08 用户拍板第 10 节全部待决事项并指示开工
> （“开始 @plans/ddd-architecture-draft.md”）。Rust 惯用化（[计划](rust-idiom-migration.md)）已于 2026-10-03 完成，
> 本计划是其后的阶段。当前位置：P0、P1、S（结构与可读性，§8）均已通过验收（2026-10-09）；P2 拆聚合的五份设计已
> 完成并经用户确认（2026-10-09，§8 P2），正在按 `ModelRegistry` → `Window`（含 `Grid`）→ `Client` → `Pane` 实施。
> 阶段进度与证据只记在 `_ref/progress/ddd-architecture/`。

## TL;DR

`src/` 乱的根因不是文件放错，而是**依赖方向反了**：组合根 `app` 本应只依赖别人、谁也不依赖它，现在每个领域都依赖它
（`app::core` 被引用 166 处、`app::server_client` 125 处、`app::server_actions` 83 处）。三个结构性原因：

1. 根状态 `CoreState` 是上帝对象：42 个字段装着全部上下文的状态，`&CoreState` 在 `src/` 出现 716 处（起草时 703）。
2. `ServerActions` 是万能应用服务：48 个函数混着会话模型用例、client 操作与重绘失效，`ServerActions::new` 被调用
   229 次（起草时 197）。
3. 聚合过大且跨上下文：`Pane` 67 字段、`Client` 66、`Window` 43、`ModelRegistry` 22，各自装着其他上下文的状态；
   为在拆文件后读私有字段，用了 65 处 `#[path]` 把平级文件挂成子模块。

目标：按 tmux 的领域语言划分上下文，顶层 19 个目录：组合根 `app`、8 个应用/表现上下文、4 个领域上下文（含新增的
`buffer`）、4 个基础设施上下文、共享内核 `kernel` 与纯文本工具 `text`；只允许向下依赖。聚合根及其完整实现同处一个模块，大聚合按上下文
拆成组件实体（Pane 的进程与 I/O 状态移到 `process`），`CoreState` 只做组装；函数能落到类型上的都是方法，跨聚合规则
做成所属上下文的服务视图。分四段推进：P0 守护规则 → P1 只搬家（不改签名）→ P2 拆聚合 → P3 反转依赖（含 `IoContext`
整体下沉 `runtime`），每段以 `just verify --full` 与新增的 `layer-deps` 棘轮规则验收；之后 P4 按上下文拆 crate。
P1 与 P2 之间插入 S：按概念拆合文件、过程式函数归位、保算法地简化过长过深的函数（用户 2026-10-09 授权，§1）。

## 1. 前提与约束

- **用户可见行为不变。** 本阶段是纯结构重组：CLI、命令、选项、格式、按键、输出、错误、退出码、control mode、
  终端字节流都保持固定 tmux 基线语义；`DIFF.md` 不因本计划新增条目。
- **既有决定继续有效**：根由 `Arc<CoreState>` 拥有（D11）；显式传 ctx，不用 `thread_local!`；不新增 `RefCell`
  解决重入（P2 把既有 `registry` 借用域按数据归属拆成各上下文的 cell、伴随表各有 cell，属于拆分既有借用域，不是
  用新 cell 放宽重入：同 store 的嵌套借用仍拒绝，用户 2026-10-09 确认）；非 POD 结构不公开字段；`#[cfg(test)]` 只加在 `mod` 上、`mod tests` 在文件末尾；不为测试打开类型；
  源码只用编辑工具修改；唯一例外是 P1 的机械搬家（用户 2026-10-08 决定）：由映射表驱动的脚本生成补丁，审阅后套用，
  编译报错、可见性与代码块搬移仍用编辑工具。搬家改写到的表达式位置绝对路径改为 `use` 导入加短名（用户 2026-10-08
  要求，细则见 `_ref/progress/ddd-architecture/p1-slices.md`）。P0–P3 期间维持单 crate；用户决定在 P3 之后按上下文拆 crate（P4，见 §8、§10.6），
  这取代惯用化计划里“默认不拆”的 D10。
- **结构与可读性（用户 2026-10-09 授权）**：“在这次ddd refactor的时候，有些文件内部本身领域划分或者有很多过程式函数，
  尽量进行文件的划分与合并，并且适度的在算法结果一致的情况，我允许你优化代码的可阅读性，现在的很多代码都有点过于复杂了”。
  据此本计划内允许：按 §6.3 拆分混有多个概念或一长串过程式函数的文件，合并同一概念的碎片文件；首参是同上下文类型的
  过程式函数收为该类型或服务视图的方法（根优先函数仍归 P3）；在**算法结果一致**（输出、错误、副作用与资源释放顺序、
  复杂度量级都不变）的前提下改写过长、过深的函数，标准同 `src/AGENTS.md`：改后更短，或同样短且更易读，做不到就不改。
  热路径（命令解析与打印、终端输入解析、screen write、grid、tty 输出、format 展开）上的改写须附配对计时（`docs/perf.md`），
  不得显著回退。已排入 P2/P3 重写的位置在对应波次一并处理，不先改一遍再被重写。拆 C 移植的大函数时保留原入口名，
  便于对照上游。
- **文档（用户 2026-10-09 要求）**：“在这个阶段同时对各种struct和function补充足够的doc”。S 期间生产代码的类型与函数补齐
  `///`：类型写它代表的领域概念、所有权或生命周期角色与不变量；函数写领域语义、前提、副作用（状态变更、通知、I/O）、
  返回错误或 `None` 的条件与顺序约束；移植自 tmux 的写明上游对应（如 “Port of `window_copy_cursor_down()`”）。字段、
  variant、常量只在名字和类型说不清时（单位、哨兵值、不变量）补。不复述名字或签名，不写计划编号，用英文；内容必须读
  代码得出，不猜。拆出的新文件加 `//!` 说明其概念。
- **验收入口**：`tests/verify.sh`（`just verify --full`，分段与 `--report` 见 `tests/README.md`）。差分基线
  `_ref/baseline/pre-idiom/tmux`。搬家类改动以“full 全部 PASS + 差分全部 SAME”为准。
- **与其他计划的关系**：Rust 惯用化计划已完成 F1–F4，本计划在其终态上进行；
  [Tokio native 架构](tokio-native-architecture.md) 的角色循环与 `IoContext` 设计是本计划“组合根/基础设施”边界的输入，
  两者冲突时先停下对齐，不在本计划里改执行模型。

## 2. 现状诊断（基点 `b12-final-green`，快照 sha256 `00de87f2…`）

数字出自 `_ref/progress/ddd-architecture/script/` 的启发式脚本，原始输出在同目录 `evidence/`（`_ref/` 不入库，
复现命令见 §11）。脚本用于定位与计数，不作为“为 0”的证明。

**2026-10-08 在 HEAD `812cfe3` 复跑**（`evidence/head-812cfe3/`）：结构问题不变，规模小幅变化。下文表格保留起草基点的
数字，开工以复跑数字为准：

| 指标 | 起草基点 | `812cfe3` | 主要原因 |
|---|---:|---:|---|
| `&CoreState` 出现次数 | 703 | 716 | — |
| `ServerActions::new` 调用 | 197 | 229 | — |
| `#[path]` | 65 | 65 | — |
| command LOC / 文件 | 21625 / 71 | 23207 / 76 | 手写递归下降解析器拆到 `command/parser/` |
| 根目录 LOC / 文件 | 36 / 3 | 1847 / 4 | 新增 `src/error.rs`（各上下文共用的错误类型，源码规则已定为共享内核与未来最底层 crate） |
| 依赖矩阵 | — | 各格变化 ≤ 7 | `app` 仍被全部领域反向依赖 |

### 2.1 规模

生产 LOC（不含空行、注释与 `mod tests`），“根优先”指首参为 `&CoreState` 的自由函数：

| 目录 | LOC | 文件 | 自由函数 | 根优先自由函数 | 持 `&CoreState` 的视图结构体 |
|---|---:|---:|---:|---:|---:|
| ui | 32531 | 58 | 380 | 39 | 9 |
| terminal | 29766 | 71 | 233 | 20 | 9 |
| command | 21625 | 71 | 225 | 17 | 5 |
| mux | 19280 | 54 | 78 | 20 | 9 |
| app | 16073 | 37 | 132 | 20 | 11 |
| format | 9141 | 29 | 314 | 12 | 1 |
| config | 8663 | 13 | 28 | 9 | 1 |
| process | 4960 | 6 | 39 | 0 | 0 |
| runtime | 4484 | 15 | 14 | 0 | 0 |
| events | 3100 | 6 | 13 | 2 | 5 |
| control | 2827 | 12 | 17 | 7 | 6 |
| platform | 2162 | 16 | 52 | 0 | 0 |
| ipc | 937 | 5 | 10 | 0 | 0 |
| environment | 187 | 1 | 1 | 0 | 0 |

`&CoreState` 出现位置：ui 206、command 100、terminal 98、mux 87、app 74、events 52、config 50、format 17、control 12、
process 5、environment 1。

### 2.2 依赖矩阵

`crate::<列>` 在 `<行>` 目录生产代码中的引用次数：

| 行 \ 列 | app | command | config | control | env | events | format | ipc | mux | platform | process | runtime | terminal | ui |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| app | · | 30 | 25 | 6 | 3 | 13 | 5 | 14 | 56 | 32 | 17 | 65 | 56 | 23 |
| command | 156 | · | 40 | 2 | 4 | 21 | 44 | · | 101 | 42 | 9 | 13 | 28 | 40 |
| config | 25 | 15 | · | · | · | 1 | 3 | · | 5 | 13 | · | · | 16 | 2 |
| control | 27 | 3 | · | · | · | 6 | 1 | · | 23 | 5 | · | 10 | · | · |
| environment | 3 | · | 2 | · | · | · | · | · | 1 | 2 | · | · | · | · |
| events | 13 | 9 | 3 | · | · | · | 9 | · | 6 | 9 | · | 1 | · | · |
| format | 25 | 6 | 3 | · | 1 | · | · | · | 16 | 13 | 2 | 2 | 24 | 5 |
| ipc | 1 | 1 | · | · | · | · | · | · | · | 1 | · | 7 | · | · |
| mux | 71 | 22 | 19 | · | 3 | 11 | 5 | · | · | 21 | 3 | 23 | 20 | 18 |
| platform | · | · | · | · | · | · | · | · | · | · | · | · | · | · |
| process | 19 | 2 | 3 | · | 4 | · | · | 3 | 2 | 4 | · | 27 | · | · |
| runtime | 3 | · | · | · | · | · | · | 1 | 3 | · | 1 | · | · | · |
| terminal | 92 | 3 | 16 | · | · | 1 | 6 | · | 23 | 21 | · | 32 | · | 1 |
| ui | 97 | 42 | 51 | · | 2 | 7 | 45 | · | 85 | 22 | 4 | 6 | 128 | · |

只有 `platform` 不依赖任何内部模块。被外部用得最多的 app 子模块：`core` 166（terminal 46、command 40、ui 25、mux 19、
config 10、control 9、events 7、process 5、format 4、environment 1）、`server_client` 125、`server_actions` 83、
`log` 58、`driver` 43、`tmux` 20、`paste` 16、`file` 7、`endpoint` 5。terminal 子模块被用得最多的是 `screen` 46、
`utf8` 32、`grid` 32、`screen_write` 30、`tty` 28；mux 是 `window` 120、`model` 109、`resize` 20。

### 2.3 反向依赖落在哪些文件

| 方向 | 次数 | 主要文件与引用 |
|---|---:|---|
| terminal → app | 92 | `tty/tty.rs`（`CoreState`×8）；`tty_keys.rs`（`CoreState`、`paste_add_bytes`、`dispatch_client_tty_output`）；`input/mod.rs`（`paste_get_top`、`ClientTheme`、`dispatch_client_tty_output`）；`tty/mod.rs`（`CoreHandle`、`ClientFlags`）；`tty/native.rs`（`RoleDriver`、`IoContext`）；`tty/commands.rs`、`tty/viewport.rs`（`ClientFlags::REDRAW_*`）；`tty_term.rs`（`TermId`）；`colour.rs`；`screen_write/writer.rs`（`ServerActions::new`） |
| mux → app | 71 | `spawn.rs`（`ServerActions`、`IoContext`、`server_client_get_cwd`）；`window/mod.rs`（core/driver/endpoint/file/server_client、`clean_name`）；`session/sessions.rs`、`window/{modes,windows,dispatch}.rs`（`ServerActions::new`）；`alerts.rs`（`ClientFlags`、`dispatch_client_tty_output`）；`resize.rs`（`ServerSessions`、`ClientFlags`）；`layout.rs`、`layout_set.rs` |
| mux → ui | 18 | `window/mod.rs`（`MenuState`、`PromptCallbacks`、`PromptInput`、`window_copy`）；`window/prompt.rs`（`prompt_update_input`）；`alerts.rs`（`status_message_set`）；`session/selection.rs`（`sort`）；`spawn.rs`（`WindowBorder`）；`window/{mode_descriptor,modes,pane,panes}.rs`（`WindowPanesFlags`） |
| config → app | 25 | `key_bindings.rs`（`ClientView`、`KeyEvent`、`IoContext`、`ClientFlags::READ_ONLY`）；`cfg.rs`（`IoContext`、`ClientFlags::CONTROL`）；`options/{entry,owner,schema,store}.rs`（`CoreState`、`checkshell`） |
| terminal → mux | 23 | `screen_write/mod.rs`（`layout_fix_panes`、`window_visible`）；`input/mod.rs`（`Pane`、`PaneFlags`）；`input/c0.rs`（`Alerts`、`AlertFlags::BELL`）；`screen_write/tty_dispatch.rs`（`ClientKey`、`WindowKey`）；`tty/commands.rs`（`ModelRegistry`） |
| process → app | 19 | `proc.rs` 直接调 `client::client_dispatch`、`server_client::server_client_dispatch`；`job.rs`（`RoleDriver`、`IoContext`）；`mod.rs`（`shell_argv0_name`） |
| config → terminal | 16 | 选项值用 `Colour`、`Style`、`Utf8State`、`GRID_DEFAULT_CELL`、`ModeKeys`（共享值对象问题，见 §3.3） |
| events → app | 13 | `payload.rs`（`ClientView`）；其余为 `CoreState` 与日志 |

### 2.4 聚合越界（按字段归属）

| 聚合（字段数） | 本属该上下文 | 属于其他上下文的字段 |
|---|---|---|
| `Pane`（67 起草时；P2 设计实测 65，`mux/window/pane.rs`） | id、key、所属 window、几何（`sx/sy/xoff/yoff`）、flags、布局节点、选项、`active_point`、`pending_lifecycle` | 进程：`argv`、`shell`、`cwd`、`pid`、`tty`、`status`、`dead_time`、`wait_item`、`editor`、`cmd_*`、`pipe_pid`；I/O：`endpoint`、`offset`、`base_offset`、`pipe_endpoint`、`pipe_offset`、`resizes`、`ictx`、`output_generation`、`last_output_time`；仿真：`base`、`status_screen`、`palette`、`sync_dirty`；UI：`mode_order`、`mode_entries`、`prompt`、`prompt_data`、`prompt_cx`、`searchstr`、`searchregex`、`sb_*`、`scrollbar_*`、`border_gc*`、`active_border_gc*`、`cached_*`、`border_status_line`、`control_bg/fg`、`last_theme` |
| `Window`（43，`mux/window/state.rs`） | id、名字、时间、活动/上一个 pane、z 序、布局树、zoom、尺寸、flags、选项、winlinks；**P2 设计（2026-10-09）后也含** `scrollbar_mode/position`（布局占宽的 Copy 输入，`mux/window/types.rs` 的值对象）与 `redraw_scene_generation`（模型变更版本号，UI 只读取） | UI：`menu: MenuState`、`menu_last_px/py`、`inside_cell`、`outside_cell`（起草时还列了 `sb`、`sb_pos`、`redraw_scene_generation`，P2 设计裁定留 mux，见 `_ref/progress/ddd-architecture/evidence/p2/README.md` §4.5）；client：`latest: ClientKey`（typed 关系，保留） |
| `Client`（66，`app/server_client/client.rs`） | — | 连接：`peer`、`peer_uid/gid`、`pid`、`fd`、`identified`、`retval`、`exit_*`、`teardown_started`；终端：`term_*`、`ttyname`、`tty`、`written`、`discarded`；输入：`keys`、`paste`、`click_*`、`pan*`、`input_requests`；视图：`status`、`message_*`、`prompt`、`overlay*`、`redraw*`、`theme*`、`progress_bar`、`title`；control：`control_state`、`pause_age`；会话关系：`session`、`last_session`；环境：`environ`、`cwd`、`path`、`source_file_depth`、`clipboard_panes` |
| `ModelRegistry`（22，`mux/model.rs`） | sessions、groups、windows、panes、winlinks 及 ID/名字索引、ID 计数器 | `clients`、`client_order`（client）；`client_files`、`client_file_index`（client 文件）；`monitors`（events）；`run_shells`（command）；`format_jobs`、`format_job_index`（format） |
| `CoreState`（42，`app/core.rs`） | 组装与生命周期（handle、cleanup、shutdown、pending work、deadline 序号） | registry、三套全局选项、全局环境、按键表、cfg 状态、paste、事件注册表、hook monitor 清理、wait-for、prompt 历史、utf8 状态、超链接、样式超链接、tparm 变量、终端表、input contexts、format/job/file 待办队列、server 状态、client 角色 |

### 2.5 类型、impl 与函数放置问题

- **65 处 `#[path]`**：
  - `app/server_client/client.rs` → `appearance`、`client_keys`、`client_paste`、`commands`、`flags`、`identify`、
    `keys`、`lifecycle`、`messages`、`mouse`、`notifications`、`pane_maintenance`、`redraw`、`terminal_state`、`turn`、
    `types`（16）；
  - `terminal/tty/tty.rs` → `native`、`context`、`deadlines`、`code`、`lifecycle`、`output`、`requests`、`cursor`、
    `viewport`、`clip`、`commands`、`colours`、`defaults`、`attributes`（14），`tty/mod.rs` 以 `mod terminal` 挂 `tty.rs`；
  - `terminal/input/parser.rs` → `apc`、`c0`、`clipboard`、`colours`、`csi`、`dcs`、`esc`、`modes`、`osc`、`pane`、
    `reply`（11）；
  - 三层链：`ui/window_customize/{mod → item.rs → state.rs → commands,draw,editor,environment,keys,lifecycle,
    options,owner,presentation}`；`ui/mode_tree/{mod → state.rs → tree.rs → draw,help,items,keys,navigation,prompt,
    search}`；
  - 其他：`terminal/grid.rs` → `grid_view.rs`（`mod view`）；`app/file.rs` → `file/client_file.rs`（与默认路径相同，
    多余）；`app/file/client_file.rs` → `client_files.rs`；`mux/session/mod.rs` 以 `state`/`group_state` 挂
    `session.rs`/`session_group.rs`（为避开 `module_inception` 而改名）。
  - 读私有字段的程度（启发式计数）：`mode_tree/tree.rs` 95、`window_customize/options.rs` 37、`input/csi.rs` 47、
    `tty/commands.rs` 46、`tty/viewport.rs` 39、`tty/output.rs` 35、`identify.rs` 29、`appearance.rs` 26、
    `grid_view.rs` 21；为 0 的（`client_keys`、`flags`、`messages`、`notifications`、`pane_maintenance`、`types`、
    `tty/code.rs`、`tty/defaults.rs`、`window_customize/{owner,presentation}.rs`、`mode_tree/` 下 7 个）只是位置问题。
- **在别的上下文给类型写 inherent `impl`**（10 个文件 11 处，P0 的 `foreign-impl` 规则逐条列出；起草时误计为 8 处）：
  `impl CoreState` 在 `config/options/owner.rs`、
  `mux/window/{appearance,close,dispatch,respawn}.rs`；`impl IoContext`（定义于 `app/driver.rs`）在
  `terminal/tty/native.rs`、`mux/window/dispatch.rs`；`impl Pane` 在 `command/cmd.rs`；`impl Environment` 在
  `mux/spawn.rs`；`impl Cell` 在 `ui/window_border.rs`；`impl Rect` 在 `mux/window/geometry.rs`。
  同上下文内跨文件 impl：`CopyModeState` 6 个文件、`Session` 2（`mux/window/links.rs`）、`WinLink` 2
  （`mux/window/appearance.rs`）、`CmdList` 2（起草时为 `cmd_parse.rs`，现为 `command/parser/mod.rs`）、`Grid` 2、`PeerMessage` 2。
- **文档自标“临时”**：`app/server_client/notifications.rs` 与 `mux/window/notifications.rs`（→ events payload）、
  `mux/window/prompt.rs`（→ `ui/pane_prompt.rs`）、`terminal/screen_write/menu.rs`（→ `ui/menu.rs`）。
- **同名不同物**：`PromptEdit`（`mux/window/prompt.rs`、`ui/prompt.rs`）；`TerminalState`（`app/core.rs`、
  `runtime/flow.rs`）；`app/client.rs`（client **进程**角色）与 `app/server_client/client.rs`（server 侧 `Client`）。
- **杂物间与错层**：
  - `app/tmux.rs`：`main`/`parse_options`/`start` 之外还有 `get_shell`、`areshell`、`expand_path(s)`、`sig2name`、
    `getversion`、`clean_name`、`shell_argv0_name`、`checkshell`，被 mux、config、process 调用。
  - `terminal/` 装着两个上下文：终端**仿真**（input、grid、screen、screen_write）与 client 物理终端**适配**（`tty/`、
    `tty_*.rs`、`terminfo/`）。
  - mode 框架（`mux/window/mode_{context,descriptor,entry,id,state}.rs`、`modes.rs`）在 mux，但 `ModeCtx` 在 ui 用
    279 次、mux 24 次。
  - `app/endpoint.rs`（pane PTY、pipe-pane、control 描述符的原生 endpoint）是 I/O 基础设施；`app/log.rs` 被 13 个
    目录使用。
- **命名**：`command/cmd_*.rs` 61 个平铺；`ui/window_*.rs` 平铺与 `window_copy/`、`window_customize/`、`mode_tree/`
  目录并存；`terminal/tty_*.rs` 与 `tty/` 并存；`app/server_*.rs` 与 `server_client/` 并存；`session/session.rs`、
  `tty/tty.rs` 自名嵌套。
- **服务视图**（持 `&CoreState` 的结构体）已经有 61 个，模式成熟，可作为 P3 的落点：
  app 11（`ServerActions`、`ServerAcl`、`ServerSocket`、`OptionChanges`、`ClientView`、`ClientFiles`、`ClientRedraw`、
  `ClientAppearance`、`ClientTtyEvents`、`IoContext`、`InputParserLease`）、mux 9（`Sessions`、`SessionGroups`、`Windows`、
  `Panes`、`Modes`、`ModeCtx`、`PanePrompts`、`Alerts`、`WindowResizes`）、terminal 9、ui 9、control 6、command 5、
  events 5、config 1、format 1。

## 3. 目标架构

### 3.1 限界上下文与分层

| 层 | 上下文（目标顶层目录） | 职责 | 主要来源 |
|---|---|---|---|
| 组合根 | `app` | 进程入口、角色选择（client 进程/server 进程）、角色 driver、`CoreState` 组装 | `app/{tmux.rs 的 main 部分,client.rs,server.rs 主循环,driver.rs,core.rs}` |
| 应用/表现 | `command` | 用例：语法解析、参数、命令表、队列、目标查找、命令 handler、wait-for、run-shell | `command/` |
| | `server` | server 级应用服务：监听与 socket、ACL、tidy/shutdown、消息日志、选项变更传播、server 范围查询 | `app/server_*.rs`、`app/option_changes.rs`、`app/server.rs` 的 `ServerState` |
| | `client` | server 侧 client 会话：连接与 identify、按键/鼠标分派、client 文件传输 | `app/server_client/`、`app/file*` |
| | `ui` | 渲染与交互：重绘与边框、状态栏、mode 框架与各 mode、menu/popup/prompt、pane prompt | `ui/`、`mux/window/mode_*`、`modes.rs`、`mux/window/prompt.rs`、`terminal/screen_write/menu.rs` |
| | `tty` | client 物理终端适配：输出、terminfo 与能力、按键解码、ACS、绘制 fan-out | `terminal/tty/`、`terminal/tty_*.rs`、`terminal/terminfo/`、`terminal/screen_write/tty_dispatch.rs` |
| | `control` | control mode 公开协议（开放主机服务 / 公开语言） | `control/` |
| | `events` | hooks、monitor、通知 payload | `events/`、两个 `notifications.rs` |
| | `format` | `#{}` 查询语言与绘制；`callbacks/` 是各上下文的只读读模型 | `format/` |
| 领域 | `mux` | 会话模型：Session、SessionGroup、Window、WinLink、Pane（模型部分）、布局、registry、命名、resize 策略、告警规则、spawn 编排 | `mux/` 去掉 mode/prompt/通知/UI 状态与 pane 的进程、I/O 状态 |
| | `emulator` | 终端仿真：VT 输入解析、Grid、Screen、ScreenWriter、超链接、pane 按键编码 | `terminal/` 去掉 tty 部分 |
| | `config` | 选项 schema/store/value、按键表、配置文件加载 | `config/` 去掉 `key_string.rs` |
| | `buffer` | paste buffer 存储：命名与自动命名、顺序、数量上限、增删改查（上游 `paste.c`）；只依赖 `kernel` 与基础设施，不依赖其他领域，是领域层的叶子 | `app/paste.rs` |
| 共享内核 | `kernel` | 跨上下文值对象与错误：`Point`/`Size`/`Rect`、`Colour`/`Style`/属性、`Key`/修饰键、`Environment`、代际 key 容器与 typed key（含 `PaneKey`）、共用错误类型 | `geometry.rs`、`error.rs`、`terminal/{colour,style,attributes}.rs`、`config/key_string.rs`、`environment/`、`mux/window/theme.rs`；`mux/model.rs` 的 `Owners`/`PinnedOwners` 视 `runtime::slots` 能否下沉而定（§7.3） |
| 纯文本工具 | `text` | 不含 tmux 领域规则的文本处理：UTF-8 解码与显示宽度、填充与清洗、可见化（vis）、数字解析（strtonum）、C 空白判断、名字清洗（`clean_name`/`check_name`）（§10.10） | `kernel/utf8.rs` 的通用部分、`platform/compat/{vis,strtonum}`、`platform::is_c_space`、`app/main.rs` 的 `clean_name`/`check_name`；grid 单元的字符打包与 `utf8_combined.rs` 归 `emulator`，宽度选项接线归 `config` |
| 基础设施 | `process` | fork/exec、job、PTY、peer 进程；pane 的进程记录（`PaneProcess`）与 PTY/pipe 的 I/O 记录（`PaneIo`），以 `PaneKey` 关联 pane | `process/`、`Pane` 的进程与 I/O 字段 |
| | `ipc` | 私有 imsg 协议 | `ipc/` |
| | `runtime` | Tokio 资源、流控、deadline、信号、原生 endpoint；I/O 回合上下文 `IoContext`（自 `app/driver.rs` 整体下沉，去掉 `core`、`process`、`jobs` 字段） | `runtime/`、`app/endpoint.rs`、`app/driver.rs` 的 `IoContext` |
| | `platform` | OS 适配、BSD compat、日志、shell/path/信号名工具 | `platform/`、`app/log.rs`、`app/tmux.rs` 的杂项工具 |

### 3.2 依赖规则

- `kernel` 不依赖任何内部模块（`error.rs` 现有规则：只能引用 std 与少数允许的外部 crate，并入 `kernel` 后保持）；
  其他所有上下文都可依赖 `kernel`，下文不再逐条列出。
- `text` 同样不依赖任何内部模块，只用 std 与外部 crate；所有上下文（含 `kernel`）都可依赖 `text`，下文不再逐条列出。
- 基础设施内部只能按 `platform` ← `runtime` ← `ipc` ← `process` 的方向依赖（右边可依赖左边）：`platform` 只依赖
  `kernel`；`runtime` → `platform`；`ipc` → `platform`、`runtime`；`process` → `platform`、`runtime`、`ipc`。
- 领域层（`mux`、`emulator`、`config`、`buffer`）→ 基础设施；领域之间只允许 `mux → emulator`（pane 持有
  仿真屏幕）、`mux → config`（对象持有选项树）、`emulator → buffer`（OSC 52 剪贴板写入 paste buffer）。`buffer` 不依赖
  其他领域。**领域层不依赖应用/表现层与 `app`。**
- 应用/表现层 → 领域、`kernel`、基础设施，以及下列同层边：`command → {server, client, ui, tty, control, events, format}`、
  `client → {ui, tty, control, events}`、`server → {client, ui, events}`、`ui → {tty, format, events}`、
  `control → {client, events, format}`、`format → {client, server}`（只读）、`events → format`。
  新增同层边先改本表。
- `app` 可依赖任何层；**没有任何模块依赖 `app`**。

机械检查：在 `tests/source/check.py` 新增规则 `layer-deps`——从 `use crate::…`/路径引用提取“源上下文 → 目标上下文”
边，按本表判定；当前全部违规写入 `tests/source/known/layer-deps.txt` 作为棘轮，只降不升，P3 结束时为空。

### 3.3 端口（领域向外输出）

领域需要外部能力时，在领域内定义端口，由上层实现，不再直接调用上层：

| 现在的反向调用 | 端口形状（候选） | 实现方 |
|---|---|---|
| `screen_write`、`input` 调 `dispatch_client_tty_output`、读 `ClientFlags` | `ScreenWriter` 产出 `TtyCommand` 序列交给 `trait TtySink`（或返回待刷新的 pane 集合） | `tty` |
| `mux`、`emulator` 调 `ServerActions::new(core).redraw_*`/`status_*` | 返回或记录 `RedrawRequest`（pane/window/session 粒度）的失效集合，由回合末统一处理 | `ui` |
| `input/c0.rs` 触发 `Alerts`（bell） | 仿真产出 `PaneEvent::Bell`，由 `mux` 的告警规则消费 | `mux` |
| `alerts.rs` 调 `status_message_set` | 告警产出 `AlertNotice`，由 `ui` 显示 | `ui` |
| `process/proc.rs` 调 `client_dispatch`/`server_client_dispatch` | peer 消息分派回调（角色注册的 `PeerDispatch`） | `app` 角色 |
| `config/key_bindings.rs` 用 `ClientView`、`KeyEvent` | 按键表只做查找，返回 `KeyBinding`；分派留在 `client` | `client` |
| `config/options/*` 用 `CoreState` | 选项读取走 `OptionView`（只借选项树与父链） | `config` 自身 |
| `tty_keys.rs`、`input/{mod,clipboard,reply}.rs` 调 `paste_add_bytes`/`paste_get_top` | 不需要端口：paste 移到领域层叶子 `buffer`，emulator 与 tty 直接依赖（§10.7） | — |
| `process/job.rs`、`process/proc.rs`、mux、command 等拿 `app::driver::IoContext`（内含 `&CoreState`、`Process`、`JobRegistry`） | 不需要端口：`IoContext` 去掉上层字段后整体下沉 `runtime`；需要 core、`Process`、`JobRegistry` 的调用方另行接收这些借用（§10.9） | `runtime` |

端口按需引入：只为现有的反向调用建端口，不预先设计插件式接口。

## 4. 结构体放置规则

1. **聚合根一个模块**：聚合根及只被它持有的实体放在同一模块树，聚合根本身写在以类型命名的文件（单文件 `session.rs`，
   或目录模块下的 `session/session.rs`；2026-10-10 修订：不写在 `mod.rs`，见 §6.3–6.4），子模块放在同名目录；字段私有，
   聚合根的全部 inherent `impl` 在它自己的文件里（§6.3），**不在别的上下文写 `impl`**。
2. **大聚合按上下文拆成组件实体**，组件持有自己的私有状态与完整实现，聚合根只组合与委托（已有先例：`ClientKeys`、
   `ClientPaste`、`ZoomState`、`PaneResizes`、`TtyOutput`/`TtyCursor`/`TtyAttributes`）：
   - `Client` → `client::Connection`（peer、凭据、identify、退出状态、teardown）＋ `tty::ClientTerminal`（能力、
     features、`Tty`、计量）＋ `client::Input`（keys、paste、点击、平移、输入请求）＋ `ui::ClientView` 状态
     （状态栏、消息、prompt、overlay、重绘、主题、进度条、标题）＋ `control::ControlState`（已有）＋
     会话关系与环境留在根上。
   - `Pane` → `mux::Pane`（模型字段）＋ `process::PaneProcess`（argv、shell、cwd、pid、tty 名、状态、退出时间、
     pipe 进程、editor、命令时间）＋ `process::PaneIo`（endpoint、offset、base_offset、pipe endpoint/offset、resize 队列、
     输出代数与最后输出时间）＋ `emulator::PaneScreens`（base/status screen、palette、sync 脏行、input parser 句柄
     `ictx`）＋ `ui::PaneUi`（mode 栈、prompt、搜索串、滚动条、边框与样式缓存、主题）。
     `PaneProcess`、`PaneIo` 归 `process` 上下文（§10.5），存放在 `process` 自己的 registry，以 `kernel` 的 `PaneKey`
     关联；`mux` 可以依赖 `process`（领域 → 基础设施），`process` 不得回头读 `mux::Pane`。`ictx` 留在 emulator 一侧，
     否则 `process` 会依赖 `emulator`。pane 的 spawn、退出、回收、pipe-pane 改为经 `PaneKey` 查 `process` 记录，
     现有 PTY、endpoint、子进程回收的清理顺序必须保持（§9）。
   - `Window` → `menu` 及其坐标（`menu_last_px/py`）、边框单元缓存（`inside_cell`/`outside_cell`）移到 `ui::WindowUi`，
     以 `kernel` 代际容器的外部 key 伴随存储按 `WindowKey` 关联（`ModelRegistry` 是唯一 issuer）；滚动条策略与
     scene generation 留在 `mux`（P2 设计裁定：前者是布局占宽输入，后者是模型版本号）；`latest` 作为关系字段保留。
3. **registry 只存本上下文的实体**：`ModelRegistry` 只留 session、group、window、winlink、pane 与 ID 索引；
   `clients`/`client_order`/`client_files` → `client`，`monitors` → `events`，`run_shells` → `command`，
   `format_jobs` → `format`；各自复用移到 `kernel` 的代际 key 容器，跨上下文引用一律用 typed key。
4. **`CoreState` 只做组装**：字段归并为各上下文的状态结构，CoreState 只持有它们与生命周期设施：
   `mux::MuxState`（registry、alerts）、`config::ConfigState`（三套全局选项、全局环境、按键表、cfg 状态）、
   `command::CommandState`（队列、wait-for、run-shell）、`ui::UiState`（prompt 历史）、`emulator::EmulatorState`
   （utf8、超链接、样式超链接、input contexts）、`tty::TtyState`（终端表、tparm 变量、tty 日志）、`server::ServerState`、
   `client::ClientState`、`events::EventState`（注册表、hook monitor 清理）、`format::FormatState`（启动队列）、
   `buffer::BufferState`（paste buffer）、`process::ProcessState`（pane 进程与 I/O 记录）。
   函数只收所需那一份（或几份）状态的 ctx，不收整根。
5. **值对象**（`Copy`/POD）可公开字段，放 `kernel` 或所属上下文；按 §6.3 它们是数据类型，进唯一宿主的文件或概念文件，
   不建 `types.rs`；非 POD 一律私有字段。
6. **改名消歧**：`PromptEdit` 合并为一个；`runtime::TerminalState` 与 `app::TerminalState` 至少一个改名；client 进程
   角色改为 `app/role/client.rs`，server 进程主循环 `app/role/server.rs`，与 `client::Client`、`server::*` 区分。

## 5. 函数放置规则

1. **能落到类型上的都是方法**：首参是某类型（含根）的自由函数改为该类型或该上下文服务视图的方法；146 个根优先自由函数
   按领域动词归入对应上下文的视图（`Sessions`、`Windows`、`Panes`、`Modes` 一类已有模式），不再挂在根上。
2. **跨聚合规则是服务视图**，放在拥有规则的上下文：kill/link/unlink/renumber/move → `mux` 的 `Windows`/`Sessions`；
   lock/suspend/detach/exit → `client`；redraw/status 失效 → `ui` 的重绘服务；tidy/shutdown/消息日志/marked pane →
   `server`。`ServerActions` 拆散后删除。
3. **自由函数只留三类**：文件私有的纯算法；命令表、format callback 等表项；`kernel` 的纯值函数。
4. **端口方法**按 §3.3。
5. 既有规则继续：私有方法须被同类型 ≥2 处使用或承担结构作用；pub 方法须被外部 ≥2 处使用或封装私有状态；不做只去
   前缀的改名。

## 6. 文件与目录规则

1. **不用 `#[path]`**：聚合实现拆分用标准目录模块；能按 §4.2 拆成组件实体的优先拆。
   `tests/source/known/path-attributes.txt` 在 P1 结束时清空。
2. **目录名即上下文或聚合名，目录名不重复上级目录名**：`tty/term.rs` 而非 `terminal/tty_term.rs`；`ui/mode/copy/` 而非
   `ui/window_copy/`；`server/acl.rs` 而非 `app/server_acl.rs`。**文件名只跟类型名走，不因与目录名重复而裁剪**：
   `config/options/option_store.rs` 放 `OptionStore`，`mux/window/window.rs` 放 `Window`（2026-10-10 按用户规则修订，取代原
   “文件名不重复目录前缀”“不出现自名嵌套”）。类型名带不带宿主前缀的判据：实例一对一属于某宿主（组成部分、派生物、专用
   视图）则带（`WindowUi`、`PaneCloseSet`、`WindowRegistry`），独立值对象不带（`Direction`、`ScrollbarMode`），视图用复数
   （`Windows`、`Panes`）；不用 `State`/`Data`/`Info`/`Ctx` 空后缀。
3. **文件 = 一个变化原因；只有行为类型一类型一文件（2026-10-10 用户规则，v3 按第一性原理重写）**。**先看使用方**
   （2026-10-11 用户规则）：生产代码里除定义文件外只有一个文件用到的类型，不论种类，是那个文件的实现细节，定义、impl、单测都放进
   使用方文件，不单独成文件（唯一使用方在别的上下文时不跨上下文搬，留待 P3；类型的操作依赖定义模块的私有状态、并进使用方就得
   放宽那些字段的可见性时也留在原位，如 `JobExpander`↔`FormatJob`）。有 ≥2 个使用方文件时，类型按身份分两类，
   不按大小：**行为类型**有自己的不变量和维护它的操作（非平凡 inherent 方法，或 `Drop`/`Iterator` 这类带算法/副作用的 trait
   impl；聚合根、registry、store、视图、服务、driver 必然在此）→ 自己的文件，文件名 = 类型名 snake_case（完整，不因目录名
   裁剪：`options/option_store.rs`、`window/window.rs`），含定义、**全部** inherent `impl` 合成一块（按阅读路径排）、trait impl、
   只服务它的数据类型与私有辅助项、单测。**数据类型**（枚举、POD、newtype、bitflags、只有 derive 与 `Display`/`From`/`Message`
   这类纯转换 impl 的类型）不单独成文件：只服务一个行为类型 → 进它的文件；一族或多方共用 → 概念文件（`error.rs`、`ids.rs`、
   `geometry.rs`；不建 `types.rs`）。trait 以 trait 名成文件。**不得把一个类型的 inherent `impl` 撕裂到多个文件**；拆分只有
   组件类型（§4.2）和 mixin trait（关注点有独立变化原因与测试面时，`impl Trait for Type` 写在以 trait 命名的文件）两种方式，
   文件大不是理由。自由函数：唯一调用方 → 该文件私有 fn；注册进表的 handler、OS/字节工具、纯算法 → ≥3 个相关函数的函数组文件；
   否则内联。
4. **`mod.rs` 只做模块装配**：只放 `mod`、re-export、`const`/`static`；不放类型、`impl`、fn（聚合根同样移出，§4.1 按此修订）。
   目录当且仅当 ≥2 个文件，否则单文件（源码规则 `single-mod-dir`）；`mod.rs` 不算内容文件，`mod.rs` 加一个 `.rs` 的
   **包装目录**同样禁止——模块名与类型文件名不一致时，文件按类型命名放进上下文目录、由上下文根 re-export，跨上下文调用方改用
   根路径。模块名稳定是对外路径稳定的唯一手段，目录 `mod.rs`
   re-export 本目录子文件的项是装配，re-export 别处的项以保留旧路径是兼容层（禁止）。
5. **文件名与内容匹配**：文件名只有四类——行为类型名、trait 名、概念名（数据族）、功能名（函数组/表）；禁动词名、只覆盖
   部分内容的名（如 `dispatch.rs` 放整个 `Events`）、`types.rs`/`misc.rs`/`util.rs`。
6. **测试**：单测在被测类型文件末尾；每个上下文至多一个 `test_support` 模块（既有硬规则 3）；迁移时测试字节不变，唯一例外
   是路径类变化——被测项或 fixture 搬家后，`use` 行、`crate::…` 限定路径、硬编码的测试注册路径字符串与 harness 里的文件/
   测试名 1:1 改到新路径，测试导入写在 `mod tests` 内。

规则 3–6 的落地是 P2 之后、P3 前的 M 波次；完整判据、去处表与实施约定见
`_ref/progress/ddd-architecture/evidence/m/brief.md`（v3）。

## 7. 文件映射（当前 → 目标）

P1 只做“位置/模块”列；“后续”列在 P2/P3。未列出的文件位置不变。

### 7.1 app → app / server / client / runtime / platform / events

| 当前 | 目标（P1） | 后续 |
|---|---|---|
| `app/tmux.rs` | `app/main.rs`（`main`、`parse_options`、`start`、`getversion`）；`platform/shell.rs`（`get_shell`、`areshell`、`checkshell`、`shell_argv0_name`、`expand_path(s)`）；`platform/signal.rs`（`sig2name`）；`mux/names.rs`（`clean_name`） | — |
| `app/client.rs` | `app/role/client.rs` | — |
| `app/server.rs` | `app/role/server.rs`（主循环）；`ServerState` → `server/state.rs` | — |
| `app/driver.rs`、`app/core.rs` | 不动 | P3：`IoContext` 去掉 `core`、`process`、`jobs` 字段后整体移到 `runtime/io_context.rs`；`CoreState` 只组装 |
| `app/endpoint.rs` | `runtime/endpoint.rs` | — |
| `app/log.rs` | `platform/log.rs` | — |
| `app/server_acl.rs`、`server_children.rs`、`server_sessions.rs`、`server_socket.rs` | `server/{acl,children,sessions,socket}.rs` | — |
| `app/server_actions.rs` | `server/actions.rs` | P3 拆散到 mux/client/ui/server 服务后删除 |
| `app/option_changes.rs` | `server/option_changes.rs` | — |
| `app/paste.rs` | `buffer/mod.rs`（`PasteStore`、`PasteBuffer` 与 `paste_*` 函数，P1 不改签名） | P3：`paste_*(core, …)` 改为 `BufferState` 的方法，调用方只借这一份状态 |
| `app/server_client/client.rs` + 16 个 `#[path]` 子文件 | `client/mod.rs`（`Client`）+ `client/{appearance,keys,client_keys→key_state,client_paste→paste,commands,flags,identify,lifecycle,messages,mouse,pane_maintenance,redraw,terminal_state,turn,types}.rs`（标准子模块） | P2 拆 `Client` |
| `app/server_client/notifications.rs` | `events/payload/client.rs` | — |
| `app/file.rs`、`app/file/client_file.rs`、`client_files.rs`、`app/file_driver.rs` | `client/file/{mod.rs（ClientFile）,files.rs,driver.rs}` | P2：`client_files` 移出 registry |

### 7.2 terminal → emulator / tty / kernel / ui

| 当前 | 目标（P1） |
|---|---|
| `terminal/input/*`（parser 及 11 个 `#[path]` 子文件、params、sequence_bytes、string_buffer、text、sgr、contexts、reply_queue、test_support、parser_tests） | `emulator/input/`：`parser` 成为 `input/parser/mod.rs`，11 个分派器为其标准子模块；`include!("parser_tests.rs")` 改为普通 `mod` |
| `terminal/grid.rs` + `grid_view.rs`、`grid_reader.rs` | `emulator/grid/{mod.rs,view.rs,reader.rs}` |
| `terminal/screen.rs`、`hyperlinks.rs`、`input_keys.rs` | `emulator/{screen,hyperlinks,keys}.rs` |
| `terminal/screen_write/*` | `emulator/screen_write/*`；`menu.rs` → `ui/overlay/menu_draw.rs`（或并入 `ui/menu`）；`tty_dispatch.rs` → `tty/dispatch.rs`（P1 若受私有字段牵制则留到 P3 端口化） |
| `terminal/tty/tty.rs` + 14 个 `#[path]` 子文件、`tty/mod.rs` | `tty/client_tty/`：`Tty` 写在模块文件，子文件为标准子模块（`native,context,deadlines,code,lifecycle,output,requests,cursor,viewport,clip,commands,colours,defaults,attributes`） |
| `terminal/tty_term.rs`、`tty_keys.rs`、`tty_features.rs`、`tty_acs.rs`、`tty_draw.rs`、`tty_driver.rs`、`terminfo/` | `tty/{term,keys,features,acs,draw,driver}.rs`、`tty/terminfo/` |
| `terminal/colour.rs`、`style.rs`、`attributes.rs`、`utf8.rs`、`utf8_combined.rs` | `kernel/{colour,style,attributes,utf8,utf8_combined}.rs` |
| `terminal/mod.rs` | 删除（拆为 `emulator/mod.rs`、`tty/mod.rs`） |

### 7.3 mux

| 当前 | 目标（P1） | 后续 |
|---|---|---|
| `mux/model.rs` | `mux/registry.rs`；`Owners`/`PinnedOwners`/`WindowOwners` 容器依赖 `runtime::slots`，只有 `slots`（连同 `identity`）能整体下沉 kernel 时才移到 `kernel/owners.rs`，否则留在 registry 内 | P2 只留模型实体 |
| `mux/session/session.rs`、`session_group.rs`、`mod.rs` | `Session` 写进 `mux/session/mod.rs`（模块文件即聚合根）；`SessionGroup` 并入 `session/group.rs`（与 `SessionGroups` 视图同文件）；去掉两个 `#[path]` | — |
| `mux/window/state.rs`、`window/mod.rs` | `Window` 写进 `mux/window/mod.rs`；现 facade 的重导出保留在同文件末尾 | P2 拆 `WindowUi` |
| `mux/window/links.rs`（`impl Session`） | 并入 `mux/session/` | — |
| `mux/window/appearance.rs`（`impl CoreState`、`impl WinLink`） | `impl WinLink` 并入 `winlink.rs`；根上的外观查询 → `ui/appearance.rs` 的视图 | — |
| `mux/window/{close,dispatch,respawn}.rs`（`impl CoreState`、`impl IoContext`） | 方法改挂到 `mux` 的 `Panes`/`Windows` 视图或新视图（机械改调用形式） | P3 端口化 `IoContext` |
| `mux/window/geometry.rs`（`impl Rect`） | `Rect::contains` 用到 mux 的 `PaneBorderLines`，不进 kernel；改为 mux 内的私有自由函数（只改调用形式）；pane 几何留 `pane.rs` | — |
| `mux/window/mode_{context,descriptor,entry,id,state}.rs`、`modes.rs` | `ui/mode/{context,descriptor,entry,id,state,stack}.rs` | — |
| `mux/window/prompt.rs` | `ui/pane_prompt.rs` | — |
| `mux/window/notifications.rs` | `events/payload/window.rs` | — |
| `mux/layout.rs`、`layout_nodes.rs`、`layout_custom.rs`、`layout_set.rs` | `mux/layout/{mod,nodes,custom,preset}.rs` | — |
| `mux/window/theme.rs` | `kernel/theme.rs`（颜色分量枚举，单独成文件；已完成） | — |
| `mux/spawn.rs`（`impl Environment`） | `inherit_spawn_path` 用到 `CoreState`、`ClientKey`，不进 kernel；改为 spawn 内的自由函数（只改调用形式） | P2：pane 进程与 I/O 状态移到 `process`（§4.2） |
| `mux/window/{io,input,dispatch}.rs` 中 pane I/O 部分 | 不动 | P2：endpoint/offset/pipe/resize 队列的处理随 `PaneIo` 移到 `process`，仿真输入（`ictx`）留 emulator |

### 7.4 ui

| 当前 | 目标（P1） |
|---|---|
| `ui/window_buffer.rs`、`window_client.rs`、`window_clock.rs`、`window_panes.rs`、`window_switch.rs`、`window_tree.rs` | `ui/mode/{buffer,client,clock,panes,switch,tree}.rs` |
| `ui/window_copy/` | `ui/mode/copy/`（`CopyModeState` 的 6 文件 impl 改为标准子模块或按组件拆，P2） |
| `ui/window_customize/`（三层 `#[path]` 链） | `ui/mode/customize/`：`mod.rs` → `item.rs` 拉平；`state.rs` 的 9 个子文件改为 `customize/` 下的标准子模块 |
| `ui/mode_tree/`（三层 `#[path]` 链） | `ui/mode/list/`（列表 mode 框架）：`ModeTree` 写在模块文件，7 个子文件为标准子模块 |
| `ui/prompt.rs`、`prompt_history.rs`、`prompt_history_view.rs`、`prompt_look.rs`、`prompt_options.rs` | `ui/prompt/{mod,history,history_view,look,options}.rs` |
| `ui/status.rs`、`status_view.rs`、`status_prompt_spec.rs` | `ui/status/{mod,view,prompt_spec}.rs` |
| `ui/screen_redraw.rs`、`window_border.rs`（`impl Cell` 移到 `kernel`/`emulator`） | `ui/redraw/{mod,border}.rs` |
| `ui/menu.rs`、`popup.rs` | `ui/overlay/{menu,popup}.rs` |
| `ui/sort.rs` | 按对象拆分（§10.8）：session/window/winlink/pane 的排序进 `mux/sort.rs`；buffer 比较器进 `buffer/`；client 比较器进 `client/`；key binding 比较器进 `config/`；`ui` 只保留排序选项的解析与展示 |

### 7.5 command、config、其余

| 当前 | 目标（P1） |
|---|---|
| `command/cmd_*.rs`（61 个 handler） | 按聚合分组（§10.2），见 §7.6 |
| `command/cmd.rs` | `command/table.rs`（`CMD_TABLE`、`Command`、`CmdList`）；`impl Pane` → `mux` |
| `command/parser/`（2026-10-05 起替代 `cmd_parse.rs`）、`arguments.rs`、`arg_string.rs`、`cmd_queue.rs` + `command_queues.rs`、`cmd_find.rs` + `target_finder.rs`、`option_target.rs`、`wait_channels.rs` | `command/parser/` 不动；`command/args/{mod,string}.rs`、`command/queue/{mod,queues}.rs`、`command/target/{mod,finder,options}.rs`、`command/wait.rs`（`cmd_wait_for.rs` 的状态部分）。`parser/mod.rs` 里的 `impl CmdList`（解析入口）与 `CmdList` 同属 command 上下文，保留 |
| `config/key_string.rs` | `kernel/key.rs`（键值、修饰键、名字表） |
| `config/cfg.rs` | `config/load.rs` |
| `environment/mod.rs` | `kernel/environment.rs` |
| `geometry.rs` | `kernel/geometry.rs` |
| `format/`、`control/`、`events/`、`ipc/`、`process/`、`runtime/`、`platform/` | 位置不变；接收上文移入的文件 |
| `error.rs` | `kernel/error.rs`（调用方路径一次改写完，不保留 `pub use` 兼容层；源码规则 `ERROR_DEPS_FILE` 同步改路径；已完成） |

### 7.6 命令 handler 分组（§10.2）

一个上游 `cmd-*.c` 对应一个目标文件，上游在一个文件里实现的多条命令不拆开；分组只决定目录。文件名去掉
`cmd_` 前缀与组名重复的部分。`command/AGENTS.md` 的文件地图保留“上游文件”列，作为对照依据。

| 目标目录 | 文件（← 当前 `command/cmd_*.rs`；括号内为同文件实现的其他命令） |
|---|---|
| `command/session/` | `new.rs` ← new_session（has-session）、`kill.rs` ← kill_session、`rename.rs` ← rename_session、`attach.rs` ← attach_session、`list.rs` ← list_sessions |
| `command/client/` | `detach.rs` ← detach_client（suspend-client）、`switch.rs` ← switch_client、`refresh.rs` ← refresh_client、`list.rs` ← list_clients、`lock.rs` ← lock_server（lock-session、lock-client） |
| `command/window/` | `new.rs` ← new_window、`kill.rs` ← kill_window（unlink-window）、`rename.rs` ← rename_window、`move.rs` ← move_window（link-window）、`swap.rs` ← swap_window、`select.rs` ← select_window（next-/previous-/last-window）、`rotate.rs` ← rotate_window、`resize.rs` ← resize_window、`respawn.rs` ← respawn_window、`list.rs` ← list_windows、`find.rs` ← find_window、`layout.rs` ← select_layout（next-/previous-layout） |
| `command/pane/` | `split.rs` ← split_window（new-pane）、`kill.rs` ← kill_pane、`join.rs` ← join_pane（move-pane）、`break_out.rs` ← break_pane（`break` 是关键字）、`swap.rs` ← swap_pane、`select.rs` ← select_pane（last-pane）、`resize.rs` ← resize_pane、`respawn.rs` ← respawn_pane、`capture.rs` ← capture_pane（clear-history）、`pipe.rs` ← pipe_pane、`list.rs` ← list_panes、`send_keys.rs` ← send_keys（send-prefix） |
| `command/buffer/` | `set.rs` ← set_buffer（delete-buffer）、`paste.rs` ← paste_buffer、`save.rs` ← save_buffer（show-buffer）、`load.rs` ← load_buffer、`list.rs` ← list_buffers |
| `command/key/` | `bind.rs` ← bind_key、`unbind.rs` ← unbind_key、`list.rs` ← list_keys |
| `command/option/` | `set.rs` ← set_option（set-window-option、set-hook）、`show.rs` ← show_options（show-window-options、show-hooks） |
| `command/environment/` | `set.rs` ← set_environment、`show.rs` ← show_environment |
| `command/mode/` | `copy.rs` ← copy_mode（clock-mode）、`choose_tree.rs` ← choose_tree（choose-client、choose-buffer、customize-mode、switch-mode、display-panes） |
| `command/prompt/` | `command.rs` ← command_prompt、`confirm.rs` ← confirm_before、`history.rs` ← show_prompt_history（clear-prompt-history） |
| `command/display/` | `message.rs` ← display_message、`menu.rs` ← display_menu（display-popup） |
| `command/flow/` | `if_shell.rs` ← if_shell、`run_shell.rs` ← run_shell、`source_file.rs` ← source_file、`wait_for.rs` ← wait_for |
| `command/server/` | `kill.rs` ← kill_server（start-server）、`access.rs` ← server_access、`list_commands.rs` ← list_commands、`messages.rs` ← show_messages |

共 61 个 handler。同组命令共用的辅助函数放在组的 `mod.rs`，跨组共用的放 `command/` 下按概念命名的模块，
不建杂物间。

## 8. 分阶段方案

每一段都在**同一 run root 上分段跑 `just verify --full` 并 `--report` 退出 0**；P1 的差分对照必须全部 SAME。
每段开始前快照基点，结束后更新 `tests/source/known/` 的棘轮名单（只允许减少）与各目录 `AGENTS.md` 的文件地图。

### P0 守护（先做，小）

- `tests/source/check.py` 增加 `layer-deps`（§3.2 的规则表 + 当前违规名单）。边按文件所属的**目标上下文**计算：
  规则带一张“源码路径前缀 → 目标上下文”的归属表（按 §7 映射写当前布局，例如 `src/terminal/tty/` → `tty`、
  `src/terminal/grid.rs` → `emulator`、`src/app/paste.rs` → `buffer`、`src/geometry.rs` → `kernel`），这样 P1 搬家前后
  的名单可比；P1 每搬一批同步改表，搬完后表退化为“顶层目录即上下文”。
- `path-attributes` 名单已在（65 条），P1 结束清空。
- 新增 `foreign-impl`：在定义上下文之外写 inherent `impl` 的位置（同样按归属表判定上下文），当前名单入库。
- 规则与名单按 `tests/AGENTS.md`、`tests/README.md` 的源码规则惯例实现，并有自身的工具测试（正例、反例、名单只降不升）。

验收：两条新规则在当前树上 PASS（名单与现状一致）；人为加一条违规能被检出；`just verify` 的 static 段 PASS。

### P1 搬家（不改签名、不改行为）

内容：§7 的“目标（P1）”列——`#[path]` 全部改为标准目录模块；`terminal` 拆为 `emulator`、`tty`、`kernel`；`geometry.rs`、
`error.rs` 等移入 `kernel`；`app/paste.rs` 移为 `buffer`；mode 框架、pane prompt、menu 绘制移到 `ui`；两个通知文件移到
`events`；`app` 的 server/client/基础设施部分各归其位；61 个命令 handler 按 §7.6 分组；自名嵌套与前缀文件名改名；
`foreign-impl` 名单的 11 处跨上下文 impl 收回（只改调用形式，如 `core.foo()` → `Panes::new(core).foo()`）。

验收：`path-attributes` 与 `foreign-impl` 名单为空；`layer-deps` 名单不升（搬家会使部分边换名，按新上下文名重算后
不升）；`just verify --full` PASS，差分 SAME；`git diff --stat -M` 显示绝大部分为重命名。

切片：按上下文并行（app→server/client、terminal→emulator/tty、mux→ui 的 mode 框架、ui 内部、command），共享的
`lib.rs`/`mod.rs` 声明由 lead 合并；同一文件只有一个切片拥有。

### S 结构与可读性（P1 验收后、P2 前；P2/P3 沿用）

依据 §1 的用户授权。先按上下文出评估（`_ref/progress/ddd-architecture/evidence/structure/`）：文件拆合映射、过程式函数
归位、长函数的保算法改写点、热路径与钉住行为的测试/差分、与 P2/P3 的分工；再按不重叠的文件租约分片实施，每片同文件
单测随函数移动，热路径附配对计时，并补齐租约内的文档（§1）。S 片没有覆盖的文件另开只补文档的 D 片，与 S 片文件不重叠。

验收：`layer-deps` 不升、其余源码规则不升；census（`_ref/progress/ddd-architecture/script/complexity.py`）中超长、过深
函数数下降；文档 census（`script/doc-census.sh`，clippy `missing_docs_in_private_items`）中类型缺失归零、函数缺失只剩
不超过 3 行的平凡访问器与委托；full PASS、差分 SAME。P2/P3 各波次动到的文件按同一标准拆合、改写与补文档。

### P2 拆聚合（改字段归属，不改行为）

逐个聚合各出单独设计（字段 → 组件、方法 → 组件、调用点改写、测试）后实施，顺序建议：`ModelRegistry`（最机械）→
`Window` → `Client` → `Pane`（最大：进程与 I/O 状态移到 `process`，见 §4.2 与 §10.5）。每个聚合一个波次。
S 评估另提出 emulator 的 `Grid`（行存储、reflow 与视图混在 `grid/mod.rs`，`Line` 的私有表示限制了纯搬移拆分）作为
候选，P2 设计时一并评估是否单开波次。

**P2 设计结论（2026-10-09，用户确认全部按 lead 推荐；五份设计与综合在 `_ref/progress/ddd-architecture/evidence/p2/`）**：
全部 typed key 与 `model_key!` 宏整体下沉 `kernel/model_key.rs`；`ModelRegistry` 拆为五个上下文容器各自 `RefCell`；
`Window`/`Pane` 的 UI 与 process 组件用 `kernel` 代际容器的外部 key 伴随存储；`Client` 用私有内嵌组件（不用侧表），
`ClientFlags`/`ClientTheme` POD 下沉 `kernel`；析构契约是可观察顺序（资源、回调、通知、日志、pin/barrier），不是 allocator
释放总序；伴随表创建/扩容的冷路径结构分配允许，热路径零新增 clone/分配；`Grid` 不单开波次，按概念机械拆
`text.rs`/`reflow.rs`（表示留 `grid/mod.rs`）并入 `Window` 波。文档口径：函数体 ≤3 行（≤5 物理行）的平凡访问器免 `///`。

验收：对应聚合字段数与跨上下文字段清零（§2.4 表逐行勾掉）；`layer-deps` 名单下降；full PASS、差分 SAME。

### P3 反转依赖（端口与状态拆分）

内容：`CoreState` 拆为上下文状态（§4.4）；`ServerActions` 拆散（§5.2）；146 个根优先自由函数归位；§3.3 的端口落地；
`IoContext` 整体下沉 `runtime`（§10.9）：先把 `core`、`process`、`jobs` 字段移出，调用方改为分别借用（例如
`job_run(&mut JobRegistry, &mut runtime::IoContext, …)`），再把类型移到 `runtime`，与 Tokio native 计划提议的窄
`IoContext { resources, deadlines }` 对齐；`paste_*(core, …)` 改为 `BufferState` 方法。

验收：`layer-deps` 名单为空（无模块依赖 `app`，领域层不依赖应用层）；`&CoreState` 只出现在 `app` 与各上下文状态的
组装/借出处；full PASS、差分 SAME。

**2026-10-16 修订（用户批准，§10 第 11 项）**：P3 第 1–77 波按“消费方端口 + app 委托”推进，名单降到 111，但端口沿 C 调用边切成
107 个文件、376 个方法（49 个纯转发），`CoreState` 成了所有端口的唯一实现者；根因与普查见
`_ref/progress/ddd-architecture/evidence/p3/{design-principles.md,census/,plan-revision-draft.md}`。此后 P3 改为**按目标模型重组，
名单清零是结果**：

- 目标分层：领域上下文各自拥有按实体 key 存放的组件仓库，只提供作用于自己仓库的步骤与类型化结果/事件；用例编排在应用服务
  （server 用例、command），由它联合多个仓库并按 C 原顺序执行效果；交互控制器（client 按键分派、mode/prompt/customize 的交互部分）
  与 command 同层；ui 的渲染、tty、control 输出是视图/适配器；端口只留在系统边界、每个产生事件的领域一个类型化 notice 端口、写屏输出，
  由专用适配器类型实现。
- 迁移顺序：① 目标快照规则回归 mux/client；② 类型化设置与选项提交服务；③ 组件仓库迁移（emulator pane 屏幕、tty client 终端等）；
  ④ 重绘失效集合数据化；⑤ 命令队列下沉为低层数据结构；⑥ mux 编排上移到 server 用例；⑦ ui 拆为视图与交互控制器并调整 §3.1/§3.2；
  ⑧ 通知端口合并、适配器替换 `CoreState` 实现，mode/prompt 收口在此框架下完成。
- 附加验收：`impl-placement`（impl 只能在类型文件或 trait 文件）名单为空；纯转发端口为 0；每类效果改表示前在原效果点钉时序见证测试。

**2026-10-16 补记（用户：“按照这个推荐设计执行”）**：规范层收敛到 `_ref/progress/ddd-architecture/design/`（`target.md` 与
`decision/001–005`），路线图在 `_ref/progress/ddd-architecture/plan/roadmap.md`。相对上段的变化：

- 组合根不实现任何 crate trait（`port-shape` 名单清零）；边界端口白名单由 `target.md` 的边界端口表驱动。
- 第 ⑥ 步改为按效果拆分：只发通知、重绘的领域步骤留在 mux，效果追加到用例持有的有序缓冲，由 server 中的执行器在原时点执行；
  真编排上移到 server，spawn 家族上移到 command 层；通知载荷不再 pin，由引用释放触发的销毁作为有序的回收效果。
- 生命周期回指不指向根：需要跨仓库清理的句柄由拥有者显式释放。
- §3.1/§3.2 矩阵：marked target 归 mux，format 不再依赖 server，server 可依赖 format、tty；其余环随第 ⑦ 步按
  “领域 < tty < client 数据 < format < events < ui 视图、control < server < 交互控制器、command < app”消除；实际依赖与允许矩阵都须无环（P4 前提）。

### P4 拆 crate（P3 之后，单独设计）

前提：P3 验收通过，`layer-deps` 名单为空，所以按上下文切 crate 时不会出现环。先出单独设计再实施：

- crate 边界按上下文划分，初步候选：`kernel`、`platform`、`runtime`、`ipc`、`process`、`buffer`、`config`、
  `emulator`、`mux` 各成 crate；应用/表现层之间同层边较多（§3.2），先合为一个 crate，再按边的密度决定是否细分；
  `app` 为二进制 crate。设计里写清每个 crate 的公开 API（现在大量 `pub(crate)` 要变成 `pub` 或收窄）。
- Cargo 的依赖图取代 `layer-deps` 对跨 crate 边的检查；同 crate 内的同层边仍由规则约束。
- 性能：跨 crate 后，未标 `#[inline]` 的小函数和非泛型代码在不开 LTO 时不能内联。release 已是 thin LTO +
  `codegen-units = 1`（`docs/perf.md`），仍须对比拆分前后的热路径：parser 基准（`docs/parser-perf/maintenance.md`
  的操作指南）、`tests/perf/` 的 latency/throughput 组。
- 验收：workspace 构建与全部门禁 PASS；差分 SAME；性能对比在噪声内或有解释。

**2026-10-20 设计定稿**（P3 验收通过后；用户指示直接推进）：设计见 `_ref/progress/ddd-architecture/design/p4-crates.md`。相对上段的变化：

- P3 结束时依赖图已无环，应用层不再需要合并：21 个上下文与 `app` 各成一个 package，目录不动（`src/<ctx>/Cargo.toml`、`lib.rs`）；
  crate 根以包装模块承载原模块树，并在根上导入依赖的上下文，全仓 `crate::<ctx>::…` 路径不变。
- 单元测试不随 crate 拆开：根 package 的 `unit` 测试目标（`src/unit.rs`，原 `src/lib.rs`）把整棵树编成一个 crate 运行；
  上下文 crate 只编译生产代码。原因是 3421 个测试中 2424 个经组合根夹具点名上层上下文。
- 只公开被其它上下文生产代码点名的项；manifest 依赖等于实际生产边，`ALLOWED_DEPS` 仍是批准矩阵，由新规则核对两者。
- 借用包表示（release text 超线的成因）在拆分后按实测单独决定。

## 9. 风险

- **搬家冲突面大**：P1 改动几乎覆盖全仓的 `use` 路径，必须在没有并行切片编辑共享树时合并；每个上下文一次合并、立刻
  full 验收，避免多次大面积 rebase。
- **端口引入额外间接**：只为现有反向调用建端口，热路径（`ScreenWriter` → tty 输出）用具体类型或泛型，不用 `dyn`，
  改动后跑 `terminal-diff` 与性能剖析（`docs/perf.md`）确认无回退。
- **生命周期顺序**：拆 `Pane`/`Client` 会改变字段 drop 顺序；涉及 PTY、endpoint、子进程回收的拆分须保留现有清理顺序，
  以 `resource-probe` 与 lifecycle/PTY 合约验证。
- **上游可追溯性**：文件改名后与 `_ref/code/tmux/*.c` 的对应关系变弱，命令 handler 按聚合分组（§7.6）后尤其明显；
  P1 在各 `AGENTS.md` 文件地图中保留“上游对应文件”列，`command/AGENTS.md` 必须逐个列出 handler 与上游文件的对应。
- **Pane 进程与 I/O 移出 mux**：spawn、退出、回收、pipe-pane 改经 `PaneKey` 查 `process` 记录，改动面大
  （`spawn.rs` 约 1600 行、`window/{io,input,dispatch}.rs`）；P2 的 Pane 波次单独设计，先用测试钉住现有生命周期顺序。
- **拆 crate**：可见性大面积变化，跨 crate 内联与编译时间都会变；见 P4。
- **启发式统计**：本文数字来自正则脚本，P0 落地的检查才是判据；实施前用编译器（`cargo check` 报错位置）复核
  搬家清单。

## 10. 已决事项（2026-10-08 用户拍板）

| 事项 | 决定 | 落到本文何处 | 放弃的选项及其理由或代价 |
|---|---|---|---|
| 1. 顶层组织 | **按上下文**：每个上下文一个顶层目录，层次由 `layer-deps` 约束 | §3.1、§7 | 按层（`domain/`、`application/`…）：路径更深，跨层的上下文（如 mux 的模型与服务视图）被拆到两处 |
| 2. 命令 handler 命名 | **按聚合分组**（`command/session/new.rs` 一类），一个上游文件对应一个目标文件 | §7.6、§9 | `command/handlers/cmd_*.rs`：与上游一一对应更直接；代价由 `command/AGENTS.md` 的对照列补偿 |
| 3. 共享内核范围 | **建 `kernel`**，收纳跨上下文值对象，`error.rs` 一并移入 | §3.1、§3.2、§7.5 | 不建 kernel、`config` 依赖 `emulator`：多一条领域间依赖 |
| 4. 范围与顺序 | **P0 → P1 → P2 → P3 逐段**，每段 full 验收；P2/P3 每个聚合与端口先出单独设计 | §8 | 先只做 P0+P1 再决定 |
| 5. Pane 的进程与 I/O | **移出到 `process`**：`PaneProcess`、`PaneIo` 归 `process`，以 `PaneKey` 关联；`ictx` 留 emulator | §3.1、§4.2、§7.3、§9 | 作为组件留在 `mux` 模块树内：改动小，但 `mux` 不是纯模型 |
| 6. 是否拆 crate | **规划拆 crate**：P3 之后的 P4，单独设计；取代惯用化计划 D10 的“默认不拆” | §1、§8 P4、§9 | 维持单 crate、只靠 `layer-deps` 约束 |
| 7. paste buffer 归属 | **独立 `buffer` 上下文**（领域层叶子，只依赖 `kernel` 与基础设施） | §3.1、§3.2、§3.3、§4.4、§7.1 | 放 `server`：emulator（OSC 52）与 tty 的写入需要端口，拆 crate 后更别扭 |
| 8. `ui/sort.rs` 归属 | **按对象拆分**：模型排序进 `mux/sort.rs`，buffer/client/key binding 比较器随各自上下文 | §7.4 | 整体留 `ui`：mux 依赖 ui，违反分层 |
| 9. `IoContext` 边界 | **整体下沉 `runtime`**：先移出 `core`、`process`、`jobs` 字段，调用方分别借用；不保留 `app` 侧的回合拼装类型 | §3.1、§3.3、§7.1、§8 P3 | 留在 `app` 对领域端口化：拆 crate 后调用链要泛型化；拆分为“窄接口下沉 + app 侧拼装”：多一个拼装类型 |
| 10. 文本工具归属（2026-10-08 补充） | **新建 `text`**：UTF-8 通用处理不算共享内核，连同 vis、strtonum、C 空白判断、名字清洗一起放进 `text`；用户原则：内容不只 utf8 才用 `text`，否则用 `util`，不为 utf8 单独建目录 | §3.1、§3.2 | 留在 `kernel`：混入非领域工具；叫 `util`：内容都是文本处理，`text` 更窄，不易变成杂物箱 |
| 11. P3 方向修订（2026-10-16 批准） | **按目标模型重组**：组件仓库归属、用例编排上移、ui 拆视图与交互控制器、端口只留边界并由适配器实现；名单清零是结果 | §8 P3 修订段 | 继续“消费方端口 + app 委托”：名单可清零，但留下上帝对象与碎片端口 |

## 11. 证据与复现

`_ref/progress/ddd-architecture/`（本地，不入库）：`README.md`（当前认知）、`exploration.md`（过程与失败路径）、
`script/`、`evidence/`。

```sh
T=_ref/progress/ddd-architecture
python3 $T/script/deps.py [app|terminal|mux]        # 目录 LOC、依赖矩阵、子模块被谁用
python3 $T/script/items.py summary|views|rootfirst  # impl 分散、跨上下文 impl、同名类型、服务视图、根优先函数
python3 $T/script/items.py files                    # 每文件：LOC、定义的类型、写在别处类型上的 impl、自由函数数
python3 $T/script/items.py layer <from> <to>        # 某目录对另一目录的引用按文件列出（在 zsh 中用 bash -c 循环）
rg -c '&CoreState' src                              # 各文件计数，合计 716（起草时 703）
rg -c 'ServerActions::new' src                      # 合计 229（起草时 197）
rg -c '\[path =' src                                # 合计 65
```

起草基点的输出在 `evidence/`，2026-10-08 复跑的输出在 `evidence/head-812cfe3/`。
