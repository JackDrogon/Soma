# soma-runtime

Soma 唯一的事件与资源运行时，建在 current-thread Tokio 之上。一个角色（client 或 server）在一个线程上跑一个回合循环，
本 crate 只提供这个循环要用的原语：资源表、原生 endpoint、流控、定时器表、信号唤醒和字节缓冲。

它不认识 Soma 的任何领域概念（pane、client、job、终端……），除 std-only 的 [`soma-slots`](../soma-slots/README.md)
外不依赖任何 Soma crate；领域 owner 在它上面，各自持有自己的身份。拆出过程与理由见
[`docs/runtime-extraction-design.md`](../../docs/runtime-extraction-design.md)。

## 模块一览

| 关注点 | 主要类型 | 位置 |
|---|---|---|
| 资源表：描述符作为有根资源、生命周期、任务准入与 join 债务、描述符租借 | `IoResources`、`ResourceLifecycle`、`TaskMetadata`、`IoTaskKind`、`FdLease`、`QuiescingLease` | `src/io_resources/` |
| 一次同步操作借用的 I/O 设施；任务准入的唯一入口 | `IoContext`、`IoContext::try_spawn_io_task` | `src/io_context.rs` |
| 资源身份 | `identity::{ResourceId, IoEpoch, PhysicalOffset}` | `src/identity.rs` |
| 原生双向 endpoint（PTY、socketpair）融合进角色回合：就绪只把身份入队，owner 在回合里服务；关闭屏障 | `NativeEndpoint`（关闭屏障 `NativeEndpoint::{begin_close_set, poll_close_set}`）、`EndpointReadyQueue` | `src/native_endpoint/` |
| 写确认、终止 fence、传输载荷计量 | `flow::*` | `src/flow/` |
| 有界 owner channel（自报 slot 与排队载荷） | `channel::{Sender, bounded}` | `src/channel/` |
| 定时器表：按 owner 与 `TimerKind` 存一条记录，按到期时间与 owner 给的 rank 排序，按回合有界弹出 | `Deadlines<K>`、`DueDeadline<K>`、`TimerKind`、`DeadlineDispatchOrder`、`DeadlineRevision` | `src/deadlines.rs` |
| 信号：handler 只计数，经一个共享 socket 唤醒循环；daemon fork 前后的信号掩码交接 | `SignalReceivers`、`BootstrapSignals` | `src/signal.rs`、`src/bootstrap_signals.rs` |
| 回合工具：回合时钟、待处理工作 fence、按回合分批的队列、safe point 回收队列 | `TurnClock`、`pending_work::PendingWork`、`turn_queue::TurnQueue`、`deferred_frees::DeferredFrees` | `src/` 同名文件 |
| 原始字节缓冲与按 EOL 取行 | `buffer::Buffer`、`BufferLineEnding` | `src/buffer.rs` |
| 描述符分类（pollable 走 reactor，regular file 等走同步 I/O） | `fd::FdClass` | `src/fd.rs` |
| 资源生命周期 witness 与 census（仅诊断 cfg） | `witness::*`、`census::*` | `src/witness/`、`src/census/` |
| USDT probe（仅 `usdt-probes` feature） | `trace::*` | `src/trace.rs` |

更细的定位与局部约束见 [`AGENTS.md`](AGENTS.md)。

## Features 与 cfg

| 开关 | 效果 |
|---|---|
| feature `usdt-probes` | 编译 `trace` 里的 USDT provider；probe 名与参数是外部 collector 的契约。普通构建没有 probe |
| `--cfg soma_internal_resource_probe` | 编译 witness 计数账本与资源 `census`（只用于诊断）；普通构建得到签名相同的零大小孪生，调用点不带 cfg |
| feature `test-support` | 编译 `test_support`：伪造资源身份、任务准入、PTY、`EndpointHarness` 等夹具，供别的 crate 的单元测试用。只在 dev-dependencies 里打开（各上下文 crate 的单元测试、根 package 的 parser bench），普通构建不会编进去 |

## 使用方式

工作区里各上下文 crate 的根写 `use soma_runtime as runtime;`，所以代码里照旧写 `crate::runtime::…`。
本 crate 内部写 `crate::…`。依赖它的上下文由 `tests/source/check.py` 的矩阵决定（`STANDALONE_PACKAGES`），
它自己可依赖的包由 `STANDALONE_DEPS` 限定。

## 测试

```sh
just test-lib          # 含 -p soma-runtime
just resource-probe    # 诊断 cfg 下的计数测试（含本 crate）与资源探针场景
```

本 crate 的测试在它自己的 libtest 二进制里（测试路径从本 crate 的模块开始，如 `census::resource_census::tests::…`）。
需要 PTY 或 fork 的场景在私有 bwrap sandbox 子进程里跑。需要角色 driver、TTY 或进程类型的组合测试放在对应的上下文里，
不在这里。
