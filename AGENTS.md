# AGENTS.md

## 项目与当前阶段

Soma 是基于固定 tmux 基线 C2Rust 翻译的终端复用器，长期方向是 AI 辅助工作流。 Tokio、Rust terminfo
迁移、Rust 惯用化与 DDD 架构重组（按上下文拆成 crate）已完成；AI 集成是后续工作，不是隐含要求。

- 用 Rust 实现复用器，而不是把 tmux 二进制当作运行时引擎的包装层。
- 迁移保留 tmux 的用户可见语义；结构重组只按已批准计划分阶段实施，不借此夹带无关功能或行为变化。
- 核心必须在没有 AI 模型、服务或网络连接的情况下仍可独立使用。
- 不要加入投机性的 AI 抽象、插件框架或模型提供方依赖。
- AI 方向不构成收集或上传终端内容、命令或 session 数据的授权。

## 工作边界与文档入口

- 使用原版 Tokio，不维护 Tokio/mio fork；兼容性以固定 C 版的用户可见行为为准。
- 开发方法、绑定约束与迁移边界遵循[开发指南](docs/devguide.md)。
- 性能分析、profiling 构建与优化方法统一见[性能工程指南](docs/perf.md)。
- 测试入口及已授权的定向同步适配见 [tests/README.md](tests/README.md)；不得扩大例外。
- 用户可见行为差异以 [DIFF.md](DIFF.md) 为准。
- DDD 重组 `src/` 的[计划](plans/ddd-architecture.md)已完成（2026-10-08 批准，P0 → P1 → P2 → P3 → P4 拆 crate，
  2026-10-20 验收）；目标架构与决定见 [design/](_ref/progress/ddd-architecture/design/target.md)，设计原则见
  [主题记录](_ref/progress/ddd-architecture/evidence/p3/design-principles.md)，后续结构改动沿用它们；
  验收结果和证据只查[主题记录](_ref/progress/ddd-architecture/README.md)，不在本文件复制。
- 2026-10-12 按[上游同步计划](plans/upstream-sync.md)把固定基线从 `e880cf63` 推进到 tmux `95c1c3d7`（同步期间
  DDD P3 暂停，验收后恢复）；移植过程、验收证据只查[主题记录](_ref/progress/upstream-sync/README.md)。
- Rust 惯用化已按[计划](plans/rust-idiom-migration.md)完成（2026-10-03），历史记录在
  [主题记录](_ref/progress/rust-idiom-migration/README.md)。
- Rust native 目标架构的详细设计见[提案](plans/tokio-native-architecture.md)；本文件只保留稳定约束。
- Tokio 与 terminfo 的历史验收分别保留在 `_ref/progress/tokio-migration/` 和
  `_ref/progress/ncurses-removal/`，不因后续重构改写。

## 代码定位

仓库内全部 Rust 代码（包括 `tests/`）遵循 [src/AGENTS.md](src/AGENTS.md) 的通用约束；
各领域目录的 `AGENTS.md` 只补充局部约束。

