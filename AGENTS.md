# AGENTS.md

## 项目与当前阶段

Soma 是一个终端复用器，长期方向是 AI 辅助的工作流。
**第一阶段是用 C2Rust 对固定 tmux 基线做 1:1 Rust 翻译。** 先保留 C 的结构、
语义、资源管理和依赖，跑通可构建、可运行、可对照验证的翻译结果；
AI 集成属于后续工作，不是当前阶段的隐含要求。

- 用 Rust 实现复用器，而不是把 tmux 二进制当作运行时引擎的包装层。
- 当前翻译阶段以保留 tmux 的 C 结构和语义为目标，不借迁移进行 Rust 化重构。
- 核心必须在没有 AI 模型、服务或网络连接的情况下仍可独立使用。
- 不要加入投机性的 AI 抽象、插件框架或模型提供方依赖。
- AI 方向不构成收集或上传终端内容、命令或 session 数据的授权。

## 仓库状态

项目根目录以用户初始化的 Cargo 工程为基础，已集成已验证的 157 个 C2Rust
翻译模块：`src/*.rs`、`src/compat/*.rs`。`src/lib.rs` 保留单库及生成模块命名空间，
`src/main.rs` 为 `tmux` 薄入口；原始转换归档保持只读。根工程 locked check、
debug/release build、全部 target 测试（2 passed）和两个二进制的 `-V` 已通过。
步骤五已完成：`just b` 入口已修复，C/Rust CLI/server 与三次真实 PTY 生命周期
检查各 32/32 通过，固定 151 项上游回归三边完整遍历，两处首次失败
（release `screen-redraw-menus`、C 基准 `cursor-test2`）原样保留。上游回归发现的
非 UTF-8 argv 入口 panic 已最小修复并新增集成测试；该结果已通过一次独立只读
gate 复核（APPROVE，无 blocker）。首次验收归档中 156 个生成模块字节未变，
`tmux.rs` 只修正参数读取，不把已完成的对照当作完整行为兼容。

当前另有用户明确授权的 libc-family 声明聚合：将已有生成的 C runtime 类型、常量和
外部声明集中到 `src/libc_bindings.rs`，包含由 system libc、libm、libresolv 以及
`src/compat` 中 BSD libc-compatible 实现提供的接口；原模块通过显式引用保留原名称。
不得替换为第三方 `libc` crate 定义；仅允许必要的绑定路径和类型引用替换，不得改动业务逻辑
或整合 libevent、ncurses、tmux 类型。
匿名类型必须按原父结构和字段对应，不能仅按 `C2Rust_Unnamed_N` 的名字合并。
对共享类型运行 `tests/libc_abi.rs` 的 C/Rust 布局对照，并继续执行隔离运行时测试。

用户随后明确授权按同样方式聚合 libevent：全部现有 libevent 声明、类型、常量及外部变量
集中到 `src/libevent_bindings.rs`，复用 `libc_bindings` 类型；各模块显式引用保留原名称。
保留固定 libevent 2.1.13 的生成布局、回调签名与原生依赖，不改业务函数体或事件循环，
不引入第三方绑定 crate。匿名类型仍按父结构/字段归属映射；不得混入 tmux 自身的
events API 或 ncurses。验收包含完整残留审计、固定版本 C/Rust ABI 对照与隔离运行。

上述 libevent 声明聚合现已暂停。用户已授权在完成
`_ref/progress/tokio-migration/plan.md` 后，按计划实施 libevent 到 Tokio 的迁移，
最终移除 libevent 依赖和链接，并通过 `just verify --full`。
该授权仅允许事件基础设施替换、必要的进程/资源边界整理，**不得改变 tmux 现有业务算法、
调度/消费规则、水位与超时策略**。相关资源尽量采用 RAII/Drop，但不是强制全量改造；
无法保证原语义时保留现状，禁止向仍由 calloc/free 管理的对象直接嵌入需要 Drop 的字段。
不借迁移进行无关重构、改测试算法或引入 AI 功能；不自动提交或操作宿主 server。

用户另已知情授权一项定向测试例外：仅在 `tty-keys.sh` 的一次性回归副本中，以显式
prompt-ready 同步替代不可靠的固定 50ms 等待。原始冻结源码、产品算法、按键集合、断言与
超时上限必须保持不变；不得据此调整其他测试或用重跑覆盖首次失败。

用户另已知情授权环境预构造 OOM 的定向行为差异：完整环境准备失败时，成功 fork 的 child
异步退出 1，不带部分环境继续执行，不终止 server 或新增父侧同步启动错误。范围、原行为与
验证要求以根目录 `DIFF.md` 为准；不得扩张为其他算法或资源耗尽策略变更。

