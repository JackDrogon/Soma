# soma-runtime

Soma 在 Tokio 与操作系统之上的适配层。一个角色（client 或 server）在一个线程上跑一个回合循环；资源表与通用读写循环在
`soma-resource`，按阶段的任务调度在 `soma-turn`，本 crate 提供它们下面碰 Tokio 与 OS 的部分：描述符流、信号唤醒、
current-thread runtime 和字节缓冲。定时器记录表是纯数据，在 `soma-timer`。

## 公开接口

| 项 | 作用 |
|---|---|
| `stream::{PtyStream, FdStream, TtyStream, PeerSocket, BlockingFdStream}` | 实现 soma-resource 的流 trait，由它的读写循环驱动；`PeerSocket` 收发 `SCM_RIGHTS`；`BlockingFdStream` 服务反应堆不能等待的普通文件，读写阻塞调用线程 |
| `fd::{FdClass, open_stream}` | 描述符分类（`Pollable`/`Blocking`）与按类打开流 |
| `SignalReceivers`、`BootstrapSignals` | 信号唤醒与 daemon fork 的信号掩码交接 |
| `runtime_startup` | 角色的 current-thread runtime |
| `buffer::{Buffer, BufferLineEnding}` | 字节缓冲与按 EOL 取行 |
| `witness`、`census` | 资源生命周期诊断（描述符、反应堆注册、payload） |
| `trace` | USDT probe |

## 测试

```sh
just test-lib          # 含 -p soma-runtime
```

接口契约与示例见 [rustdoc](src/lib.rs)；资源层的分工见[资源层设计](../../docs/resource-layer-design.md)，文件布局与维护约束见 [AGENTS.md](AGENTS.md)。