| 关注点                                                                                                    | 位置                                                                               |
| --------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------- |
| 入口                                                                                                      | `src/main.rs` → `soma_app::app::main::main`（`src/app/main.rs`）                   |
| crate 划分：每个上下文一个 package `soma-<ctx>`（`src/<ctx>/{Cargo.toml,lib.rs}`，根 `#[path = "mod.rs"] pub mod <ctx>;` 加依赖上下文的 `use soma_<dep>::<dep>;`）；单元测试在被测代码所在的 crate 运行（[测试归位设计](docs/test-placement-design.md)）；结构体字段不跨 crate，项只在被别的 crate 使用时才 `pub`（整树死代码检查 `soma-reach`，`tests/reach/`，crate 根 `src/reach.rs`） | `Cargo.toml` workspace；设计 `_ref/progress/ddd-architecture/design/p4-crates.md` |
| 根状态与角色循环                                                                                          | `CoreState`（`src/app/core.rs`）；`RoleDriver`、`run_role`（`src/app/driver.rs`）  |
| client/server 进程角色                                                                                    | `src/app/role/`                                                                    |
| server 级应用服务                                                                                         | `src/server/`，见 [server 指南](src/server/AGENTS.md)                              |
| server 侧 client 会话与文件传输                                                                           | `src/client/`、`src/client/file/`，见 [client 指南](src/client/AGENTS.md)          |
| paste buffer                                                                                              | `src/buffer/`，见 [buffer 指南](src/buffer/AGENTS.md)                              |
| 事件与资源原语、原生 endpoint：独立 crate `soma-runtime`（只依赖外部库与 `soma-slots`，不含领域词；各上下文 crate 根 `use soma_runtime as runtime;`，测试在本 crate 内，别的 crate 的测试经 `test-support` feature 的 `runtime::test_support`） | `crates/soma-runtime/`，见 [runtime 指南](crates/soma-runtime/AGENTS.md)            |
| 角色定时器属于哪个领域 owner、到期做什么：`DeadlineOwner`、`DeadlineKind`、`DeadlineState`（表机制在 runtime） | `src/deadline/`                                                                    |
| 内部资源探针的场景记录器（`cfg(soma_internal_resource_probe)`，普通构建是空孪生）                         | `src/resource_probe/`                                                              |
| 命令、配置与按键、格式；`codepoint-widths` 默认策略/解析/刷新                                             | `src/command/`、`src/config/`（`widths.rs`）、`src/format/`                        |
| 纯命令语言：参数值、校验与打印、命令规格/身份、命令树与列表分组 | `src/language/`，见 [language 指南](src/language/AGENTS.md) |
| 命令解析机器：词法、语法、显式帧栈与可恢复挂起协议 | `src/parser/`，见 [parser 指南](src/parser/AGENTS.md) |
| 命令队列的状态机数据：共享状态、队列 owner、item 顺序、item 与 batch、存储与生命周期、封闭续接值、wait-for 阻塞数据（执行与 `wait-for` handler 仍在 `src/command/`） | `src/queue/`，见 [queue 指南](src/queue/AGENTS.md) |
| session/window/pane 与布局                                                                                | `src/mux/`，数据借用包 `MuxBorrow`（`src/mux/mux_borrow.rs`，根唯一装配）；模型 registry 为 `ModelRegistry`（`src/mux/model_registry.rs`，只存 mux 实体；client/file/monitor/run-shell/format-job 各有自己上下文的 registry） |
| hook/通知事件                                                                                             | `src/events/`                                                                      |
| 共享内核：几何、错误、颜色/样式/属性、命名规则、按键名、packed 字符身份、环境变量、theme、typed 模型 key 与 event sink 身份、client wire flags、目标与按键事件纯值；静态 UTF-8 诊断 | `src/kernel/`，字符编码在 `packed_char.rs`，key 在 `model_key.rs`，flags 在 `client_flags.rs`，目标与事件在 `target.rs`、`key_event.rs`；见 [kernel 指南](src/kernel/AGENTS.md) |
| 纯文本工具：UTF-8 编解码、宽度表与文本处理、vis/unvis、strtonum、C 空白判断                               | 独立 crate `crates/soma-text/`，见 [text 指南](crates/soma-text/AGENTS.md)          |
| 进程/PTY/job、control mode                                                                                | `src/process/`、`src/control/`                                                     |
| 每个 client 连接的入站协议分发（server 侧一帧一个 `match`：解码 → 调 client/server/command 操作 → 回包；协议错误判定） | `src/connection/`（`soma-connection`），见 [connection 指南](src/connection/AGENTS.md) |
| tmux 私有协议的传输（imsg 帧编解码、peer 表 `Peers` 与链路、监听 socket 与接纳；只有两端依赖）：独立 crate，使用方 crate 根 `use soma_tmux_transport as tmux_transport;` | `crates/soma-tmux-transport/`，设计见 `docs/transport-extraction-design.md` |
| tmux 私有协议的无状态规则（消息类型号、协议版本、帧头布局与上限、每种消息的载荷编解码 `message::*` 与 `Outgoing`；只有传输与两端依赖）；其他协议（如 web）另建自己的 crate | `crates/soma-tmux-ipc/`，设计见 `docs/tmux-ipc-design.md`；边界检查 `just ipc-boundary` |
| 代际 slot 存储与它的 key（kernel 经 `kernel::slots` 重导出；runtime 直接依赖） | `crates/soma-slots/`；依赖边见 `tests/source/check.py` 的 `STANDALONE_PACKAGES` |
| 测试进程工具（只作开发依赖，任何 crate 的测试可用）：仓库根、在子进程或沙箱里单独重跑一个测试、fork 子进程所有权与信号屏蔽、分配计数与 fork 后分配陷阱 | `crates/soma-test-harness/`，见其 [README](crates/soma-test-harness/README.md)；只进测试构建由 `check.py` 的 `harness-edge` 保证 |
| 终端输入、屏幕                                                                                            | `src/emulator/`                                                                    |
| TTY、terminfo                                                                                             | `src/tty/`；terminfo 为独立 crate `crates/soma-terminfo/`，见其 [README](crates/soma-terminfo/README.md) |
| 窗口模式与状态栏                                                                                          | `src/ui/`                                                                          |
| OS 适配、BSD compat、日志、shell/path 与信号名                                                            | `src/platform/`                                                                    |
| 测试                                                                                                      | `tests/AGENTS.md`、`tests/README.md`；e2e `tests/e2e/`，上游回归 `tests/upstream/` |

