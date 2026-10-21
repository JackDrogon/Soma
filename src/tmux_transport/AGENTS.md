# tmux_transport：tmux 私有协议的传输

## 概览

tmux client 与 server 之间**私有** imsg 线协议的传输：编解码、socket 收发与描述符传递（crate `soma-tmux-transport`）。它不是公开接口，公开的
control mode 在 `src/control/`；以后其他协议（如 web）有自己的传输，不放进这里。

## 文件地图

| 关注点 | 位置 |
| --- | --- |
| 模块装配与 re-export | `mod.rs` |
| 已接受连接 `AcceptedConnection` 与对端凭据 `PeerCredentials` | `accepted_connection.rs` |
| 监听 socket 的创建 `create_listener`（C `server_create_socket`：umask、bind、listen、非阻塞）与路径上限 `SOCKET_PATH_CAPACITY`；socket 权限更新留在 `src/server/server_socket.rs` | `listener.rs` |
| listener 到角色的移交 `AcceptedInput`、`accepted_input_channel` 与受监管的 `run_listener` task | `accepted_input.rs` |
| peer 表 `Peers`（按值归 driver 的 `IoState`，`Peers::new` 收 peer 就绪队列）：peer、已移除 peer、待退休资源、outbox；`add_peer`/`add_peer_fd`、`kill_peer`、`shutdown_peer`、`drain_outbox`、`retire_peers`、`check_version`，数据步骤 `read_peer`/`next_frame`、`begin_peer_dispatch`/`finish_peer_dispatch`、`write_peer`（`PeerWrite`）/`end_peer` 与 lost-client 身份复核，probe 下的 `census`；`Peer`、`PeerId`、`PeerTarget` | `peers.rs` |
| 发送端 `PeerSender::send`（收 `soma_tmux_ipc::Outgoing`；原始帧路径 `send_payload` 只在本 crate 内） | `peer_sender.rs` |
| imsg 帧编解码：跨读拼帧、描述符绑定与记账的 `PeerMessageCodec`、`DecodeError`；帧头读写委托 `soma_tmux_ipc::FrameHeader` | `codec.rs` |
| `PeerMessage`：拥有型消息（`soma_tmux_ipc::FrameHeader`、payload、可选描述符）；随帧描述符的唯一出口 `take_descriptor` | `peer_message.rs` |
| 写队列中的已编码帧 `EncodedPeerFrame`，按 `msgbuf_write` 逐帧记账 | `encoded_peer_frame.rs` |
| 融合进 core 的 `PeerLink`、`PeerRead`（`recvmsg`/`sendmsg` + SCM_RIGHTS、写批次） | `peer_link.rs` |
| 一个 `recvmsg` 批次保留的描述符 `ReceivedDescriptors` | `received_descriptors.rs` |
| 测试 fixture `peer_message`、`closed_sender` | `test_support.rs`（仅 `cfg(test)`） |

协议知识（消息类型号、协议版本、帧头布局与长度规则）只在独立 crate `crates/soma-tmux-ipc/`（设计见 `docs/tmux-ipc-design.md`）。

## 局部约束

- 帧格式与上限跟随固定基线的 imsg：长度字段高位 `IMSG_FD_MARK` 标记携带描述符，最大帧 `MAX_IMSGSIZE`。畸形长度返回带已消耗字节数的 `DecodeError`，不得 panic。
- 描述符只随写批次的**首帧**发送（见 `peer_link.rs` 中与上游 `msgbuf_write` 对齐的分批逻辑）；收到的描述符立即成为 `OwnedFd`，`ReceivedDescriptors` 只保留一帧可绑定的那一个，其余立即关闭，不能泄漏或二次关闭。
- 部分读写是常态：接收缓冲按已解码位置推进，写入按字节数逐帧记账；短传输同样清除 readiness，再等下一个边沿。
- 编码失败时（与上游 `imsg_compose` 一致）不接管调用方的描述符；改动错误路径时保持这一所有权约定。
- `Peers` 只作显式参数：端点函数（接纳、杀 peer、server client 帧分发）在签名里收 `&mut Peers`，由 driver 经
  `RoleDriver::io_context_and_peers` 拆借传入；不放进 `ServerIo`、`ProcessIo`、`IoContext` 或任何借用包。`IoState` 里
  `peers` 声明在 `resources` 之前，peer 先于资源表释放 socket。
- peer 分段只交付数据：wire/version、消息及 FD 所有权、身份与退役归 `Peers`；尚无完整 frame 不产生终止通知。每帧同步派发后才取
  下一帧，target 只恢复给原 epoch 的存活 peer。逐 peer 读帧/同步派发/写入、`flush_peer`、`shutdown_peers` 与 lost-client 复核由
  driver 编排；`Peers` 保留 pending/exit/identity 查询、`shutdown_peer` 的 half-close/terminal 提交与 `retire_peers` 的资源关闭屏障，
  不执行角色派发或等待。
