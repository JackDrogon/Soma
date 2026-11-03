# soma-tmux-transport

tmux 私有 imsg 协议的传输；使用入口见 [README](README.md)。本文件讲内部布局与约束。协议知识（消息类型号、
帧头布局与载荷）只在 `soma-tmux-ipc`；公开的 control mode 在 `soma-control`。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `peers.rs` | 角色的 peer 表：加入（socket 进资源表，启动读写循环与会话）、取帧、kill、half-close、退役、版本检查与回合边界的发送并入 |
| `peer_session.rs` | 每个 peer 的读循环：读一次、上报 `PeerEvent`、等 driver 派发完再读；bad 后撤回读意图，写完再上报结束 |
| `imsg_codec.rs`、`peer_message.rs` | imsg 的 `Decoder` 与编码；收到的一帧（实现 `DescriptorFrame`，按帧头认领描述符） |
| `peer_stage.rs`、`peer_sender.rs` | 每个 peer 的发送暂存区；发送能力：只收消息目录产生的 `Outgoing` |
| `listener.rs`、`accepted_connection.rs` | 监听 socket 的创建；已接受的连接 |
| `listener_session.rs` | `ListenerSession`：持有监听 socket 的接受任务，单槽移交一个连接，`take` 后再接受下一个；丢弃即关闭 socket |

## 设计约束

- 只有 tmux 协议的两端（`soma-client`、`soma-server`、`soma-app`）可依赖本 crate。
- socket 的收发由 `soma-runtime` 的 `PeerSocket` 与 `soma-resource` 的读写循环完成；本 crate 只解帧、配描述符、暂存发送，不做系统调用
  （half-close 经 `Port::with_fd` 借 fd）。
- 帧格式与上限跟随基线 imsg；畸形长度返回 `InvalidData`，不 panic。
- 描述符的配对跟随上游 `ibuf_read_process`：帧头末尾落在哪次读里，就认领那次读带来的描述符；无人认领的随解码越过而关闭。
  发送时描述符只随它所在帧的首字节写出，写出后关闭。
- 发送失败时把描述符交还调用方，不接管、不关闭。
- 派发必须同步、在 driver 的 peer 阶段进行：会话任务只管读的节奏，不派发。
- `Peers` 只作显式参数传给端点函数，不放进任何借用包或 I/O 块；它只交付数据，不认识 client、role 等领域身份，也不做
  角色派发——那些由 app driver 编排。
- debug 日志走 `log` facade，由 platform 的 logger 写入同一个日志文件；需要退出进程的失败（如 `add_peer_fd` 的 `AddPeerError`）
  返回给调用方，由调用方照原文案 `fatal!`。

## 测试归属

- 本 crate 的单元测试在自己的 libtest 二进制；需要真实角色 driver 的 peer 测试在 `crates/soma-app/src/driver.rs`（仓库根相对路径）。
- 其他 crate 的测试经公开的 `Peers` 与真实 socket 自己搭收发场景，不借本 crate 的夹具。
- 诊断 cfg 下的计数测试经 `just resource-probe` 运行。
