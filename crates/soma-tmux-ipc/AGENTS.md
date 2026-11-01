# soma-tmux-ipc

tmux 私有协议的无状态规则；使用入口见 [README](README.md)。本文件只讲内部布局与局部约束。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `src/message_type.rs` | 消息类型号与协议版本 |
| `src/frame.rs` | imsg 帧头、长度上限与描述符标记 |
| `src/outgoing.rs` | 编码后的待发送消息 |
| `src/payload.rs` | 载荷错误与共用编解码步骤 |
| `src/message.rs`、`src/message/` | 消息目录及 identify、command、lifecycle、file 四组载荷 |

## 局部约束

- 本 crate 不做 I/O、不保存连接状态、不打日志；跨读分帧、描述符传递、peer 表与监听 socket 属于 `soma-tmux-transport`。
- 收到消息后的路由、状态机、environ/cwd 取舍与重复 identify 判错属于两端：`soma-client`、`soma-server`、`soma-app`；
  入站分发在 `crates/soma-app/src/connection/`。日志与 fatal 文案由调用方按 C 的文本与先后输出。
- 只有传输与两端可依赖本 crate；其他协议各建自己的协议 crate 与传输上下文，不往这里加。
- 协议规则对照固定 tmux `95c1c3d7` 的 `tmux-protocol.h`、`proc.c`、`client.c`、`server-client.c`、`file.c`，不混用版本。
- 单元测试与实现同文件；消息目录测试覆盖全部已知类型号，版本 8 之前的三个 stream 号只做识别，不要求载荷编解码。
