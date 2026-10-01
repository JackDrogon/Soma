# ipc 私有 peer 消息

## 概览

client 与 server 之间的**私有** imsg 线协议：编解码、socket 收发与描述符传递。它不是公开接口，公开的 control mode 在 `src/control/`。

## 文件地图

| 关注点 | 位置 |
| --- | --- |
| 已接受连接 `AcceptedConnection`、对端凭据 `PeerCredentials`、`PeerMessage` 所有权类型 | `owned.rs` |
| imsg 帧编解码：`WIRE_HEADER_LEN`、`MAX_IMSGSIZE`、`IMSG_FD_MARK`、`PeerMessageCodec` | `codec.rs` |
| identify payload 与 command argv 的 typed 编解码 | `messages.rs` |
| 受监管的 `run_listener` task 与 `accepted_input_channel`；融合进 core 的 `PeerLink`（`recvmsg`/`sendmsg` + SCM_RIGHTS） | `transport.rs` |

peer 上层的消息类型与 peer 状态在 `src/process/proc.rs`。

## 局部约束

- 帧格式与上限跟随固定基线的 imsg：长度字段高位 `IMSG_FD_MARK` 标记携带描述符，最大帧 `MAX_IMSGSIZE`。畸形长度返回 `DecodeErrorKind`，不得 panic。
- 描述符只随写批次的**首帧**发送（见 `transport.rs` 中与上游 `msgbuf_write` 对齐的分批逻辑）；收到的描述符立即成为 `OwnedFd`，`ReceivedDescriptors` 只保留一帧可绑定的那一个，其余立即关闭，不能泄漏或二次关闭。
- 部分读写是常态：接收缓冲按已解码位置推进，写入按字节数逐帧记账；短传输同样清除 readiness，再等下一个边沿。
- 编码失败时（与上游 `imsg_compose` 一致）不接管调用方的描述符；改动错误路径时保持这一所有权约定。
