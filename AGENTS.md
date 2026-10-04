# AGENTS.md

## 项目与当前阶段

Soma 是基于固定 tmux 基线 C2Rust 翻译的终端复用器，长期方向是 AI 辅助工作流。 Tokio 与 Rust terminfo
迁移已完成，当前按授权实施 Rust 惯用化；AI 集成是后续工作，不是隐含要求。

- 用 Rust 实现复用器，而不是把 tmux 二进制当作运行时引擎的包装层。
- 迁移保留 tmux 的用户可见语义；Rust 惯用化只按已批准计划逐域实施，不借此夹带无关功能或行为变化。
- 核心必须在没有 AI 模型、服务或网络连接的情况下仍可独立使用。
- 不要加入投机性的 AI 抽象、插件框架或模型提供方依赖。
- AI 方向不构成收集或上传终端内容、命令或 session 数据的授权。

## 工作边界与文档入口

- 使用原版 Tokio，不维护 Tokio/mio fork；兼容性以固定 C 版的用户可见行为为准。
- 开发方法、绑定约束与迁移边界遵循[开发指南](docs/devguide.md)。
- 性能分析、profiling 构建与优化方法统一见[性能工程指南](docs/perf.md)。
- 测试入口及已授权的定向同步适配见 [tests/README.md](tests/README.md)；不得扩大例外。
- 用户可见行为差异以 [DIFF.md](DIFF.md) 为准。
- 当前 Rust 惯用化按[计划](plans/rust-idiom-migration.md)执行；阶段进度、验收结果和证据
  只查[主题记录](_ref/progress/rust-idiom-migration/README.md)，不在本文件复制。
- Rust native 目标架构的详细设计见[提案](plans/tokio-native-architecture.md)；本文件只保留稳定约束。
- 按 DDD 重组 `src/` 的领域划分是惯用化之后的下一阶段，方案见[草案](plans/ddd-architecture-draft.md)（draft，未批准，
  不据此改代码）。
- Tokio 与 terminfo 的历史验收分别保留在 `_ref/progress/tokio-migration/` 和
  `_ref/progress/ncurses-removal/`，不因后续重构改写。

## 代码定位

仓库内全部 Rust 代码（包括 `tests/` 与 `build.rs`）遵循 [src/AGENTS.md](src/AGENTS.md) 的通用约束；
各领域目录的 `AGENTS.md` 只补充局部约束。

| 关注点                                 | 位置                                                                               |
| -------------------------------------- | ---------------------------------------------------------------------------------- |
| 入口                                   | `src/main.rs` → `src/lib.rs::run` → `src/app/tmux.rs::main`                        |
| 根状态与角色循环                       | `CoreState`（`src/app/core.rs`）；`RoleDriver`、`run_role`（`src/app/driver.rs`）  |
| client/server 生命周期、资源原语       | `src/app/`、`src/runtime/`                                                         |
| 命令、配置与按键、格式                 | `src/command/`、`src/config/`、`src/format/`                                       |
| session/window/pane 与布局             | `src/mux/`，registry 为 `ModelRegistry`（`src/mux/model.rs`）                      |
| hook/通知事件、环境变量                | `src/events/`、`src/environment/`                                                  |
| 进程/PTY/job、私有 IPC、control mode   | `src/process/`、`src/ipc/`、`src/control/`                                         |
| 终端输入、屏幕、TTY、terminfo          | `src/terminal/`，terminfo 在 `src/terminal/terminfo/`                              |
| 窗口模式与状态栏、OS 适配与 BSD compat | `src/ui/`、`src/platform/`                                                         |
| 测试                                   | `tests/AGENTS.md`、`tests/README.md`；e2e `tests/e2e/`，上游回归 `tests/upstream/` |

## 基线与参考边界

- `_ref/code/tmux/` 是上游参考源码，非 Soma 实现；默认只读，仅任务明确要求时修改。
- 当前翻译基线固定为 tmux `e880cf63e0a9fe095d7c5d313761520fb1a8653c` (`next-3.9`)，C2Rust 固定为
  `627cc9f96f8c8b1754acca77c43024497bd36e5a`；本阶段验收平台为 Linux x86_64，生成代码使用
  `edition 2024`， 首次翻译用 `nightly-2026-03-03`；当前构建工具链以 `rust-toolchain.toml`
  为准（`nightly-2026-09-24`，含 `rust-analyzer`、`rust-src` 组件）。crate
  布局以固定生成器的实际输出为起点；根 `build.rs` 只声明 `rustc-check-cfg` 与
  `rerun-if-changed`，不添加原生链接；不使用原 tmux C core 补洞。
- 需要时再明确做出这些决定，并把已采纳的决定记录到长期维护的项目文档中。不要把当前主机平台或参考检出说成产品层面的支持承诺。
- 参考检出里的上游构建命令和指引针对的是 tmux，不是 Soma。

## 上游参考

移植某个行为之前，先从对应的上游手册章节和实现读起。本表路径都相对于 `_ref/code/tmux/`：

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
（all-features `-D warnings`）与 `unsafe_code = "deny"` 已是常设门禁，保留的 `unsafe` 只在已审计的 OS 边界。
先跑针对性的测试，再跑更大范围的检查；对受影响的行为补上真实终端验证。

## 工作纪律

- 按已授权计划持续推进；中间切片完成不是自行停工的理由，不擅自缩小任务终点。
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
