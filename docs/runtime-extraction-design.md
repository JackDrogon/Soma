# runtime 去领域化与外提设计

2026-10-22，lead 设计。用户原话：“ok, 那我们现在需要考虑runtime的事情了，研究一下它如何拆解出来”
“你开始处理，处理完CStr后继续处理runtime拆解，都按照最优方案拆解，拆解完之后进行实现”。起因是用户问
“soma-tmux-transport 查出来成为了单独的 crate 还没有吧”：transport 外提的前提是 runtime 先成为不依赖任何 Soma 领域概念的独立 crate。
进度与证据：[`_ref/progress/runtime-extraction/`](../_ref/progress/runtime-extraction/README.md)。

## 1. 目标与边界

终态：`crates/soma-runtime/` 是一个普通独立 crate，和 `crates/soma-tmux-ipc/` 同一形态：

- 依赖只有外部库（tokio、rustix、nix、signal-hook-registry、可选 usdt）和新的 std-only 底层 crate `soma-slots`（§3.1）；
  不依赖 soma-kernel、soma-platform 或任何上下文；
- 自己的模块路径（`soma_runtime::IoResources`），内部写 `crate::…`；
- 自己的测试在本 crate 内运行，不再被 `soma-unit` 当源码编进去；
- 里面没有 pane、client、job、tty、control、peer 这类领域词。

不变：用户可见行为、resource probe 报告、USDT probe 名与参数、调度顺序与时点。纯结构重组，不夹带行为变化。

不在本设计内：`tmux_transport` 外提（§8 记录剩余依赖，另行立项）。

## 2. 现状（2026-10-22 取证）

`src/runtime/` 约 12.5k 行。生产代码只依赖 kernel；测试伸进 app、tty、platform、process。领域概念残留：

| 位置 | 领域内容 | 使用面 |
|---|---|---|
| `deadlines.rs` | `DeadlineKind` 28 个领域变体、`DeadlineOwner`（Client/Session/Window/Pane/Monitor/RunShell key、UI mode、input parser、tty）、`InputDeadlineOwner`、`ModeInstance` | 11 个上下文 |
| `deadline_state.rs` | `role_deadline_order` 只认 ServerTidy/Redraw/AlertsDispatch | 10 个上下文 |
| `io_resources.rs` | `ModelLink { Role, Pane(PaneId), Job(JobId), File(i32), Control(ClientKey) }`——表**不保存也不读**它（`try_new` 的参数名是 `_model`） | 147 处调用点传值 |
| `native_endpoint.rs` | `EndpointOwner { Pane, Pipe, Control }`——runtime 内部不用，只有 app 用 | app、control 测试 |
| `io_terminal.rs` | `JobTerminalCause`、`JOB_READ_QUANTUM`；`Failed(io::ErrorKind, Option<i32>)` 与 `flow::IoFailure` 是同一事实的两份表示 | process、mux、app |
| `flow/transport_progress.rs`、`io_resources.rs` | `TtyChunkSequence`、`TtyDiscard`、`IoTaskKind::{TtyActive, TtyRestore}`、`TtyRestoreResource`、`try_lease_tty_restore` | tty |
| `deferred_frees.rs` | 队列元素是 `kernel::DeferredFree`（Client/Pane/Session/WinLink key） | app、client、mux |
| `census/resource_census.rs` | `OwnerFamily` 枚举列出 Control、Job、File、Peer、Tty、ScmRights 等上层家族 | 各上下文 census |
| `probe.rs` | 1410 行，control/pane/pipe 场景记录器（`ControlDecisionReason` 等）；只用 runtime 的 census，runtime 内无人调用它 | app、control、mux、process、server |
| `trace.rs` | `ROLE_CLIENT/SERVER`、`SPAWN_PANE/JOB/PIPE_PANE` 标签常量 | app、process |
| `signal.rs` | `ROLE_SIGNALS`（tmux `proc_set_signals` 的信号集）写死在 runtime | app |
| kernel 依赖 | `identity::{ResourceId, IoEpoch, PhysicalOffset, JobId}`、`slots::{GenerationalKey, ResourceSlots}`、`model_key`、`pane_id`、`DeferredFree` | — |

## 3. 决定

### 3.1 底层：`crates/soma-slots`（std-only）

`kernel/slots/{generational_key,generational_slots}.rs` 搬到新 crate `soma-slots`（`GenerationalKey`、`GenerationalSlots`）。runtime 与 kernel
都依赖它；`kernel::slots` 改为重导出，kernel 的使用方路径不变。理由：资源表需要代际 slot 存储，kernel 的 model registry 也需要；
runtime 不能依赖 kernel（kernel 装的是领域值），复制一份又违反 DRY，所以同一实现下沉一层。一个概念：“代际 slot 存储与它的 key”。

### 3.2 资源身份归 runtime

