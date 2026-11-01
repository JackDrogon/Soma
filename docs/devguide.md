# 开发指南

本指南记录 Soma 的开发与验证规范。当前迁移阶段及兼容性边界见
[AGENTS.md](../AGENTS.md)，隔离运行时测试入口见 [tests/README.md](../tests/README.md)。

## 文档分工

- `AGENTS.md`：项目定位、稳定的工作约束与文档入口，不记录逐轮进度或验收流水。
- 本指南：开发方法与工程约定，不堆放具体运行结果。
- [perf.md](perf.md)：C/Rust 性能分析与优化的唯一方法论来源。仓库采集器 contract 见
  [perf-observability.md](perf-observability.md)。
- [tests/README.md](../tests/README.md)：测试入口与隔离前提；验收语义见 [verification.md](verification.md)，经授权的
  fixture 适配规则见 [tmux-regress-suite.md](tmux-regress-suite.md)。
- [DIFF.md](../DIFF.md)：已授权的用户可见行为差异及适用边界。
- [Tokio 性能根因与原生执行模型](tokio-architecture-performance.md)：按日期冻结的架构分析快照，
  记录当时的证据边界、预期收益与风险；它不描述当前代码状态，也不替代 [perf.md](perf.md)
  或迁移计划、验收。
- `_ref/progress/<topic>/README.md`：主题当前结论与证据索引；`exploration.md`：行动与失败路径；
  `evidence/`：测试成绩、门禁裁定、二进制 hash、原始观测和运行路径。

更新进展或完成验收时，只更新相应主题记录，不把测试数量、PASS/FAIL、后台任务 ID、
临时运行路径或逐轮修复经历回填到 `AGENTS.md`。既有历史证据保持原样。

## 翻译与 Rust 惯用化迁移边界

- C2Rust 首次翻译保留了固定 tmux 基线的结构、语义和资源管理；该历史阶段不再约束当前源码保持 C
  的文件布局、结构体形状、命名或内部 self-FFI。现阶段按
  [`plans/rust-idiom-migration.md`](../plans/rust-idiom-migration.md)
  原地渐进重构：以文件为工作单元、以类型依赖定顺序，用计划中的重构手法（M1–M13）逐步把
  结构体与框架改为 Rust 原生模型，每一步保持固定 tmux 的用户可见语义并可独立验证。
- 结构、命名、内部表示与算法实现都可以演进；约束是用户可见行为、资源安全与来源可追溯。
  改变算法或解析/编码实现时，旧实现删除前须有差分测试。只移动文件、增加 wrapper 或降低 `pub`
  可见性，不能单独算作完成。
- Rust visibility 与链接符号分别治理：本 crate 内的调用一律走普通 Rust 路径和领域自有类型。
  应用自身的 `no_mangle`、foreign declaration 和 C-layout 壳随相应调用方闭包一起删除， 不再以外部 C
  ABI 消费者确认为退休前置；增量迁移期间的存量声明要登记退休任务。 应用 C ABI
  与内存布局不是兼容承诺，迁移也不得新建长期存在的 FFI 适配层。
- 集中 libc 声明文件已删除：应用代码不手写 `extern "C"` 声明、不复制 C 类型布局，也不直接依赖
  `libc` crate。能力按“标准库优先，OS 调用其次 rustix，nix 待清理”选 typed API（见下文）；必须直接调用的 C 函数经 `nix::libc`
  重导出并写 `// SAFETY:`。crate 级已设 `unsafe_code = "deny"`，剩余 unsafe 只在经审计的
  OS 边界白名单内。
- 字节串约定：终端、环境、参数、选项、缓冲区等数据按原始字节处理。拥有型用 `Vec<u8>` 或
  `bstr::BString`，借用型用 `&[u8]` 或 `&BStr`，字符串操作优先用 `bstr` 的 `ByteSlice`/`ByteVec`；
  编译期文本用 `&'static str`。`CString`/`CStr`/`c_char`/`c"…"` 不出现在任何接口里，只作三处 OS 边界的私有表示：
  process 的 exec 镜像（`crates/soma-process/src/exec_string.rs`，fork 前备好）、NSS 查询（`crates/soma-platform/src/query.rs`）与 `system(3)`
  （`crates/soma-platform/src/system.rs`）；C 的“遇 NUL 截断”用 `text::c_string_bytes` 原地显式写出。源码规则 `c-strings` 守住这条
  （[计划](../plans/cstr-removal.md)）。`BStr` 的 `Display` 会把非法字节替换为
  U+FFFD，只能用于日志和调试，写给终端、client、control、文件或子进程的输出必须原样写出字节。
  不得为方便改用 `String` 或 lossy UTF-8。
