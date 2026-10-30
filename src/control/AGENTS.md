# control 公开 control mode

## 概览

tmux control mode（`-C`/`-CC`）的公开文本协议：命令行读入、回复分帧、pane 输出与异步通知。与
`crates/soma-tmux-transport/` 的私有 imsg 无关，这里的输出格式本身就是兼容性契约。

## 文件地图

| 关注点 | 位置 |
| --- | --- |
| 模块装配、对外门面导出与 `CONTROL_MAXIMUM_REPLY_BUFFER` | `mod.rs` |
| control 层夹具 `ControlFixture`（events 夹具 + `ControlStore`，`borrow()` 只经 `ControlBorrow::new` 装配；client 只登记记录，不登记 ui view）、`install_queued` 与 `reply_lines`（根上的 `queued_client`/`replies` 在 `app::test_support::control`，转调这两步），以及上层测试够到 control 非 `pub` 项的分组转调：`control_store`、`control_state`，`transport` 下的同名镜像句柄 `ControlEndpoint` 与镜像枚举 `ControlLifecycle`。单元测试在 soma-control 自己的 lib 测试目标里运行 | `test_support.rs`（`cfg(any(test, feature = "test-support"))`） |
| `ControlBorrow<'a>`：control 生产代码的唯一借用包（字段私有：一份 `EventsBorrow` 加 `ControlStore`；`monitors()`、`formats()`、`clients()`、`mux()`、`pins()` 投影），由 `CoreState::control_borrow()` 与 `ServerBorrow::control()` 经 `ControlBorrow::new` 装配；control 不依赖 app（transport 的 I/O 收 `runtime::IoContext`） | `control_borrow.rs` |
| `ControlClients` 领域视图（持 `ControlBorrow`）、通知资格与扇出（sink `control_notification(ControlBorrow, &Notification)`，由 `src/server/event_dispatch.rs` 在 `SinkKind::Control` 项上调用）、deferred output/EOF dispatch、保留 client payload census；事件路由与 pinned payload 的 ID/名称读取规则；同文件的 `ControlCtx`（定义与完整实现）、`ControlNotification`（通知字节编码及 golden tests；私有 `write_named`）、双 ID 解析阶段 `notify_window_pane_changed` / `notify_session_window_changed`、`ControlPaneOutput`（pane cursor、off/pause/continue 与背压读取判断，`PaneReadState`）、`ControlSubscriptions`（`%subscribe` 增删）与 `WindowScope` | `control_clients.rs` |
| monitor change 到订阅输出的映射 `control_sub_change`：显式短借 `MuxState`/`ClientState`，释放后经 `ControlReplies` 保持 guard 延迟与原始字节 | `control_subscriptions.rs` |
| `ControlState`：每 client 状态、pane/window/block 注册与所有权、回复写入/输出刷新与 age 流控规则；同文件的 `ControlBlock`、`ControlBlockKind`、`ControlPane`、`ControlRegistry`（按 id 排序的 client 自有对象）、`ControlWindowSize`、`ControlReplyBuffer`、`DeferredLines`、`ControlTransportState`、`AgedOutput` | `control_state.rs` |
| `ControlStore`：按 `ClientKey` 的 `ControlState` 伴随仓库（根持有，字段声明在 client 仓库之前，shutdown 整仓析构）：transport start 时 `install`，关闭屏障与 deferred free（`release_owner` 之前，C `server_client_lost` 先 `control_stop` 后移除 peer）时 `take`；`state[_mut]` 一次只借一个操作。`pause_age` 是 client 设置，在 `Client` | `control_store.rs` |
| `ControlReplies`、`ControlLine`：回复预算、guard 与延迟通知 | `control_replies.rs` |
| `ControlGuard` | `control_guard.rs` |
| `ControlOutputQueue`：pending 调度与 `CONTROL_IGNORE_FLAGS`；私有 admission、live-pane/block snapshot、missing-pane discard、barrier commit 与 trailing-message flush 阶段 | `control_output_queue.rs` |
| `OutputMessage`：`%output`/`%extended-output` 编码 | `output_message.rs` |
| `ControlTransport`：生命周期、endpoint 事件、打开/关闭；私有 `admit_endpoints`、`close_endpoints`；LF 分行的 pull 步骤 `next_control_line`（CR/NUL、空行退出与 inline probe）、`ControlEndpointOutcome` readiness 与 parse-error 输出（`control_lifecycle_dispatch`、`control_endpoint_event`）；命令准入在 `command`，由 app driver 在原点串接 | `transport/control_transport.rs` |
| `ControlLifecycle`：仅由 transport 推进的生命周期状态 | `transport/control_transport_state.rs` |
| `control_wait_exit`：退出等待的缓冲行扫描 | `transport/control_wait_exit.rs` |
| `ControlOutput`、`ImmediateControlOutput`、`ControlEndpoint`：描述符分类、即时输出失败封装与共享 endpoint 所有权 | `transport/control_output.rs`、`transport/control_endpoint.rs` |
| transport 模块装配 | `transport/mod.rs` |

描述符 I/O 经 `crates/soma-runtime/src/native_endpoint/`；上游对照 `control.c`、`control-notify.c` 与
`regress/control-client-sanity.sh`。

## 局部约束

- guard block 打开期间产生的通知进入 `DeferredLines`，按产生顺序在 `%end`/`%error`
  之后输出；不得插进 guard 内部，也不得重排。
- pane 数据是原始字节：`%output` 只对 0x20 以下的控制字节和 `\` 做八进制转义，其余字节（含 0x7f 与非
  UTF-8）原样透传；不要改成 UTF-8 校验或替换。
- guard 行字段（时间、命令号、flags）按基线格式逐字输出；改动分帧时补充或更新 `control_replies.rs`
  中的逐字节与顺序断言测试。
- 背压以 block 队列与 `pause_age` 计算，`%pause` 的触发与跳过语义跟随固定 C
  版；不要用丢弃数据来替代暂停。
