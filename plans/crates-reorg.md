# 按内聚把上下文 crate 搬到 `crates/` 并重组

- 状态：lead 设计，2026-10-31。用户原话：「我需要你对src目录下的代码按照合理的组织拆解出crate 放到 crates/」
  「这不只是直接移动这么简单，有些事耦合的过于紧密了，并且很多代码需要小范围内重构的，更加结构化 crate需要更加内聚」
  「我要出门了，你自己驱动开发不要问我了」——本计划不再单独停下等批准，按阶段直接实施；Liais LIA-571。
- 普查（探索用，不作验收证据）：`_ref/progress/crates-reorg/script/modgraph.py` 把每个上下文的顶层模块当节点，统计生产代码的
  模块级引用（`evidence/modgraph/`）；`misplaced.py` 列出与别的上下文耦合多于与本上下文的模块（`evidence/misplaced.tsv`）。
- 进度：S1、C1、C3 于 2026-10-31 完成，C2 取消（§5）；C4 的 W1–W2b 完成（§6）；2026-10-31 纠偏，后续顺序见 §7。门禁结果见
  `_ref/progress/crates-reorg/README.md`。
- 验收只认 Rust 工具链与真实二进制：`just typecheck`、`just lint`、`just test`、`just typecheck-probe`、`just resource-probe`、
  `just verify --full`（上游 216 项、七项差分）。依赖方向以 `Cargo.toml` 为准、由 rustc 保证；Python 脚本（`tests/source/*.py`、
  `_ref/.../script/*.py`）只用于探索与保持既有门禁通过，不作设计依据，也不作“改对了”的证据（§7）。

## 1. 现状

- 22 个上下文 crate 在 `src/<ctx>/`（`Cargo.toml`、包装根 `lib.rs`、模块树 `mod.rs`），7 个独立 crate 在 `crates/`。
- 生产代码行数（不含测试与注释）：command 36k、ui 30k、emulator 15k、mux 15k、platform 11k、format 10k、tty 10k、server 9k、
  kernel 9k，其余都在 6k 以下，buffer、deadline、connection、resource_probe 不到 1k。
- 内聚问题（模块级引用，生产代码）：
  1. **命令执行与交互混在一个 crate。** `command/interaction`（按键分派与 window mode 控制器，13.6k）对 ui 有 294 处引用，对本 crate
     只有 84 处；而命令队列（`queue/continuations.rs`）、prompt 分派、spawn/editor 回调、`send-keys` 又反过来点名它——command 内部
     执行内核、交互控制器、handler 三层互相引用。
  2. **window mode 拆在两处。** 模型与视图在 `ui/mode`（18.6k），控制器在 `command/interaction/mode`（19.5k 含测试）；ui 内 mode、
     prompt、pane 三个模块互相引用（mode→pane 5、pane→mode 10、mode→prompt 10、prompt→mode 3）。
  3. **platform 是杂物箱。** 一半是 strftime（`calendar`、`formatter`、`spec`、`era`、`time_writer`、`time_locale`、`time` 与生成的
     `lc_time` 表，只依赖 text、jiff、pure-rust-locales），其余是日志、fnmatch/glob、regex、shell、PTY、`close_from` 等 OS 适配。
  4. 一批小模块只有别的上下文在用（`misplaced.tsv` 的 only_used_by_one_ctx 列），要逐个核对后归位。

## 2. 决定

| # | 决定 | 理由 |
|---|---|---|
| 1 | 每个上下文 crate 搬到 `crates/soma-<ctx>/`：`Cargo.toml`、`AGENTS.md` 在 crate 目录，源码（包装根 `lib.rs` 与模块树 `mod.rs` 及子模块）在 `src/` | 与已有独立 crate 同一布局；`src/` 只剩二进制入口与整树检查的根 |
| 2 | ~~保留 `crate::<ctx>::…` 路径约定与包装根~~（2026-10-31 作废，见 §7：理由是为了让整树 crate `soma-reach` 继续工作，而 soma-reach 本身要删） | 原理由：整树死代码检查 `soma-reach` 把全部上下文编成一个 crate，靠这一约定解析路径 |
| 3 | 搬移与重组分开提交：先纯搬移（S1），再逐项内聚重组（C1…），每步门禁全过 | 搬移是机械的，重组要读代码；混在一起出错时分不清原因 |
| 4 | 历史设计与性能记录（`docs/*-design.md` 的取证段、`docs/parser-perf/**`）不改旧路径 | 它们记录当时的树；现行文档（各 `AGENTS.md`、`README.md`、`tests/README.md`、`DIFF.md`、`docs/devguide.md`）与工具全部改到新路径 |

