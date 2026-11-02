# AGENTS.md

Soma 是用 Rust 实现的终端复用器：以固定 tmux 基线的 C2Rust 翻译为起点，原地重构为 Rust native 实现。
长期方向是 AI 辅助工作流，但 AI 集成是后续工作，不是当前的隐含要求。

本文件只写全仓稳定的规则和入口，按目录逐层披露：子目录的结构与局部约束写在该目录自己的 `AGENTS.md`。
计划进度、验收结果、运行记录和证据放在 `plans/` 与 `_ref/progress/<topic>/`，不写进本文件。

## 1. 产品边界

- Soma 自己实现复用器，不包装 tmux 二进制作运行时引擎，也不用原 tmux C core 补洞。
- 用户可见语义以固定 tmux 基线为准。结构重组只按已批准的计划分阶段进行，不夹带无关功能或行为变化。
- 核心在没有 AI 模型、服务或网络时完整可用；不加投机性的 AI 抽象、插件框架或模型提供方依赖。
- AI 方向不授权收集或上传终端内容、命令或 session 数据。
- 使用原版 Tokio，不维护 Tokio/mio fork。

## 2. 目录与文档

| 目录 | 内容 | 指南 |
| ---- | ---- | ---- |
| `src/main.rs` | 二进制薄入口，只调用 `soma_app::entry::main` | — |
| `crates/` | 全部 Rust 实现，每个上下文一个 crate `soma-<ctx>` | [crates/AGENTS.md](crates/AGENTS.md) |
| `tests/` | 集成测试、e2e、上游回归与验收入口 `verify.sh` | [tests/AGENTS.md](tests/AGENTS.md) |
| `docs/` | 开发指南、编码风格、性能与设计文档 | 见下表 |
| `plans/` | 已批准的计划 | — |
| `_ref/` | 参考源码、进度与证据、临时产物，不进入产品 | 见第 6 节 |

| 文档 | 何时读 |
| ---- | ------ |
| [开发指南](docs/devguide.md) | 开发方法、绑定约束与迁移边界 |
| [Rust 编码风格](docs/rust-coding-style.md) | 写任何 Rust 代码之前（第 4 节是其中最常被违反的部分） |
| [性能工程指南](docs/perf.md) | 性能分析、profiling 构建与优化 |
| [tests/README.md](tests/README.md) | 测试入口、前提与运行命令 |
| [验收设计](docs/verification.md)、[上游回归](docs/tmux-regress-suite.md) | 验收阶段的语义；上游回归已授权的一次性副本适配，不得扩大例外 |
| [DIFF.md](DIFF.md) | 已授权的用户可见行为差异，以它为准 |
| [DDD 目标架构](_ref/progress/ddd-architecture/design/target.md)、[设计原则](_ref/progress/ddd-architecture/evidence/p3/design-principles.md) | 做结构改动之前 |
| [Rust native 目标架构](plans/tokio-native-architecture.md) | 改动运行时、角色循环与资源所有权之前 |

## 3. 兼容基线与上游参考

### 基线

- 当前兼容基线是 tmux `95c1c3d7c50795170fd95ec8614bf45fea09faab`（`next-3.9`）。源码树在
  `_ref/progress/upstream-sync/c-ref/95c1c3d7/`（含同参数构建的 C 参考二进制），完整上游克隆在 `_ref/code/tmux-upstream/`，
  两者只读。
- 首次翻译基线是 tmux `e880cf63e0a9fe095d7c5d313761520fb1a8653c`，C2Rust 固定为
  `627cc9f96f8c8b1754acca77c43024497bd36e5a`；其检出 `_ref/code/tmux/` 只用于追溯翻译来源。
- 验收环境：Linux x86_64，`edition 2024`，工具链以 `rust-toolchain.toml` 为准；不设 `build.rs`，不加原生链接，
  `rustc-check-cfg` 由 `[workspace.lints]` 声明。这是验收环境，不是产品的平台支持承诺；新的平台或构建决定在需要时
  明确做出，并记入长期文档。
- 参考检出里的构建命令和指引针对 tmux，不适用于 Soma。

### 上游参考

移植一个行为之前，先读对应的手册章节和实现。路径相对于基线源码树（追溯首次翻译时用 `_ref/code/tmux/` 的同名文件）：

