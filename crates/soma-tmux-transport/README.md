# soma-tmux-transport

tmux 私有 client/server 协议的传输：跨多次读的 imsg 分帧、`SCM_RIGHTS` 描述符传递、角色的 peer 表与发送能力、监听 socket 的创建
与接纳。消息类型号、帧头布局与各载荷布局在 [`soma-tmux-ipc`](../soma-tmux-ipc/README.md)；一帧是什么意思、交给谁，由持有该 peer 的
端点决定（client 角色或 server 侧的 client）。

## 公开接口

| 项 | 作用 |
|---|---|
| `Peers`、`Peer`、`PeerId`、`PeerWrite`、`AddPeerError` | peer 表、读写步骤与生命周期管理 |
| `PeerSender` | 可克隆的消息发送能力 |
| `PeerMessage`、`PeerRead` | 收到的一帧（帧头、载荷、可选描述符）与一次读的结果 |
| `AcceptedConnection`、`AcceptedInput*`、`run_listener` | 接纳与 listener 到角色的移交 |
| `create_listener`、`SocketAccess`、`SOCKET_PATH_CAPACITY` | 上游 `server_create_socket` 的 socket 部分 |

## 测试

```sh
just test-lib          # 含 -p soma-tmux-transport
```

接口契约与示例见 [rustdoc](src/lib.rs)；拆分理由见[设计](../../docs/transport-extraction-design.md)，文件布局与维护约束见 [AGENTS.md](AGENTS.md)。