- 单元测试写在被测文件内唯一的 `#[cfg(test)] mod tests` 中（多组用内部子模块），不新增独立的
  `*_tests.rs` 文件或 `#[path]` 挂载。
- 日志与致命错误用 `crate::log_debug!`、`crate::fatal!`、`crate::fatalx!`；原始字节参数用
  `app::log::LogBytes` 包装，以保持与 C `%s` 相同的逐字节转义结果。
- **标准库优先**：任何能力（不只系统调用，也包括集合、文本、路径、进程、I/O、同步）先看 std（含 `std::os::unix`
  扩展，允许 nightly 特性）。std 有语义等价的 API 就用 std，不因仓库别处已在用某个 crate 就沿用它。“等价”指行为、
  标志（如 `CLOEXEC`、`O_NONBLOCK`）、错误值、副作用都相同，在 fork 之后调用时还要求同样 async-signal-safe、不分配内存。
  不等价时才用第三方 crate，并在调用处写明 std 差在哪里（例：`UnixStream::pair` 固定带 `CLOEXEC`，而 C 的 socketpair
  不带）。例如工作目录用 `env::current_dir`/`set_current_dir`，删除文件用 `fs::remove_file`，文件锁用 `File::lock`，
  本进程 id 用 `process::id`。只作身份记录、比较或打印的进程 id 用 std 的表示 `u32`（与 `process::id`、`Child::id`
  一致），“没有进程”用 `Option` 表达，不用 0/-1 哨兵；要交给 `kill`/`waitpid` 等系统调用的 id 才用 rustix `Pid`。
- **OS 调用在 std 之外走 `rustix`，`nix` 是待清理的依赖**：rustix 有的接口一律用 rustix，包括 `waitpid`、
  `kill_process`/`kill_process_group`、`setpgid`、`Pid`、`Signal`、`Errno`、termios、PTY、poll、cmsg、uid/gid、rlimit、
  `uname`。rustix 的 `runtime` 模块不能用于链接了 libc 的进程，不算 rustix 提供。nix 只留 rustix 确实没有的：`fork`、
  `sigaction`/`sigprocmask`/`SigSet`、`raise`。fork 返回的 nix `Pid` 在 fork 处立即转成 rustix `Pid`；nix `Signal`
  只出现在 sigaction、信号掩码与 raise 的调用处。Tokio 只用于运行时本身的 I/O。
- 仍须直接调用的 libc 函数（fork 后的 `execve`/`_exit`/`close_range`、锁屏 `system`、`getpwuid_r`）只经 `nix`
  的 `libc` 重导出调用，每处带 `// SAFETY:`；不手写 `extern "C"` 声明，新增直接 libc 调用须先说明 typed API
  为何不满足契约。
- 会报告给用户的失败只有一种类型：`crate::error::Error`（xerror，定义全在 `src/error.rs`）。`Code` 的变体是限界上下文，
  上下文枚举的变体是 kind（聚合在前命名，如 `MuxError::PaneModal`），字段只放数据；文本由 `Message` 渲染成 tmux 原文
  字节，不存字符串。命令里构造、报告、失败分三句写：`let error = Error::from(..); ctx.report(&error); return Err(error);`。
  `src/error.rs` 只依赖 std、`bstr`、`xerror` 与 `ByteWriter`（源码规则 `error-deps`）；生产代码不写
  `Result<_, BString|String|Vec<u8>|()|&str>`（源码规则 `stringly-errors`），不上报的内部失败用有名字的本地类型。
- OS 边界的错误类型为 `std::io::Error`（`io::Result`），上报时作为 kind 的 `source` 字段。`Errno` 只出现在边界：系统
  调用处用 `?` 转换；std 没有 stable `ErrorKind` 的 errno（EIO、ENOEXEC、ECHILD、ELOOP 等）按原始数值比较；私有文件
  协议里编解码的 errno 数值。用户可见的错误原因用 `ByteWriter::os_error`（C locale 的 `strerror` 文本）。