| 关注点 | 入手位置 |
| ------ | -------- |
| 用户可见行为与配置 | `tmux.1`、`example_tmux.conf` |
| 核心模型与 client/server 生命周期 | `tmux.h`、`server.c`、`client.c`、`session.c`、`window.c` |
| 命令解析与执行 | `cmd-parse.y`、`cmd-*.c` |
| 选项与格式展开 | `options.c`、`options-table.c`、`format.c` |
| 终端输入、输出与屏幕状态 | `input*.c`、`tty*.c`、`screen*.c`、`grid*.c` |
| 回归场景 | `regress/`，尤其是 `regress/control-client-sanity.sh` |
| 源码来源与许可 | `README`、`COPYING`、各源文件头部 |

- 权威上游是 <https://github.com/tmux/tmux>。手册、源码和观察到的行为取自同一个已记录的基线，不混用版本，
  也不悄悄跟随最新版；不为让某次对比通过而改动上游参考。
- `/data/C/Source/GitHub/Projects/ProgrammingLanguage/Rust/rmux` 是只读的 Rust 设计参考，不是 1:1 tmux 实现：
  不搬代码、不继承其行为假设、不作兼容基准，借鉴的思路仍要对照固定 C tmux 验证。
- 来源只在 `README.md` 的“来源与许可”一节说明，新增非 tmux 来源时补一句；不维护逐文件来源映射或第三方声明文件。
  存在 tmux 参考源码不等于选定了 Soma 的许可证。

### 兼容性契约

- 声称兼容之前，先记录目标 tmux commit 和测试所用的平台与环境。逐特性记录上游契约、已支持行为、缺口与证据，
  不把子集说成完整兼容。
- 保留 CLI 参数与命令别名、目标选择与 ID、配置与选项语义、按键绑定、输出/错误/退出状态及终端行为，不为演示简化。
- 保留 session/window/pane 语义：window 可以跨 session 链接，pane 拥有 PTY，client detach 不结束 session 及其中的程序。
- 保留 client/server 行为，包括随特性落地的重新 attach 与多 client。
- tmux 私有的 client/server IPC 及与上游 tmux 的互操作是单独的决定，不由用户可见兼容性推出。
- **control mode 是有文档的公开接口，不是私有 IPC**：命令、输出分帧和通知都属于兼容契约，都要测试。
- 文档、源码和观察到的行为互相矛盾时，做最小复现并明确裁决，不猜测，也不悄悄改变语义。

## 4. Rust 编码规则（强制）

写 Rust 代码之前先读 [Rust 编码风格](docs/rust-coding-style.md)。下面是最常被违反的条目，违反任何一条都不算完成。
测试、夹具和 mock 与生产代码适用同一套规则；子代理的派工书必须要求先读本节。

- **导入与路径**
  - 不重导出：不写 `pub use`、`pub(crate) use`、`pub(super) use`，crate 根上不起别名、不导入（`use soma_mux as mux;`）。
    唯一例外是 compat 按版本或平台选择实现。使用方按定义处路径导入（`use soma_command::queue::cmd_ctx::CmdCtx;`）。
  - 代码里的路径不超过两段（`absolute-paths-max-segments = 2`）：长路径放进文件头或函数内的 `use`，不在表达式、类型、
    断言里写 `crate::a::b::f()`、`soma_x::y::Z::new()`。
  - 不用 glob 导入，只有 `mod tests` 开头的 `use super::*` 例外。
  - 一条 `use` 只从一个模块导入（`{..}` 里不出现 `::`），按 std → 外部 crate → workspace 分组。
  - 函数导入其模块后写 `模块::函数()`；类型和 trait 导入后用短名，trait 优先在函数内局部导入。
- **状态与所有权**：状态显式传递，不用可变全局变量（`static mut`、存领域状态的全局 `static`）代替参数，测试的 mock 也一样
  （行为放进显式传入的值或不可变的 `static` 表）。单例函数等设计模式在必要时可以用，写明理由；`thread_local!` 可以用于
  缓存、复用缓冲等性能目的，但不当全局变量的替代。尽量不用 `Rc`/`Arc`，用时写明谁共享、为什么；借用优先于 `.clone()`。
- **可见性**：只用私有、`pub(super)`、`pub(crate)`、`pub`，不写 `pub(in …)`。项只在被别的 crate 使用时才 `pub`；
  结构体字段不跨 crate 公开。
