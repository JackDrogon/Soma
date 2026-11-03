# soma-server

server 级应用服务：把 mux、client、ui、events、control 的数据步骤按上游顺序编排成用例，执行通知、重画与资源释放。
进程角色与主循环在 `soma-app/src/role/server.rs`，命令 handler 在 `soma-command`。

## 文件布局

文件按用例命名，大多对应上游一个或一组函数。

| 位置 | 内容 |
| ---- | ---- |
| `server_borrow.rs`、`server_io.rs` | server 生产代码的唯一借用包 `ServerBorrow`；`ServerIo` 借入根上的 job registry 与回合请求，以 `with_jobs` 限定 registry 借用范围 |
| `server_state.rs`、`server_actions.rs` | server 状态（含定时器表与等 pane 退出的两张表）；刷新、锁定、teardown、shutdown 与维护动作 |
| `server_timer.rs` | server 的定时器（整点 tidy、重画、每个 pane 的 resize），在 server 自己的表里 |
| `server_sessions.rs`、`server_children.rs`、`server_socket.rs`、`acl/` | registry 查询视图；socket 附着与权限；ACL |
| `session_*.rs` | session 的创建与回收、window link 与选择、group、锁定计时 |
| `window_*.rs` | window 生命周期、尺寸策略、zoom、改名、菜单 |
| `pane_*.rs` | pane 的创建、选择、焦点、mode 进出、prompt、wait、editor、输入解析、endpoint 回调与呈现查询 |
| `pane_wait.rs`、`pane_editor.rs`、`editor_file.rs` | pane 退出等待源表 `PaneWaits`（持完成发送端与 item 上下文）与编辑器文件表 `PaneEditors`、退出码换算、`awaits_exit_status`；编辑器临时文件 |
| `layout_fix.rs`、`custom_layout.rs` | 布局修复与 layout 函数用例；自定义布局的应用 |
| `client_*.rs` | client 的创建与释放、每 turn 维护、loss、session attachment、请求、终端、viewport、flags、外观、输出 |
| `client_loss.rs` | client 断开时按原次序释放等待源；初始 client 的配置等待通过发送完成信号解除，不直接推进命令队列 |
| `tty_lifecycle.rs`、`terminal_input.rs`、`terminal_viewport.rs` | 终端资源生命周期；终端输入；viewport |
| `event_dispatch.rs`、`hook_invocations.rs`、`monitor_reports.rs` | 通知派发 `fire`（唯一入口）；hook 触发的插入；monitor report 交付 |
| `wait_events.rs`、`wait_release.rs` | wait-for 事件 sink 的执行；waiter 的释放与 flush |
| `mux_effects.rs`、`input_effects.rs` | mux 与 emulator 效果缓冲的执行器 |
| `alerts.rs`、`queue_reports.rs`、`buffer.rs`、`option_changes.rs` | 告警投递；队列错误输出；buffer 用例；选项变更传播 |
| `job_launch.rs` | job 请求 `JobSpec`，以及启动前解析的环境、`default-shell`（无效时回退 `/bin/sh`）与 home |

## 设计约束

- server 不命名 `CoreState`：视图与用例只持 `ServerBorrow` 或它的子包，也不在旁边另存它已含的子包。
- 下层只做数据步骤，server 在原效果点按上游顺序执行通知、重画与释放；registry 借用内不做 I/O、通知或重画。
- 生命周期的释放次序（模型、process、屏幕、UI 记录、hook 监视租约）是角色契约，改动前先看对应用例里的现有顺序。
  pane 的等待与编辑器条目在销毁时完成或放弃，存储回收时与 process 记录同点清掉。
- 等 pane 退出的工作由 server 持有并判断：mux 的销毁规则只收 `awaits_exit_status` 给出的事实，退出码用 `soma-child` 的
  `WaitStatus` 解码。
- 所有通知经 `event_dispatch::fire` 派发，一次执行一个 sink。
- 标记目标的存储与存活规则只在 mux，server 直接调用，不保留转发包装。
