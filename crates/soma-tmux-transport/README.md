# soma-tmux-transport

tmux 私有 client/server 协议的传输：跨多次读的 imsg 分帧、`SCM_RIGHTS` 描述符传递、角色的 peer 表与发送能力、监听 socket 的创建
与接纳。消息类型号、帧头布局与各载荷布局在 [`soma-tmux-ipc`](../soma-tmux-ipc/README.md)；一帧是什么意思、交给谁，由持有该 peer 的
端点决定（client 角色或 server 侧的 client）。拆出理由与决定见 [`docs/transport-extraction-design.md`](../../docs/transport-extraction-design.md)。

## 依赖

只依赖 [`soma-runtime`](../soma-runtime/README.md)（资源表、融合 endpoint 的就绪队列、witness）、`soma-tmux-ipc` 与外部库
`log`、`rustix`、`tokio`；不依赖任何上下文 crate。debug 日志走 `log` facade，platform 的 logger 把它写进同一个日志文件；
需要退出进程的失败（如 `add_peer_fd` 的 `AddPeerError`）返回给调用方，由调用方照原文案 `fatal!`。

## 公开接口

| 项 | 作用 |
|---|---|
| `Peers`、`Peer`、`PeerId`、`PeerWrite`、`AddPeerError` | 角色的 peer 表（上游 `struct tmuxproc` 的 peer 列表）：加入、读帧、写出、kill、half-close、退役，版本检查 |
| `PeerSender` | 可克隆的发送能力：只收 `soma_tmux_ipc::Outgoing`，线上字节只能经消息目录产生 |
| `PeerMessage`、`PeerRead` | 收到的一帧（帧头、载荷、可选描述符）与一次读的结果 |
| `AcceptedConnection`、`AcceptedInput*`、`run_listener` | 接纳与 listener 到角色的移交 |
| `create_listener`、`SocketAccess`、`SOCKET_PATH_CAPACITY` | 上游 `server_create_socket` 的 socket 部分 |

## 谁可以依赖它

只有 tmux 协议的两端：client、server、connection、app（`tests/source/check.py` 的 `TRANSPORT_USERS`）；`just ipc-boundary` 守住
其余代码不出现这些类型。

## 测试

```sh
just test-lib          # 含 -p soma-tmux-transport
just resource-probe    # probe cfg 下的计数测试（含本 crate）
```

本 crate 的单元测试在它自己的 libtest 二进制里；需要真实角色 driver 的 peer 测试在 `src/app/driver.rs`。别的 crate 的测试经
`test-support` feature 的 `test_support`（`closed_sender`、`received_message`、`send_raw`）。