## 3. 阶段

| 阶段 | 内容 | 退出条件 |
|---|---|---|
| S1 | `git mv src/<ctx> crates/soma-<ctx>`（源码进 `src/`）；workspace 成员与依赖路径；`[lib] path` 改默认；`src/reach.rs` 用 `#[path]` 指向各 crate 的 `src/mod.rs`；`include_str!` 相对路径；`tests/source/check.py` 的上下文前缀与源码树、`known/*.txt`、`pod-structs.txt`、`ipc_boundary.py` 与其测试；现行文档 | `just typecheck`、`just lint`、`just test`、`verify --full` 全过 |
| C1 | 新独立 crate `soma-time`：platform 的 strftime 栈整体搬出（calendar、formatter、spec、era、time_writer、time_locale、time、lc_time），只依赖 soma-text、jiff、pure-rust-locales；使用方（format、ui、command、app）改依赖 | 同上；platform 不再依赖 jiff、pure-rust-locales（若无别的用处） |
| C2 | 只服务进程的 OS 适配归 process：`platform/pty`、`platform/close_from` 等（逐个核对使用方） | 同上 |
| C3 | 单一使用方的小模块归位：按 `misplaced.tsv` 逐个读代码确认概念归属后搬，概念上属于共享内核的不搬 | 同上；每个搬动在结果里写一行“放哪、为什么” |
| C4 | command 拆成执行内核、交互（按键分派与 mode 控制器）、命令 handler 三层：先写设计（队列执行对命令表与续接的反向调用如何去环），再实施 | 设计写进本文 §6 后实施；依赖无环、门禁全过 |
| C5 | window mode 模型与控制器的内聚（`ui/mode` 与 `command/interaction/mode`）：在 C4 的层次上定 | 同上 |

## 4. C1：`soma-time`

- 放哪、为什么：独立 crate `crates/soma-time/`（与 `soma-text` 同类，不进上下文矩阵）。日历转换与 C 语义的 strftime 是纯值计算，
  只依赖 soma-text、jiff、pure-rust-locales，与 platform 其余的 OS 适配没有共同的变化原因；它对应的是 libc 的
  `localtime_r`/`gmtime_r`/`ctime_r`/`strftime`，不是 tmux 的某个源文件。
- 搬入：`calendar`、`formatter`、`spec`、`era`、`time_writer`、`time_locale`、`lc_time/` 保持原名；`time.rs` 改名 `conversion.rs`，免得
  crate 里出现 `soma_time::time`。crate 根导出 `Calendar`、`TimeLocale`、`localtime`、`gmtime`、`ctime`，与原先 `platform` 的
  导出一致；其余仍是 crate 私有。
- 使用方 format、ui、command、app 的 crate 根写 `use soma_time as time;`，代码写 `crate::time::…`（同 text、terminfo）。依赖矩阵加边
  标签 `time`，只授予这三个上下文（app 全有）；`STANDALONE_DEPS` 为 soma-text、jiff、pure-rust-locales。
- platform 去掉 pure-rust-locales，保留 jiff（日志时间戳仍用）。
- 新 crate 的公开 API 按 `doc-examples` 规则每项带围栏示例。

## 5. C2、C3：逐个核对后的归位

C2 取消。核对使用方后，`platform/pty`（`open_pty`，glibc `openpty`）、`platform/close_from`（`compat/closefrom.c`）、
`platform/system`（`system(3)`）、`platform/glob`（`glob(3)`）都是 libc/compat 的等价物，正是 platform 的概念；生产使用方只有一个
不改变这一点。`open_pty` 还被 8 个 crate 的测试和 platform 自己的 `osdep_linux` 测试使用，搬进 process 会让 platform 的测试反向依赖
process。`platform/environment`（`log_environment`）要同时用 kernel 的 `Environment` 与 platform 的日志宏，只能在 platform。

C3 按 `misplaced.tsv` 逐个读代码，只搬三项；其余保留并写明理由：