## 基线与参考边界

- 当前兼容基线固定为 tmux `95c1c3d7c50795170fd95ec8614bf45fea09faab`（`next-3.9`，2026-10-12 由 `e880cf63` 同步而来）：
  源码树 `_ref/progress/upstream-sync/c-ref/95c1c3d7/`（含同参数构建的 C 参考二进制），完整上游克隆
  `_ref/code/tmux-upstream/`；两者默认只读。`_ref/code/tmux/` 仍是首次翻译基线 `e880cf63` 的参考检出，只用于追溯翻译来源。
- 首次翻译基线为 tmux `e880cf63e0a9fe095d7c5d313761520fb1a8653c` (`next-3.9`)，C2Rust 固定为
  `627cc9f96f8c8b1754acca77c43024497bd36e5a`；本阶段验收平台为 Linux x86_64，生成代码使用
  `edition 2024`， 首次翻译用 `nightly-2026-03-03`；当前构建工具链以 `rust-toolchain.toml`
  为准（`nightly-2026-09-24`，含 `rust-analyzer`、`rust-src` 组件）。crate
布局以固定生成器的实际输出为起点，现按上下文拆成 22 个 crate（2026-10-21 加入 `connection`，2026-10-22 加入 `deadline`、`resource_probe`，runtime 外提为
`crates/soma-runtime`，tmux 传输外提为 `crates/soma-tmux-transport`，2026-10-24 text 与 terminfo 分别外提为 `crates/soma-text`、`crates/soma-terminfo`）；`rustc-check-cfg` 由 `[workspace.lints]` 声明；
  不设 `build.rs`，不添加原生链接；不使用原 tmux C core 补洞。
- 需要时再明确做出这些决定，并把已采纳的决定记录到长期维护的项目文档中。不要把当前主机平台或参考检出说成产品层面的支持承诺。
- 参考检出里的上游构建命令和指引针对的是 tmux，不是 Soma。

## 上游参考

移植某个行为之前，先从对应的上游手册章节和实现读起。本表路径都相对于当前基线源码树
`_ref/progress/upstream-sync/c-ref/95c1c3d7/`（追溯首次翻译时用 `_ref/code/tmux/` 的同名文件）：

| 关注点                            | 入手位置                                                  |
| --------------------------------- | --------------------------------------------------------- |
| 用户可见行为与配置                | `tmux.1`、`example_tmux.conf`                             |
| 核心模型与 client/server 生命周期 | `tmux.h`、`server.c`、`client.c`、`session.c`、`window.c` |
| 命令解析与执行                    | `cmd-parse.y`、`cmd-*.c`                                  |
| 选项与格式展开                    | `options.c`、`options-table.c`、`format.c`                |
| 终端输入、输出与屏幕状态          | `input*.c`、`tty*.c`、`screen*.c`、`grid*.c`              |
| 回归场景                          | `regress/`，尤其是 `regress/control-client-sanity.sh`     |
| 源码来源与许可                    | `README`、`COPYING`、各源文件头部                         |

