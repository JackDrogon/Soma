# Soma：C2Rust 到 Rust 惯用实现的完整迁移计划

状态：计划已完成并通过一次独立可执行性审查；迁移执行已获单独授权并开始，未勾选任务仍未实施或验收。

## TL;DR (For humans)

目标是保持固定 tmux 的用户可见行为，将 C2Rust 翻译核逐步改造为模块边界明确、
类型定义唯一、表示私有、所有权可解释的 Rust 实现。顺序是模块聚合和接口封装，
然后域内表示与资源所有权迁移，最后清除过渡设施并按实际收益决定是否拆 crate。
不永久冻结生成代码，也不通过目录搬迁、增加 wrapper 或单纯减少 unsafe 数量宣称完成。

计划编写时的授权仅覆盖计划本身；后续用户已单独授权执行迁移。提交和发布仍是分别需要明确授权的操作。

计划包含 7 个实施 Wave、32 个工作包与 4 个最终验证任务。前 7 个工作包建立基础并完成
environment 试点，随后用类型闭包与领域边界解开实际耦合，再完成全部剩余域和根 owner。
最重要的阶段区别是“已组织 / 已封装 / 已转换”；只有最后一种才能计入全仓迁移完成。

最终仍可以是单 crate。目标不是目录或 unsafe 数字变好看，而是一个模块更换私有实现时，
调用者不再被迫复制其结构、操作其字段或重声明其链接符号。

## Scope

### 基线与证据

- 计划编写基点：`f4db73ee80c0139352d11d64f02132cfd643ae26`；执行基点更新为
  `1c732654a35276dde59eddf7094950bc65067b49`（仅 prefix unused C-ABI callback parameters）。
  Task 2 仍须针对执行工作树重建完整行为基线，不能用该说明代替验证。
- 兼容基线：tmux `e880cf63e0a9fe095d7c5d313761520fb1a8653c`，`next-3.9`。
- 当前平台与工具链：Linux x86_64 GNU、edition 2024、`nightly-2026-03-03`。
- 当前 crate：`soma` 同时输出 `rlib`、`staticlib`，二进制名仍为 `tmux`。
- 工作树存在本任务之外的未提交改动。执行时必须重新记录 HEAD、diff 和源码身份，
  不使用本计划基点或旧测试成绩假冒当时工作树的验证结果。
- 设计依据：`src/lib.rs`、`src/main.rs`、`src/environ.rs`、`src/cmd.rs`、
  `src/cmd_parse.rs`、`src/session.rs`、`src/process_spawn.rs`、`tests/layout_consistency.rs`。
- 约束入口：`AGENTS.md`、`docs/devguide.md`、`tests/README.md`、`DIFF.md`。
- 补充调研：`_ref/progress/rust-idiom-migration/README.md` 与
  `_ref/progress/rust-idiom-migration/evidence/privacy-boundary/NOTE.md`。
  这些是可选背景，执行契约以本文件和正式仓库文档为准。

### 必须交付

1. 每个生产模块都有明确的领域 owner；跨域通过显式 Rust 接口协作。
2. 关闭不必要的公开模块树，内部测试不再迫使实现成为公开 Rust API。
3. 相同应用概念采用唯一类型定义，不再靠多份 `repr(C)` 布局和内部 self-FFI 接起来。
4. 封装后逐域迁移存储、错误和资源所有权，并删除被替换的实现。
5. 完成所有遗留调用者和过渡桥的收尾，不把 environment 或单个命令试点当作全仓完成。
6. 建立与最终代码形态相符的测试、lint、格式、工具链和来源映射治理。

### 不顺带做

- 不增加 AI、插件、远程服务、Web UI 或任何新产品功能。
- 不借 Rust 化修改 CLI、选项/格式语义、control mode、按键、错误、退出码和终端行为。
- 不重新引入 native tmux core、libevent/ncurses fallback 或 Tokio/mio fork。
- 不改 terminfo 默认搜索优先级、平台支持范围或分发策略；这些是独立的产品决策。
- 不默认改成多线程、actor、全 async 或 `Arc<Mutex<_>>` 模型；不宣称未测得的性能收益。
- 不自动重跑生成器覆盖当前手写改动，不重写、删除或“修正”已归档的历史证据。
- 不为目录整齐建立通用 `types`/`shared` 大杂烩或要求普通模块形成严格 DAG。

### 三个不同的完成层级

| 层级 | 必须成立的事实 |
| --- | --- |
| 已组织 | 文件归组、职责明确；仍可能保留原 C 风格实现 |
| 已封装 | 一个类型 owner，表示私有，正常调用经过 Rust 路径，不再泄漏内部 entry/链表布局 |
| 已转换 | 内部已完成 Rust 表示和所有权迁移，旧实现删除；剩余真实 OS/ABI unsafe 边界有明确证明义务 |

`pub(crate)` 不会隐藏 `no_mangle` 符号。每个域必须同时检查 Rust 可见性、链接符号、
重复 nominal 类型和直接字段访问。`extern "C" fn` 的 callback 调用约定可以暂时保留，
它与“通过 foreign declaration 调用本 crate 的同名实现”不是一回事。

### 完整源码归属表

这是计划基点的全量归属规则，不是一次性搬迁指令。路径省略的 `src/` 前缀均指仓库源码目录。
每个现有 `.rs` 必须恰好命中一个主 owner；新增文件随实现进入同一清单，不能留在无 owner 的 legacy/shared 目录。
测试文件随被测模块迁移；下表的“分拆”表示同一原文件的不同职责落入明确目标，来源映射允许一对多。
本轮 `rg --files src` 得到 186 个 Rust 文件，包含伴随测试；这是计划时快照，不是执行时硬编码的新文件上限。

| 目标 owner | 当前文件或完整匹配规则 | 分工与例外 |
| --- | --- | --- |
| 根入口 | `lib.rs`、`main.rs` | 仅模块接线和薄入口；starter `greet` 在确认无消费者后删除 |
| `environment` | `environ.rs` | storage 与 session/options policy 分开，不再暴露 entry |
| `command` | `cmd.rs`、`arguments.rs`、全部 `cmd_*.rs` | `cmd_parse`、`cmd_queue`、`cmd_find` 为 core，其余为私有 handlers；一个文件可能注册多条命令 |
| `config` | `cfg.rs`、`options.rs`、`options_table.rs`、`key_bindings.rs`、`key_string.rs` | 配置加载、schema、继承/覆盖和绑定，不迁入一个通用 map 工具包 |
| `format` | `format.rs`、`format_draw.rs`、`regsub.rs`、`json.rs`、`fuzzy.rs` | 表达式与字节处理；render context、job provider 经窄接口传入 |
| `events` | `events.rs`、`events_payload.rs`、`hooks.rs`、`monitor.rs` | 事件、hook 与订阅；monitor 的跨对象查询通过 owner view |
| `mux` | `session.rs`、`window.rs`、`layout.rs`、`layout_custom.rs`、`layout_set.rs`、`resize.rs`、`names.rs`、`alerts.rs`、`window_visible.rs`、`spawn.rs` | session/window/winlink/pane 图及创建/布局策略；spawn 的 child trampoline 属于 process |
| `terminal` | `attributes.rs`、`colour.rs`、`style.rs`、`utf8.rs`、`utf8_combined.rs`、`hyperlinks.rs`、`grid.rs`、`grid_reader.rs`、`grid_view.rs`、`input.rs`、`input_keys.rs`、`screen.rs`、`screen_write.rs`、全部 `tty*.rs`、`terminfo.rs`、`terminfo/*.rs`、`input_allocation_tests.rs` | 分 values/grid/screen/input/tty/terminfo；不重写成 Ratatui，不更改终端契约 |
| `ui` | `menu.rs`、`mode_tree.rs`、`popup.rs`、`prompt.rs`、`prompt_history.rs`、`status.rs`、`screen_redraw.rs`、`sort.rs`；`window_border.rs`、`window_buffer.rs`、`window_client.rs`、`window_clock.rs`、`window_copy.rs`、`window_customize.rs`、`window_panes.rs`、`window_switch.rs`、`window_tree.rs` | modes、覆盖层、状态和展示排序；sort 是业务对象排序，不是 OS 功能 |
| `control` | `control.rs`、`control_notify.rs` | 有文档的公开 control-mode 契约 |
| `ipc` | `compat/imsg.rs`、`compat/imsg_buffer.rs` | 私有 transport/frame/FD passing；另从 proc/file 中接收对应职责 |
| `process` | `proc.rs`、`job.rs`、`process_spawn.rs`、`process_spawn_pane.rs`、`process_spawn_tests.rs` | proc 的进程/信号部分保留，peer/frame 部分在任务 22 分拆至 ipc |
| `app` | `tmux.rs`、`client.rs`、`server.rs`、`server_acl.rs`、`server_client.rs`、`server_fn.rs`、`file.rs`、`paste.rs`、`log.rs` | client/server 根 owner 与编排；file 的 message/FD 搬运在任务 22 分拆至 ipc，paste buffer 的领域操作保持独立子模块 |
| `runtime` | `runtime/*.rs`、`trace.rs` | 现有 reactor/buffer/signal/slots 与可选观测；不增加 payload 采集 |
| `platform` | `libc_bindings.rs`、`osdep_linux.rs`、`xmalloc.rs`、`compat/*.rs` 排除 `imsg.rs`/`imsg_buffer.rs` | 真实 OS/C ABI 与必要兼容算法；本地 Rust compat provider 最终用 Rust 调用，不借此保留 self-FFI |