| 项 | 放哪、为什么 |
|---|---|
| `tty/dispatch.rs`（`project_ranges`，18 行） | 并进 `ui/screen_dispatch.rs` 作私有函数：tty 自己不用它，唯一使用方是 ui 的屏幕派发（把 mux 可见区间投成 emulator 绘制区间） |
| `mux/pane_input_modes.rs`（`PaneKeyInput`） | 并进 `command/interaction/pane_input.rs`：它是 `send_key`（C `window_pane_key()`）的入参记录，mux 不用，全部使用方在 command |
| `format/box_drawing.rs`（`BoxDrawing`，C `screen_write_box()`） | 搬到 `ui/box_drawing.rs`：format 自己不用它，6 个使用方文件全在 ui（菜单与 mode 树）；放 format 只因它要同时看到 emulator 写屏与 `format_draw`，ui 也都看得到 |

保留（概念上属于所在上下文）：kernel 下各项（共享内核，`kernel/name` 另有 app 指南的明确决定）；server 的
`client_flags`/`pane_create`/`window_menu`/`custom_layout`/`client_requests`/`monitor_reports`/`client_lifecycle`/`session_lock`
（server 应用服务，由上层 command、connection、app 调用，是设计好的方向）；`format/scrollbar_style`（format 展开）、
`config/scrollbar_style` 与 `config/environment`（读选项定义的配置规则）；`client/sort`（DDD 计划“`ui/sort.rs` 按对象拆分”的决定）；
`format/format_borrow`、`connection/dispatch`、`command/pane_lifecycle`（由 app 组合根装配或调用）。

## 6. C4/C5 设计（2026-10-31，lead）

### 6.1 取证

`_ref/progress/crates-reorg/script/command-edges.py`（探索用）列出 command 顶层分组之间的 `crate::command::…` 引用，结果在
`evidence/command-edges.tsv`；脚本只按顶层 `#[cfg(test)] mod` 截断，下列每条都已逐个读代码确认是生产代码（脚本报出的
`args → table`、`queue_item_handle → key_bindings_dispatch`、`queues → finish_startup` 在测试模块里，不算）。

执行核心（queue、args、parser、target、wait、`CmdCtx`、`CommandBorrow`）向上的生产引用只有五类：

1. **命令执行**：`queue_item_handle` 调 `table::dispatch`，并用 `table::{CmdExec, CmdResult}` 两个类型（C `cmd_entry->exec`）。
2. **续接分派**：`queue/continuations.rs` 的 `dispatch`/`cancel` 是封闭 `Continuation` 的唯一 match，分支点名 configuration
   （启动屏障）、`flow::source_file`、`interaction::key_dispatch`（DispatchKey）、`interaction::mode::list::prompt_accept`、
   `prompt::dispatch::status_key`、`CopyJobs::{start,cancel}`、`SourceFiles::cancel`（C `cmdq_get_callback1` 的回调指针）。
3. **借用包持上层仓库**：`CommandBorrow` 的 `file_operations`、`run_shells`、`source_files`、`copy_jobs` 字段的类型定义在
   handler 与 interaction 模块里（`tree_continuations` 来自 ui，在下层，不成问题）。
4. **命令状态持上层数据**：`CommandState` 持 `flow::if_shell::IfShellCompletions`。
5. `parser/entry.rs` 用 `table::cmd_get_alias`，它只是 `config::options::command_alias` 的重导出，直接改导入即可。

交互层（`interaction/*`、`prompt/dispatch.rs`、`spawn`、`configuration`）向 handler 的生产引用：`drag.rs` 调
`pane::{join,split,resize}` 的三个鼠标辅助函数（只有 drag 用）；`key_dispatch` 调 `prompt::command::set_pane_prompt`
（C `window_pane_set_prompt`，在 window.c 而不是 cmd-command-prompt.c）；`prompt/dispatch.rs` 调 `prompt/{command,confirm}.rs`
里的输入策略；`copy_jobs` 调 `jobs::release`。handler 指向交互层的引用（6 个 handler 用 `ModeEntry` 进 mode，`send-keys` 用
key/mode 分派与 `send_key`，`resize-pane` 用 drag）是正常方向。

### 6.2 决定：command 拆成三个 crate