权威上游是 <https://github.com/tmux/tmux>。手册、源码和观察到的行为要取自
同一个已记录的基线；不要混用不同版本，也不要不声不响地跟随最新版。
`/data/C/Source/GitHub/Projects/ProgrammingLanguage/Rust/rmux` 是用户提供的只读 Rust
设计参考，不修改它。 它不是 1:1 tmux
实现，不直接搬用代码、继承行为假设或作为兼容性基准；借鉴的思路仍须对照固定 C tmux 用户面验证。
来源只在 `README.md` 的“来源”一节说明，不维护逐文件来源映射或第三方声明文件；新增非 tmux
上游来源时补一句。 存在 tmux 参考源码不等于选定 Soma 的许可证。

## 兼容性契约

- 声称兼容之前，先记录目标 tmux 版本/commit 以及测试所用的平台/环境。
- 增量移植；逐特性记录上游契约、已支持行为、缺口与证据，不将子集标称为完整 tmux 兼容。
- 保留 CLI 参数与命令别名、目标选择与
  ID、配置与选项语义、按键绑定、输出/错误/退出状态及终端行为；不要为演示简化。
- 保持 session/window/pane 语义：window 可以跨 session 链接，pane 拥有 PTY，并且 client detach
  不得结束 session 或其中正在运行的程序。
- 保持 client/server 行为，随着相关特性落地，也包括重新 attach 和多 client。
- tmux 私有的 client/server IPC，以及与上游 tmux client/server
  的互操作，是独立的决定，不由用户可见兼容性推导而来。
- **control mode 是有文档的公开接口，不是私有 IPC。**
  支持后，命令、输出分帧和通知都纳入兼容性契约与测试。
- 当文档、源码和观察到的行为互相矛盾时，做出最小复现并明确解决分歧，而不是猜测或悄悄改变语义。

## 验证

行为变更要补针对性的回归测试，并与已记录的 tmux 基线对比。 修 bug
时，只要可行，就先建立一个失败的复现再动实现。

- 使用隔离的 server、明确的测试 socket 路径、受控配置和一次性 session。
  绝不要把测试挂到开发者正在使用的 server 上，也不要对共享/默认 socket 做清理。
- 对比时要控制终端尺寸、`TERM`、locale、shell 和环境变量。比较稳定状态
  或渲染后的屏幕结果；只对真正不确定的字段做归一化，不要抹平行为差异。
- 覆盖相关的命令/配置解析、按键处理、session/window/pane 操作，以及链接 window 的生命周期。
- 对输入输出、全屏程序、resize、detach/reattach 和多 client 行为，要用真实 PTY 和 交互式 client
  来验证；只有单元测试和截图是不够的。
- 改动终端处理时，测试分块的 UTF-8/转义序列、宽字符与组合字符，以及畸形/截断输入。
  改动生命周期代码时，测试断连、错误、资源清理，以及在正常退出、已处理的失败
  和受支持的终止信号下的终端状态恢复。
- 新的测试运行要用明确的超时加以限制，并且只清理该次运行自己创建的资源。
  如实汇报实际跑了什么以及哪些行为未经验证；绝不要把计划中的检查说成已通过。
- 可重复的 CLI/server、真实 PTY 和固定上游回归入口及前提见 `tests/README.md`； 这些入口必须保持
  bwrap 隔离，运行产物写入 `_ref/tmp`，不得回退连接宿主 tmux。

构建、检查、测试统一经根 `justfile` 运行，不直接调用裸 `cargo`；缺少常用任务时补 recipe。

```sh
just fmt-check   # 格式检查；改完代码运行 just fmt（并行编辑规则见 src/AGENTS.md）
just lint        # 全仓 Clippy -D warnings
just test        # nextest 全部 target + doctest；无 nextest 时用 just test-cargo
just b           # 构建
just verify      # 验收（quick）；交付前 just verify --full，退出 0 即通过，失败看 stdout 指向的日志
```

验收检查全部在 `tests/`（入口 `tests/verify.sh`，阶段与分段执行见 `tests/README.md`）；不在主线程
手工拼凑检查组合，也不把验收脚本放进 `_ref/`。

