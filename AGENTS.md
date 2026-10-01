# AGENTS.md

## 项目与当前阶段

Soma 是一个终端复用器，长期方向是 AI 辅助的工作流。
工程以固定 tmux 基线的 C2Rust 翻译为基础；Tokio 事件后端与 Rust terminfo 迁移已完成，
当前进入已授权的 Rust 惯用化迁移阶段。
AI 集成属于后续工作，不是当前任务的隐含要求。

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
- Tokio 与 terminfo 的历史验收分别保留在 `_ref/progress/tokio-migration/` 和
  `_ref/progress/ncurses-removal/`，不因后续重构改写。

## 代码定位

- 入口：`src/main.rs` → `src/lib.rs::run` → `src/app/tmux.rs::main`；client/server 生命周期和
  角色调度见 `src/app/`，资源原语见 `src/runtime/`。
- 命令解析、目标选择与执行见 `src/command/`；配置选项与按键见 `src/config/`；格式展开见
  `src/format/`。
- session/window/pane 与布局见 `src/mux/`；进程、PTY 与 job 见 `src/process/`；私有 peer
  消息编解码及传输见 `src/ipc/`，公开 control mode 见 `src/control/`。
- 终端输入、屏幕与 TTY 见 `src/terminal/`；交互窗口模式和状态栏见 `src/ui/`；C ABI 与
  过渡平台适配见 `src/platform/`。这些目录中的 `AGENTS.md` 只补充各自的局部约束。
- 测试入口与隔离边界见 `tests/AGENTS.md` 和 `tests/README.md`；真实 e2e 和固定上游
  回归分别见 `tests/e2e/`、`tests/upstream/`。构建和检查入口以根 `justfile` 为准。

## 基线与参考边界

- `_ref/code/tmux/` 存放的是上游 tmux 参考源码，不是 Soma 的实现。
  除非任务明确要求改动该参考检出，否则按只读对待。
- 当前翻译基线固定为 tmux `e880cf63e0a9fe095d7c5d313761520fb1a8653c`
  (`next-3.9`)，C2Rust 固定为 `627cc9f96f8c8b1754acca77c43024497bd36e5a`；
  本阶段验收平台为 Linux x86_64，生成代码使用 `edition 2024`，首次翻译用
  `nightly-2026-03-03`；当前构建工具链以 `rust-toolchain.toml` 为准（`nightly-2026-09-24`，
  含 `rust-analyzer`、`rust-src` 组件）。crate 布局以固定生成器的实际输出为起点，原生依赖与
  运行时路径由根 `build.rs` 固定到已验证的 C base 配置；不使用原 tmux C core 补洞。
- 需要时再明确做出这些决定，并把已采纳的决定记录到长期维护的项目文档中。
  不要把当前主机平台或参考检出说成产品层面的支持承诺。
- 参考检出里的上游构建命令和指引针对的是 tmux，不是 Soma。

## 上游参考

移植某个行为之前，先从对应的上游手册章节和实现读起。
本表中的所有路径都相对于 `_ref/code/tmux/`：

| 关注点 | 入手位置 |
| --- | --- |
| 用户可见行为与配置 | `tmux.1`、`example_tmux.conf` |
| 核心模型与 client/server 生命周期 | `tmux.h`、`server.c`、`client.c`、`session.c`、`window.c` |
| 命令解析与执行 | `cmd-parse.y`、`cmd-*.c` |
| 选项与格式展开 | `options.c`、`options-table.c`、`format.c` |
| 终端输入、输出与屏幕状态 | `input*.c`、`tty*.c`、`screen*.c`、`grid*.c` |
| 回归场景 | `regress/`，尤其是 `regress/control-client-sanity.sh` |
| 源码来源与许可 | `README`、`COPYING`、各源文件头部 |

权威上游是 <https://github.com/tmux/tmux>。手册、源码和观察到的行为要取自
同一个已记录的基线；不要混用不同版本，也不要不声不响地跟随最新版。
用户另提供`/data/C/Source/GitHub/Projects/ProgrammingLanguage/Rust/rmux`作为只读Rust设计参考。
它不是1:1 tmux实现，不能直接搬用代码、继承其行为假设或当作兼容性基准；参考的实现思路仍须
在Soma中对照固定C tmux的用户面验证，不修改该参考仓库。
来源只在 `README.md` 的“来源”一节做项目级说明，不维护逐文件的来源映射或第三方声明文件；
引入新的上游来源（非 tmux）时在该节补一句。仓库中存在 tmux 参考源码并不等于选定了 Soma 的许可证。