`ResourceId`、`IoEpoch`、`PhysicalOffset` 与 `ResourceSlots` 是 runtime 资源表的身份，搬进 runtime 的 `identity` 模块；
`JobId` 是 process 的概念，留在 kernel。使用方改路径 `crate::runtime::identity::…`（编译器给清单）。kernel owners 测试里拿 `ResourceId`
当夹具 key 的，改用测试本地 key。

### 3.3 删除 `ModelLink`

表从不读它，是死参数。`IoResources::try_register(resource)`、`NativeEndpoint::create(fd, read_enabled, write_enabled)`、
`EndpointState::Pending` 去掉 `model`。147 处调用点机械删除实参。

### 3.4 deadline：机制留 runtime，身份成为新上下文 `crates/soma-deadline/src/`

- runtime：`Deadlines<K: TimerKind>`、`DueDeadline<K>`、`DeadlineRevision`、`DeadlineDispatchOrder` 泛型化；
  `pub trait TimerKind: Copy + Eq + Debug { type Owner: Copy + Eq + Debug; fn belongs_to(self, owner: Self::Owner) -> bool; }`，
  `register`/`transfer` 的配对断言保留在原处（经 trait 调用）。
- 新上下文 `soma-deadline`（`crates/soma-deadline/src/`，依赖 kernel、runtime）：`DeadlineOwner`、`DeadlineKind`（`impl TimerKind`）、`InputDeadlineOwner`、
  `ModeInstance`、`DeadlineState`（含 role rank），以及 `pub type Deadlines = runtime::Deadlines<DeadlineKind>`、
  `pub type DueDeadline = runtime::DueDeadline<DeadlineKind>`，使用方只改 `crate::runtime::X` → `crate::deadline::X`。
- 放哪、为什么：这是“role 的定时器属于哪个领域 owner、到期做哪件事”这一个概念；它要同时引用 kernel 的 model key 和 runtime 的资源身份
  （`Tty { resource, epoch }`），只能在两者之上；11 个上下文都 arm deadline，所以它在它们之下。C 侧对应各对象自带的 `evtimer`。
- R3 细化（2026-10-22）：`DeadlineDispatchOrder`、`DeadlineRevision` 是机制值，留在 runtime，路径不变；`DeadlineState` 从
  `deadline::DeadlineState` 直接导出（不再有 `deadline_state` 公共模块）。`Deadlines<K>` 手写 `Default`（derive 会给 `K` 加 `Default` 约束）。
  runtime 的 deadline 测试改用测试本地的 `TimerKind` 实现（断言不变）；真实 kind/owner 配对表的 panic 测试在 `crates/soma-deadline/src/` 另有一份。
  这次之后 runtime 生产代码不再用 kernel，`soma-runtime` 去掉 `soma-kernel` 依赖。

### 3.5 其他领域内容移出或改名

| 现在 | 改成 |
|---|---|
| `EndpointOwner` | 搬到 app（`crates/soma-app/src/endpoint_owner.rs`），只有 app 用 |
| `DeferredFrees` | `DeferredFrees<T>` 泛型；使用方写 `DeferredFrees<DeferredFree>` |
| `JobTerminalCause`、`JOB_READ_QUANTUM` | `StreamTerminalCause`、`READ_QUANTUM`；`Failed(io::ErrorKind, Option<i32>)` → `Failed(IoFailure)`（同一事实统一成一份，DRY） |
| `TtyChunkSequence`、`TtyDiscard` | `ChunkSequence`、`ChunkDiscard` |
| `IoTaskKind::TtyActive`、`TtyRestore`；`TtyRestoreResource`、`try_lease_tty_restore` | `IoTaskKind::ChunkedWriter`、`QuiesceTask`；`QuiescingLease`、`try_lease_quiescing`（按机制命名：分块写进度账本的 task；只在 quiescing 时准入的 task） |
| `OwnerFamily` 枚举 | `pub struct OwnerFamily(&'static str)`（`const fn new`）；runtime 只定义自己的家族（Resources、PublicFlow、Endpoint、Transit、TransportLocals、OwnerChannels），上层家族的常量定义在各自 census 代码旁；完整性要求的家族表由 app 提供，覆盖位按该表下标——表顺序与今天的 `ALL` 相同，报告字节不变。R3 细化见下 |
| `probe.rs` | 新上下文 `crates/soma-resource-probe/src/`（`soma-resource-probe`，依赖 runtime）：“内部资源探针的场景记录器”一个概念，Soma 自有诊断，无 C 对应；`with_resource_probe_trace` 等测试钩子随之搬家。R3 定名 `resource_probe` 而非 `probe`：仓库里已有十几个测试用 `probe` 模块和 USDT probe，名字要回答“探什么” |
| `trace.rs` 的 `ROLE_*`、`SPAWN_*` | 常量搬到使用方（app、process）；provider 留在 runtime：usdt 的探针宏是 crate 局部的，provider 只能定义一次，而 runtime 自己发 `transport-poll-*`；probe 名与参数是 collector 契约，不变 |
| `ROLE_SIGNALS`、`RoleSignalReceivers` | `SignalReceivers::install(signals)`，信号集由调用方传；`ROLE_SIGNALS` 搬到 process（C `proc.c` 的 `proc_set_signals`）；SIGCHLD 合并是 POSIX 语义，留在 runtime |

