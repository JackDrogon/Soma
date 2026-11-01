# soma-runtime

Soma 唯一的事件与资源运行时，建在 current-thread Tokio 之上。一个角色（client 或 server）在一个线程上跑一个回合循环，
本 crate 只提供这个循环要用的原语：资源表、原生 endpoint、流控、定时器表、信号唤醒和字节缓冲。

## 公开接口

| 项 | 作用 |
|---|---|
| `IoResources`、`ResourceLifecycle`、`TaskMetadata`、`IoTaskKind`、`FdLease`、`QuiescingLease` | 资源表、生命周期、任务准入与描述符租借 |
| `IoContext`、`IoContext::try_spawn_io_task` | 同步操作的 I/O 借用与任务准入 |
| `identity::{ResourceId, IoEpoch, PhysicalOffset}` | 资源身份 |
| `NativeEndpoint`、`EndpointReadyQueue` | 原生双向 endpoint、就绪队列与关闭屏障 |
| `flow` | 写确认、终止 fence 与传输载荷计量 |
| `channel::{Sender, bounded}` | 有界 owner channel |
| `Deadlines<K>`、`DueDeadline<K>`、`TimerKind`、`DeadlineDispatchOrder`、`DeadlineRevision` | 定时器表 |
| `SignalReceivers`、`BootstrapSignals` | 信号唤醒与 daemon fork 的信号掩码交接 |
| `TurnClock`、`PendingWork`、`TurnQueue`、`DeferredFrees` | 回合时钟、待处理工作、分批队列与延迟回收 |
| `buffer::{Buffer, BufferLineEnding}` | 字节缓冲与按 EOL 取行 |
| `fd::FdClass` | 描述符分类 |
| `witness`、`census` | 资源生命周期诊断 |
| `trace` | USDT probe |

## 测试

```sh
just test-lib          # 含 -p soma-runtime
```

接口契约与示例见 [rustdoc](src/lib.rs)；拆分理由见[设计](../../docs/runtime-extraction-design.md)，文件布局与维护约束见 [AGENTS.md](AGENTS.md)。