Tokio 迁移当前阶段：WP3 的合并进程边界（pipe-pane、job、pane、client/server bootstrap）
已通过独立门禁 **APPROVE / HIGH、blocker NONE**，见
`_ref/progress/tokio-migration/evidence/wp3-process-gate-review.md`。该裁定只允许进入 WP4，
**不批准在生产启用 Tokio，也不宣告迁移完成**；生产事件路径仍完全是 legacy libevent，
依赖与链接都还在。裁定条件限于 Linux x86_64 GNU、固定 glibc 与已审计的
`fork`/`forkpty`/`closefrom`/exec 调用图，假设变化须重新审计。WP4 的共享 `TokenSlots` 提取已通过
定向测试和 quick 验证，native 契约已逐次追加并验证至126行，真实 driver 交接探针已通过。
隔离 reactor 的automatic rearm失败callback/errno语义已限定修正；负责人新debug/release runtime
各51项通过，`just verify --full`（`_ref/tmp/verify-bTz7zNQa`）151/151与CLI/32PTY全部通过。
验证入口已增加并发前只读binary快照。旧门禁`bg_65d68af5`的errno REJECT与旧PASS只读保留；
新源码/QA见`wp4-reactor-errno-source.sha256`、`wp4-reactor-errno-qa.md`。独立复审`bg_fdc87781`
已返回**APPROVE / HIGH、blocker NONE**，见主题`evidence/wp4-reactor-gate-review.md`；WP4隔离
组件门禁完成。该批准不允许生产接线，不代表整体迁移完成；libevent依赖与链接仍在。
WP5首个纯字节buffer切片已交付并获**LIMITED SLICE APPROVED**：仅Rust-owned Vec存储、基础字节
操作与C malloc/free行所有权；不包含registry/C handle/FD/BufferedIo/printf/move或生产接线。
负责人QA见主题`evidence/wp5-buffer-manual-qa.md`，独立门禁`bg_ee784cd8`返回
**APPROVE / HIGH、blocker NONE**，见主题`evidence/wp5-buffer-gate-review.md`，边界见
`evidence/wp5-buffer-slice.md`。该批准只覆盖该受限切片，不得视为完整WP5、生产Tokio接线或
迁移完成；libevent依赖与链接仍在。
WP5 cached-readiness 的潜在行为取舍见 `evidence/wp5-readiness-decision-pending.md`（位于
`_ref/progress/tokio-migration/`）；用户已明确选择严格保真，不批准该EAGAIN过滤差异，未证明等价前不得接线。
WP0 性能噪声/自动 watermark/内部计数与 WP7 信号计数缺口
仍未完成，release 完整回归的 `prompt-words-history` 失败原样保留。最终验收条件不变。

- `_ref/code/tmux/` 存放的是上游 tmux 参考源码，不是 Soma 的实现。
  除非任务明确要求改动该参考检出，否则按只读对待。
- 当前翻译基线固定为 tmux `e880cf63e0a9fe095d7c5d313761520fb1a8653c`
  (`next-3.9`)，C2Rust 固定为 `627cc9f96f8c8b1754acca77c43024497bd36e5a`；
  本阶段验收平台为 Linux x86_64，生成代码使用 `edition 2024` 和
  `nightly-2026-03-03`。crate 布局以固定生成器的实际输出为起点，原生依赖与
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
改编上游代码时，保留必需的版权/许可声明，并记录来源。
逐文件确认许可条款；仓库中存在 tmux 参考源码并不等于选定了 Soma 的许可证。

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

- 本节的 idiomatic Rust、safe Rust、RAII 和替代依赖指导不作为当前 1:1 C2Rust
  翻译阶段的门槛。当前阶段保留生成器布局、原始指针、`unsafe`、C 风格资源管理
  和原生依赖；除上述明确授权的 libc/libevent 声明聚合外，仅依据实际转换、编译、链接或
  行为差异做必要修正。
- 根 `unused_must_use = "deny"` 保留；生成模块命名空间按已复现的 C 表达式
  丢弃值告警使用 `warn`，不会为消除这些告警改写原始生成模块。其他手写代码仍为 deny。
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

## 验证

行为变更要补针对性的回归测试，并与已记录的 tmux 基线对比。
修 bug 时，只要可行，就先建立一个失败的复现再动实现。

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

后续进入 Rust 工程治理阶段后，在仓库根目录运行适用的检查：

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace
```

这些是后续 Rust 工程治理关卡，不是当前 1:1 翻译的前置或验收门槛；当前阶段
不因 rustfmt、Clippy、`unsafe` 或 idiomatic Rust 问题阻断翻译。
先跑针对性的测试，再跑更大范围的检查；对受影响的行为补上真实终端验证。

## 工作纪律

- 没有新信息或可执行动作时，结束当前响应并交回控制权；不得在模型内部持续生成 thinking
  来模拟等待，也不得反复输出“等待通知”。后台任务结果只在真实完成通知到达后收取。
- 每次改动都要能追溯到当前的移植任务。不要夹带 AI 的前期铺垫、无关重构，
  也不要为了让某次对比通过就改动上游参考。
- 保留无关的工作区改动。除非被要求，不要提交、切分支，也不要 reset/stash 别人的工作。
- 项目文档和面向用户的说明用简体中文；关键技术术语、标识符、路径和命令保持英文原样，
  代码、代码标识符和代码注释同样保持英文。
- Cargo 构建产物使用默认的 `target/` 目录，不设置 `CARGO_TARGET_DIR`。
- 其他一次性的构建产物、日志、fixture 和测试 socket 放在 `_ref/tmp/` 下，并显式指定输出路径。
  需要留存复用的脚本、下载的参考资料和日志分别放在 `_ref/script/`、`_ref/code/` 和 `_ref/log/`。
- 跨会话的调查证据放在 `_ref/progress/<topic>/` 下，用 `README.md` 记录当前结论，
  用 `exploration.md` 按日期记录行动与结果。这些是工作证据，不能替代已入库的产品契约、
  回归 fixture 或贡献者文档。
- 保持本文件与项目实际状态一致；随着决定落地，替换其中的暂定说法。