| crate | 内容 | 对应 C | 依赖 |
|---|---|---|---|
| `soma-command`（保留名字与 `crate::command::…` 路径） | 队列循环与 item 句柄、`CmdCtx`、args、parser 薄驱动、target、wait、`CommandBorrow`，以及命令侧各仓库的**数据**（run-shell、source-file、file-operation、copy-job、if-shell completions） | `cmd-queue.c`、`cmd-find.c`、`arguments.c`、`cmd-parse.y` 驱动 | 现有下层 |
| `soma-interaction`（新上下文 `interaction`） | 按键分派、全部 window mode 控制器、pane 输入路由、drag（连同三个鼠标辅助函数）、copy job 启动、prompt 投递与输入策略（含 `set_pane_prompt`）、spawn（含 editor）、configuration | `server-client.c` 按键路径、`window-*.c`/`mode-tree.c` 的 key/command 部分、`status.c` prompt 回调、`spawn.c`、`cfg.c` | command |
| `soma-handlers`（新上下文 `handlers`） | 92 个命令 handler、命令表的执行绑定 `dispatch`、续接分派、file-operation 交付、job 事件分派 | `cmd-*.c`、`cmd.c` 表 | command、interaction |

放哪、为什么：执行核心不认识任何具体命令（C 里 `cmd-queue.c` 只经 `cmd_entry->exec` 调 handler）；交互层是“终端用户怎样触发命令”
（按键、mode、prompt），它入队命令但不执行具体命令；handler 是每个命令自己的效果。三者的变化原因不同，现在却互相点名。

**唯一接缝：静态执行表。** `soma-command` 定义
`pub struct Executor { command: fn(CommandId, &Command, &mut CmdCtx) -> CmdResult, continuation: fn(CommandBorrow, QueueItemId, Continuation, &mut ServerIo) -> CmdResult, cancel: fn(CommandBorrow, Continuation), file_event: fn(&mut FileOperation, CommandBorrow, Option<ClientKey>, ClientFileEvent) -> usize }`
（第四个绑定由 W2a 加入：client 文件传输机制——仓库、准入、三个交付入口——在核心，拒绝准入时也要当场跑业务回调，
所以各命令的文件回调体经它上行，对应 tmux `file.c` 的回调指针 `cb`），
`soma-handlers` 提供 `pub static EXECUTOR`，app 在唯一装配点 `CoreState::command_borrow()` 把 `&EXECUTOR` 放进 `CommandBorrow`。
这是 C 的 `cmd_entry->exec` 与 cmdq 回调指针的直接对应：函数指针、无 `dyn`、不点名根，不是 trait 端口，`port-shape` 规则不变。
测试构建里已有的 synthetic handler 探针（`table/registration.rs` 的 `probe`）随 `dispatch` 进 handlers。

**数据下沉，行为留上层**（沿用 soma-queue 的先例：`QueueItem`、`Continuation` 是数据在下层，分派在 command）：第 3、4 类仓库的
类型（槽表、记录、payload）移到 `soma-command`，读写它们的业务体留在 interaction/handlers，经仓库的公开数据步骤操作。

**C5 结论：mode 模型/视图留 ui，控制器全部进 soma-interaction，不合并。** server（`pane_mode` 进入/退出编排、
`window_lifecycle::free_pane_modes`）与 ui 自己的重绘、状态行都在 command 之下使用 mode 模型；控制器要入队命令、开 prompt、
起 editor，必须在 command 之上。合并要把 server → mode 倒过来，代价远大于收益；拆分本身对应 C 里 VIEW 回调与 key/command 回调的分工。
C5 的内聚收益由“控制器集中到一个 crate”取得。

### 6.3 测试归位

W2b 之后按将来的三层数（2026-10-31）：核心 182 个测试，其中 147 个所在文件驱动命令队列（`cmdq_next`、`run_role`、`IoFixture`、
binding/argv 准入）；交互层 280 个（169）；handler 177 个（146）。拆开后核心与交互层看不到 handler，开发依赖反指会编出两份
`soma-command` 类型，所以**驱动真实命令的测试不能留在下两层**。按 `docs/test-placement-design.md` §3 逐个归位：

- 断言的是队列、按键分派、mode、prompt 自己的规则，真实命令只用来搭场景或当载荷 → 留在原文件，改用本层夹具：核心的
  `test_support` 给 `CommandFixture` 一个**测试执行表**（现有 synthetic handler 探针扩成按名字绑定的测试命令），像 parser 的
  `ParserFixture` 回答挂起协议那样回答队列的上行。
