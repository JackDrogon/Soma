# soma-tmux-ipc

tmux 私有 client/server 协议的无状态规则：消息类型号、协议版本、帧头布局与长度上限、每种消息的载荷编解码。
基线是 tmux `95c1c3d7`（`next-3.9`），不承诺与上游 tmux 的 client/server 互通。

## 公开接口

| 项 | 作用 |
|---|---|
| `MessageType`、`PROTOCOL_VERSION`、`FrameHeader::version_accepted` | 消息类型号与版本检查 |
| `FrameHeader`、`WIRE_HEADER_LEN`、`MAX_IMSGSIZE`、`MAX_PAYLOAD_LEN`、`IMSG_FD_MARK`、`MalformedLength` | imsg 帧头编解码、长度上限与描述符标记 |
| `message` | identify、命令与 shell、生命周期、文件传输的消息目录 |
| `Outgoing` | 编码后的待发送消息与大小检查 |
| `PayloadError` | 载荷布局错误 |

## 测试

```sh
just test-lib          # 含 -p soma-tmux-ipc
```

接口契约与示例见 [rustdoc](src/lib.rs)；完整设计见[协议设计](../../docs/tmux-ipc-design.md)，传输用 [soma-tmux-transport](../soma-tmux-transport/README.md)，维护约束见 [AGENTS.md](AGENTS.md)。