## 兼容性契约

- 声称兼容之前，先记录目标 tmux 版本/commit 以及测试所用的平台/环境。
- 增量移植。对每个特性，明确它的上游契约、已支持行为、
  已知缺口和验证证据。不要把不完整的子集标称为完全兼容 tmux。
- 用户可见的兼容性包括 CLI 参数与命令别名、目标选择与 ID、
  配置与选项语义、按键绑定、输出/错误/退出状态，以及终端行为。
  移植某个特性时要保留这些；不要为了演示而悄悄简化。
- 保持 session/window/pane 语义：window 可以跨 session 链接，pane 拥有 PTY，
  并且 client detach 不得结束 session 或其中正在运行的程序。
- 保持 client/server 行为，随着相关特性落地，也包括重新 attach 和多 client。
- tmux 私有的 client/server IPC，以及与上游 tmux client/server 的互操作，
  是独立的决定，不由用户可见兼容性推导而来。
- **control mode 是有文档的公开接口，不是私有 IPC。** 一旦支持，它的命令、
  输出分帧和通知都属于兼容性契约和测试范围。
- 当文档、源码和观察到的行为互相矛盾时，做出最小复现并明确解决分歧，
  而不是猜测或悄悄改变语义。

## Rust 与终端工程

- 首次 C2Rust 翻译的门槛只要求保行为；该阶段已经结束。当前按迁移计划对翻译代码做原地、渐进的重构：
  每一步保持用户可见行为并可独立验证，结构体、框架、命名、内部表示与算法实现都可以演进，
  约束只有用户可见行为、资源安全与来源可追溯；不做 greenfield 重写，不长期并存两套实现。
- 稳定目标是 Rust native：领域之间走普通 Rust 调用和领域自有类型，内存与资源交给原生容器和 RAII，
  不再用 malloc/realloc/free 手工管理；描述符等句柄用带所有权与借用语义的强类型（如 `OwnedFd`、
  `BorrowedFd` 及对应的 typed API）表达，而不是裸 `RawFd`。应用自身的 `extern "C"`、`no_mangle`
  和为对齐 C 布局而复制的结构壳都是过渡产物，不是最终架构；应用层的 C ABI 与内存布局不是需要长期
  维持的兼容承诺。
- 不用 `thread_local!` 或全局单例取状态。状态沿调用链显式传递：根状态 `&CoreState`，或只借所需部分的
  领域 ctx（如 `CmdCtx`、`ModeCtx`、`EventContext`），需要时可新增 ctx 类型。新代码不新增 `thread_local!`；
  现存的 `current_core()` 与其他生产代码中的 `thread_local!` 属于迁移对象。根状态由 `Arc` 拥有（为之后的多线程
  支持，见计划 D11）：函数收 `&CoreState`/借用型 ctx，只有跨调用长期持有根的一方克隆 `Arc`；registry 内对象不持
  强引用根。
- 操作系统能力优先经 std、Tokio 或契约吻合的 typed Rust crate 访问。这些依赖内部怎么调用 syscall 或
  libc 是它们的实现细节，不构成 Soma 的应用级 ABI 承诺，也不要求 Soma 去消除依赖链里的 libc。
  Soma 自身的 libc 声明（`src/platform/libc_bindings.rs`）与 OS 类 compat 模块是过渡边界，按计划删除。
- 模块归组不等于完成 Rust 化。一个领域只有在表示私有、类型唯一、调用经过 Rust 路径、
  被替换实现和过渡桥已删除后，才能标记为已转换。
- 不要求一次消除全部 `unsafe`。仍由 calloc/free 管理的对象不得嵌入需 Drop 的字段；一个对象的分配、
  使用与销毁必须作为同一个闭合范围一起迁移，不得长期混用两套管理方式。剩余的 unsafe 与外部边界
  必须随着领域迁移收敛到有明确不变量的位置。终态为 crate 级 `unsafe_code = "deny"`，剩余 unsafe
  只在经审计的 OS 边界白名单内，每处写明 `// SAFETY:`。
- 一边重构一边消除 unsafe：改到哪里就在同一步把那里的 unsafe 解决掉，不留给后续批次。任何切片都不得使
  所触及文件的 `unsafe` 计数上升；唯一例外是纯搬移造成的逐文件转移，只在同一组内允许，该组涉及文件的合计
  不得上升，切片结束时所拥有范围的合计必须下降；新写的访问器、算法与辅助函数在函数体允许时为 safe `fn`；函数体已不含
  unsafe 操作的函数去掉 `unsafe`（仅 Rust 调用的同时去掉 `extern "C"`/`no_mangle`）；能改为在拥有型数据
  （`&T`/`&mut T` 加 key）上操作的逻辑，不再经裸指针句柄访问。
