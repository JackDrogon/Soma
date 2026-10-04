# app 角色层

## 概览

client/server 角色的生命周期与单线程调度：入口 `tmux.rs::main` 选角色，`driver.rs` 驱动每个角色的 turn 循环。

## 文件地图

| 关注点 | 位置 |
| --- | --- |
| 进程入口、角色选择、杂项 helper（如 `set_blocking`） | `tmux.rs` |
| 角色 driver：`run_role`、`RoleDriver`、各 `dispatch_*_turn`、owner endpoint 路由、延迟释放与 `IoContext` | `driver.rs` |
| 角色共享状态：`CoreState`/`CoreHandle`、`DeferredFree`、home 字节缓存、format 启动请求、deadline 注册 | `core.rs` |
| 原生双向 endpoint（pane PTY、pipe-pane socketpair、control client 描述符） | `endpoint.rs` |
| client 角色：`ServerStartMode` 连接与 `ServerLock` 启动锁、identify、`ClientRole` exit message 分派、终端 raw 模式与退出恢复 | `client.rs` |
| server 角色：监听、主循环、关闭与显式根访问 | `server.rs` |
| server ACL 编排视图 `ServerAcl`、principal 与权限表 | `server_acl.rs` |
| server 刷新、锁定、session teardown、tidy/shutdown、window/pane resize 与 buffer 维护、可选 client 输出、消息日志与 marked pane 视图 `ServerActions` | `server_actions.rs` |
| registry 的 server session 查询视图 `ServerSessions` | `server_sessions.rs` |
| registry 的 child-pid pane 选择视图 `ServerChildren` | `server_children.rs` |
| listener 创建、socket 附着状态与权限更新视图 `ServerSocket` | `server_socket.rs` |
| 选项变更、缓存失效与 client 重绘传播视图 `OptionChanges` | `option_changes.rs` |
| client facade：模块声明与兼容重导出 | `server_client/mod.rs` |
| `Client` 状态、完整 inherent impl、共享导入与测试 fixture；根上的 `ClientView`（exec、overlay、默认 key table、command error、drag handler、terminal reset、loss/exit 与 deferred free、retain/release） | `server_client/client.rs` |
| client 值类型、wire flags 与共享常量 | `server_client/types.rs` |
| client 创建与 peer 注册顺序；创建/打开/引用生命周期 pin | `server_client/lifecycle.rs` |
| 按键更新、key table dispatch 与 menu/prompt 路由 | `server_client/keys.rs` |
| 鼠标事件分类与 pane/scrollbar 命中测试 | `server_client/mouse.rs` |
| 角色 turn、TTY/deadline dispatch | `server_client/turn.rs` |
| client deadline dispatch 与 pane resize/buffer 维护 pin | `server_client/pane_maintenance.rs` |
| 私有字段的 `ResetState`：capture/commit 快照与 terminal cursor/mode 状态同步 | `server_client/terminal_state.rs` |
| client redraw 判定与绘制调度 | `server_client/redraw.rs` |
| peer message 总分派、command 与 identify 分派 | `server_client/messages.rs`、`server_client/commands.rs`、`server_client/identify.rs` |
| `ClientKeys`：key table 引用、活动时间、最近 binding 与 dead-pane 按键策略 | `server_client/client_keys.rs` |
| `ClientPaste`：bracket/assume paste 状态与超时 | `server_client/client_paste.rs` |
| client 通知 payload（临时，后续归位 `events/payload.rs`） | `server_client/notifications.rs` |
| 标题、路径、进度条与 theme 颜色 | `server_client/appearance.rs` |
| client flags 文本与 cwd | `server_client/flags.rs` |
| identify payload 与 command argv 的 typed 编解码 | `../ipc/messages.rs` |
| client 文件 facade 与外部调用迁移 shim | `file.rs` |
| `ClientFile` 与文件协议、回调、传输顺序 | `file/client_file.rs` |
| `ClientFiles` 领域视图：短借用、I/O 状态移交、取消、输出与 census | `file/client_files.rs` |
| 文件 driver 事件与 `FileTransport` | `file_driver.rs` |
| paste buffer、日志 | `paste.rs`、`log.rs` |

## 局部约束

- 区分两类 I/O：endpoint（`endpoint.rs`）与 peer socket（`ipc/transport.rs::PeerLink`）都**融合进角色 core**，没有 task 持有它们；waker 只携带身份并入队（`EndpointReadyQueue`），由 core 在 turn 中服务。只有 listener 等少数 transport 是经 `try_spawn_io_task` 受监管的 task，结果通过 channel（如 `AcceptedInput`）回到 core。不要把融合资源改成独立 task，也不要反过来。
- 每类 dispatch 都有配额（`*_DISPATCH_QUANTUM`），保证单个来源不饿死其他来源；新增事件源要走同样的有界 turn。
- endpoint 读入的是原始字节，直接追加到 owner 消费的 `ingress`；不在这里解码 UTF-8 或裁剪内容。描述符以 `OwnedFd`/`Descriptor` 持有，owner 保留 endpoint 句柄直到关闭完成。
- 对象延迟释放走 `DeferredFree` 队列，在 turn 边界统一处理；不要在回调中途直接销毁 client/session/winlink。
