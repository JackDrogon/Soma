# connection：每个 client 连接的入站协议分发

## 概览

server 侧每个 client 连接收到的 tmux 私有协议帧在这里分发（crate `soma-connection`，对应 C `server-client.c` 的
`server_client_dispatch`、`server_client_dispatch_identify`、`server_client_dispatch_command`、`server_client_dispatch_shell`）。
设计见 [`docs/client-server-protocol-design.md`](../../docs/client-server-protocol-design.md)。它是协议端点：可以依赖
`soma-tmux-ipc` 与 `soma-tmux-transport`；它在 command 之上，所以收到命令、首个 client 的配置启动和文件数据都当场调用，不再回传 driver。

## 文件地图

| 关注点 | 位置 |
| --- | --- |
| 入口 `dispatch(command, key, frame, peers, io)`：DEAD 忽略、`None` 即连接丢失、未知类型号忽略；唯一的 `match` 按调用分组（identify、client 发起的调用及其应答、client 通知、server 调用的应答），每个分支“解码载荷 → 调一个操作”；协议错误先记 invalid-frame 诊断再 `kill_peer`；`MSG_COMMAND` 先查 EXIT 再解码 | `dispatch.rs` |
| identify 帧：已 identify 即协议错误；字段解码后调 `client::ClientIdentify` 的操作；`IDENTIFY_DONE` 的收尾顺序（提交身份 → control 启动或终端安装 → resize → TERMINAL 与关 identify stdout → client-created → paste 过期 → 首个 client 启动配置） | `identify.rs` |

## 局部约束

- 每帧在本帧内同步处理完，不排队、不插入事件循环轮次。
- 底层（client、server、command）只收已解码的值；新增入站消息只在这里加分支，不把 `MessageType` 带进底层。
- `&mut Peers` 只作显式参数，由 driver 拆借传入（`crates/soma-tmux-transport/AGENTS.md`）。
