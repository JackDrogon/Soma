# Runtime 领域

## 概览

`soma-runtime` 是唯一基于 Tokio 的事件与资源运行时，提供 current-thread runtime builder
和各应用角色使用的原语；它不是可选择的后端层。它是独立 crate：依赖只有外部库与 `soma-slots`，各上下文 crate 根写
`use soma_runtime as runtime;`，所以那里的 `crate::runtime::…` 路径照旧；本 crate 内部写 `crate::…`。下表“位置”列相对本 crate 的 `src/`；说明里的 `src/<ctx>/…` 指仓库根下的上下文。

## 定位

| 关注点                                                                                           | 位置                                       |
| ------------------------------------------------------------------------------------------------ | ------------------------------------------ |
| crate 根：模块表与重导出（子目录 `mod.rs` 同样只做装配）                                         | `lib.rs`                                   |
| current-thread runtime 构建（`build_current_thread`）                                            | `runtime_startup.rs`                       |
| 原始字节缓冲 `Buffer`、`BufferLineEnding` 与按 EOL 风格取行（`take_line_bytes`）                 | `buffer.rs`                                |
| 回合时钟 `TurnClock`（C `server.c` 的全局 `current_time`：server 每回合开头 `sample` 一次，events、control、client、monitor 与 history 读 `now`；根持有） | `turn_clock.rs` |
| 最底层 I/O 借用块 `IoContext<'a>`：资源表、任务集、data sender、endpoint/peer ready 队列、回合请求位；task 准入的唯一实现 `try_spawn_io_task`（reserve → spawn → track）。不含根；由 app 的 `IoState` 装配，`process::ProcessIo` 内嵌它 | `io_context.rs` |
| runtime 启动前跨 daemon fork 的信号掩码准备与交接 `BootstrapSignals`                             | `bootstrap_signals.rs`                     |
| 角色唯一的待处理工作 fence 与 waker `PendingWork`（shutdown 准入事实与唤醒；format 启动 FIFO、process 请求与 deferred 工作共用，由 `CoreState` 按值持有） | `pending_work.rs` |
| 资源身份 `ResourceId`、`IoEpoch`、`PhysicalOffset`（`ResourceId` 由 `soma_slots::key_type!` 声明；`IoResources` 直接用 `SlotMap<ResourceId, _>` 存放资源） | `identity.rs` |
| FD 分类（`FdClass`）；资源表 `IoResources`、`FdLease`、`Rooted` 与资源/任务生命周期（`ResourceLifecycle`） | `fd.rs`；`io_resources/{io_resources,fd_lease,rooted,lifecycle}.rs` |
| 原生双向 endpoint `NativeEndpoint`（pane PTY、pipe-pane socketpair、control client 描述符）与关闭屏障；就绪队列 `EndpointReadyQueue`（owner 身份 `EndpointOwner` 归 app：`src/app/endpoint_owner.rs`） | `native_endpoint/native_endpoint.rs`；`native_endpoint/endpoint_ready_queue.rs` |
| 有界 owner channel：`Sender`/`Permit`、`Receiver`、`OwnedPermit`、`Reservation`、`Slot`、`Queued`、计数账本 `Ledger` | `channel/{sender,receiver,owned_permit,reservation,slot,queued,ledger}.rs` |
| 写确认与流控：`CoreFlowState`、写协议值（`WriteSequence`、`WriteTerminalFence`）、`PendingWrite`、`TransitBytes`、`TransportProgress`、`ResourceFlowProducer`、`DataEntrySender`/`DataEntryReceiver` | `flow/{core_flow_state,write_protocol,pending_write,transit_bytes,transport_progress,resource_flow_producer,data_entry_sender,data_entry_receiver}.rs` |
| safe point 回收队列 `DeferredFrees<T>`（元素类型由调用方定，app 用 kernel 的 `DeferredFree`；`TurnQueue<T>` 的唯一 owner；`push` 入队并经 `PendingWork` 唤醒，`turn_cutoff`/`pop` 按 turn 预算取出；根持有，mux 经 `MuxBorrow::defer_free` 入队） | `deferred_frees.rs` |
| deadline 存储与分派的机制 `Deadlines<K: TimerKind>`、`DueDeadline<K>`、`DeadlineDispatchOrder`、`DeadlineRevision`（kind 与 owner 的配对规则经 `TimerKind::belongs_to`；领域 owner/kind 与角色本地 `DeadlineState` 在 `src/deadline/`）；信号唤醒 `SignalReceivers`（信号集由调用方传入，角色信号集 `ROLE_SIGNALS` 在 `src/process/process.rs`） | `deadlines.rs`；`signal.rs` |
| 资源生命周期 witness（`Descriptor`、`DescriptorWitness`、`JoinDebt`、`Lifetime`、`Payload`、`Ledger`） | `witness/{descriptor,descriptor_witness,join_debt,lifetime,payload,ledger}.rs` |
| census（`ResourceCensus::new(required)`、`NativeResourceSnapshot`；`OwnerFamily(&'static str)` 是开放标签，runtime 只定义自己的六个家族，上层家族常量挂在各 owner 类型上，必需家族表 `OWNER_FAMILIES` 在 `src/app/driver.rs`）；探针记录器在 `src/resource_probe/` | `census/resource_census.rs`、`census/native_resource_snapshot.rs` |
| 可选 USDT probe，仅在 `cfg(feature = "usdt-probes")` 下编译；provider 只在此定义（usdt 0.6 的探针宏是 crate 局部的），别的 crate 调泛型包装函数 `runtime_start`、`spawn_parent`、`pane_output_consumed` 等（闭包参数，在调用方 crate 单态化，探针未启用时不求值） | `trace.rs`                                 |
| 测试 fixture `test_support`（`cfg(any(test, feature = "test-support"))`）：伪造资源身份、任务准入、PTY，以及只复刻角色 driver endpoint 路径的 `EndpointHarness`/`run_local`（仓库根与子进程测试工具在 `crates/soma-test-harness/`）；使用方只在 `[dev-dependencies]` 打开 `test-support`，普通构建不编译它 | `test_support.rs`                          |
| 原生契约与 owner 测试（本 crate 的测试在自己的 libtest 二进制里；要 TTY/process/角色 driver 的组合测试在对应上下文） | [`tests/README.md`](../../tests/README.md) |