census 家族的 R3 细化（2026-10-22）：

- runtime：`OwnerFamily(&'static str)`，`const fn new`；自己的六个家族是关联常量 `OwnerFamily::{RESOURCES, PUBLIC_FLOW, ENDPOINT, TRANSIT,
  TRANSPORT_LOCALS, OWNER_CHANNELS}`，各自带原来的文档。`ResourceCensus::new(required: &'static [OwnerFamily])`（至多 16 项，超出 panic）；
  `cover` 按 `required` 的下标置位，`required` 外的家族记一次 fault；`NativeResourceSnapshot` 多一个 `required` 字段，`coverage()` 按它的顺序列缺失。
  `collect_after_owners(required)` 同样收表。
- 上层家族是 owner 类型的关联常量，与它的 `census` 方法同处：`ControlClients::CENSUS_FAMILY`（control）、`JobRegistry::CENSUS_FAMILY`（job）、
  `ClientFiles::CENSUS_FAMILY`（file）、`Peers::CENSUS_FAMILY`（peer）、`Tty::CENSUS_FAMILY`（tty）；`scm-rights` 只由 app 声明，常量在
  `crates/soma-app/src/resource_census.rs`。
- 完整性表 `OWNER_FAMILIES` 在 `crates/soma-app/src/driver.rs`（要点名 `Peers`，只有端点能点名 transport），顺序与原 `ALL` 相同，报告字节不变。
- probe 的 `record_shutdown_completed` 改为收快照闭包（与 `record_shutdown_phase` 同形），app 传 `resource_census::after_owners`
  （普通构建的空孪生返回 `()`）；探针因此不再自己调 census。runtime 测试用 `test_support` 里一份同名同序的测试表，proof 行的 coverage 不变。

### 3.6 外提

- `src/runtime/` → `crates/soma-runtime/src/`；内部 `crate::runtime::` → `crate::`；`lib.rs` 即原 `mod.rs` 的内容。
- 使用方的 crate 根把 `use soma_runtime::runtime;` 换成 `use soma_runtime as runtime;`；`src/unit.rs`、`benches/parser.rs` 的
  `mod runtime;` 同样换成 `use soma_runtime as runtime;`。所有 `crate::runtime::…` 路径因此不变。
- 测试：只用 runtime 自身的测试留在 crate 内，`just test-lib` 加 `-p soma-runtime -p soma-slots`。夹具要用 app/tty/process/platform 的测试
  （`RoleDriver`、`test_core`、`TtyRestore`、`ExecSignalState`、`TtyOutputChunk`）是组合测试，搬到夹具所在上下文的 `mod tests`，测试体只改路径；
  只为开 PTY 用 `platform::pty` 的，改用 rustix 直接开。
- 别的 crate 的测试要用的 runtime 测试辅助（`pending_endpoint`、`source`、`receive_input`）：只依赖 runtime 公开 API 的放进 runtime 的
  `test-support` feature（`soma-unit` 在 `[dev-dependencies]` 打开，resolver 2 不把它统一进普通构建）；要用 `RoleDriver` 的搬到 app 的 test_support。
  原来靠 `soma-unit` 单 crate 而对测试可见的 `pub(crate)` 项，同样只经 `test-support` feature 暴露，不为测试放宽成 `pub`。
