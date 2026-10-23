# app 角色层

## 概览

client/server 角色的生命周期与单线程调度：入口 `main.rs::main` 选角色，`driver.rs` 驱动每个角色的
turn 循环。

## 文件地图

| 关注点                                                                                                                       | 位置             |
| ---------------------------------------------------------------------------------------------------------------------------- | ---------------- |
| 模块装配与 re-export（`CoreHandle`、`CoreOwner`）                                                                            | `mod.rs`         |
| 进程入口、角色选择与入口 helper（`set_blocking`、`find_cwd`、`get_timer`）                                                   | `main.rs`        |
| 角色 driver（client loss、redraw/repeat/exit deadline 与 server role 的维护点直接路由到 `server::{client_loss,client_loop}`，click deadline 交 command，session lock deadline 交 `server::session_lock`）：`run_role`、`RoleDriver`、`IoState`、`*_DISPATCH_QUANTUM`、各 `dispatch_*_turn`、owner endpoint 路由与延迟释放；`IoState` 拥有 I/O 设施，`IoState::context()`/`RoleDriver::io_context()` 装配 `server::ServerIo`（内嵌 `process::ProcessIo` 与 `runtime::IoContext`，均不含根；accepted input 不进块，`role/server.rs` 直接从 `IoState` 借）；peer 的 `service_peer`/`read_peer` 逐帧同步调用两角色 dispatcher：client 角色调 `client_dispatch`，server client 帧调 `crate::connection::dispatch`（命令准入、首个 client 的配置启动与文件数据交付都在 connection 内当场完成）；文件完成在 shutdown-ready 后交 `deliver_completion`，transport 写进度交 `deliver_write_progress`；job 事件在原点交 `command::jobs::{event,drive}`，每个 finalization 后立即把 `JobReleased` 交给 `command::jobs::release`；终端任务 `TtyTask`（Active/Restore）由 driver 在原 `drive_tty` 点经 `server::tty_lifecycle` prepare → 任务准入 → commit；终端输入每步独立 `with_terminal_input(prepare)` → command key dispatch → `with_terminal_input(finish)`，read 与 key-expiry 共用 `next_terminal_key`；control endpoint 返回 ReadReady 后，`dispatch_control_endpoint` 逐条 pull 并同步交 `CommandQueues::submit_control_line`，之后才取下一行 | `driver.rs`      |
| 根身份 `CoreHandle`（只命名根，不解析回根）                                                                                  | `core_handle.rs` |
| 根所有者 `CoreOwner`：持有稳定根并在 `Drop` 中有序关闭                                                                       | `core_owner.rs`  |
| 角色共享状态：`CoreState`（持有 runtime 的 `DeferredFrees` 回收队列并委托；`DeferredFree` 值在 `src/kernel/deferred_free.rs`）、HOME 缓存 `platform::account::HomeDirectory`（只持有）、唯一 `runtime::PendingWork`（shutdown fence 与 waker）；按上下文分段的状态 owner（`ProcessState`、`WindowUiState`、`MuxState`、`PaneScreenStore`、`PaneUiState`、`ClientState`、`EventMonitorState`、`ClientFileOwners`、`DeadlineState`、`EmulatorState`、`TtyState`、`EventDispatchState`、`ConfigGlobals`、`RunShellStore`、`WaitState`、`FormatJobStore`、`FormatStartState`（`WaitState` 由 queue 定义），队列存储 `QueueStore`（紧挨 `CommandState` 之前：item 先于组号签发与 if-shell completions 析构），以及队列续接 owner `SourceFiles`、`CopyJobs`、`TreeContinuations`（排在命令状态之后、prompt history 之前）等，各在所属上下文定义；**字段声明顺序即析构顺序**，约束见 `core.rs` 字段注释）及原有 `with_*` 短借用入口、M/C、M/P、M/S 联合借用、注册/回收用的 M/P/S 联合借用；选项门面 `option_views()` 与 `options(owner)` 只装配 `mux::options` | `core.rs`        |
| pane ui 伴随表注册、访问与回收的根集成测试（format 呈现端口由 `ui::pane_ui_state::PaneUiState` 实现，根只在 `format_borrow()` 装配引用；pane mode 事实经 `FormatBorrow::pane_mode_facts` 采样） | `pane_ui.rs`（仅 `cfg(test)`） |
| ui 伴随表的存储访问器 `register_window_ui`/`take_window_ui`、`register_pane_ui`/`take_pane_ui`、`register_client_view`/`take_client_view`（take 交回拥有值，调用方在借用外 drop；配对时点由 `src/server/{window_lifecycle,pane_create,client_lifecycle}.rs` 决定）；client view 的短借用 `with_client_view[_mut]` 与联合借用 `with_client_and_view_mut`（`client_views` 字段紧接 `clients`，直接析构时 view 晚于 client） | `core.rs` |
| mux 数据借用包装配 `mux_borrow()`（唯一装配点）；`with_registry*`、`with_pane_process*` 等短借用入口只在 `MuxBorrow` 上（根不保留同名方法），借用顺序规则不在根复制 | `core.rs` |
| command 借用包装配 `command_borrow()`（唯一装配点，`command::CommandBorrow` 内嵌 `server_borrow()`）；根上不保留下层包方法的别名或裸字段出借——测试与 bench 同样经包访问（队列准入 `client_borrow().admission()`、`Sessions::new(core.mux_borrow())` 等），需要弱根时 `Arc::downgrade(&owner.shared_state())` | `core.rs` |
| server 借用包装配 `server_borrow()`（唯一装配点，`server::ServerBorrow` 内嵌 `ui_borrow()`）；输入与终端输入借用经 `ServerBorrow::{with_input, with_terminal_input}`（栈上 `PanePresentation` 由 server 建）；buffer 用例与可见屏借用束经 `ServerBorrow::{buffer_use_case, visible_screens}`；顺序效果执行和 pane 解析编排归 server | `core.rs`；`src/server/{server_borrow,pane_presentation,input_effects,pane_input}.rs` |
| monitor 借用包装配 `monitor_borrow()`（唯一装配点）；monitor deadline 由 driver 路由到 `server::monitor_reports::handle_deadline` | `core.rs`、`driver.rs` |
| emulator 值由 ui 包装配：`UiBorrow::history_clock`（回合时钟与启动时间）、`UiBorrow::screen_resources`（宽度表、字符表、超链接仓库、`extended_keys` 设置）；根不为下层类型实现 `From`（`port-shape` 的 `root-conversion` 类禁止） | `core.rs` |
| events、control 借用包装配 `events_borrow()`、`control_borrow()`（唯一装配点；两上下文不点名根，`design/context/app.md` §0 第 3 条）；回合时钟 `turn_clock()`（`runtime::TurnClock`，server 角色每回合开头采样）；models + clients 联合借用委托 `ClientState` | `core.rs` |
| ui 借用包装配 `ui_borrow()`；`with_pane_writer_borrow` 委托 `ui::UiBorrow` 的唯一组装（writer、mode、prompt、screen 资源直接经 `UiBorrow::{with_writer, with_mode, prompt, screen_resources}`）（栈上 `ScreenDispatch` 持包、不持根）；client 输出包经 `ClientBorrow::output()` 装配 `client::ClientOutput` | `core.rs`；`src/ui/screen_dispatch.rs` |
| client 角色：`client_main`、identify、`ClientRole` exit message 分派、终端 raw 模式与退出恢复；`ServerStartMode` 与 connect 失败时 root 移交（上游 `client.c`） | `role/client/client_role.rs` |
| fork 继承的启动锁 `ServerLock`、`LockOutcome`                                                                                | `role/client/server_lock.rs` |
| server 角色：监听、主循环、关闭与显式根访问；server 状态与消息在 server，非持有标记及规则在 mux，无标记端口实现 | `role/server.rs`；`src/server/server_state.rs`；`src/mux/{mux_state,marked_target}.rs` |
| 跨上下文测试 helper（`io_state`、子进程运行与日志断言、唯一终端协议 helper `terminal_input_next`）                                                                      | `test_support.rs`（仅 `cfg(test)`） |