- 所改代码持有引用而不是裸指针：参数与局部变量在借用期间无其他别名读写时用 `&T`/`&mut T`，调用写
  `target.session()` 而不是 `(*target).session()`；裸指针在来源处一次转换为引用并写 `// SAFETY:`，不逐个调用点解引用。
- 不写多重解引用（`(*(*target).window()).sx`、`(*find_state_window(target)).sx`）：经指针到达的对象先绑定为
  有名字的引用局部变量（`let window = …;`），再写 `window.sx`。
- 不写 `::core::ptr::null_mut::<T>()` 这类全路径：`use std::ptr;` 后写 `ptr::null_mut()`（类型可推断时省略
  turbofish）；`::core::ffi::`、`::core::mem::` 同理用 `use` 导入，`size_of` 直接用 prelude。
- 根 `unused_must_use = "deny"` 保留；尚未转换的生成模块命名空间暂按已复现的 C 表达式
  丢弃值告警使用 `warn`，该豁免随领域完成转换撤销，不单独为消除告警改写模块。其他手写代码仍为 deny。
- 写地道的 Rust，对 client、session、PTY、socket 和子进程有明确的所有权。
  让终端解析、屏幕状态、渲染与操作系统/进程交互在概念上保持区分；
  但这不意味着每个概念都要一个 crate 或一层抽象。
- 优先 safe Rust 和 RAII。隔离必要的 `unsafe`/FFI，并写明确切的安全不变量、
  描述符所有权以及相关的信号/线程约束。
- client 拆除时必须恢复自己的终端状态，同时不破坏 server 持有的持久 session。
  显式销毁 session/pane 时要尊重共享 window 的生命周期，并释放自己持有的资源。
- 显式处理部分读写、EOF、系统调用失败、resize 事件和子进程回收。
  不要吞掉 I/O 错误，也不要把畸形的外部输入变成 panic。
- 把终端输出和 IPC 输入当作不可信字节流。UTF-8 和转义序列可能跨越多次读取；
  要给解析状态和缓冲设上界，同时不能悄悄丢弃合法的终端行为。
- 在自造通用的 PTY、终端解析、Unicode 宽度或 IPC 机制之前，先把上游行为与
  标准库设施、已有依赖和维护良好的库做对比。契约吻合就复用；
  当本地实现确实是更简单完整的方案时，说明理由。
- 不要仅为将来可能用到就引入异步运行时、庞大的 trait 体系或共享抽象。
  依赖和并发选择要可见，并由当前任务证明其必要性。
- 链式调用不超过 3 段（`a.b().c().d()` 已是上限）。更长的链拆成名字有意义的临时变量；
  `Option`/`Result` 上的 `map`/`and_then`/`map_or_else`/`unwrap_or_else` 等组合子串联，
  优先直接展开为 `match`、`if let`、`let … else` 或 `?`。可读性优先于简短。
- 重构的目标是简化：改动后的代码应当更短或同样短且更易读。真实使用中有界的值直接用自然类型的普通运算，
  不为不可能的情况绕道 `i64`、加 `checked_*`/`try_from`/分支/helper/测试；做不到更简单就不改。
- 改算术、类型、哨兵或边界之前，先弄清值在真实 tmux 中的来源、实际大小和用法（值域事实表见
  `_ref/progress/rust-idiom-migration/value-ranges.md`，均出自固定 C 源码）。不为不可能出现的状态加分支、测试或
  “回绕”注释；真实可达的回绕在生产方显式化，保留的 `wrapping_*` 注释要写明触发它的具体场景；
  不用扩宽后取模、截断等写法伪装回绕。
- C 的标量类型在 Rust 路径上一律改原生写法：浮点 `f64`/`f32`，字节 `u8`（`c_char` 只留在 `CStr`/C 调用边界），
  码点 `char`，真假 `bool`，`time_t` 等系统标量用对应宽度原生整数或 `nix` 的 typed 类型（`Pid`、`Mode`）。
  整数：下标/长度用 `usize`，坐标/尺寸用 `u32`，字节用 `u8`，固定宽度值用
  `u16`/`u32`/`u64`；有负值语义的用 `i8`/`i16`/`i32`/`i64`/`isize`（偏移与增量 `i32`，下标差 `isize`，
  时间差 `i64`）；-1 哨兵改 `Option`，0/1 标志改 `bool`；遍历用迭代器而不是 `while (i as usize) < len`。
  `c_int`/`u_int`/`size_t` 等 C 别名只留在真实 C ABI 边界，并在边界处一次转换；截断或变号转换用 `TryFrom`。
