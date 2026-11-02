# soma-pane-io

pane 的字节流（上游 `struct window_pane` 里 `fd`、`event`、`offset`、`base_offset`、`resize_queue`、`pipe_*` 等字段）：
终端与 pipe-pane 的 `NativeEndpoint`、入口缓冲里各消费者的取模偏移、待发的尺寸变化、输出代数与时刻。记录按 `PaneKey`
存放；pane 背后程序的身份与退出状态在 `soma-pane-process`。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `pane_io.rs` | `PaneIo`：两个 endpoint、读写、pipe 转发、`send_resize`、输出代数与时刻 |
| `pane_buffer_offset.rs` | `PaneBufferOffset`：一个消费者在入口缓冲里的取模绝对位置，以及作用于 `&[u8]` 的未读计算 |
| `pane_resizes.rs` | `PaneResize`：一次待发给终端的尺寸变化 |
| `pane_streams.rs` | 按 `PaneKey` 的伴随表 `PaneStreams` 与角色持有它的借用单元 `PaneStreamState` |

## 设计约束

- 入口缓冲是多消费者的字节日志：parser、pipe、各 control client 各有一个 `PaneBufferOffset`，只有最慢的消费者读过的前缀
  才被丢弃。偏移计算（`consumed_in`、`unread_in`、`unread_len`）只依赖 `&[u8]` 与 base，保持纯函数，测试不用建 socket。
- 绝对计数按 `usize` 取模回绕，与上游一致；不要改成饱和或 checked 运算。
- 这里只有资源与记账，不放规则：什么时候关 endpoint、关闭屏障怎么推进、pane 何时销毁由 mux 与 server 决定。
- endpoint 的读写只入队并唤醒角色，不同步做 IO，也不回调 pane。
- `send_resize` 对 pane 自己的终端做 `TIOCSWINSZ`，失败是 fatal，与上游一致。
