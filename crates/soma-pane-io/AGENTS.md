# soma-pane-io

pane 的字节流（上游 `struct window_pane` 里 `fd`、`event`、`offset`、`base_offset`、`resize_queue`、`pipe_*` 等字段）：
终端与 pipe-pane 的资源句柄、入口缓冲里各消费者的取模偏移、待发的尺寸变化、输出代数与时刻。记录按 `PaneKey`
存放；pane 背后程序的身份与退出状态在 `soma-pane-process`。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `pane_io.rs` | `PaneIo`：PTY 与 pipe 流、读闸门、读写、pipe 转发、经 `Port<Pty>` 的控制与 `send_resize`、输出代数与时刻 |
| `pane_stream.rs` | `PaneStream`：一个资源句柄与其任务的取消作用域，PTY 另带读条件 |
| `pane_buffer_offset.rs` | `PaneBufferOffset`：一个消费者在入口缓冲里的取模绝对位置，以及作用于 `&[u8]` 的未读计算 |
| `pane_resizes.rs` | `PaneResize`：一次待发给终端的尺寸变化 |
| `pane_streams.rs` | 按 `PaneKey` 的伴随表 `PaneStreams`、借用单元 `PaneStreamState` 及共享的资源表与条件表 |
| `test_fixtures.rs` | 私有的内存双向流与手动 poll 夹具 |

## 设计约束

- 入口缓冲是多消费者的字节日志：parser、pipe、各 control client 各有一个 `PaneBufferOffset`，只有最慢的消费者读过的前缀
  才被丢弃。偏移计算（`consumed_in`、`unread_in`、`unread_len`）只依赖 `&[u8]` 与 base，保持纯函数，测试不用建 socket。
- 绝对计数按 `usize` 取模回绕，与上游一致；不要改成饱和或 checked 运算。
- 这里只有资源与记账，不放规则：什么时候取出并丢弃句柄、pane 何时销毁由 mux 与 server 决定。句柄丢弃同步关闭流，作用域丢弃取消任务。
- 资源表的读写只登记意图或入队并唤醒任务，不同步做 IO，也不回调 pane；读闸门状态由调用方设置并通知条件表。
- `send_resize` 经 `Port<Pty>::set_terminal_size` 设置 pane 的终端，失败是 fatal，与上游一致；描述符不外借。