- 代码风格以根目录 `rustfmt.toml` 为准（`max_width = 113`、`chain_width = 0` 等）；
  写完代码运行 `just fmt`。
- 代码与注释中不写计划或任务编号（如 `B6`、`B9.T6`、`M8`）；阶段与进度只记在计划和进度文档。
- 构建、检查、测试等任务统一经根目录 `justfile` 运行，不直接调用裸 `cargo`；缺少常用任务时补 recipe。

## 验证

行为变更要补针对性的回归测试，并与已记录的 tmux 基线对比。
修 bug 时，只要可行，就先建立一个失败的复现再动实现。

- 性能分析与优化遵循[性能工程指南](docs/perf.md)，不在此重复维护。

- 使用隔离的 server、明确的测试 socket 路径、受控配置和一次性 session。
  绝不要把测试挂到开发者正在使用的 server 上，也不要对共享/默认 socket 做清理。
- 对比时要控制终端尺寸、`TERM`、locale、shell 和环境变量。比较稳定状态
  或渲染后的屏幕结果；只对真正不确定的字段做归一化，不要抹平行为差异。
- 覆盖相关的命令/配置解析、按键处理、session/window/pane 操作，以及链接 window 的生命周期。
- 对输入输出、全屏程序、resize、detach/reattach 和多 client 行为，要用真实 PTY 和
  交互式 client 来验证；只有单元测试和截图是不够的。
- 改动终端处理时，测试分块的 UTF-8/转义序列、宽字符与组合字符，以及畸形/截断输入。
  改动生命周期代码时，测试断连、错误、资源清理，以及在正常退出、已处理的失败
  和受支持的终止信号下的终端状态恢复。
- 新的测试运行要用明确的超时加以限制，并且只清理该次运行自己创建的资源。
  如实汇报实际跑了什么以及哪些行为未经验证；绝不要把计划中的检查说成已通过。
- 可重复的 CLI/server、真实 PTY 和固定上游回归入口及前提见 `tests/README.md`；
  这些入口必须保持 bwrap 隔离，运行产物写入 `_ref/tmp`，不得回退连接宿主 tmux。

Rust 工程治理检查在仓库根目录运行：

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace
```

格式化随写随做：改完代码运行 `just fmt`（`cargo fmt --all`）。多个代理并行编辑时，
各代理只对自己拥有的文件运行 `rustfmt --edition 2024 <文件>`，全仓 `just fmt` 由主线程在无并行编辑时执行。
Clippy 门禁随领域完成转换逐域启用，全仓门禁在迁移计划的治理收尾批次执行；
尚未转换的生成模块不因 Clippy 或 `unsafe` 告警阻断其他切片。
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
  预计超过 240 秒的构建或测试拆成多个前台步骤，每步设显式 timeout 且不超过 240 秒；
  编译类步骤被 timeout 中断后重跑即可复用已完成的产物。
- 主线程（主 agent）的 Cargo 构建产物始终使用默认的 `target/` 目录，不设置 `CARGO_TARGET_DIR`。
  并发子代理可以用 `just agent-target <slice>` 建立私有目录 `_ref/tmp/target/<slice>` 作为自己的
  `CARGO_TARGET_DIR` 做检查；任务结束时运行一次 `just agent-target-clean <slice>` 清理，中途不清理。
- 其他一次性的构建产物、日志、fixture 和测试 socket 放在 `_ref/tmp/` 下，并显式指定输出路径。
  需要留存复用的脚本、下载的参考资料和日志分别放在 `_ref/script/`、`_ref/code/` 和 `_ref/log/`。
- 跨会话的调查证据放在 `_ref/progress/<topic>/` 下，用 `README.md` 记录当前结论，
  用 `exploration.md` 按日期记录行动与结果。这些是工作证据，不能替代已入库的产品契约、
  回归 fixture 或贡献者文档。
- 本文件只维护稳定规则与文档入口。测试成绩、运行 hash、后台任务 ID、门禁裁定、临时路径
  和逐轮修复流水写入主题进度与证据文档，不得再追加到本文件。