需要拆开的原文件先按主 owner 迁位，再在专属任务中分拆；不允许两个域同时拥有同一状态。
`ui`、`events`、`config`、`format`、`ipc` 不是新增产品功能，而是先前粗粒度目录草案中未单列的既有职责。

## Verification strategy

执行阶段采用“先锁定契约，再保行为重构”的策略；发现 bug 时先取得定向失败证据，
不得顺手改变未授权行为或扩大既有测试适配。每个阶段都必须有可复现的正向和失败路径。

### 通用验证层

| 标记 | 执行内容 | 成功证据 |
| --- | --- | --- |
| V0 | 接口可见性、类型身份、内部符号和 bridge 清单检查 | 正向调用可编译；非法私有访问因 E0603 等预期原因失败；无退役链接名 |
| V1 | 受影响域的定向单元/契约测试 | 正常、边界、失败和释放路径均通过；原始字节与错误没有被归一化掉 |
| V2 | ABI、布局、源路径和所有权 source guards | 未迁移消费者仍有完整覆盖；已退役检查有明确替代证明 |
| V3 | 隔离 CLI/server、真实 PTY、control、process 回归 | 精确输出/退出状态、部分 I/O、断连与清理证据，不只看源码 |
| V4 | 固定上游的相关 case | 固定输入、单次运行、原断言和超时、明确 binary 身份 |
| V5 | debug/release 全量及 all-features | 全部必需阶段通过，保留首次失败、不可变 binary 和退出状态 |
| V6 | 格式、Clippy、unsafe/导出/来源清单最终治理 | 全仓检查通过或仅存在明确批准且局部限定的 ABI 命名等例外 |

基线与每个完成域的 checkpoint 使用 V5；小切片先运行 V0-V4 的相关部分。
不是每个文件移动后都重跑完整上游，也不能跳过完成域的完整验证。

执行命令的基础形式如下。实施者须先核对当时目录和入口；仅允许更新文件落点，不能借更新命令缩小范围：

```sh
cargo check --workspace --locked --all-targets
cargo test --workspace --locked --all-targets
just verify --full
cargo test --workspace --locked --release --all-targets
cargo test --workspace --locked --all-features --all-targets
bash tests/upstream/run-regress.sh --source "$TMUX_SOURCE" --binary "$RELEASE_SNAPSHOT" --jobs 64 --all
```

`TMUX_SOURCE` 必须通过 `tests/upstream/tmux-regress.sha256` 验证，不能使用未记录版本。
`RELEASE_SNAPSHOT` 必须是刚成功构建产物的只读副本，并记录 SHA-256，不连接默认/共享 socket。
`just verify` 的快照语义继续保持，不能因并行 Cargo 重链接而换掉正在测试的 binary。

定向命令使用下面的形式；任务中的 case 列表不是描述性别名，而是固定 source 的 `.sh` basename：

```sh
cargo test --locked --test module_boundaries
cargo test --locked --lib '<domain>::'
bash tests/upstream/run-regress.sh --source "$TMUX_SOURCE" --binary "$SNAPSHOT" --jobs 64 environ environ-update new-session-environment
bash tests/e2e/cli-smoke.sh --binary "$SNAPSHOT"
bash tests/e2e/run-pty.sh --binary "$SNAPSHOT"
bash tests/e2e/process-spawn.sh --binary "$SNAPSHOT"
bash tests/e2e/bootstrap.sh --binary "$SNAPSHOT"
bash tests/e2e/control-disconnect.sh --binary "$SNAPSHOT"
bash tests/e2e/control-backpressure.sh --binary "$SNAPSHOT"
bash tests/e2e/terminfo.sh --binary "$SNAPSHOT"
```

`module_boundaries` 在任务 4 新增；测试内移后的布局/ABI 检查通过 `cargo test --lib` 的实际模块名运行。
凡采用 filter 或 `format-*.sh` 一类 case 家族，先从固定 runner 的 `--list`/测试清单中解析成显式集合，
保存选中清单，匹配数必须大于零且 completed 等于 selected；不能把 shell 未展开的通配符传进去。
资源所有权阶段还须使用 `tests/README.md` 的 `soma_internal_resource_probe` 构建与 e2e 入口，
立即冻结 diagnostic binary；其结果不冒充普通构建或性能验收。

### 验证纪律

- Cargo 产物仍放默认 `target/`，不设置 `CARGO_TARGET_DIR`。一次性 fixture、socket 和日志用
  `_ref/tmp/<owned-run>/`；可复现的验收索引与保留证据放
  `_ref/progress/rust-idiom-migration/evidence/<task-id>/<run-id>/`。
- 以下工作包中的 `E(N)` 表示上述 `evidence/task-N/<run-id>/`，其中记录精确命令、源码身份、
  binary hash、exit code、stdout/stderr、首次失败及清理结果。不得只写一个 PASS 文本。
- 所有前台程序设显式 timeout；预计超过 240 秒的构建或测试用 `long-running-task` 的有界后台 worker，
  总 deadline 明确、控制调用短时返回，不反复 polling 或用 sleep 占住会话。
- 真实运行入口保留 bwrap 隔离、私有 HOME/TMPDIR/socket；namespace 中 `/tmp/work` 只能映射本次 owned run。
- 正向、畸形输入、失败、断连和回收分别验证。negative control 必须因预期原因失败，不能把语法错误、
  缺工具或超时误当成“私有性/失败路径检查通过”。
- OOM/fork/exec、signal handler、FD 所有权、C/Rust allocator 配对继续遵守 `DIFF.md` 和开发指南。
- 现有性能预算与历史 FAIL 不变，不由本计划自动恢复性能专项或更改预算；不将功能通过解释为性能通过。
  热路径表示/算法变化须记录开销风险，任何性能收益声明都需要同工作量、同 profile 的测量。

### 测试如何随架构演进

`tests/layout_consistency.rs` 的 120 份布局检查用于保护当前重复表示，不是要求永久保留 120 份结构。
每次合并时必须建立“旧声明/旧断言 → 唯一类型/新证明”的对应关系：未迁移复制体仍检查布局；
真实 C ABI 仍对照固定 C；已纯 Rust 的内部类型改测类型身份、可见性与所有权/行为，而不是继续冻结旧偏移。
内部测试可以内移，不能为测试公开实现、静默减少场景或删除失败用例。
源路径守卫的调整须保留它保护的操作顺序、禁止项和生命周期条件。

