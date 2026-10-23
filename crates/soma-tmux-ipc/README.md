# soma-tmux-ipc

tmux 私有 client/server 协议的无状态规则：消息类型号、协议版本、帧头布局与长度上限、每种消息的载荷编解码。
只用 `std`，不做 I/O，不保存连接状态，不打日志。完整设计见 [`docs/tmux-ipc-design.md`](../../docs/tmux-ipc-design.md)。

兼容基线是 tmux `95c1c3d7`（`next-3.9`）的 `tmux-protocol.h`、`proc.c`、`client.c`、`server-client.c`、`file.c`；
类型号、版本号、帧头字节布局与各载荷布局逐项照它，与上游 tmux 的 client/server 能否互通则另行决定，不由本 crate 承诺。

## 公开接口

| 项 | 作用 |
|---|---|
| `MessageType`、`PROTOCOL_VERSION`、`FrameHeader::version_accepted` | 已知消息类型（数值同上游 `enum msgtype`，从线上整数构造时拒绝未知值）与版本规则 |
| `FrameHeader`、`WIRE_HEADER_LEN`、`MAX_IMSGSIZE`、`MAX_PAYLOAD_LEN`、`IMSG_FD_MARK`、`MalformedLength` | imsg 帧头的编码与解码、长度上限、描述符标记；长度不合法时返回 `MalformedLength` |
| `message::*` | 消息目录，每种消息一个类型，按上游分四组：连接建立（identify）、命令与 shell、其余调用（版本、ready、resize、exit、detach、lock、suspend、exec、flags）、文件传输（`msg_read_*`/`msg_write_*`）。只提供生产代码用到的方向：发送的有 `encode`，校验的有 `decode` |
| `Outgoing` | 一条待发送的消息（类型 + 载荷）；只能由本 crate 的消息编码器构造，所以线上字节只能经消息目录产生；`fits()` 对应上游 `imsg_compose` 的大小检查 |
| `PayloadError` | 载荷与布局不符：长度不对，或 C 字符串字段为空、缺 NUL 结尾 |

## 不在这里的东西

- 跨多次读的分帧、描述符传递、peer 表、发送能力、监听 socket：在传输 crate [`soma-tmux-transport`](../soma-tmux-transport/README.md)。
- 收到消息以后做什么（路由、状态机、environ/cwd 的取舍、重复 identify 判错）：在两端（`src/client/`、`src/server/`、`src/connection/`、`src/app/`）。
- 日志与 fatal 文案：由调用方按 C 的文本与先后输出。

## 谁可以依赖它

只有传输与两端：`tmux_transport`、`client`、`server`、`connection`、`app`（`tests/source/check.py` 的 `TMUX_IPC_USERS`）。
其余代码连这些类型名都不能出现，由 `just ipc-boundary` 在 typed HIR 上检查（设计 §6）。以后的其他协议（例如 web）
各建自己的协议 crate 与传输上下文，不往这里加。

## 测试

```sh
just test-lib          # 含 -p soma-tmux-ipc
just ipc-boundary      # 协议边界规则
```

单元测试与实现同文件：帧头编解码与长度边界、每种消息的 encode/decode 往返与畸形载荷、消息目录覆盖每个已知类型号（版本 8 之前的三个 stream 号只做识别，除外）。
