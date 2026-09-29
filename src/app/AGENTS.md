# app 角色层

## 概览

client/server 角色的生命周期与单线程调度：入口 `tmux.rs::main` 选角色，`driver.rs` 驱动每个角色的 turn 循环。

## 文件地图

| 关注点 | 位置 |
| --- | --- |
| 进程入口、角色选择、杂项 helper（如 `setblocking`） | `tmux.rs` |
| 角色 driver：`run_role`、`RoleDriver`、各 `dispatch_*_turn`、`IoContext`、continuation | `driver.rs` |
| 角色共享状态：`CoreState`/`CoreHandle`、`DeferredFree`、format 启动请求、deadline 注册 | `core.rs` |
| 原生双向 endpoint（pane PTY、pipe-pane socketpair、control client 描述符） | `endpoint.rs` |
| client 角色：连接、identify、终端 raw 模式与退出恢复 | `client.rs` |
| server 角色：监听、主循环、关闭 | `server.rs`、`server_fn.rs`、`server_acl.rs` |
| client facade：导入、`with_client_registry!`、尚未拆出的生命周期/按键/鼠标/turn | `server_client/mod.rs` |
| client 值类型、wire flags 与共享常量 | `server_client/types.rs` |
| client 附着计数、session 切换、suspend/detach/exec | `server_client/attachment.rs` |
| key table 选择与活动时间 | `server_client/key_table.rs` |
| bracket/assume paste 状态 | `server_client/paste.rs` |
| overlay 开关、绘制与 screen 访问 | `server_client/overlay.rs` |
| overlay 可见区间几何（临时，后续归位 `VisibleRanges`） | `server_client/clipping.rs` |
| client 通知 payload（临时，后续归位 `events/payload.rs`） | `server_client/notifications.rs` |
| 标题、路径、进度条与 theme 颜色 | `server_client/appearance.rs` |
| client flags 文本与 cwd | `server_client/flags.rs` |
| client 文本输出 | `server_client/output.rs` |
| identify payload 解码与 `CommandMessageHeader`（临时，后续归位 `ipc/messages.rs`） | `server_client/protocol.rs` |
| client 文件读写与其 driver 事件 | `file.rs`、`file_driver.rs` |
| paste buffer、日志 | `paste.rs`、`log.rs` |

## 局部约束

- 区分两类 I/O：endpoint（`endpoint.rs`）与 peer socket（`ipc/transport.rs::PeerLink`）都**融合进角色 core**，没有 task 持有它们；waker 只携带身份并入队（`EndpointReadyQueue`），由 core 在 turn 中服务。只有 listener 等少数 transport 是经 `try_spawn_io_task` 受监管的 task，结果通过 channel（如 `AcceptedInput`）回到 core。不要把融合资源改成独立 task，也不要反过来。
- 每类 dispatch 都有配额（`*_DISPATCH_QUANTUM`），保证单个来源不饿死其他来源；新增事件源要走同样的有界 turn。
- endpoint 读入的是原始字节，直接追加到 owner 消费的 `ingress`；不在这里解码 UTF-8 或裁剪内容。描述符以 `OwnedFd`/`Descriptor` 持有，owner 保留 endpoint 句柄直到关闭完成。
- 对象延迟释放走 `DeferredFree` 队列，在 turn 边界统一处理；不要在回调中途直接销毁 client/session/winlink。