- **不为测试开洞**：生产代码里不出现 `test_support` 模块、`test-support` feature、测试专用的 `pub`、`Probe` 变体或转调，
  也不为测试放宽可见性。测试要替换依赖时，在依赖处保留一层合理的抽象（trait 或函数指针表），生产实现与测试的
  fake/stub/mock 都实现它，经依赖注入传入（参照 muduo 的 `SocketsOps`），mock 由测试自己写。测别的 crate 私有步骤的
  测试搬回定义它的 crate；每个 crate 的夹具是私有的 `#[cfg(test)] mod test_fixtures`。
- **抽象**：为当前确有的需要（包括测试注入依赖）加抽象，不算投机设计；但不随意添加，例如没有理由的泛型参数。
- **控制流与错误**：用模式匹配，不先检查再 `unwrap`；生产代码不 `unwrap()`，必须 panic 时用 `expect("原因")`；
  组合子链不如 `match`/`if let`/`?` 清楚时展开；守卫语句提前返回，不堆深层嵌套；链式调用最多三段；不用 `catch_unwind`、
  `for_each`；错误用 `soma-error` 的 `Result` 与错误枚举。
- **lint 例外**：不随手加 `#[allow(..)]`/`#[expect(..)]`；确需时限定在最小范围，并用 `reason = "…"` 写明为什么规则在此不适用。
- **文档与注释**：非私有项都有 `///`；注释写为什么，不复述名字，不留注释掉的代码，不写计划或任务编号。
- **类型**：C 标量改原生类型（长度和下标 `usize`，坐标和尺寸 `u32`，字节 `u8`，-1 哨兵改 `Option`）；能 `#[derive]`
  就不手写；能实现标准 trait 就不另起同名方法；getter 不加 `get_`。
- **交付**：改完运行 rustfmt；本 crate 的 `cargo clippy --tests -- -D warnings` 零告警。

## 5. 验证

### 原则

- 行为变更补针对性的回归测试，并与基线 tmux 对比；修 bug 时尽量先建立失败的复现，再改实现。
- 代码层面的验收只认 Rust 工具链（rustc、cargo、clippy、rustdoc、Rust 测试）和真实二进制的行为测试。用脚本解析
  Rust 源码只能用于探索和定位，不能证明改对了。
- 测试替换依赖走抽象加依赖注入，不在生产代码开洞（见第 4 节）。
- 如实汇报实际运行了什么、哪些行为没有验证；不把计划中的检查说成已通过。

### 测试环境与覆盖

- 用隔离的 server、明确的测试 socket、受控配置和一次性 session；不连开发者正在用的 server，不清理共享或默认 socket。
- 对比时固定终端尺寸、`TERM`、locale、shell 和环境变量；比较稳定状态或渲染后的屏幕，只归一化真正不确定的字段，
  不抹平行为差异。
- 覆盖相关的命令与配置解析、按键处理、session/window/pane 操作，以及链接 window 的生命周期。
- 输入输出、全屏程序、resize、detach/reattach 和多 client 要用真实 PTY 与交互式 client 验证，单元测试和截图不够。
- 改终端处理时，测分块的 UTF-8 与转义序列、宽字符与组合字符、畸形与截断输入。改生命周期代码时，测断连、错误、
  资源清理，以及正常退出、已处理的失败和受支持的终止信号下的终端状态恢复。
- 每次测试运行都有明确的超时，只清理本次运行创建的资源。
- CLI/server、真实 PTY 和上游回归入口及其前提见 [tests/README.md](tests/README.md)；这些入口保持 bwrap 隔离，产物写入
  `_ref/tmp`，不回退连接宿主 tmux。

### 命令

构建、检查和测试都经根 `justfile`，不直接调用裸 `cargo`；缺少常用任务时补 recipe。

```sh
just b           # 构建
just fmt-check   # 格式检查；改完运行 just fmt（并行编辑时的规则见 crates/AGENTS.md）
just lint        # 全仓 Clippy（all-features，-D warnings）
just test        # nextest 全部 target 加 doctest；没有 nextest 时用 just test-cargo
just verify      # 验收（quick）；交付前跑 just verify --full，退出 0 即通过，失败时看 stdout 指向的日志
```

