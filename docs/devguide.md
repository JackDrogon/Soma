# 开发指南

本指南记录 Soma 的开发与验证规范。当前迁移阶段及兼容性边界见
[AGENTS.md](../AGENTS.md)，隔离运行时测试入口见 [tests/README.md](../tests/README.md)。

## 文档分工

- `AGENTS.md`：项目定位、稳定的工作约束与文档入口，不记录逐轮进度或验收流水。
- 本指南：开发方法与工程约定，不堆放具体运行结果。
- [perf.md](perf.md)：C/Rust 性能分析与优化的唯一方法论来源。仓库采集器 CLI contract 见
  [`scripts/perf/README.md`](../scripts/perf/README.md)。
- [tests/README.md](../tests/README.md)：测试入口、隔离前提及经授权的 fixture 适配规则。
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
- libc-family 类型、常量和声明统一在 `src/platform/libc_bindings.rs`，包括 system
  libc 和 `src/platform/compat`
  提供的兼容接口；尚未转换的调用方不得另起声明或改用第三方 `libc` crate 定义。
  该文件与 OS 类 compat 模块是过渡边界，随调用方转换逐类删除，终态由 std、Tokio、rustix/nix 等
  typed API 替代；终态 crate 级 `unsafe_code = "deny"`，剩余 unsafe 只在经审计的 OS 边界白名单内。
- 字节串约定：终端、环境、参数、选项、缓冲区等数据按原始字节处理。拥有型用 `Vec<u8>` 或
  `bstr::BString`，借用型用 `&[u8]` 或 `&BStr`，字符串操作优先用 `bstr` 的 `ByteSlice`/`ByteVec`；
  `CString`/`CStr` 只出现在 OS 调用与 NUL 结尾边界。`BStr` 的 `Display` 会把非法字节替换为
  U+FFFD，只能用于日志和调试，写给终端、client、control、文件或子进程的输出必须原样写出字节。
  不得为方便改用 `String` 或 lossy UTF-8。
- 单元测试写在被测文件内唯一的 `#[cfg(test)] mod tests` 中（多组用内部子模块），不新增独立的
  `*_tests.rs` 文件或 `#[path]` 挂载。
- 日志与致命错误用 `crate::log_debug!`、`crate::fatal!`、`crate::fatalx!`；原始字节参数用
  `app::log::LogBytes` 包装，以保持与 C `%s` 相同的逐字节转义结果。C 变参入口仅供未迁移调用方过渡使用。
  匿名类型按父结构和字段对应，不能仅凭生成名称合并；仍跨真实系统 ABI 的绑定须核对布局。
  应用内部的重复类型则收敛为唯一 Rust 定义，不继续冻结 C 偏移。这些过渡规则不限制已迁移领域 改用
  std、Tokio 或契约吻合的 typed Rust crate API；process child trampoline 经审计的单一
  `nix::libc::execve` 调用属于该 OS 边界，不允许据此增加其他 direct libc 引用或手写声明。
- 事件基础设施已完成定向替换：`src/runtime/` 的 Tokio 后端是唯一产品实现，legacy 后端、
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
- 测试同步例外仅限 [tests/README.md](../tests/README.md) 中已授权的 `tty-keys` 与
  `prompt-words-history` 一次性副本；冻结来源、产品解码、按键集合、断言和 case 超时不变。
  不扩展到其他 case，不用新结果覆盖首次失败。
- 环境预构造 OOM 的定向例外以 [DIFF.md](../DIFF.md) 为准，不扩展为其他资源耗尽策略。
- Tokio 默认切换、legacy 删除和功能验收已经完成；其历史计划和中间切片不能作为当前 Rust
  惯用化的完成证明。验收结果只查
  [主题记录](../_ref/progress/tokio-migration/README.md)，不从旧验收摘录推断当前状态，
  也不把历史证据改写为通过。

## 性能分析与优化

性能方法只见 [C/Rust 性能手册](perf.md)。