- 事件基础设施已完成定向替换：`crates/soma-runtime/` 的 Tokio 后端是唯一产品实现，legacy 后端、
  `tokio-backend` feature、过渡期私有 FFI 和原生 libevent 链接都已删除。新增代码不得引入
  后端选择开关或运行时 fallback。使用原版
  Tokio，不维护 Tokio/mio fork；旧的 libevent 声明聚合方案不再推进。
- 仓库中保留的 libevent 只出现在 `tests/runtime/check-libevent-contracts.sh` 这类固定 C 参考
  对照工具中，它们是采集 native 行为的依据，不是 Soma 的构建或运行依赖，也不构成对 Rust 实现的验收。
- 兼容性以固定 C 版的用户可见行为为准，不要求内部接口、缓存、回调次数或分配步骤逐项相同。 不改变
  CLI、配置、按键、control mode 协议、数据顺序、终端表现、生命周期、错误、水位、
  超时、公平性或退出策略；正常 WouldBlock/Pending 不得变成断连或丢数据，真实错误不得吞掉。
- 相关资源以原生容器和 RAII/Drop 为终态，按领域闭包增量转换；不得向仍由 calloc/free 管理的对象
  嵌入需 Drop 的字段。同一对象的分配、使用与销毁整体迁移，不得长期混用两套管理方式。
  不能保证语义的切片保持未完成，不把旧实现的长期包装当作 Rust 化完成，也不借迁移重写无关业务算法。
- 普通 Rust 模块允许必要的协作回边；只有提取 crate 时才要求依赖图无环。不得为拆环建立全局
  `types`/`shared` 大杂烩、trait 空壳或到处使用 `Arc<Mutex<_>>`。
- 迁移中每个 bridge 必须记录现存消费者、负责删除的任务和验收方法；不能保留双实现或用新的 全局
  singleton 隐藏原全局状态。
- 测试同步例外仅限 [tmux-regress-suite.md](tmux-regress-suite.md) 中已授权的 `tty-keys` 与
  `prompt-words-history` 一次性副本；冻结来源、产品解码、按键集合、断言和 case 超时不变。
  不扩展到其他 case，不用新结果覆盖首次失败。
- 重构的目标是简化：改后更短，或同样短而更易读，做不到就不改。改算术、类型、哨兵或边界前，先查清值在真实 tmux 中的来源与
  大小（[值域事实表](../_ref/progress/rust-idiom-migration/value-ranges.md)）；有界的值直接用自然类型的普通运算，不为不可能的
  情况加 `checked_*`、分支、helper 或测试。真实可达的回绕在生产方显式写出，`wrapping_*` 旁注明触发场景，不用扩宽后取模伪装。
- C 标量的原生写法：偏移与增量 `i32`，下标差 `isize`，时间差 `i64`，`time_t` 等系统标量用对应宽度的整数或 `nix` typed 类型；
  `c_int`/`size_t` 等 C 别名只留在真实 C ABI 边界并在边界一次转换，截断或变号用 `TryFrom`。
- 改动不得增加 `unsafe`；触及的 `unsafe` 同一步消除。剩余的只在审计过的 OS 边界，用引用而非裸指针，每处写 `// SAFETY:`。
- 终端、进程与资源：
  - client、session、PTY、socket、子进程都有明确的 owner；终端解析、屏幕状态、渲染与 OS 交互分开，但不为每个概念建 crate 或抽象层。
  - client 拆除要恢复终端且不破坏持久 session；销毁 session/pane 要尊重共享 window 的生命周期并释放自有资源。
  - 显式处理部分读写、EOF、系统调用失败、resize 和子进程回收；不吞 I/O 错误。
  - 终端输出与 IPC 输入是不可信字节流：UTF-8 与转义序列可跨读取，解析状态与缓冲有上界，畸形输入不 panic，不丢合法行为。
  - 自造 PTY、终端解析、Unicode 宽度或 IPC 之前，先对比上游行为、标准库、已有依赖与成熟库；契约吻合就复用。
- 内存耗尽走 Rust 默认处理（abort），不写可失败分配路径或其故障注入（[DIFF.md](../DIFF.md)，计划 D7）；
  来自外部输入的长度仍按协议上限校验。
- Tokio 默认切换、legacy 删除和功能验收已经完成；其历史计划和中间切片不能作为当前 Rust
  惯用化的完成证明。验收结果只查
  [主题记录](../_ref/progress/tokio-migration/README.md)，不从旧验收摘录推断当前状态，
  也不把历史证据改写为通过。

## 性能分析与优化

性能方法只见 [C/Rust 性能手册](perf.md)。