## 局部约束

- `clean_name`/`check_name` 在 `src/kernel/name.rs`：多上下文共享 tmux 命名策略，不属于纯文本工具。
- `CoreState` 只装配标记的 mux 状态；UI 与 format 直接访问 mux，不实现标记端口。

- 区分两类 I/O：endpoint（`crates/soma-runtime/src/native_endpoint/`）与 peer
  socket（`tmux_transport/peer_link.rs::PeerLink`）都**融合进角色 core**，没有 task 持有它们；waker
  只携带身份并入队（`EndpointReadyQueue`），由 core 在 turn 中服务。只有 listener 等少数 transport
  是经 `try_spawn_io_task` 受监管的 task，结果通过 channel（如 `AcceptedInput`）回到
  core。不要把融合资源改成独立 task，也不要反过来。
- 每类 dispatch
  都有配额（`*_DISPATCH_QUANTUM`），保证单个来源不饿死其他来源；新增事件源要走同样的有界 turn。
- peer turn 按 read → 每帧 version → 同步 dispatcher → 消息/剩余 FD 释放 → write → bad drained 后 `None`；帧交给持有该 peer sender 的一方
  （`PeerHolder`：`CoreState::installed_client_role` 的 peer 或 `ClientRegistry::client_with_peer`），无人持有即 client 已丢失、删除 peer，每次派发后重查。wire/IO、bad/terminal、outbox 与资源退役步骤由 `tmux_transport::Peers` 拥有；`IoState` 按值持有它（声明在 `resources` 之前），端点函数只经 `RoleDriver::io_context_and_peers` 拆借得到 `&mut Peers` 参数。
- `RoleDriver::process_turn` 保持 outbox → wait → signal → bounded peer → retire → IO → retire → outbox；`run_process` 在原点执行角色 maintenance。`flush_peer` 与 `shutdown_peers` 的等待、错误传播和 owner 通知也归 driver，不新增反向端口；`Peers` 仅提供数据与 IO 步骤。单 peer flush 保留 missing/terminal-with-output 的 `BrokenPipe` 与 process exit 可留输出成功，shutdown half-close 失败只通知 owner。
- endpoint 读入的是原始字节，直接追加到 owner 消费的 `ingress`；不在这里解码 UTF-8
  或裁剪内容。描述符以 `OwnedFd`/`Descriptor` 持有，owner 保留 endpoint 句柄直到关闭完成。
- 对象延迟释放走 `DeferredFree` 队列，在 turn 边界统一处理；不要在回调中途直接销毁
  client/session/winlink。
