# soma-tmux-transport

tmux 私有 imsg 协议的传输；使用入口见 [README](README.md)。本文件讲内部布局与约束。协议知识（消息类型号、
帧头布局与载荷）只在 `soma-tmux-ipc`；公开的 control mode 在 `soma-control`。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `peers.rs` | 角色的 peer 表：加入、读帧、写出、kill、half-close、退役与版本检查 |
| `peer_link.rs`、`received_descriptors.rs` | 融合进 core 的 socket 收发与 `SCM_RIGHTS`；一次接收保留的描述符 |
| `codec.rs`、`peer_message.rs`、`encoded_peer_frame.rs` | 跨读拼帧与描述符绑定；收到的一帧；写队列中的已编码帧 |
| `peer_sender.rs` | 发送能力：只收消息目录产生的 `Outgoing` |
| `listener.rs`、`accepted_connection.rs`、`accepted_input.rs` | 监听 socket 的创建；已接受的连接；listener 到角色的移交 |

## 设计约束

- 只有 tmux 协议的两端（`soma-client`、`soma-server`、`soma-app`）可依赖本 crate。
- 帧格式与上限跟随基线 imsg；畸形长度返回带已消耗字节数的错误，不 panic。
- 描述符只随写批次的首帧发送；收到的描述符立即成为拥有型，每帧只绑定一个，其余立即关闭，不泄漏、不二次关闭。
- 部分读写是常态：接收按已解码位置推进，写入按字节数逐帧记账。
- 编码失败时不接管调用方的描述符。
- `Peers` 只作显式参数传给端点函数，不放进任何借用包或 I/O 块；它只交付数据，不认识 client、role 等领域身份，也不做
  角色派发或等待——那些由 app driver 编排。
- debug 日志走 `log` facade，由 platform 的 logger 写入同一个日志文件；需要退出进程的失败（如 `add_peer_fd` 的 `AddPeerError`）
  返回给调用方，由调用方照原文案 `fatal!`。

## 测试归属

- 本 crate 的单元测试在自己的 libtest 二进制；需要真实角色 driver 的 peer 测试在 `crates/soma-app/src/driver.rs`（仓库根相对路径）。
- 其他 crate 的测试经公开的 `Peers` 与真实 socket 自己搭收发场景，不借本 crate 的夹具。
- 诊断 cfg 下的计数测试经 `just resource-probe` 运行。
