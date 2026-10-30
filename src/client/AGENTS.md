# client 会话层

## 概览

server 侧 `Client` 的连接、identify、输入与文件传输。client **进程角色**在
`src/app/role/client/`，与这里的会话实体不同。

## 文件地图

| 关注点 | 位置 |
| --- | --- |
| 模块装配与 re-export | `mod.rs` |
| client 生产代码的唯一借用包 `ClientBorrow<'a>`（Copy；字段私有：一份 `MuxBorrow` 加 client 仓库、file owners、`QueueStore`、key bindings、字符表、`ConfigState`、`TtyState`、`TurnClock`、`platform::account::HomeDirectory`、`RootId`；`pins()`、`options()` 由 client 仓库与 `mux()` 现建），只在 `CoreState::client_borrow()` 经 `ClientBorrowInit` 装配；`ClientView` 与 client 自由函数收它，`output()`/`admission()` 由包内字段组装 `ClientOutput`/`QueueAdmission`。client 不依赖 control/events | `client_borrow.rs` |
| `Client` 聚合根：组合 `PeerIdentity`、`pause_age`（`refresh-client -f pause-after` 设置；control 协议状态在 `control::ControlStore`）、`ClientTerminal`（`src/tty/client_terminal.rs`）、`Input` 与 environ/path/cwd/flags/session 等根字段，以及下层要读的唯一值：status 行区间表（`status_entries`/`status_range`，ui 绘制时与 status 一起取出放回）、theme、theme colours、redraw 计费、format 循环 deadline 序号；表现状态 `ClientViewState` 不在 client，在 ui 伴随仓库（client 生产代码不 `use crate::ui`）；同名 `pub(crate)` 委托访问器、跨组件编排（输出 split-borrow、identify、loss/exit 与 deferred free）、直接 drop 时保序的根 `Drop`；`PeerIdentity`（名字、peer sender、凭证与 identify 身份、终端 fd 别名、exit deadline 序号、待发的 `ExitReply`、teardown latch）与 identified stdin/stdout `IdentifiedDescriptors`；单 client 终端输出的具体借用束 `ClientOutput`（client 仓库、`TtyState`、`DeadlineState`、全局选项视图，经 `ClientBorrow::output()` 装配）：`send` 收非绘制命令，`send_drawing` 把 target redraw 行段交回调用方在下一个 client 之前执行 | `client.rs` |
| 待发的退出应答 `ExitReply`（`Exit { status, message }`、`Shutdown`、`Detach { mode, session }`，C 的 `exit_type` 加 `retval`/`exit_message`/`exit_session`；只在 `server::client_loop::check_exit` 编码；detach/shutdown 之后的 status/message 写入被忽略，C 永远不发）与 `DetachMode`（`ClientFlags`、`ClientTheme` 类型在 `src/kernel/{client_flags,theme}.rs`，flags 值仍是 `Client` 的唯一位集） | `exit_reply.rs` |
| models + clients 联合借用的唯一规则 `ClientState::with_registry_and_clients[_mut]`（先 models 后 clients，释放反序；根与 `FormatBorrow` 委托） | `client_state.rs` |
| 命令队列准入 `QueueAdmission`（`ClientState` + `QueueStore` 具体段，由 `ClientBorrow::admission()` 装配；“item 是否 current”的组合规则 `is_current`，command 与 events 委托）：append/insert_after 为每项取 `ClientPin` 再交 store，insert 用锚点 item 的 client；`cmdq_name`（上游 `cmdq_append`、`cmdq_insert_after`、`cmdq_name`） | `queue_admission.rs` |
| client keep-alive pin 的签发与释放规则 `ClientPins<'a>`（`ClientState` + runtime `DeferredFrees` + `PendingWork` 的 Copy 借用束；control 关闭尾部的 `release_closed_control` 先断言 client 侧已拆完（flags、teardown、identified FD）再释放 owner pin，“control 状态已取走”由 control 对自己的 `ControlStore` 断言）：`retain` 交出 `ClientPin`，`release` 记 unref 日志、unpin，最后一个 pin 才入 `DeferredFree::Client`；ui 的 `ModeBorrow` 与 `ClientView` 共用这一份规则 | `client_pins.rs` |
| `ClientView`（持 `ClientBorrow`：exec、默认 key table、command error 直接经 `QueueAdmission` 入队、retain/release 与 `release_pin`，释放委托 `ClientPins`；flags 提交数据步骤 `commit_flags`（返回 `MSG_FLAGS` 位与 `CONTROL_NO_OUTPUT` 是否改变，编排在 `src/server/client_flags.rs`）；loss 无 barrier 时的 `release_loss_owner`（barrier 由 server 查 `ControlStore`）；terminal reset（C `server_client_reset_state`）在 `src/server/client_terminal.rs::reset_state`，deferred free 在 `src/server/client_lifecycle.rs`，exit 检查 `check_exit` 在 `src/server/client_loop.rs`）；事件目标规则 `notification_target`（payload 构造与派发归 server 的 `client_notification`）、`server_client_get_cwd` | `client_view.rs` |
| attachment 历史、当前 session 与 FOCUSED 的自有数据提交 `Client::commit_attachment` 留 client；focus/resize/alerts/通知/redraw 与 socket 编排、latest client 的更新与丢失替换归 server | `client.rs`；`src/server/client_session.rs` |
| `Input`：key table 引用、活动时间、click/repeat/pan 状态与 pending input requests；私有 `ClientPaste`：bracket/assume paste 状态与超时（时钟由根采样后以 `now: i64` 传入） | `input.rs` |
| `ClientKeys`：key table 引用、活动时间与最近 binding 数据 | `client_keys.rs` |
| 终端输入到 `kernel::key_event::KeyEvent` 的 `from_terminal` 转换与 `KEYC_*` 常量；`client::KeyEvent` 保留为同一类型的重导出 | `key_event.rs`；`mod.rs` |
| 按键交互控制器：key table dispatch、menu/prompt/dead-pane 路由与鼠标分类；app 在原输入/deadline 点转交，不由 client 向上调用 | `src/command/interaction/key_dispatch.rs` |
| drag action 短借快照与六分支执行归 command；TTY 保留 drag 状态与 action 值，client 不反调控制器 | `src/command/interaction/drag.rs` |
| client 存储创建与 peer 注册顺序；创建/打开/引用生命周期 pin（表现伴随的注册与 deferred free 配对在 `src/server/client_lifecycle.rs`） | `lifecycle.rs` |
| 每 turn 维护循环、redraw 调度、repeat/exit deadline 与 client loss 编排已在 server（`src/server/{client_loop,client_loss}.rs`）；client 只提供数据步骤（loss 的字段清理、无 barrier 时的 owner 释放等；barrier 判定读 `ControlStore`，在 server） | `src/server/client_loop.rs`、`src/server/client_loss.rs` |
| TTY 事件分派 `ClientTtyEvents`：按稳定 client 身份，key/output 分派前结束借用 | `client_tty_events.rs` |
| identify 字段的提交操作 `ClientIdentify`（每个字段一个方法，收已解码的值；`finish` 提交身份并返回 `IdentifiedClient`：Control，或带 stdin 的 Terminal）；终端安装 `install_identified_terminal`（成功交回 `#[must_use]` 凭证 `InstalledTerminal`，由 connection 在 resize 后 `finish`：设 TERMINAL、关 identify stdout；初始化失败的 quiesce/forget/关 stdout 留在这里）；client-created 之后的 `finish_identified_client`（paste 过期，返回本 client 是否启动配置）；resize redraw / wakeup 的 client 状态步骤。协议解码与入站分发在 `src/connection/`，client 不按消息类型分支 | `client_messages.rs`；`src/connection/` |
| 标题、theme 的纯状态步骤 `ClientAppearance`（只借 `ClientState`：标题比较/提交、theme 提交与比较、terminal palette 提交）；要展开 format 的编排在 `src/server/client_appearance.rs`；事件 target 的唯一规则 `ClientView::notification_target` | `client_appearance.rs`、`client_view.rs` |
| `ClientRegistry`：client 的 pinned owner 存储、accept 顺序 `client_order`，持有某个 peer 的 client `client_with_peer`（driver 按它路由帧、判 client 丢失），以及经显式 `&ModelRegistry` 的 session/current window/pane 关系查询（`CoreState.clients`，经 `ClientBorrow::{with_clients[_mut], with_registry_and_clients[_mut]}` 借用） | `client_registry.rs` |
| 具体 stores 上的 client 目标查询 `ClientTargets`（`client_target`、`inside_pane`、`current_client`、`best_client`），不持有根或对象 pin | `client_targets.rs` |
| 已 attach client 的纯排序快照 `client_ranks`：尺寸、创建/活动时间与原始字节名字 | `sort.rs` |
| client 层夹具 `ClientFixture`（mux 夹具加 client bundle 的全部存储；`split` 借出只出站的 I/O 半 `ClientIoFixture`，与 `RoleDriver` 的帧对照测试在 `src/app/test_support.rs`）、只登记 client 记录的 `insert_client`，以及上层测试够到 `pub(crate)` 项的分组转调（定义处的 `test_hooks`）；根上的注册夹具（view、server 建 session、identify 分派）在 `app::test_support::clients`。单元测试在 soma-client 自己的 lib 测试目标里运行 | `test_support.rs`（`cfg(any(test, feature = "test-support"))`） |
| client 通知 payload | `src/events/payload/notification.rs` |
| 协议载荷（identify、command、lifecycle、文件消息）的编解码 | `crates/soma-tmux-ipc/src/message/` |
| `ClientFile`、`ClientFileState`、交付事件值 `ClientFileEvent` 与续接槽 `FileContinuation { None, Idle, InFlight }`（记录不存闭包、不点名根：创建时按调用方有无业务续接设 None/Idle，交付期间 InFlight 即重入防护；业务状态在 `src/command/file_operations.rs`） | `file/client_file.rs` |
| `ClientFileRegistry`、`FileScope`：文件传输 owner 存储与 scoped stream 索引（由 `ClientFileOwners` 持有，经其唯一短借用 `with_registry` 读取） | `file/client_file_registry.rs` |
| `ClientFiles` 视图（持 `ClientBorrow`，包内 `files: &ClientFileOwners`）：短借用、I/O 状态移交、取消、输出与 census；`read`/`write` 收 `continuation: bool`，返回 `FileAdmission { Refused, Admitted { file, cancellable } }`（shutdown 时 Refused 不建记录）；两段交付 `begin_read`/`finish_read`（`FileData`，按 consumed 归还余量）、`begin_completion`/`finish_completion`（`FileCompletion`；先标 Delivered，finish 时 remove → 释放 client pin → drop）、`begin_write_progress`/`finish_write_progress`，编排在 command | `file/client_files.rs` |
| 文件 I/O 状态 `ClientFileIo` | `file/client_file_io.rs` |
| `FileTransport`、文件打开/读写/关闭与 shutdown 流程（`file_write_open`、`file_read_open`、`file_shutdown_begin`；`file_read_data` 只追加并返回待交付的 key，由 `src/connection/` 在同一帧交 command 的 `deliver_data`）；I/O 收 `runtime::IoContext` 加 file 事件 sender，pollable 文件 task 的准入 `spawn_file_task` | `file/file_operations.rs` |
| 文件 driver 事件 `FileDriverEvent` 与事件/输出 channel | `file/file_transport.rs` |
| 文件传输的标准流 fd 常量与缓冲 append/drain；stream 编号 `FileStream`（含 errno 规则 `error_number`）；载荷布局在 `soma_tmux_ipc::message` | `file/file_protocol.rs`、`file/file_stream.rs` |

## 局部约束

- client/session/winlink 延迟释放走 `DeferredFree` 队列，在 turn 边界处理，不在回调中途直接销毁。
- 文件协议保留 stream scope、errno、raw path 与完成顺序；回调和 I/O 在文件/registry 借用结束后执行。
- 单元测试留在各自源码文件末尾的 `mod tests`；共享 fixture 只在现有 `test_support` 模块。