## 局部约束

- Tokio 是唯一的产品事件后端。不要加入后端选择、遗留实现或运行时 fallback。
- 区分描述符所有权、就绪注册、lease、排队工作和 task join 债务；表项消失不能证明底层资源已经释放。
- runtime 不依赖任何上下文，也不出现领域词；领域概念放到它上面的上下文（`deadline`、`resource_probe`、app）。
- 资源计数只用于诊断。计数状态（`witness` 与 `channel` 账本）和 probe 记录（`src/resource_probe/recorder.rs`）只在
  `cfg(soma_internal_resource_probe)` 下存在，各自通过计数版/空版孪生实现，因此调用点不带
  cfg。census 遍历及 owner census 入口只在该 cfg 下编译。生产代码从不为计数检测
  `cfg(test)`：断言账本计数的测试在各自 `mod tests` 内以 `#[cfg(soma_internal_resource_probe)]`
  门控，并通过 `just resource-probe` 运行。任何生命周期改动都用
  [`tests/README.md`](../../tests/README.md) 中列出的具名测试和隔离运行时流程验证。
- runtime 是 OS/资源边界，不要把命令或 session
  策略迁入这里。调用方可见行为与上级指南的兼容性契约保持一致。
- endpoint 读入的是原始字节，直接追加到 owner 消费的 `ingress`，不在这里解码 UTF-8
  或裁剪内容。描述符以 `OwnedFd`/`Descriptor` 持有，owner 保留 endpoint 句柄直到关闭完成。