针对性检查：`just check-lib`（仅 lib 快速类型检查）、`just typecheck`（全部
target）、`just test-lib`、 `just lint-files <路径>`（只看指定文件的 Clippy 诊断）。全仓 Clippy
（all-features `-D warnings`）与 `unsafe_code = "deny"` 已是常设门禁，保留的 `unsafe` 只在已审计的
OS 边界。 先跑针对性的测试，再跑更大范围的检查；对受影响的行为补上真实终端验证。

## 工作纪律

- 按已授权计划持续推进；中间切片完成不是自行停工的理由，不擅自缩小任务终点。
- lead 与子代理都直接在工作目录里改代码，不建代码副本、候选树或 patch 合入流程；能按文件所有权并发就并发，
  文件冲突、没法并发的工作合成大卡串行，不为了并发把任务切碎。
- 设计与计划（设计文档正文、取证、裁定、路线图、合卡与派工书里的方案）由 lead 亲自读代码、亲自写，不交给子代理起草或取证；
  子代理只做方案已定的实现与验证，停线报告里的事实由 lead 复核后再裁定。
- 子代理只做编译检查和本卡的定向测试；全量门禁（test-quick/`just test`、全量 lint、probe、resource-probe、`tests/source/check.py`、
  上游回归、e2e、`just verify`）只由 lead 在收口时跑一次。派工书的验证段只能整段复制
  `_ref/progress/ddd-architecture/plan/brief-template.md` 的模板块，并带 lead 实测的 `## Size` 段（单卡 ≤150 改动点、≤20 分钟、
  未决接缝 0，超出就切卡），派发前必须运行
  `python3 -B _ref/progress/ddd-architecture/script/brief-check.py <brief>`，退出码 0 才能派。
- `src/` 下新增顶层上下文/目录、或把模块搬到另一个上下文，属于结构决定：上下文只装一个概念（说明里不能用“和”串起不同种类的东西，
  如“值”和“机器”），名字回答“它为什么存在”，并对照 C 的文件划分。做出决定的当轮，在给用户的回复里用一行写明“放哪、为什么”，
  不等实现落地后才让用户在目录里看到。
- 没有新信息或可执行动作时，结束当前响应并交回控制权；不得在模型内部持续生成 thinking
  来模拟等待，也不得反复输出“等待通知”。后台任务结果只在真实完成通知到达后收取。
- 每次改动都要能追溯到当前的移植任务。不要夹带 AI 的前期铺垫、无关重构，
  也不要为了让某次对比通过就改动上游参考。
- 保留无关的工作区改动。除非被要求，不要提交、切分支，也不要 reset/stash 别人的工作。
- 项目文档和面向用户的说明用简体中文；关键技术术语、标识符、路径和命令保持英文原样，
  代码、代码标识符和代码注释同样保持英文。
- 本项目不使用 `long-running-task` skill / `long-job` 后台 worker（覆盖全局规则中的对应要求）。
  预计超过 240 秒的构建或测试拆成多个前台步骤，每步设显式 timeout 且不超过 240 秒； 编译类步骤被
  timeout 中断后重跑即可复用已完成的产物。
- 主线程（主 agent）的 Cargo 构建产物始终使用默认的 `target/` 目录，不设置 `CARGO_TARGET_DIR`。
  并发子代理可以用 `just agent-target <slice>` 建立私有目录 `_ref/tmp/target/<slice>` 作为自己的
  `CARGO_TARGET_DIR` 做检查；任务结束时运行一次 `just agent-target-clean <slice>` 清理，中途不清理。
- 其他一次性的构建产物、日志、fixture 和测试 socket 放在 `_ref/tmp/` 下，并显式指定输出路径。
  需要留存复用的脚本、下载的参考资料和日志分别放在 `_ref/script/`、`_ref/code/` 和 `_ref/log/`。
- 跨会话的调查证据放在 `_ref/progress/<topic>/` 下，用 `README.md` 记录当前结论， 用
  `exploration.md` 按日期记录行动与结果。这些是工作证据，不能替代已入库的产品契约、 回归 fixture
  或贡献者文档。
- 本文件只维护稳定规则与文档入口。测试成绩、运行 hash、后台任务 ID、门禁裁定、临时路径
  和逐轮修复流水写入主题进度与证据文档，不得再追加到本文件。
