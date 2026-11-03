# soma-tmux-transport

tmux 私有 client/server 协议的传输：imsg 分帧与描述符配对、角色的 peer 表、每个 peer 的读会话与发送能力、监听 socket 的创建
与接纳。socket 本身是资源表里的 `Socket`，收发由 runtime 的 `PeerSocket` 与资源层的读写循环完成。消息类型号、帧头布局与各载荷布局在 [`soma-tmux-ipc`](../soma-tmux-ipc/README.md)；一帧是什么意思、交给谁，由持有该 peer 的
端点决定（client 角色或 server 侧的 client）。

## 公开接口

| 项 | 作用 |
|---|---|
| `Peers`、`Peer`、`PeerId`、`AddPeerError` | peer 表、取帧与生命周期管理 |
| `PeerEvent` | peer 会话留给 driver peer 阶段的上报：可读或已结束 |
| `PeerSender` | 可克隆的消息发送能力，帧先进本 peer 的暂存区 |
| `PeerMessage` | 收到的一帧（帧头、载荷、可选描述符） |
| `ListenerSession`、`AcceptedConnection` | 接受循环（上游 `server_accept`）与逐个移交给角色的已接受连接 |
| `create_listener`、`SocketAccess`、`SOCKET_PATH_CAPACITY` | 上游 `server_create_socket` 的 socket 部分 |

## 测试

```sh
just test-lib          # 含 -p soma-tmux-transport
```

接口契约与示例见 [rustdoc](src/lib.rs)；拆分理由见[设计](../../docs/transport-extraction-design.md)，文件布局与维护约束见 [AGENTS.md](AGENTS.md)。
