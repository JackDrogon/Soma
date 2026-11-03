# soma-runtime

Soma 在 Tokio 与操作系统之上的适配层；它是什么、提供什么见 [README](README.md)。本文件讲内部布局与约束。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `runtime_startup.rs`、`bootstrap_signals.rs` | current-thread runtime 构建；daemon fork 前后的信号掩码交接 |
| `fd.rs` | 描述符分类（反应堆能否等待）与按类选流；`ReactorOpener` 实现资源层的 `DescriptorOpener`，为角色打开流与监听 |
| `listener.rs` | `ListenerSocket`：资源层 `Accept` 的实现，经 `AsyncDescriptor` 登记 |
| `stream/` | PTY、终端、普通描述符与 peer socket 的 Tokio 流适配器，共用 `AsyncDescriptor` 的登记与「就绪后调用一次」原语；普通文件与内存设备用 `BlockingFdStream`（不登记 reactor，读写阻塞调用线程） |
| `terminal.rs` | 描述符级终端控制：尺寸读取与设置、非阻塞设置、pending input（先零超时 poll 再 FIONREAD）、保留继承输入波特率的 termios 应用；流适配器与进程启动共用 |
| `signal.rs` | 信号计数与唤醒（定时器记录表在 `soma-timer`） |
| `test_fixtures.rs` | 私有测试夹具：PTY |

## 设计约束

- runtime 不出现领域词；领域概念与 owner 身份放在它上面的 crate。资源表、读写循环与任务调度不在这里（`soma-resource`、`soma-turn`）。
- Tokio 是唯一的产品后端，不加后端选择、遗留实现或运行时 fallback。
- 登记到 reactor 只经 `AsyncDescriptor::register`：`AsyncFd` 登记的 `unsafe` 与存活见证都只在这一处，新的适配器复用它，
  不另写登记。
- 流读入的是原始字节，原样交给资源表；描述符以拥有型类型持有。
- 生命周期改动用 [tests/README.md](../../tests/README.md) 列出的隔离入口与 [资源探针报告](../../docs/resource-witness-report.md) 验证。

## 测试归属

- `test_fixtures` 只在 `cfg(test)` 下编译，供本 crate 测试使用；其他 crate 经公开 API 自己搭场景。
- 需要 PTY 或 fork 的场景在私有 bwrap sandbox 子进程里跑；需要角色 driver、TTY 或进程类型的组合测试放在对应上下文。
- 测试在本 crate 的 libtest 二进制运行，路径从本 crate 模块开始（如 `stream::pty_stream::tests::…`）。
