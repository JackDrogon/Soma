# 开发指南

本指南记录 Soma 的开发与验证规范。当前迁移阶段及兼容性边界见
[AGENTS.md](../AGENTS.md)，隔离运行时测试入口见 [tests/README.md](../tests/README.md)。

## 文档分工

- `AGENTS.md`：项目定位、稳定的工作约束与文档入口，不记录逐轮进度或验收流水。
- 本指南：开发方法、工程约定与性能分析流程，不堆放具体运行结果。
- [tests/README.md](../tests/README.md)：测试入口、隔离前提及经授权的 fixture 适配规则。
- [DIFF.md](../DIFF.md)：已授权的用户可见行为差异及适用边界。
- [Tokio 性能根因与原生执行模型](tokio-architecture-performance.md)：按日期冻结的架构分析快照，
  记录当时的证据边界、预期收益与风险；它不描述当前代码状态，也不替代迁移计划或验收。
- `_ref/progress/<topic>/README.md`：主题当前结论与证据索引；`exploration.md`：行动与失败路径；
  `evidence/`：测试成绩、门禁裁定、二进制 hash、原始观测和运行路径。

更新进展或完成验收时，只更新相应主题记录，不把测试数量、PASS/FAIL、后台任务 ID、
临时运行路径或逐轮修复经历回填到 `AGENTS.md`。既有历史证据保持原样。

## 翻译与 Rust 惯用化迁移边界

- C2Rust 首次翻译保留了固定 tmux 基线的结构、语义和资源管理；该历史阶段不再约束当前源码永久保持 C
  的文件布局或内部 self-FFI。现阶段按
  [`plans/rust-idiom-migration.md`](../plans/rust-idiom-migration.md)
  逐域聚合、封装和转换，同时保持固定 tmux 的用户可见语义。
- 每个领域迁移先建立唯一类型 owner 和窄 Rust API，再替换私有表示与资源所有权，最后删除旧实现和 临时
  bridge。只移动文件、增加 wrapper 或降低 `pub` 可见性，不能单独算作完成。
- Rust visibility 与链接符号分别治理：本 crate 内的调用一律走普通 Rust 路径和领域自有类型。
  应用自身的 `no_mangle`、foreign declaration 和 C-layout 壳随相应调用方闭包一起删除， 不再以外部 C
  ABI 消费者确认为退休前置；增量迁移期间的存量声明要登记退休任务。 应用 C ABI
  与内存布局不是兼容承诺，迁移也不得新建长期存在的 FFI 适配层。
- libc-family 类型、常量和声明统一在 `src/platform/libc_bindings.rs`，包括 system
  libc、libm、libresolv 和 `src/platform/compat`
  提供的兼容接口；尚未转换的调用方不得另起声明或改用第三方 `libc` crate 定义。
  匿名类型按父结构和字段对应，不能仅凭生成名称合并；仍跨真实系统 ABI 的绑定须核对布局。
  应用内部的重复类型则收敛为唯一 Rust 定义，不继续冻结 C 偏移。这些过渡规则不限制已迁移领域 改用
  std、Tokio 或契约吻合的 typed Rust crate API；process child trampoline 经审计的单一
  `nix::libc::execve` 调用属于该 OS 边界，不允许据此增加其他 direct libc 引用或手写声明。
- 事件基础设施已完成定向替换：`src/runtime/` 的 Tokio 后端是唯一产品实现，legacy 后端、
  `tokio-backend` feature、过渡期私有 FFI 和原生 libevent 链接都已删除。新增代码不得引入
  后端选择开关或运行时 fallback；`tests/tokio_event_facade_source.rs` 会固定这一点。 使用原版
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
  惯用化的完成证明。性能预算与原生 async/actor 改造仍是独立后续范围，不由当前授权隐含恢复。 Tokio
  删除后的功能验收结果和历史性能 FAIL 只查
  [主题记录](../_ref/progress/tokio-migration/README.md)，不从旧验收摘录推断当前状态，
  也不把历史证据改写为通过。

## 性能分析与优化

性能优化必须基于观测和前后对照。源码阅读用于提出假设，不能单独作为热点归因或性能提升的证据。

### 构建与可比性

- 使用 `release` 构建，并在 [Cargo.toml](../Cargo.toml) 中显式设置 `opt-level = 3`。
- 基线与候选保持相同的优化配置、工具链、依赖环境和固定工作负载；记录构建命令、源码身份及 二进制
  hash，使用不可变快照，避免并行构建替换被测文件。
- 为调用栈解析增加调试信息或 frame pointers 时，两边采用相同设置并记录差异。 用于定位的插桩或
  profiling 构建不能冒充无插桩性能验收。
- 保持负载、预热、样本数、超时及判定标准一致；不筛掉慢样本，不用重跑覆盖首次失败。
  基线噪声过大时先改善测量条件，不能据此宣称性能通过。

### 观测工具与流程

仓库内可复用的 PID-scoped USDT、PTY/BCC 入口、精确命令和输出 contract 见
[`scripts/perf/README.md`](../scripts/perf/README.md)。

1. 检查 `perf`、eBPF/BCC/bpftrace 及 FlameGraph 工具的可用性、版本、权限和内核支持。 工具通过 `PATH`
   或显式传入的配置定位，不写死发行版、包管理器或个人安装目录。 例如可用 `command -v perf bpftrace`
   检查命令；具体子命令与选项以本机工具帮助为准。
2. 优先采集 on-CPU 与 off-CPU profile，并生成对应 flamegraph，分别区分执行热点和阻塞等待。 可以组合
   perf on-CPU 与 BCC/eBPF off-CPU；工具缺少某项能力时，记录实际限制及替代方式。
3. 明确采样起止和 workload gate，区分工作负载与启动、预热、空闲和清理阶段。 核对目标 PID、namespace
   与二进制身份，避免采到错误进程。
4. 用样本数、CPU 时间、阻塞时间、调用栈占比及双边差分定量定位。
   检查丢样、未知符号和截断栈比例；kernel-only 栈不能标称完整 userspace 调用栈。 flamegraph
   的宽度代表什么必须注明，不能只凭图形外观下结论。
5. 根据证据实施最小修复，再用相同配置与负载比较前后结果，并执行相关行为回归。
   报告实际提升、离散度及未解决项；没有测量支持的优化仍只是待验证假设。

### 隔离与证据

- 只采集本次自建隔离测试进程，不做宿主全进程采集，不连接或操作开发者的 server。
- 不擅自修改 sysctl、系统权限策略、CPU affinity、governor 或 priority，也不终止无关进程。
  权限或环境不足时如实记录，不通过放宽安全边界制造测量结果。
- 保留原始 profile、folded stacks、flamegraph、精确命令、二进制 hash、采样窗口、环境及栈质量信息。
  跨会话证据放在项目 `_ref/progress/<topic>/`，一次性产物放在 `_ref/tmp/`；工具输出与缓存位置
  显式指向项目内的相应目录，不依赖本机绝对路径。
- 清理仅限本次创建的进程、socket 与临时资源；保留首次失败和用于支持结论的原始证据。
