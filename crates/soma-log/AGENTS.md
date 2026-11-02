# soma-log

进程日志（上游 `log.c`）：日志文件、级别、保留原始字节的消息、fatal 退出，以及接到共享字符算法上的日志诊断。
日志宏导出在本 crate 根（`soma_log::log_debug!`、`fatal!`、`fatalx!`、`log_message!`）。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `logger.rs` | 进程级日志状态、文件生命周期、`log` facade 的实现与日志/fatal 宏 |
| `log_message.rs`、`log_bytes.rs` | 显式消息缓冲与格式适配；原始字节参数 |
| `text_diagnostics.rs` | `TextDiagnostics` 的日志实现，以及带日志的字符表、宽度与名字操作 |

## 设计约束

- 消息先完整组装再交给 sink，不输出半条；原始字节（含非 UTF-8 与 NUL）走字节方法。
- 日志关闭时宏不做任何格式化。
- 独立 crate 经 `log` facade 写日志，由本 crate 的 logger 实现，不直接依赖本 crate。