- R4 细化（2026-10-22，按编译器清单裁定）：
  - production 可见性不用动：runtime 自 P4 起就是独立 crate。接缝只有一类——`soma-unit` 把 runtime 当模块编进来时，别的上下文的测试
    能看到 runtime 的 `pub(crate)` 项（编译器报 61 处，几乎都是测试伪造资源身份：`ResourceId::new`、`IoEpoch::INITIAL/new/checked_next`、
    `ResourceEpoch::new`，外加 `DeadlineRevision::get`、`DataFact::source`、`try_reserve_task`/`track_reserved_task`、
    `DATA_ENTRY_MESSAGE_CAPACITY`）。这些项不放宽：runtime 提供 `#[cfg(any(test, feature = "test-support"))] pub mod test_support`，
    里面是显式命名的 fixture 函数（`resource`、`epoch`、`INITIAL_EPOCH`、`next_epoch`、`resource_epoch`、`revision`、`fact_source`、
    `reserve_task`、`track_reserved_task` 等），调用点从“构造私有身份”改成“调 fixture”；`Buffer::len` 改读公开的 `as_bytes().len()`。
  - native_endpoint 的白盒测试（读私有 `state`/`ingress`/`terminal`、结构体字面量构造 endpoint）不能搬到 app。它们测的是 runtime 自己的
    状态机，`RoleDriver` 只是被借来当 reactor；所以留在 runtime，改用 `test_support::EndpointHarness`（只复刻 driver 的 endpoint 路径：
    `IoContext`、按就绪队列快照分派一轮、等待就绪、shutdown）和 `run_local`（同 `run_role`）。测试体只换入口。
  - 真依赖上层类型的组合测试才搬：`TtyRestore` 的 panic 后恢复测试、`TtyOutputChunk` 的 channel 计数测试搬到 tty，`ExecSignalState`
    的掩码交接测试搬到 process；`receive_input`（要 `RoleDriver`）搬到 app 的 `test_support`。只为开 PTY 用 `platform::pty` 的改用 runtime
    测试夹具里的 rustix 实现，`repo_root` 在 runtime 的 `test_support` 另有一份（crate 边界，不能用 `soma-unit` 的）。
  - runtime 的测试在 `soma_runtime` 自己的 libtest 二进制里，名字不再带 `runtime::` 前缀；proof 收集器（`tests/e2e/resource_proofs.py`）
    因此多一种可执行文件 `runtime`，源码清单覆盖 `crates/**`。
  - 源码规则：`runtime` 不再是 `CONTEXT_PREFIXES`/`ALLOWED_DEPS` 里的上下文，`soma-runtime` 进 `STANDALONE_PACKAGES`（允许依赖 `soma-slots`）；
    `src/` 里的 `crate::runtime::…` 经 crate 根别名指向独立 crate，layer-deps 按独立包处理。
- 门禁：`tests/source/check.py` 的扫描范围加上 `crates/*/src`（今天只扫 `src/`，外提的代码不能因此逃出 unsafe 白名单、c-scalars 等规则），
  `CONTEXT_PREFIXES`、`ALLOWED_DEPS` 去掉 runtime 上下文（`deadline`、`resource_probe` 已在 R3 加入），known 清单路径随搬家更新。

## 4. 阶段

每阶段独立过 `just verify --full` 与 probe 基线对比，再派一位新审查者审该阶段 diff。

| 阶段 | 内容 | 卡 |
|---|---|---|
| R1 | §3.1、§3.2：`soma-slots`；身份搬进 runtime | 1 张（编译器驱动的路径改写） |
| R2 | §3.3、§3.5 的改名与泛型化（ModelLink、EndpointOwner、DeferredFrees、StreamTerminalCause、Chunk*/Quiesce*、SignalReceivers、trace 常量） | 按上下文目录分卡的 flip 波 |
| R3 | §3.4 deadline 上下文；§3.5 的 census 家族与 resource_probe 上下文 | 原定按概念分 2 张；取证发现 5 个文件重叠，改为按文件所有权切的 3 卡 flip 波（lead 先做新 crate 装配） |
| R4 | §3.6 物理外提与测试搬家 | 1 张实现 + lead 改门禁 |

## 5. 必须保持的不变量

- resource probe 报告（26 个 snapshot、shutdown、summaries）与基线逐项相同；`reported` 位不变。
- USDT provider 名、probe 名与参数不变。
- deadline 的派发顺序、revision 与配对断言不变；signal 的计数、合并与派发顺序不变。
- 搬走的测试只改入口与路径，断言不变、强度不降；每组搬走的测试各做一次能让它变红的变异。

## 6. 验收

- `crates/soma-runtime/Cargo.toml` 没有任何 `soma-*` 依赖（`soma-slots` 除外）；`cargo tree -p soma-runtime` 可证。
- runtime 源码里 `pane|client|job|tty|control|peer|session|window` 只出现在注释的 C 对照说明里（lead 用 rg 复核，逐条裁定）；
  例外是 §3.5 保留的 USDT probe 名与它们的包装函数（如 `pane_output_consumed`），那是 collector 契约，不改名。
- `just verify --full` PASS、probe 等于基线、审查 PASS。

## 7. 风险

- 测试搬家最容易丢测试：搬前后用 nextest 列表核对测试名一一对应（只允许路径变化）。
- `test-support` feature 若被普通构建统一进去，测试辅助会进产品：用 `cargo tree -e features -p soma` 核对普通构建不含它。

## 8. 后续：`tmux_transport` 外提的剩余依赖（另行立项）

R4 后 transport 仍依赖：kernel（`ClientKey`、`ClientFlags`、`ServerError`/`Result`）、platform（`fatal`/`log_debug` 日志宏、`set_blocking`）。
其中 `build_c_string` 已由 C 字符串清理计划删除。日志与错误类型的归属要单独设计。