- 断言的是某条命令的效果 → 搬到该命令 handler 文件的 `mod tests`。
- 只有组合根能搭的场景 → app。

`CommandFixture::borrow()` 现在点名 `table::EXECUTOR`，拆分后核心夹具改收执行表参数，handler 层夹具组合它并填真表。

### 6.4a W3 的做法

W3 与测试归位合成一组 flip 波：先建两个 crate 的骨架并改生产路径（ast-grep 机械改写 `crate::command::{interaction,spawn,
configuration}` → `crate::interaction::…`、handler 分组 → `crate::handlers::…`，`table::CmdExec` 等改指核心），再用
`just check-crate-tests soma-command`、`soma-interaction` 让编译器列出够到上层的每个测试，lead 按上面三条逐个裁定写进派工书，
按文件所有权分卡并发。收口时一次全量门禁。

### 6.4 波次（每波 `just verify --full` 全过）

| 波 | 内容 | 退出条件 |
|---|---|---|
| W0 | lead 普查：五类接缝的全部调用点、四个仓库与 if-shell completions 的字段与方法、6.3 的测试普查；出 W1–W2 派工书 | 普查进 `evidence/`，派工书过 brief-check |
| W1 | 单 crate 内建 `Executor`：队列与续接经它调用，`continuations.rs` 的 match 与 `table` 的绑定移到 handler 侧模块；`cmd_get_alias` 改导入 | 行为不变；执行核心不再点名 `table::dispatch` 与续接 owner |
| W2a | 单 crate 内把在途状态仓库下沉到核心模块 `command::pending`（tmux 的 `cmd_*_data`）：run-shell 状态与仓库、if-shell 状态与 completions、source-file 状态/仓库/完成记录、`FileOperation` 与其仓库（含 `LoadBufferCompletion`）、copy job 仓库、`jobs::release`、`PaneInputRequest`（`window_pane_start_input`）；它们只用核心与下层。`FileOperation` 的分派与准入改成留在上层的自由函数（inherent impl 必须跟类型） | `command-edges.py` 显示 `CommandBorrow`、queue、pending 不再引用 handler 与 interaction 模块 |
| W2b | prompt 拆成 handler 与交互两半：`command-prompt`、`confirm-before` 的执行函数与 `CMD_*` const 留 handler，其余（输入策略 `handle_input`、`cmd_confirm_before_callback`、`set_pane_prompt`、`set_status_prompt`、安装与配置、`prompt/dispatch.rs`）进 `interaction/prompt/`；drag 用的三个鼠标函数连同只服务它们的私有几何辅助函数移进 `interaction/drag.rs`；测试按被测函数归位（派前 lead 逐个列出私有接触点） | `command-edges.py` 显示交互层不再引用 handler 模块 |
| W3 | flip 波物理拆分：两个新 crate 的 `Cargo.toml`/`lib.rs`（正常 crate，见 §7 F），路径改写（ast-grep）、各 `AGENTS.md` | 三个 crate 按 `Cargo.toml` 的依赖编译通过（soma-command 不依赖另两个、soma-interaction 不依赖 soma-handlers），这才是 W2 “没有向上引用”的证明；全量门禁 |
| W4 | 测试归位（6.3） | `just test-list` 前后按测试名 diff 只有路径变化 |

W2a/W2b 的退出条件用的是探索脚本 `command-edges.py`，只说明脚本没找到向上引用，不是证明；证明在 W3 由 rustc 给出。

## 7. 纠偏（2026-10-31，用户指出）

用户原话：「soma connection的依赖，有点离谱吧」「reach.rs 这个写的是啥玩意儿，又来个巨大的」「去掉了unit搞出了reach，你在干什么」
「不要使用check.py 这种理解好弱的脚本来解决问题」「这里你用rmux类似bin的写法」「清理掉你那些奇奇怪怪的用python来约束rust repo状态的
脚本，我宁愿用linter和clippy啊，或者自己写对应的rust linter而不是这些正则脚本」。

错误的根子是同一个：把脚本与它的规则当前提，让架构去迁就（为了保住“未被别的 crate 使用的 pub”检查留下整树 crate；按
`ALLOWED_DEPS` 的思路给 connection 单开 crate；拿正则脚本当完成判据）。改正：