- 针对性检查：`just check-lib`（只类型检查 lib）、`just typecheck`（全部 target）、`just test-lib`、
  `just lint-files <路径>`（只看指定文件的诊断）。先跑针对性检查，再跑大范围的，并给受影响的行为补真实终端验证。
- 全仓 Clippy 与 `unsafe_code = "deny"` 是常设门禁；保留的 `unsafe` 只在审计过的 OS 边界。
- 验收检查全部在 `tests/`（入口 `tests/verify.sh`，分阶段执行见 [验收设计](docs/verification.md)）；不在主线程手工拼凑检查组合，
  也不把验收脚本放进 `_ref/`。

## 6. 工作方式

### 推进与分工

- 按已授权的计划推进到终点；完成中间切片不是停下的理由，不擅自缩小任务范围。
- 每处改动都能追溯到当前任务，不夹带无关重构或 AI 方向的铺垫。
- 设计与计划（设计文档、取证、裁定、路线图、合卡与派工书里的方案）由 lead 亲自读代码、亲自写；子代理只实现和验证已定的方案，
  其停线报告里的事实由 lead 复核后再裁定。
- lead 与子代理都直接在工作目录里改代码，不建代码副本、候选树或 patch 合入流程。能按文件所有权并发就并发；
  文件冲突或无法并发的工作合成大卡串行，不为了并发把任务切碎。
- 子代理只做编译检查和本卡的定向测试。全量门禁（`just test`、全量 lint、probe、resource-probe、上游回归、e2e、
  `just verify`）只由 lead 在收口时跑一次。
- 派工书的验证段整段复制 `_ref/progress/ddd-architecture/plan/brief-template.md` 的模板块，并带 lead 实测的 `## Size` 段
  （单卡不超过 150 个改动点、20 分钟、0 个未决接缝，超出就切卡）；派发前运行
  `python3 -B _ref/progress/ddd-architecture/script/brief-check.py <brief>`，退出码为 0 才能派。
- 新增 crate 或顶层目录、把模块搬到另一个上下文，都是结构决定：一个上下文只装一个概念（说明里不能用“和”串起不同种类的
  东西，如“值”和“机器”），名字回答“它为什么存在”。划分从领域和要提供的功能出发，追求高内聚、低耦合，不照搬现有文件
  或 C 的文件划分：C 与现有代码只用来核对行为、找出遗漏，不决定边界。做出决定的当轮，就在回复里用一行写明放哪、为什么。
- 没有新信息或可执行的动作时，结束响应交回控制权；不在内部持续思考来模拟等待，也不反复输出“等待通知”。
  后台任务的结果只在收到完成通知后收取。

### 构建与产物

- 不使用 `long-running-task` skill 或 `long-job` 后台 worker（覆盖全局规则）。预计超过 240 秒的构建或测试拆成多个
  前台步骤，每步设显式 timeout 且不超过 240 秒；编译被 timeout 中断后重跑即可复用已完成的产物。
- 主线程的 Cargo 产物始终在默认的 `target/`，不设置 `CARGO_TARGET_DIR`。并发子代理用 `just agent-target <slice>` 建立私有的
  `_ref/tmp/target/<slice>` 作为自己的 `CARGO_TARGET_DIR`，任务结束时运行一次 `just agent-target-clean <slice>`，中途不清理。
- 一次性的构建产物、日志、fixture 和测试 socket 放在 `_ref/tmp/`，并显式指定输出路径；要留存复用的脚本、下载的参考资料和
  日志分别放在 `_ref/script/`、`_ref/code/`、`_ref/log/`。
- 跨会话的调查放在 `_ref/progress/<topic>/`：`README.md` 记当前结论，`exploration.md` 按日期记行动与结果。它们是工作证据，
  不能替代入库的产品契约、回归 fixture 或贡献者文档；历史验收记录不因后续重构改写。

### 工作区与语言

- 保留无关的工作区改动；除非被要求，不提交、不切分支，也不 reset/stash 别人的工作。
- 项目文档和面向用户的说明用简体中文，技术术语、标识符、路径和命令保持英文；代码、标识符和代码注释用英文。
- 本文件只放稳定规则与入口；测试成绩、运行 hash、后台任务 ID、门禁裁定、临时路径和逐轮修复流水写进主题进度与证据文档。
