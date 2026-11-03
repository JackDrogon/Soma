# soma-control

tmux control mode（`-C`/`-CC`）的公开文本协议：命令行读入、回复分帧、pane 输出、订阅与异步通知（上游 `control.c`、
`control-notify.c`）。它与 tmux 私有 imsg 无关；这里的输出格式本身就是兼容契约。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `control_borrow.rs` | control 生产代码的唯一借用包 `ControlBorrow` |
| `control_store.rs`、`control_state.rs` | 按 client 的 control 状态仓库；每个 client 的 pane/window/block 注册、回复写入与流控 |
| `control_clients.rs` | `ControlClients` 视图：通知资格与扇出、pane 输出与背压读取、订阅增删 |
| `control_replies.rs`、`control_guard.rs` | 回复预算、`%begin`/`%end` guard 与延迟通知 |
| `control_output_queue.rs` | pane 输出的调度与准入 |
| `output_message.rs` | `%output`/`%extended-output` 编码 |
| `control_subscriptions.rs` | monitor 变化到订阅输出的映射 |
| `transport/` | control stdio（输入流与输出流、任务作用域与唤醒条件；重定向到普通文件也是流）、启动与同步停止、按行读入命令、退出等待 |

## 设计约束

- guard 打开期间产生的通知进入延迟队列，按产生顺序在 `%end`/`%error` 之后输出，不插进 guard 内部，也不重排。
- pane 数据是原始字节：`%output` 只对 0x20 以下的控制字节和 `\` 做八进制转义，其余（含 0x7f 与非 UTF-8）原样透传。
- guard 行字段（时间、命令号、flags）按基线格式逐字输出；改分帧时补逐字节与顺序断言。
- 背压按 block 队列与 `pause_age` 计算，`%pause` 的触发与跳过跟随上游；不用丢数据代替暂停。
- 命令准入在 `soma-command`，由 app 的 control 输入会话逐行串接；描述符 I/O 是 `soma-resource` 的流，读写循环与会话任务
  由 app 启动，本 crate 只交出 `Port` 并记录读闸门、编码请求与 EOF 等状态。生产依赖不含 `soma-runtime`。
- 命令行按 `\n` 用 `AnyDelimiterCodec` 切分，不设最大长度，只解完整行、不调 `decode_eof`，与上游一致。
- `stop` 是同步的：取消任务、先关输出再关输入、移除唤醒条件，与上游 `control_stop()` 当场释放 bufferevent 一致。

## 验证

上游 `regress/control-client-sanity.sh` 与 `tests/` 下的 control 回归（断连、通知、背压、wait-for）。