每个迁移域逐步启用局部格式和 lint 要求；全仓尚未迁移时，不要求一次清零所有生成告警。
最终统一执行 V6，包括：

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-targets --all-features --locked
cargo build --workspace --locked
```

## Execution strategy

计划采用单 crate、逐域收口；可并行的是明确互不重叠的核查和验证，不并行修改同一个
类型族、源路径映射或全局 owner。跨域 bridge 必须登记消费者、负责退休的任务和删除条件。

### 已决定的原则

- 领域类型放在语义 owner 内，不先建设全仓 `types` crate。`repr(C)` 相同不自动证明语义或 nominal 类型相同。
- 编译期通过普通 Rust imports/calls 建立约束；跨域字段访问收敛到操作或只读 view，不能仅把所有字段改成 pub(crate)。
- unsafe 可以暂时留在已封装模块内；只有实际证明有效期、别名和线程/回调约束后，才把 unsafe API 改成 safe。
- 缓冲、环境、parser 和协议输入默认按原始字节处理；不能通过 `String` 或 lossy UTF-8 掩盖合法输入差异。
- session/window/pane 的共享关系用明确 owner 和引用身份表达；不得让某个 session 的 Drop 错误销毁被另一 session 链接的 window。
- 分配器和 owner 的变化独立于目录/可见性变化。仍由 calloc/free 管理的对象不能直接新增 Drop 字段。
- 每种状态只有一套生产实现；过渡 adapter 负责表示或调用接线，不保留第二套业务事实源。
- 资源边界优先复用标准库、现有设施和成熟库；引入通用能力前做一次有界选型，但不预设必须换库。
- 当前单线程/事件调度的行为先保留。Rust idiom 不等于给所有对象加锁、给所有函数加 async 或建立 trait 层级。

### 类型统一与调用迁移的顺序

environment 的核心类型大多已经通过不透明指针被使用，因此可先做任务 5-7。
后续 command 的直接调用涉及 terminal/mux/app 的重复类型，必须先执行任务 8-9 的类型收敛。
默认从叶类型开始，但遇到相互引用的 record/callback 家族，应以最小可编译闭包一起处理，
不能假设类型图严格无环，也不能用新增调用点 `as *mut _` 转型绕过 E0308。

任务 8-9 是按下一批调用实际需要的类型族进行机械变更，不是在第一天统一整个仓库：
保留 C 名称、字段顺序、初始化/释放方式，不同时改算法、重命名或追加 Drop。
等价性由原 C record、字段角色、匿名嵌套类型、ABI/layout 共同证明；文本完全相同只是快速路径，
不能因生成的 `C2Rust_Unnamed_*` 名称相同或不同就自动合并/拒绝。
现有 runtime 句柄已经在 `runtime/mod.rs` 定义并被 re-export，不重复制造“再去重 120 份句柄”的任务。

### 全局执行顺序与并行限制

| Wave | 任务 | 阶段出口 |
| --- | --- | --- |
| A | 1-4 | 新执行契约、可复现基线、薄入口、边界与来源审计 |
| B | 5-7 | 环境操作与存储 Rust 化；仅登记的 legacy-owner/policy 接线待后续退休 |
| C | 8-10 | 类型闭包与目录归属统一，未转换实现继续明确标记 |
| D | 11-16 | command/config/format/events 的接口、值模型和执行状态收敛 |
| E | 17-24 | process/terminal/ui/ipc/control/runtime/platform 的资源和行为边界收敛 |
| F | 25-28 | mux/client/app 根所有权落地，关闭跨域遗留 owner 接口 |
| G | 29-32 | helper/feature/治理/可选 crate 决策与全部遗留清零 |

以每项任务的依赖为准，不只是按表格顺序。共享类型或 callback 家族迁移串行推进；
独立测试 fixture、只读核查和已冻结 binary 的验证可以并行。task 11-24 若需要跨域私有性改动，
必须连带更新真实消费者，但不顺带改消费者的业务算法。

### 过渡接口退休账本

账本放在 `tests/fixtures/module-boundaries.tsv`，每条记录包含 owner、符号/类型、现存消费者、引入任务、
负责退休的任务和验收方法。初始盘点可以发现已有边；实现后不能无说明地扩大允许范围。

| 接口族 | 允许的过渡用途 | 最迟退休任务 |
| --- | --- | --- |
| 环境 raw entry/迭代符号 | 将调用者移到 lookup/view/iterator | 6 |
| 环境 session/options policy 接线 | 若完整 model 类型尚未统一，暂留原符号；不得外泄环境 storage | 10 |
| Environment raw-owner 接口 | C-layout session/client 暂存指针，不嵌入 Drop | 26、27 |
| command callback/target 的 legacy context | 维持已有回调时序直到 model/client owner 可用 | 28 |
| screen/input/tty/mode 的 C-layout 壳 | 保持旧父对象布局，不让 calloc/free 管理 Drop 字段 | 26、27、28 |
| IPC peer/file 与 client 的旧 handle | 在迁移 FD/message owner 时衔接 app | 27、28 |
| runtime `soma_*` 固定符号 | 旧调用者逐项改普通 Rust 路径；变参 helper 单独退役 | 24，变参部分 29 |
| 根全局状态与原 application self-FFI | 单一 owner 替换后删除，不能藏到新的全局 singleton | 27、29 |

真正的系统 FFI、signal callback 或经确认的外部 ABI 是终态边界，不是假称“迁移桥已清零”的例外袋。
它们必须单独列出用途、所有权和 unsafe 不变量；没有已确认消费者的内部导出不在终态清单内。

### 外部 ABI 与执行前置

仓内已知调用者包括 binary、内部结构测试和留存的研究 helper；这不证明没有仓外 staticlib/rlib 消费者。
任务 1 必须确认这一点：确认没有消费者则内部 API 可按计划收紧；有消费者则列出精确符号与语义，
保留其薄边界并迁移内部实现。未确认前不得删除疑似对外 ABI，但无需因此冻结不相关的目录和内部测试工作。
本计划不自行引入新的稳定 C/Rust SDK，也不默认允许破坏真实外部消费者。
同理，是否使用专属 worktree 由执行时的工作区状态和用户授权决定；不默认创建分支、stash 或丢弃改动。
真正无法避开的 hunk 冲突阻塞对应实现，不阻塞本计划的撰写和只读准备。

### feature 与 helper 的退休条件

| 项目 | 本轮已核对的真实使用 | 退休条件与任务 |
| --- | --- | --- |
| `c_variadic` | `environ_set/log`、`log_*`、`xasprintf/xsnprintf` 等仍定义 `c2rust_args: ...` | 各域迁移调用，29 清理内部变参定义/依赖 VaList 的残留；30 用去掉 feature 的真实编译证明 |
| `extern_types` | 生成模块仍有 `extern type`，并非真正没有实现的所有类型都需要长期 opaque | 8-29 将应用类型指向真实 owner；真实外部 opaque 类型单独设计 FFI 表示，30 决定是否仍有必要 |
| `allocator_api` | `runtime/buffer.rs` 的 AllocError，backend/reactor 的 `Box::try_new`、`Rc::try_new` | 不能只替换错误类型就删除；24/30 覆盖全部 fallible allocation 和失败契约后再处理 |
| `c2rust-bitfields` | 当前 Cargo 依赖与翻译 bitfield 表示 | 相关值类型转换后审计全部 derive/访问；29 仅在无真实用途时删依赖 |
| `staticlib` 与固定导出名 | Cargo 明确产出 archive，不等于已承诺 C SDK | 1 确认消费者；29 保留精确真实 ABI 或删除不再需要的产物/导出 |
| 根级宽 allow / 生成命名空间 | 根 allow 覆盖手写和翻译代码，原 `src` 特别放宽 unused_must_use | 10 保留局部过渡 lint，逐域撤销；29-30 删除旧 namespace 与宽豁免 |

固定 nightly 是当前明确选择，不把 stable 切换附带进来。终态可以保留有现实用途且经验证的
最小 nightly 特性；不能通过用 infallible allocation 替代 fallible API 来获得表面的 stable 构建。

### 回退与停点

每个切片保持可编译、可运行。出现未解释的行为差异、生命周期/allocator 风险或目标 hunk 与他人改动冲突时，
停止扩大修改，保存失败证据，仅撤回自己这一切片的改动或回到其 task-owned 检查点。
不使用 reset/stash/全文件覆盖处理混合工作区，不修改上游 fixture 或让测试跳过来制造通过。
实现中发现需要改变产品语义或既定边界时，先更新决策并取得所需授权，再继续受影响部分。

## Todos

每项任务都包含实现与相应测试。`依赖` 指前置任务；`E(N)` 的约定见验证章节。
`Commit` 仅表示建议检查点，是否提交始终遵守 Commit strategy，不构成自动提交授权。
所有源码路径均相对项目根；“新增”路径表示实施时建立，不是本轮已存在的产物。

### Wave A：执行契约与真实边界的基础

- [x] 1. `AGENTS.md` / 开发指南：建立新阶段执行契约和外部消费者清单
  - Recommended task executor category: deep
  - 依赖：无；执行迁移前先取得实施授权，不从本次写计划授权推导代码修改权限。
  - 参考：`AGENTS.md`、`docs/devguide.md`、`Cargo.toml`、`src/lib.rs`、`src/main.rs`、`DIFF.md`。
  - 动作：记录当前 HEAD、完整差异和未解释 hunks；确认 staticlib/rlib 的真实消费范围；
    将“翻译时保留 C 结构”和“新阶段允许内部 Rust 化”分清，正式文档只记录稳定边界与计划入口。
    建立类型 owner、符号消费者和临时 adapter 的清单，后续按域补全，不先合并全仓类型。
  - 验收：产品行为、ABI 处理分支、工作区保护和证据路径明确；未知外部消费不能被当作不存在。
  - QA：V0；正向核对 binary/tests/helper 的已知引用均在清单；失败路径为发现外部消费者或 hunk 冲突时
    将对应破坏性操作标为 blocked，而非覆盖继续。证据 `E(1)/scope-and-consumers.md`。
  - Commit：阶段契约和清单，不夹带产品重构。

- [ ] 2. 测试入口：冻结执行起点并建立可复现行为基线
  - Recommended task executor category: deep
  - 依赖：1。
  - 参考：`tests/README.md`、`tests/verify.sh`、`tests/upstream/tmux-regress.sha256`、`rust-toolchain.toml`。
  - 动作：以接受的工作树建立 debug/release 快照、源码清单、当前 test inventory 与现有 lint 基线；
    运行 V5，记录原始失败及归因，不把旧 151/151 或旧 APPROVE 复制成本轮基线。
  - 验收：验证绑定不可变 binary；所有必需检查有真实退出状态。基线失败先隔离原因，不能静默跳过。
  - QA：正向 `just verify --full` 和 release/all-features；失败路径验证缺 baseline source、快照失败、
    sandbox 不可用会明确失败且不连接宿主。证据 `E(2)/baseline/`。
  - Commit：仅必要的基线验证设施；运行记录不混入正式源码提交。

- [ ] 3. `lib.rs` / `main.rs`：以薄启动入口替代公开翻译模块树
  - Recommended task executor category: deep
  - 依赖：1、2。
  - 参考：`src/lib.rs`、`src/main.rs`、`tests/layout_consistency.rs`、`tests/libc_abi.rs`。
  - 动作：增加有文档的 `pub fn run()`，保持原启动/退出语义；binary 只调用这个入口。
    将布局/ABI 私有实现测试移入库内并保留断言；确认消费者后收紧 `src` 和 libc 模块的 crate 外可见性。
    起步保留私有 `mod src`，不同时重命名全部内部路径。留存研究 helper 在新主题适配，旧归档不变。
  - 验收：外部 Rust consumer 可调用启动入口但不可访问私有实现；全部布局/ABI 场景仍被实际执行。
  - QA：V0-V3；正向运行 binary、argv bytes、布局和 C ABI probe；负向编译原内部路径访问，
    要求因可见性失败而不是找不到依赖。证据 `E(3)/entry-privacy/`。
  - Commit：入口和内部测试迁位必须同一可运行检查点。

- [ ] 4. 边界守卫与来源映射：让迁移进度能够由工具核查
  - Recommended task executor category: deep
  - 依赖：3。
  - 参考：`tests/libc_bindings_source.rs`、`tests/event_owner_release_source.rs`、`tests/process_*source.rs`、
    `third_party/tmux-sources.tsv`、`THIRD_PARTY_NOTICES.md`。
  - 动作：新增 `tests/module_boundaries.rs` 和 `tests/fixtures/module-boundaries.tsv`，记录域、owner、
    允许的真实 FFI 与待退休 adapter；路径查询集中到 `tests/support/source_map.rs`，
    复用既有守卫，不开发通用代码生成框架。每次迁位同步来源映射、许可与实际 include/read 路径。
  - 验收：能区分系统 FFI、真实外部 ABI 和内部 self-FFI；域外重新声明内部符号或复制已合并类型会失败。
    源码检查之外仍有编译和行为验证；不把 rg 命中数单独当作封装证明。
  - QA：V0/V2；正向当前允许边界通过；负控添加内部 extern、私有字段访问或漏映射源文件均被拒绝，
    隔离 fixture 不改生产代码。证据 `E(4)/boundary-controls/`。
  - Commit：守卫与映射设施，不预先批量移动所有源文件。

### Wave B：environment 完整试点

- [ ] 5. `environment/`：封装环境操作并打通 set/show 用户路径
  - Recommended task executor category: deep
  - 依赖：4。
  - 参考：`src/environ.rs`、`src/cmd_set_environment.rs`、`src/cmd_show_environment.rs`。
  - 动作：新增领域模块并迁入当前实现；建立唯一 Environment/entry 定义与 byte-first API。
    lookup 区分 Missing、Cleared、Value，并保留 flags；先迁移 set/show，仍经 cmdq 输出。
    底层 RB-tree、分配器、callback ABI 和调度不改；不在新模块外继续增加 entry 指针消费者。
  - 验收：两个 handler 不再声明 `extern environ_*` 或解引用 `environ_entry`；模块内部调用可由 Rust 检查。
    这一步仅是接口试点，不标记整个环境域完成。
  - QA：V0-V4；正向 global/session set/show、hidden、clear/unset、shell escaping；失败路径为空名、
    非法参数、目标不存在及精确 exit/error；补 raw-byte 与排序测试。证据 `E(5)/environment-api/`。
  - Commit：模块、set/show 接线与回归一起保持可运行。

- [ ] 6. 环境消费者：收敛全部表示访问并分离存储与上层策略
  - Recommended task executor category: deep
  - 依赖：5。
  - 参考：`src/environ.rs`、`src/{client,session,server_client,tmux,spawn,format,cmd_find,cmd_parse,tty_term,window_customize}.rs`、
    `src/process_spawn.rs` 及仓内全部 `environ_*`/`environ_entry` 引用。
  - 动作：将所有环境 handle 指向同一类型，迁移所有查询、迭代、复制、导出调用者；隐藏 entry 字段。
    从 storage core 移出 `environ_update` 的 options 遍历和 `environ_for_session` 的 session/socket 策略。
    删除相应重复声明、内部 no_mangle 和 entry bridge；仅保留有清单的 legacy-owner raw-handle 接口。
    若这两处 policy 暂受未统一的 model 类型约束，可保留原 policy 符号至任务 10；
    storage 必须只接受显式环境/字节/标量输入，不能为避开类型问题新增指针转型。
  - 验收：域外没有环境节点字段访问或自声明环境函数；copy/clear 的 flags 行为与 update fnmatch 行为保持。
  - QA：V0-V4；正向 env overlay、config assignment、format 查询、spawn 导出；负向为不匹配 update 的 clear、
    非 UTF-8、hidden/cleared 过滤、已授权 OOM 路径。证据 `E(6)/environment-consumers/`。
  - Commit：按消费者族形成可验证检查点，最终删除清单不能遗漏未迁移调用者。

- [ ] 7. 环境实现：在私有边界内完成 Rust 存储与所有权转换
  - Recommended task executor category: deep
  - 依赖：6。
  - 参考：`src/environ.rs` 的原操作契约、新 `environment/`、`src/process_spawn.rs`、`DIFF.md`。
  - 动作：在原始字节有序、tombstone/hidden 明确的模型上选用契约匹配的 owned storage；
    先比较标准容器及现有依赖的排序、分配失败和引用稳定性，记录选择后实施，不默认 String map。
    删除被替换的 RB-tree 和 xmalloc/free 业务实现；C-layout owner 暂留的 raw-handle adapter 由后续 owner 任务退休。
  - 验收：所有客户端查询路径不随存储替换改变；只有一套环境实现；PreparedEnvironment 仍在父侧准备并活过 fork。
  - QA：V0-V5；正向所有环境场景及导出顺序；失败路径为分配/clear/unset/重复覆盖与 Drop 回收，
    对照既有 OOM 契约而不是新增 panic 或同步错误。证据 `E(7)/environment-complete/`。
  - Commit：存储转换与等效回归，不能混入 parser/queue 重写。

### Wave C：类型闭包与源码归组

- [ ] 8. 领域叶类型：统一直接调用需要的值类型与不透明类型身份
  - Recommended task executor category: deep
  - 依赖：7。
  - 参考：`src/runtime/mod.rs`、`src/{utf8,grid,screen,style,arguments,environ,options}.rs`、`tests/layout_consistency.rs`。
  - 动作：核对已有 runtime canonical 句柄；将后续调用需要的叶类型定义归 owner，删除对应重复声明或 extern type。
    每批输出来源/字段角色/布局对应表，保持原 C 名、初始化、allocator 和业务控制流。
  - 验收：同一概念使用同一 Rust 类型；未证明等价的 partial/role-specific 类型保持区分；没有新 pointer-cast 接线。
  - QA：V0-V3；正向类型同一性与未迁移布局检查；负向引入错误字段或错误 opaque alias 时检查必须失败。
    执行 `cargo check --workspace --locked --all-targets`；证据 `E(8)/type-equivalence/`。
  - Commit：按最小可编译类型族分批，不混入命名或算法重写。

- [ ] 9. mux/command/app 类型闭包：消除跨域函数签名中的重复应用结构
  - Recommended task executor category: deep
  - 依赖：8。
  - 参考：`src/{session,window,client,cmd,cmd_queue,cmd_find,tty}.rs`、`src/cmd_new_session.rs`、`tests/layout_consistency.rs`。
  - 动作：统一 session/window/pane/winlink、client/tty/status、command context 和相关 callback 类型族；
    互相引用的类型按可编译闭包处理，定义仍归各自 owner，不建立全局 types.rs。
    此阶段字段可保留必要 crate 内可见性并登记消费者，不冒充封装完成。
  - 验收：`session_create` 等真实调用可以直接类型检查；重复 struct 副本被实际删除；layout 清单与剩余副本一致。
  - QA：V0-V5；正向编译与 `session-ops window-ops pane-ops targets`；负向类型错接应产生类型错误，
    不能以 reinterpret cast 通过。证据 `E(9)/recursive-type-families/`。
  - Commit：保持语义与布局的机械去重，可按已证明的闭包拆检查点。

- [ ] 10. 生产模块归组：执行完整归属表并接通真正的 Rust imports
  - Recommended task executor category: deep
  - 依赖：9。
  - 参考：本计划完整源码归属表、`src/lib.rs`、`third_party/tmux-sources.tsv`、所有 `*_source.rs` 守卫。
  - 动作：逐域移动原文件，更新真实 Rust 引用、来源与测试路径；对已准备好的签名移除本地 foreign declaration。
    不建立维持旧 `crate::src::*` 的重导出枢纽；环境 policy 在此改成类型正确的普通 Rust 调用并移除临时符号。
    未转换的生成子模块暂保留局部 `warn(unused_must_use)`，不意外把移位变成全仓 lint 清理。
  - 验收：全量生产文件都有唯一 owner；旧路径引用/缺来源记录为零；尚存 self-FFI 与后续任务一一对应。
  - QA：V0-V5；正向全构建/快照入口；负向漏一个 path-attached helper 或移位后遗漏审计路径必须失败。
    证据 `E(10)/module-map/`。
  - Commit：每批文件移动、引用、许可映射与 source guards 同一检查点；格式化独立审阅。

### Wave D：命令、配置、格式与事件

- [ ] 11. command registry/arguments：将命令描述与参数存储改为唯一 Rust 模型
  - Recommended task executor category: deep
  - 依赖：10。
  - 参考：原 `src/cmd.rs`、`src/arguments.rs`、全部 `cmd_*_entry`，包括一个文件提供多 entry 的情况。
  - 动作：注册表通过私有 handler 直接引用；统一 command/args/list 的表示、创建与释放，私有字段配合访问 API。
    保留别名、flags、可变参数取值和排序；不假设注册表长度等于 handler 文件数。
  - 验收：不再 extern 声明 command entry；参数和命令列表只有一个 owner；不用 trait object 重建整套 vtable。
  - QA：V0-V4；正向 `list-commands command-alias cmd-template-replace`、argv bytes；负向非法参数、缺参数、
    未知命令的文本和状态与基线一致。证据 `E(11)/command-registry/`。
  - Commit：注册表/参数所有权与所有受影响 handler 接线一起验证。

- [ ] 12. command parser：以私有 ParseContext 和类型化结果取代全局解析状态
  - Recommended task executor category: deep
  - 依赖：11。
  - 参考：原 `src/cmd_parse.rs`、`src/cfg.rs`、`tests/argv_bytes.rs`，固定 `cmd-parse.y`。
  - 动作：显式持有 parser 状态、输入来源、错误位置和命令结果；保留现有语法与必要的表驱动算法。
    字节输入、引号、转义、条件、环境赋值和嵌套 source 分别锁定；不顺带更换 parser library 或简化语法。
  - 验收：无全局 parse_state 互相污染；调用者得到有所有权的解析结果，失败也完整释放中间状态。
  - QA：V1-V4；正向 `conf-syntax command-order if-shell-nested`；负向截断输入、不匹配引号、嵌套错误、
    非 UTF-8 参数和多次解析无状态泄漏。证据 `E(12)/parser/`。
  - Commit：解析状态/结果迁移与语法差分同一切片，不把所有控制流格式化混入。

- [ ] 13. command queue/targets：封装续执行、取消和目标解析接口
  - Recommended task executor category: deep
  - 依赖：12。
  - 参考：原 `src/cmd_queue.rs`、`src/cmd_find.rs`、`src/cmd_wait_for.rs` 与 hooks/control/UI 调用者。
  - 动作：为 queue/item/group/continuation 建立明确状态和释放者；handler 通过窄 context 操作 target/output。
    拆开可立即 owned 的命令值与尚借用 model/client 的连接，后者登记到任务 28，不到处包装 raw pointer。
  - 验收：cmdq_item 字段不再被域外任意修改；Waiting/继续/错误/取消顺序保持；回调重入不会产生长持有可变借用。
  - QA：V0-V4；正向 `command-order targets targets-panes wait-for-E`；负向 target 消失、等待中断连、
    嵌套命令与失败后队列继续/终止行为。证据 `E(13)/queue/`。
  - Commit：队列和 target API 成组，client/mux owner 接口待 28 关闭并明确记录。

- [ ] 14. config：收拢 schema、选项继承、配置加载与 key bindings
  - Recommended task executor category: deep
  - 依赖：13。
  - 参考：原 `src/{options,options_table,cfg,key_bindings,key_string}.rs` 和 set/show-option、bind/unbind handlers。
  - 动作：schema 与 store 同域管理；用类型化 value 表达字符串/数值/array/command/hook，不复制 union 布局。
    父层继承、默认值、取消项、append/index、键名解析和 mutation 副作用经明确 API；C-layout 根只保留登记的 owner handle。
  - 验收：域外不能改 options_entry/value 或 binding tree；返回值/错误保持；重配置不会泄漏旧值或失去 hook。
  - QA：V0-V5；正向 `options-array options-scope options-values show-options-output`；负向未知选项、类型不符、
    越界/取消 array、无效键与 source 失败。证据 `E(14)/configuration/`。
  - Commit：schema/store/消费者迁移分批闭合；根 owner 接线最迟 27 退休。

- [ ] 15. format：封装求值上下文、JSON/regex/fuzzy 与异步 job 接口
  - Recommended task executor category: deep
  - 依赖：14。
  - 参考：原 `src/{format,format_draw,regsub,json,fuzzy}.rs`，format 变量表和 UI/control/config 调用者。
  - 动作：区分纯表达式/字节处理、model 查询 view、渲染上下文和外部 job 生命周期；结果和缓存明确持有。
    保留递归限制、时间/数值格式、匹配与错误语义；通用解析能力先做契约选型，不凭名字换库。
  - 验收：求值器不遍历别的域私有树；无长期跨回调借用；job 取消/缓存失效与原规则一致。
  - QA：V0-V5；正向全部 `format-*.sh` 与 `json.sh`；负向 malformed/深度边界/非 UTF-8、
    job 失败或 target 消失后无悬垂引用。证据 `E(15)/format/`。
  - Commit：表达式、query view、job 接口分开闭合，不顺便修改展示样式。

- [ ] 16. events/hooks/monitor：明确事件载荷与订阅生命周期
  - Recommended task executor category: deep
  - 依赖：13、15。
  - 参考：原 `src/events.rs`、`src/events_payload.rs`、`src/hooks.rs`、`src/monitor.rs`。
  - 动作：用明确类型表示事件载荷与订阅；保留触发点、排序、deferred 时机和销毁中的上下文。
    subscription/token/载荷各有释放者；model/client 的过渡引用列入 26-28，不把 payload 变成无类型 Any 容器。
  - 验收：退订、销毁和回调内 mutation 不造成重复通知、漏通知或 UAF；无新的全局 event singleton。
  - QA：V0-V4；正向 `hooks hooks-after hooks-lifecycle hooks-notify set-hook-B set-hook-E set-hook-R`；
    负向在回调中删除 target/订阅并核对 `control-notify-events control-notify-guard`。证据 `E(16)/events/`。
  - Commit：事件载荷和订阅收口；不改变调度器或制造 async actor 系统。

### Wave E：进程、终端、交互和传输

- [ ] 17. process：统一 job/spawn、信号和父子进程的资源契约
  - Recommended task executor category: deep
  - 依赖：7、13、16。
  - 参考：原 `src/{proc,job,process_spawn,process_spawn_pane,spawn}.rs`、process tests、`DIFF.md`。
  - 动作：明确 job、PID、FD、准备缓冲和 child view 的 owner；保持父侧准备与 child 最小 trampoline。
    将 spawn 的 model 创建策略留在 mux；proc 的 peer 协议职责留待 22 分拆，避免与信号重构同时改线协议。
  - 验收：fork 后不分配、不记录日志、不进入 Tokio/Drop；既有异步 exec/OOM 语义不被 Command::spawn 或新 error pipe 改变。
  - QA：V1-V5；process_spawn/bootstrap、raw argv/env/cwd、OOM 正负控制；上游 `pipe-pane run-shell-output
    if-shell-error kill-session-process-exit`；覆盖 EOF、信号与回收。证据 `E(17)/process/`。
  - Commit：资源族逐个闭合，不改变成功 fork 的父侧可见结果。

- [ ] 18. terminal values/grid/screen：隐藏存储并迁移为 Rust-owned 状态
  - Recommended task executor category: deep
  - 依赖：9、15。
  - 参考：原 `src/{grid,grid_reader,grid_view,screen,screen_write,utf8,utf8_combined,colour,attributes,style,hyperlinks}.rs`。
  - 动作：先迁移所有 cell/line/history/selection 直接消费者到 view/操作 API，再替换私有存储和释放逻辑。
    不在仍被 calloc 的 pane/client 中直接嵌入 Drop；必要的 C-layout 壳只持 handle，最迟 26-28 删除。
  - 验收：宽字符、组合字符、历史/reflow、style 与 hyperlink 不变量显式；一次 resize/clear/free 后资源完整回收。
  - QA：V0-V5；正向 `utf8-test combine-test capture-pane-sgr0 capture-pane-hyperlink style-trim tab-cell-background`；
    负向零尺寸/截断 UTF-8、宽字符边界、历史裁剪和分配失败。证据 `E(18)/terminal-storage/`。
  - Commit：分别闭合值类型、grid、screen，不把 renderer/UI 重新设计混入。

- [ ] 19. terminal input/keys：显式持有增量解析状态和输入映射
  - Recommended task executor category: deep
  - 依赖：18。
  - 参考：原 `src/input.rs`、`src/input_keys.rs`、`src/tty_keys.rs`、`src/input_allocation_tests.rs`。
  - 动作：parser 拥有跨读取的字节/UTF-8/escape 状态；键输入与终端回复有明确结果与缓冲上界。
    保留状态机语义、超时、请求/回复次序，统一 callback/临时资源释放；不新增“更现代”解码默认值。
  - 验收：分块方式不改变有效输入结果；畸形/截断输入不 panic、不无界增长、不吞合法尾部数据。
  - QA：V1-V5；全部 `input-*.sh`、`tty-keys.sh`、`client-key-order-focus`；补逐字节/边界分块及 EOF 测试，
    授权同步适配不扩大。证据 `E(19)/terminal-input/`。
  - Commit：按 parser state 和 keys 接线划分，不改上游期望。

- [ ] 20. terminal tty/terminfo：封装输出与终端恢复责任
  - Recommended task executor category: deep
  - 依赖：17、18、19。
  - 参考：原 `src/tty*.rs`、`src/terminfo.rs`、`src/terminfo/`、terminfo/linkage/真实 PTY tests。
  - 动作：把 capability snapshot、输出队列、部分写、resize 与 termios 恢复放在明确 owner 接口后。
    原 terminfo loader/expander 作为已存在的 Rust 实现接入新模块，只处理内部边界，不改路径或能力政策。
    legacy client 暂持 tty handle，最终 owner 合并由 27 完成。
  - 验收：无域外 tty 字段写入；detach/退出/已处理错误恢复终端但不杀 session；无原生 ncurses/libevent 依赖回归。
  - QA：V0-V5；terminfo fixture、linkage、32-fact PTY；上游 `tty-draw-line am-terminal decrqm-sync
    sync-output-atomic sync-output-cursor`；慢 reader、部分写和失败清理。证据 `E(20)/tty/`。
  - Commit：输出/恢复和 owner 接线，绘制语义保持不变。

- [ ] 21. ui/modes：私有化交互状态、排序和绘制上下文
  - Recommended task executor category: visual-engineering
  - 依赖：13、14、15、18、20。
  - 参考：完整归属表的全部 ui 文件，尤其 `window_copy`、`window_panes`、`status`、`popup`、`sort`。
  - 动作：每个 mode/overlay 拥有自己的状态和清理路径，读取 mux/terminal/config 的 view，不直接改其结构。
    sort 使用领域查询结果而非遍历外部全局树；保留原交互、颜色/布局和按键，不做视觉改版。
  - 验收：切模式、resize、target 销毁和 popup/job 退出均正确；window-mode callback/父 owner 接口有任务 28 的退休记录。
  - QA：V1-V5；`copy-mode-*.sh`、`screen-redraw-*.sh`、`prompt-*.sh`、`choose-tree choose-client choose-buffer
    clock-mode customize-mode menu-mouse display-panes mode-kill mode-mutation`；负责人用真实 PTY 操作并保留输出证据。
  - Commit：一个 mode/overlay 家族一个可验证切片，不批量重写 UI。

- [ ] 22. ipc/file transport：收拢私有消息与 FD passing 的所有权
  - Recommended task executor category: deep
  - 依赖：17、20。
  - 参考：原 `src/compat/imsg.rs`、`src/compat/imsg_buffer.rs`、`src/proc.rs`、`src/file.rs`、client/server 协议调用者。
  - 动作：将 proc/file 的 peer/frame/FD 搬运职责划入 ipc；帧、buffer、FD 的创建/移交/失败释放显式。
    本计划保持现有私有线格式和握手，不顺带改协议或承诺与上游 tmux 二进制互操作。
  - 验收：不透明 buffer/peer 类型有唯一 owner；半帧、短读写、EOF、坏长度和 FD 转交错误不越界、不泄漏。
  - QA：V0-V5；新增私有 socketpair/frame/FD 传输回归与失败注入，CLI/bootstrap/control e2e 确认真实接线；
    私有协议不等于无需测试。证据 `E(22)/ipc/`。
  - Commit：wire parser、FD owner 和调用者分批闭合；root client 接线最迟 27-28 退休。

- [ ] 23. control：保留公开协议并收敛 client 通知与背压状态
  - Recommended task executor category: deep
  - 依赖：13、16、22。
  - 参考：原 `src/control.rs`、`src/control_notify.rs`，`tests/control_disconnect.rs`、`tests/control_backpressure.rs`。
  - 动作：命令响应、notification、subscription、pause/resume 和断连的状态有单一 owner；
    序列化走明确的字节接口，保留原 framing/order，不用新 IPC 抽象遮住公开协议。
  - 验收：slow reader 不饿死其他 client，detach/断连不销毁持久 session；notification 不重排、丢失或重复。
  - QA：V1-V5；全部 `control-*.sh`、两个专用 e2e 与背压负控；覆盖启动/退出、部分帧和断连。
    证据 `E(23)/control/`。
  - Commit：协议状态与序列化分批，协议 golden 不变。

- [ ] 24. runtime/platform：移除内部链接旁路并限定真实系统边界
  - Recommended task executor category: deep
  - 依赖：16、17、19、20、21、22、23。
  - 参考：`src/runtime/`、原 `src/libc_bindings.rs`、`src/compat/`、`src/osdep_linux.rs`、Tokio/owner/source guards。
  - 动作：现有调用者经普通 Rust 路径进入 runtime；删除不再需要的 `soma_*` 导出，变参部分登记至 29。
    系统 C 声明保持 canonical，不能改回各模块重复声明或直接混用第三方 libc 类型。
    local-compat Rust 实现直接调用并封装字节/分配语义，不把它们误算成必须保留的外部 ABI。
  - 验收：真实 FFI 有符号/类型/所有权不变量清单；rearm/cancel/EOF/errno/公平性与现有 runtime 测试相符。
  - QA：V0-V5；runtime unit、libc ABI/source、owner release、USDT 和 resource probe；
    正向正常 I/O，负向 stale token、重入、分配失败、关闭/取消与清理。证据 `E(24)/runtime-platform/`。
  - Commit：FFI 接线与实际系统资源所有权检查，不重新设计 Tokio 后端。

### Wave F：耦合模型与应用根 owner

- [ ] 25. mux 表示决策：用可执行生命周期用例锁定 owned graph 方案
  - Recommended task executor category: ultrabrain
  - 依赖：13、16、17、18、21、23、24。
  - 参考：原 `src/{session,window,layout,resize,spawn,server_client}.rs`，linked-window 与 lifecycle 回归。
  - 动作：盘点所有创建/链接/借用/延迟销毁/最终释放路径，先建立状态转换测试，再确定内部表示。
    默认采用单线程 registry 持有对象、跨对象使用类型化 ID；需要稳定地址的过渡对象由稳定分配承载。
    在标准容器、现有 handle 设施与成熟 arena 之间做一次契约比较，不预设新依赖或到处 Rc<RefCell>。
  - 验收：方案能明确唯一释放者、linked-window 引用、pending callback/job lease 和 stale handle 处理；
    公开 `$`/`@`/`%` ID（包括 0）不与内部 generation key 混为一谈。设计记录本身不算完成 model 转换。
  - QA：V1/V4；正向两 session 链同一 window 后 detach/unlink；负向在 pending callback 时销毁 pane/client，
    没有 double-free、UAF 或提前结束仍被链接的程序。证据 `E(25)/ownership-decision/`。
  - Commit：生命周期契约测试与确定的表示决策；若候选无法满足条件先停止，不以新产品行为消除难题。

- [ ] 26. mux：落地 session/window/pane/layout 的唯一 owner
  - Recommended task executor category: deep
  - 依赖：25。
  - 参考：完整归属表全部 mux 文件、任务 25 的生命周期模型及所有直接字段消费者。
  - 动作：先将 remaining model 字段访问迁到命名操作/view，再分资源族转换 registry、links、layout、
    pane state 和 screen/input/mode 所有权；删除对应 C-layout 父壳和复制布局，保留事件/回收的原顺序。
  - 验收：model 字段在 owner 内私有；一个 session 的销毁不释放其他 session 仍使用的 window；
    Environment、screen、input/mode 的 model-owner adapter 被真正删除，不只是改名。
  - QA：V0-V5；`session-ops window-ops pane-ops session-group-resize layout-custom layout-set
    layout-nesting-limit floating-pane-geometry lifecycle-deferred`，并覆盖正常/错误/信号下回收。
    证据 `E(26)/mux-owned/`。
  - Commit：以生命周期闭包拆分，每个检查点均可运行，不能混用 Rust Drop 与旧 free。

- [ ] 27. app：收拢 client/server 根状态与启动、退出责任
  - Recommended task executor category: deep
  - 依赖：26、22、23。
  - 参考：原 `src/{tmux,client,server,server_client,server_fn,server_acl,file,paste,log}.rs`，bootstrap/PTY/control tests。
  - 动作：以进程角色持有明确 AppState/client registry、config/environment 根、paste buffers 和服务资源；
    将原全局状态调用者改为受限 context，不把全局变量换个名字藏进新的全局 RefCell/Mutex。
    删除 client 的 tty/IPC/environment legacy-owner 接口，保留 socket、终端与 server/session 的不同生命周期。
  - 验收：client 退出只释放自身；server exit/daemon/autostart、ACL、socket 错误和 self-exec 行为保持。
    根 Drop/显式 shutdown 顺序可解释并经测试，不能依赖尚未运行的析构完成信号清理。
  - QA：V0-V5；bootstrap、CLI/32-fact PTY、control；上游 `server-access server-socket-error
    cfg-client-lost clear-on-attach buffers kill-session-process-exit` 和多 client 失败清理。
    证据 `E(27)/app-owned/`。
  - Commit：按角色/根资源闭合；不改 CLI 名称、版本或产品安装方式。

- [ ] 28. 跨域收尾：关闭 queue/event/UI 的遗留 owner 连接
  - Recommended task executor category: deep
  - 依赖：27。
  - 参考：任务 13/16/18-23 的 bridge 记录，所有 command handlers、hook callbacks、mode 和 IPC/client 连接。
  - 动作：将已具备最终 owner 的借用/续执行改到最终接口；清除过渡 raw context、旧 entry/owner 壳和
    application 级 c_void 数据传递，不为绕过借用检查滥用 unsafe 或 RefCell。
  - 验收：所有领域达到“已封装/已转换”的完整条件；只剩真正 OS/外部 ABI，不再存在登记为“以后处理”的迁移桥。
    每个域可替换私有存储而不迫使域外改字段访问。
  - QA：V0-V5；正向命令→model→hook→命令、mode mutation、control 通知；
    负向嵌套 callback 中销毁/取消和 stale identity 的完整路径。证据 `E(28)/bridge-retirement/`。
  - Commit：按剩余桥的 owner 闭合；不得用一个大 wrappers 文件冒充清零。

### Wave G：实现残留与工程治理收尾

- [ ] 29. helper/导出残留：退休内部变参、旧符号和翻译脚手架
  - Recommended task executor category: deep
  - 依赖：28。
  - 参考：原 `src/{log,xmalloc,cmd_queue,control,environ}.rs`、runtime printf helper、全仓符号/类型/来源清单。
  - 动作：将内部 C variadic 定义和调用按真实语义迁到 typed/byte-writing 接口；
    fmt::Arguments 只用于契约匹配部分，不通过 String/lossy UTF-8 改写原始字节，浮点/时间/系统格式化单独对照。
    删除无人消费的 application no_mangle/foreign declarations、重复常量/匿名类型、旧路径和空的翻译命名空间。
    真实外部 ABI 保留精确薄边界；staticlib 仅在任务 1 已确认无消费者后才可移除。
  - 验收：无内部 self-FFI 或临时 adapter；应用类型有唯一 owner；不需要的 C2Rust helper/依赖已删除，
    保留项有真实用途而不是“也许外部会用”。
  - QA：V0-V5；比较导出/依赖清单与允许的终态 ABI；失败路径为重新引入旧符号、变参 helper 或重复类型时审计为红。
    证据 `E(29)/translation-retirement/`。
  - Commit：残留按来源族清理，不能删除未证明无用的符号或绕过外部消费者确认。

- [ ] 30. 工具链/lint/format：建立适用于最终 Rust 代码的统一门禁
  - Recommended task executor category: deep
  - 依赖：29。
  - 参考：`src/lib.rs`、`Cargo.toml`、`rust-toolchain.toml`、`.github/workflows/ci.yml`、`justfile`、格式/lint 配置。
  - 动作：移除全局宽 allow，将真实 ABI 命名等例外限定在最小范围并说明原因；迁移完成域全面格式化。
    逐一审计 c_variadic、extern_types、allocator_api 的全部实际使用点，能移除才移除；
    CI/本地明确安装并使用固定工具链，不凭安装 stable 的 action 假定项目已可在 stable 构建。
  - 验收：V6 真正执行通过；无全局 missing_safety_doc/unsafe_op_in_unsafe_fn 等逃逸。
    若保留 nightly 特性，必须有最小使用点、不变量、测试和为何稳定替代不满足契约的记录，不能声称 stable 支持。
  - QA：V5/V6；正向全部治理入口；负向在已迁移域加入未检查 unsafe 操作/丢弃必须处理的结果/无理由 allow 时失败。
    证据 `E(30)/rust-governance/`。
  - Commit：语义修复与纯格式改动分别审阅，禁止全仓 cargo fix 自动改行为。

- [ ] 31. crate 决策：只提取已经能证明收益的稳定模块
  - Recommended task executor category: deep
  - 依赖：30。
  - 参考：最终模块依赖图、Cargo 构建/测试依赖、类型与 ABI 清单。
  - 动作：默认保留单 crate；逐个检查候选是否无内部 FFI/反向全局依赖、API 窄、独立测试/依赖隔离收益明确。
    不满足则记录“不拆”并完成任务；满足时只提取该完整模块，保持 publish=false、默认 target/ 和现有 binary 入口。
    不新造 interface/types crate 只为切断循环，也不改变发布或安装策略。
  - 验收：有明确且可复核的拆/不拆结论；若拆，workspace 依赖无环且不重新暴露内部实现。
  - QA：不拆时核查决策条件和图；拆时 V0-V6，全 workspace feature/binary/test 发现完整，
    负向禁止回依赖和私有实现访问。证据 `E(31)/crate-decision/`。
  - Commit：仅有证据支持的模块提取；零新 crate 是合法完成结果。

- [ ] 32. 仓库收尾：同步维护契约、许可证、测试入口和实际完成矩阵
  - Recommended task executor category: writing
  - 依赖：31。
  - 参考：`README.md`、`CONTRIBUTING.md`、`AGENTS.md`、`docs/devguide.md`、`tests/README.md`、`THIRD_PARTY_NOTICES.md`、来源表。
  - 动作：使正式文档与最终模块/API/工具链一致；逐源核查拆分/合并后的许可来源，更新测试定位与调用方式。
    保留迁移证据和全部首次失败；已退休脚手架真正删除；完成状态矩阵逐域引用最终源码和同身份验证。
  - 验收：正式文档不再把 C 物理结构当现阶段约束，不含旧路径/废 feature/不存在命令；
    没有仅因为代码移动就被标成“已转换”的域。
  - QA：V0/V6；正向逐条复核命令、路径和来源；负向 source-map 缺项或错误 retired 状态会被审计拒绝。
    证据 `E(32)/closure/`。
  - Commit：收尾文档和来源一致性，不改写已结束的历史任务记录。

## Final verification wave

全部工作包完成后运行 F1-F3；它们可以在不互相覆盖构建产物的前提下并行。
F4 必须等实际证据齐备再审查，只有一个独立总门禁 reviewer，不组织多个重复代码审查面板。
这里的“通过”都是未来实施阶段的要求，不是本次写计划已经跑出的成绩。

- [ ] F1. 结构与边界闭环审计
  - Recommended task executor category: deep
  - 依赖：1-32 全部完成。
  - 检查：全量源码映射无遗漏/重复 owner；应用内部 self-FFI 为零；重复概念类型和域外私有字段访问为零；
    迁移 bridge 为零；导出名精确等于已确认的真实 ABI 清单；无旧 `src` 兼容枢纽或第二套实现。
  - QA：运行 V0/V2 的正负控制，核对实际定义/引用与链接产物，不只搜索字符串；
    对每个已删除检查找到替代证明。证据 `evidence/final/<run-id>/boundaries/`。
  - 失败判定：任何“暂留至未来任务”的迁移桥、未确认的导出/类型或没有实际执行的 negative control。

- [ ] F2. 同身份的完整行为与真实运行验证
  - Recommended task executor category: deep
  - 依赖：1-32 全部完成。
  - 检查：V5 debug/release/all-features；固定 151 项上游完整执行；真实 CLI、PTY、control、process、
    linked-window/multi-client、异常输入、信号、FD/内存与回收场景；无 libevent/ncurses 产品依赖回归。
  - QA：负责人亲自运行真实用户面，复用同一源码/二进制身份的有效证据；不能用委派自报、截图或源码审计替代行为。
    保存命令、stdout/stderr、hash、首次失败和 owned 资源清理，路径 `evidence/final/<run-id>/behavior/`。
  - 失败判定：遗漏 case、匹配零测试、超时、错误退出、遗留进程/socket、或无法解释的基线差异；不能通过重试抹掉首错。

- [ ] F3. 工程治理、来源与可复现构建审计
  - Recommended task executor category: deep
  - 依赖：1-32 全部完成。
  - 检查：V6、本地与 CI 工具链一致、feature/依赖都有真实用途、来源/版权随拆分保留、文档命令和根目录布局一致。
    若存在多个 crate，核对完整 workspace 构建/测试/feature 发现与依赖无环。
  - QA：真实运行 fmt/Clippy/build/test 与 source-map 守卫；若仍有必要 unsafe/feature/FFI 例外，逐项核对其契约与测试。
    证据 `evidence/final/<run-id>/governance/`；本轮仅审查迁移效果，不重新宣称历史性能预算通过。
  - 失败判定：宽 lint 豁免掩盖未迁移代码、缺少来源、失效命令、未验证的工具链声明或新增无关功能。

- [ ] F4. 独立总门禁与最终交付
  - Recommended task executor category: deep
  - 依赖：F1、F2、F3。
  - 动作：由一个未参与该轮实现的只读 reviewer（可使用 Oracle）核对完整目标、实际 diff、阶段清单和 F1-F3 证据。
    findings 必须指向明确目标、约束或证据缺口；修复后只重新验证受影响内容，复审使用新独立上下文。
  - 验收：无未解决阻断，所有域达到对应终态；列明真实保留的 OS/ABI/nightly 边界，不宣传“零 unsafe”或完整跨平台兼容。
  - QA：核对最终源码/hash 与证据一致；任何未完成项均明确 blocked，不能把未执行检查写为通过。
    门禁和交付记录在 `evidence/final/<run-id>/review.md`；只在授权下提交/发布。

## Commit strategy

每个完整、可验证的逻辑切片可以作为执行检查点；只有用户明确授权时才创建提交。
只纳入该切片自己的 hunks，不能 stage 或覆盖未解释改动，不自动 amend、push 或创建 PR。

## Success criteria

全仓迁移完成需要同时证明行为保持、模块边界有效、旧实现与迁移桥已收尾，以及
最终工程治理检查通过；不能以文件移动量、pub 数量或 unsafe 计数单独判定完成。

最终必须同时满足：

1. 归属表覆盖执行时全部生产源码；所有领域完成，不留下无人负责的 generated/legacy 剩余堆。
2. binary 只使用薄入口；内部实现不会为测试或临时脚本而成为公开 API。
3. 应用类型只有一个语义 owner；Rust 调用路径能校验类型和可见性，内部链接旁路已删除。
4. 跨域不再访问内部 tree/node/entry 字段；已替换实现和过渡 bridge 已实际删除。
5. 每个资源有创建、借用、取消和最终释放规则；allocator 不混用，fork/exec、signal、linked-window 和终端恢复契约保持。
6. 容器、错误与状态采用契约匹配的 Rust 表示；剩余 unsafe 是明确 OS/FFI/必要底层边界，不是整域未迁移的借口。
7. 所有源路径/ABI/布局守卫都有迁移后的等效意义；来源与许可完整，没有通过削弱测试制造通过。
8. V5/V6 与 F1-F4 完成，首次失败、限制和真实保留项清楚；现有性能延期事项没有被偷换为通过。
9. crate 是否拆分有明确结论，但新 crate 数量不是成绩；默认保持单 crate 也可以完整完成本计划。
10. 当前任务外改动、固定参考检出和历史归档原样保留；无未授权提交、push、安装或共享基础设施修改。

### 执行入口

后续执行者先阅读 Scope 与任务 1，重新核对工作树和授权，再按依赖推进。
实施进度、命令、失败和验收写入 `_ref/progress/rust-idiom-migration/`；正式契约修改进入仓库文档。
本计划交付时所有任务框保持未勾选：完成计划写作不等于完成迁移。