- **约束只用 Rust 工具链**：依赖方向 = 各 `Cargo.toml`，由 rustc 强制；可见性、死代码、风格由 rustc/Clippy lint（`[workspace.lints]`、
  `clippy.toml`）与 `typos` 承担。编译器没有的规则，要么写 Rust lint，要么放弃，不写正则脚本。
- **R（已完成）**：删除 `soma-reach`（`tests/reach/`、`src/reach.rs`）。根 package 与 rmux 一样只有薄的二进制入口 `src/main.rs`，
  链接各 lib crate。workspace `unexpected_cfgs` 去掉为整树 crate 开的 `test-support` 豁免。
- **T（已完成）**：删除 `tests/source/` 全部正则规则脚本与棘轮名单（`check.py` 及其 30 条规则、`ipc_boundary.py`、六个扫描器、
  `known/*.txt`、`pod-structs.txt`）；verify 去掉 `source-rules`、`ipc-boundary` 阶段，改为 `typos` 阶段（`just spellcheck`，合法缩写
  登记在 `typos.toml`）。门禁 `_ref/tmp/verify-tests-cleanup` 全 PASS（216/216，3628/3628），证据 `evidence/tests-cleanup-gate/`。
- **C6（已完成）**：soma-connection 并回 `crates/soma-app/src/connection/`。它是 server 角色的入站适配器，只有 app 用、依赖闭包是全系统，
  与 client 角色的分派对称地放在 app。
- **L（已完成）**：规则落到工具：`rustfmt.toml`（导入粒度与分组）、`clippy.toml`、`[workspace.lints]`（rustc 与 Clippy 各项，清单与
  例外原则见 `docs/rust-coding-style.md` §13）、`deny.toml` 与 `just deps-check`（cargo-shear、cargo-deny）。
- **F（已完成）**：各 crate 改成正常 crate：原 `mod.rs` 即 `lib.rs`，去掉 `#[path = "mod.rs"] pub mod <ctx>` 包装与 `crate::<ctx>::` 前缀，
  依赖写 `use soma_<dep> as <dep>;`；app 入口模块改名 `entry`（`main` 触发 `special_module_name`）。存量代码按上述 lint 清理到
  `just lint`、`just typecheck`、`just typecheck-probe` 与 `usdt-probes` 检查零告警。
- **风格规范（已完成）**：`docs/rust-coding-style.md` 按 Google Rust 风格指南全文重写，每节末尾补“Soma 加严”。用户四项裁定：
  允许 unstable 特性；rustfmt `max_width = 113`；打开公开 API 文档（rustc `missing_docs`）；成套 API 与 `Default` 按 Google 改
  （Clippy `new_without_default`、`len_without_is_empty` 设为 warn，补 `impl Default` 与 `is_empty`）。
- **D 去重导出（已完成，取代 F 的别名写法）**：用户原话「crates/soma-ui/src/lib.rs 这种re_ex/import严令禁止，这个只有在compat做根据不同
  版本/导入不同macro做兼容才会需要」「不只是是这个其他所有的都不允许」。全仓删除 `pub use`/`pub(crate) use`/`pub(super) use`、根别名
  `use soma_<dep> as <dep>;` 与根导入，使用方一律写定义处路径（`use soma_kernel::geometry::Size;`）；唯一保留 3 处 cfg 孪生选择实现
  （compat 例外）。改写用 syn 写的一次性 codemod（`_ref/script/dereexport/`），只做改写，完成判据是 `just lint`、`just typecheck`、
  `just typecheck-probe`、`usdt-probes` 检查与 doctest 零告警。kernel 的 `slots` 转手模块删除，用到 slot 的 crate 直接依赖 `soma-slots`。
- 然后 C4 W3（拆 soma-interaction、soma-handlers），新 crate 直接按正常 crate 建，完成判据是 rustc 按 `Cargo.toml` 编译通过且零告警。
  按 D：新 crate 不做根导入，`test_support` 只放本 crate 的夹具或转调函数，不重导出下层的 `test_support`。
  **已完成（2026-11-01）**：三个 crate 按 `Cargo.toml` 编译通过，W4 的测试归位随 W3 一起做完（结果与搬迁清单见
  `_ref/progress/crates-reorg/README.md`）。W3.5 预设要裁的依赖边逐条核对后都有生产引用，属于真实依赖；只删了 cargo-shear
  报出的 5 条未用依赖。
