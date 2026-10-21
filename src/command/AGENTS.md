# Command 领域

## 概览

`command/` 包含命令参数适配、命令定义与解析、队列执行，以及按聚合分组的命令 handler；纯语言值归 `src/language/`。它直接与
server、config、control、format、mux、process 和 UI 领域协作；这是模块边界，不是隔离层。command 不依赖 app：生产代码只持
`CommandBorrow`，不点名根。

## 定位

路径相对 `src/command/`；上游文件相对固定基线 `_ref/code/tmux/`。

| 关注点 | 位置 | 上游对应文件 |
| --- | --- | --- |
| 模块装配与 re-export | `mod.rs`、各子目录 `mod.rs` | 无 |
| command 生产代码的唯一借用包 `CommandBorrow<'a>`（Copy；字段私有：一份 `ServerBorrow` 加 command 自有仓库 `run_shells`、`file_operations`、`command_state`、`source_files`、`copy_jobs`、`tree_continuations`；一跳访问器 `ui()`、`mux()`、`clients()`、`formats()`），只在根 `CoreState::command_borrow()` 装配；命名：借用包叫 `command`，与解析后的 `command: &Command` 同处时叫 `command_pack` | `command_borrow.rs` | 无 |
| client 文件操作的业务续接：`FileOperation`（`LoadBuffer`、`SaveBuffer`、`SourceFile`、`PaneInput`，字段为原闭包捕获；测试钩子 `Probe(probe::FileProbe)` 与 `events::probe` 同形，生产不可构造）与按 `ClientFileKey` 的 `FileOperations` 仓库（根字段紧挨 client 文件仓库之前）；`admit`（Refused 时就地执行 Done(INTR)）与三个编排入口 `deliver_data`/`deliver_completion`/`deliver_write_progress`：client begin → 取出 op（运行期间仓库不借用）→ 执行 → Data/WriteProgress 放回、终态在原闭包 drop 点 drop → client finish；业务体 `on_file_*` 留在 `buffer/{load,save}.rs`、`flow/source_file.rs`、`pane/pane_input_request.rs` | `file_operations.rs` | `file.c` 回调（`cmd-load-buffer.c`、`cmd-save-buffer.c`、`cmd-source-file.c`、`window.c` 的各自 cb） |
| client 按键交互控制器：保序的 message/dead-pane/modal/capture/menu/prompt 准入（菜单选中命令行时先入队再关闭菜单）、mouse 分类与命中、prefix/repeat binding 分派及 click deadline；队列执行入口 `server_client_key_callback` | `interaction/key_dispatch.rs` | `server-client.c`（当前固定基线 `95c1c3d7`） |
| window mode 控制器（模型与 VIEW 回调留 `src/ui/mode/`）：`ModeEntry::set_pane` 按 `ModeKind` 选 init 后调 `server::pane_mode::enter`，init 以捕获命令借用包的栈上闭包传入（进入/退出编排、重画与通知在 server）；init/command/key 按 `ModeKind` 选择，回调签名 `fn(CommandBorrow<'_>, &mut ModeCtx, args)`——包来自 command 调用栈，`ModeCtx` 不持根（测试构建以模块替换加 `Fixture`；fixture 直接调 `enter`）；display-panes 的 init zoom 在 `panes.rs`。view mode 的 init/追加在 `src/ui/mode/copy/mode.rs`，`server_client_print` 在 `src/server/client_print.rs` | `interaction/mode/{entry,dispatch}.rs` | `window.c`（`window_pane_set_mode`） |
| copy/view mode 输入：命令表与分派、`window_copy_cmd_*`、`CopyCtx` 编排、参数展开、输出/pipe（copy job 经 `interaction/copy_jobs.rs` 入队）、deadline、拖动入口 | `interaction/mode/copy/` | `window-copy.c` |
| 列表 mode 输入：共享 `TreeInput`（按键、prompt、搜索、命令模板提交 `run_command`、prompt accept 续接）与 zoom；choose-tree、client、buffer 的 init 与 key 输入，choose-tree 的命令/kill/刷新续接、鼠标与 swap 执行（ui 回调只返回 `LinkSwap`），buffer 的 editor 完成 | `interaction/mode/list/{input,prompt,search,zoom}.rs`；`interaction/mode/{tree,client,buffer}.rs` | `mode-tree.c`、`window-tree.c`、`window-client.c`、`window-buffer.c` |
| customize mode：init、key 输入、prompt/editor、option/key/environment 的提交与变更回调 | `interaction/mode/customize/{input,change,editor,options,keys,environment}.rs` | `window-customize.c` |
| display-panes、switch、clock 的 init/key；display-panes 选择命令的实例化（从 ui 状态取出 `queue::PreparedCommand`，借用外展开后放回；期间 mode 已释放则立即释放）与 display 定时器 | `interaction/mode/{panes,switch,clock}.rs` | `window-panes.c`、`window-switch.c`、`window-clock.c` |
| drag 控制器：短借 TTY 读取 action 后直接执行 join/move、floating/tiled resize、split、copy update/release；release 在 end_drag 前，update 在 SyncStart 后，wheel 不结束 drag | `interaction/drag.rs`（`dispatch_installed`、`dispatch`） | `server-client.c`、`window-copy.c`（当前固定基线 `95c1c3d7`） |
| copy-pipe job 的延迟启动：入队前 pin session，启动或取消时显式归还（不随 job 完成） | `interaction/copy_jobs.rs`（`CopyJobs`：`prepare`、`start`、`cancel`；`Continuation::StartCopyJob` 携 `CopyJobKey`） | `window-copy.c`（`window_copy_pipe_buffer`） |
| 真实按键与 `send-keys` 共用的 pane 输入路由：missing mouse → mode 优先 → application 准入/编码 → 非 mouse 同步；`send-keys -X` 仍直接派发 mode command；paste 先过 mode 闸门（mode 中丢弃）再交 mux 准入与同步扇出 | `interaction/pane_input.rs`（`send_key`、`paste`）；mux 提供准入/目标查询，emulator 编码并通过 process 输出 | `window.c`（`window_pane_key`，当前固定基线 `95c1c3d7`） |
| pane 关闭屏障的每轮 pass `dispatch_lifecycle`（driver 每轮两个维护点调用）：window respawn 步骤 → pane storage 快照 → 打开合格 endpoint → 逐 pane 关闭屏障步骤 → 按快照序结算完成项（销毁调 `ServerActions::destroy_pane_after_close`，mux 交回的 respawn/pipe 请求在原点 commit 或 cancel，window FIFO 一次推进一个动作，耗尽时经 `server::window_lifecycle::release_window` 释放生命周期 pin）；逐 pane 数据步骤留 mux | `pane_lifecycle.rs` | `window.c`、`server.c` 的 pane 关闭与 respawn 路径 |
| spawn 行为：`SpawnContext`、`spawn_window`、`spawn_pane`（通知在原点直接派发）；respawn 的 prepare/commit/cancel 与请求 pin 的唯一显式释放 `release_respawn_pins`（先 window 后 session；请求数据与 pin 身份在 `src/mux/spawn/owned_respawn_request.rs`）；editor 打开 `spawn_editor`/`open_editor`（收 ui 续接数据 `EditorContinuation`）与临时文件；editor 业务完成 `deliver_editor`（按变体执行 buffer 替换/customize 提交，之后 drop file） | `spawn/{spawn_context,respawn_request,editor}.rs`；PTY fork 在 `src/process/pane/pane_spawn_data.rs` | `spawn.c` |
| job 事件与生命周期的原点分派：driver 事件进入 `event`/`drive`，按 `JobOwner` 交付 update/complete（run-shell、if-shell、format job），finalization 的释放事实由 `release` 调各 owner 的显式释放步骤 | `jobs.rs`（`event`、`drive`、`release`） | `job.c` 的 update/complete/free callback |
| format job 的启动与输出接线：pending FIFO 原点 `start`（ticket 校验、按需 cwd/home、accept/reject）、`apply_update`/`apply_complete` 写回缓存后 `mark_status` 标记状态栏重绘；缓存状态步骤留在 `src/format/jobs/` | `format_jobs.rs` | `format.c`（`format_job_get`、`format_job_update`、`format_job_complete`） |
| 参数值、flag 存储、参数词、校验、打印与纯模板复制 | `src/language/`，见 [language 地图](../language/AGENTS.md)；数字/百分比解析在 `src/kernel/number.rs` | `arguments.c` |
| 参数的 format 展开自由函数、layout 适配 | `args/args.rs`（`number_and_expand`、`percentage_and_expand`、`CommandLayoutArguments`）；copy-spec 转换在 `interaction/mode/copy/copy_argument_spec.rs` | `arguments.c` |
| 预备命令的行为：准备（`args_make_commands_prepare`/`_now` 产出数据 `queue::PreparedCommand`）、实例化 `commands`（从纯值来源重建 `CommandParseInput`/`FindState`）、`command_name` 与释放 `release_prepared`（取出 pin 交 `client::ClientPins`；if-shell 按 client → else → if；run-shell 在 owner 移除后） | `args/prepared_command_state.rs` | `arguments.c`（`args_make_commands_*`） |
| 命令目录与查找 | `table/registration.rs`（`CMD_TABLE`、`cmd_find`、`cmd_get_alias`）；规格类型与身份归 `src/language/`，注册顺序前 48 项的唯一规格及纯参数规则归 `src/language/catalogue/`，其余 static 暂留 handler；共用 usage 从语言目录重导出 | `cmd.c` |
| 命令执行分派与通用结果类型 | `table/registration.rs`（`command_catalogue!` 将 language 身份绑定到 92 项 `CMD_TABLE` 和穷举 `dispatch`；`CmdExec`、`CmdResult`）；handler 的独立 `CMD_*_EXEC` const 保留私有执行函数，队列经 `table::execution::dispatch` 调用 | `cmd.c`、`cmd-queue.c` |
| 命令名解析后追加到列表 | `src/language/catalogue/registration.rs::append_parsed`（由 `src/parser/` 直接调用）；纯 `Command`、`CmdList`、`ListGroupIssuer` 在 `src/language/` | `cmd.c` |
| 命令模板替换 | `src/platform/command_words.rs`（`template_replace`） | `cmd.c` |
| 文本/配置解析的同步薄驱动 | `parser/{entry,command_parse_input}.rs`；`entry.rs` 的自由函数 `parse`、`parse_config`、`parse_config_file`、`parse_arguments` 与选项默认命令的原点编译 `parse_default` 经 `parser/mod.rs` 导出，同步回答 `NeedFormat`、`NeedAlias`、`EmitDiagnostic` 并写回 flags/line；词法、语法与 DFS 构建归 `src/parser/`，见 [parser 地图](../parser/AGENTS.md) | `cmd-parse.y` |
| 配置用例：startup barrier、一次性加载与完成（`start_cfg`、`load_cfg`、`finish_startup`）；同步编译与入队（`load_cfg_from_buffer`）；cause 的选路、`%config-error` 与 view-mode 输出（`cfg_show_causes`、`cfg_print_causes_by_id`）；数据在 `src/config/config_state.rs` | `configuration/{startup,load,causes}.rs` | `cfg.c` |
| 目标状态、来源选择、查找优先序与错误编排（纯值 `ResolvedTarget`、`FindFlags`、`TargetKind` 在 `src/kernel/target.rs`） | `target/find_state.rs`（`FindState`、`find_target_bytes`、`find_client`） | `cmd-find.c` |
| 目标字节语法、别名与数字规则 | `target/syntax.rs` | `cmd-find.c` |
| 目标查找的 registry 选择 | `target/target_finder.rs`（`TargetFinder`） | `cmd-find.c` |
| 队列执行、延迟完成与移除编排（准入在 `src/client/queue_admission.rs`；移除按 deferred pin → queue pin → 续接取消 → list/state 显式释放，`complete_pending` 的 drain pin 包住 finish → continue → drain → turn；copy-pipe job 的 pin、延迟启动与取消归 `interaction/copy_jobs.rs`）；`submit_control_line` 是 control 行解析、入队与 framed parse-error 续接的唯一准入；binding 准入（`queue_binding` 与其 repeat/read-only 策略 `BindingPolicy`）和按键续接入队（`queue_key`）由按键控制器直接调用；client argv 准入 `submit_incoming`（解析失败经 `ClientView::queue_command_error` 报错并请求退出）由 `src/connection/` 在 `MSG_COMMAND` 帧点调用；默认按键脚本由 `key/bind.rs::key_bindings_init` 直接经 `queue_default_binding`/`queue_defaults_done` 入队 | `queue/queues.rs`（`CommandQueues`、`cmdq_next`）；item 顺序 `ItemOrder` 与 owner 身份 `QueueOwner` 在 `src/queue/`，见 [queue 地图](../queue/AGENTS.md) | `cmd-queue.c` |
| item 句柄：按 id 读写 item 的执行侧视图（目标解析、`FindState` 与 item 的 kernel 目标值在此转换、after hook、control guard） | `queue/queue_item_handle.rs`（`QueueItemHandle`）；item 记录、batch 与存储在 `src/queue/`（`QueueItem`：续接 item 持 take-once 的 `Option<Continuation>`，`Wait` 只保留 item、不重放 work） | `cmd-queue.c` |
| 续接执行：先从存储取出 work，再在 item 借用外经唯一 match 分派到领域 owner；未执行的 work 在原 closure 释放点显式取消（source-file、copy job、tree share 各由 owner 释放） | `queue/continuations.rs`（`take`、`dispatch`、`cancel`）；封闭值 `Continuation` 在 `src/queue/continuation.rs` | `cmd-queue.c`（`cmdq_get_callback1`） |
| 命令侧角色状态：clientless source-file 深度、if-shell completions（list 组号签发与队列存储在 `src/queue/queue_store.rs`，client pin 是 kernel `ClientPin`） | `queue/command_state.rs`（`CommandState`） | `cmd-queue.c` |
| handler 执行上下文与输入/目标快照 | `queue/cmd_ctx.rs`（`CmdCtx`：借用包 `command`（`CommandBorrow`，访问器 `command_borrow()`；`command()` 是解析后的 `&Command`）与 I/O `io` 是两个字段，均不带根；由 `queue/mod.rs` 重导出；`CommandSnapshot` 从 item 取 list/state 共享与目标，转成 `FindState`） | `cmd-queue.c` |
| wait 编排：signal/unlock 在状态借用结束后执行；event waiter 的唤醒、释放规则与 client loss 清理在 `src/server/wait_release.rs`，事件 sink 的执行在 `src/server/wait_events.rs`（handler 只注册 `SinkKind::WaitFor`）；数据在 `src/queue/{wait_for_state,wait_state}.rs` | `wait/wait_channels.rs`（`WaitChannels`）；handler 在 `flow/wait_for.rs` | `cmd-wait-for.c` |
| 选项作用域与存储选择 | `target/options.rs`（`SelectedOptionStore`） | `cmd-set-option.c`、`cmd-show-options.c` |
| pane stdin/输入请求 `PaneInputRequest`（split-window、display-message 共用，直接使用 client 文件读取与队列；字节交给 server 的 pane 输入用例；不持弱根、无 `Drop`，`FileOperation` 在 4 个终态点显式 `release(self, ClientBorrow)`，整体 teardown 不释放） | `pane/pane_input_request.rs`（由 `pane/mod.rs` 重导出）；`src/server/pane_input.rs` | `window.c`（`window_pane_start_input`、`window_pane_input_callback`） |
| 菜单/window 与 popup/client 定位快照、格式坐标与夹紧 | `display/menu.rs`（私有 `DisplayPosition`） | `cmd-display-menu.c` |
| prompt 命令状态与队列直接调用；pane prompt 打开 `set_pane_prompt`（C `window_pane_set_prompt`：ui `prompt_option_scope` → server `clear_prompt` → ui `install` → 派发 pane-prompt-opened）；状态 prompt 安装 `set_status_prompt`（command-prompt 与 confirm 共用，ui 返回需要时立即排自动接受）；输入策略 `handle_input` 作用于 ui 持有的续接数据 `CommandPromptState`，等待 item 从 prompt 身份 take（接受/取消/MOVE 与 free 只有一方续接） | `prompt/command.rs` | `cmd-command-prompt.c` |
| confirm 输入策略：作用于 ui 续接数据 `ConfirmBeforeState`，使用打开它的 client（不是当前输入 client） | `prompt/confirm.rs` | `cmd-confirm-before.c` |
| prompt 输入交付的唯一分派：ui 触发点返回 `PromptFire`（续接数据已取出、在途），`deliver` 按 `PromptContinuation` 变体执行各命令的输入策略，再交 ui `finish_input`（放回原身份；已 free 则立即 `release`；已裸 drop 则丢弃）；`status_key`/`pane_key`/`fire`/`key`/`action` 是 command 侧的触发入口 | `prompt/dispatch.rs` | `status.c` `status_prompt_*` 回调调用点 |
| 唯一共享测试出口；私有访问适配 | `test_support.rs`；单命令适配在 `src/language/cmd_list.rs::tests`，parser 适配仍在 `parser/command_parse_input.rs::tests`；synthetic command 的独立 `HANDLERS` 表留在各同文件测试模块，仅测试版 `execution` 按 spec 地址选 handler，内置命令仍用生产分派 | Rust 测试与 benchmark 接线，无上游文件 |

### Handler 文件地图

同一上游文件里的命令与别名保留在一起；分组不改变注册表顺序。
已下沉的规格只在 `language/catalogue/` 定义；handler 保留执行与对唯一规格的必要引用，不复制参数接受规则。

| 分组        | 位置                                                                                   | 上游对应文件                |
| ----------- | -------------------------------------------------------------------------------------- | --------------------------- |
| session     | `session/new.rs`（含 has-session）                                                     | `cmd-new-session.c`         |
| session     | `session/kill.rs`                                                                      | `cmd-kill-session.c`        |
| session     | `session/rename.rs`                                                                    | `cmd-rename-session.c`      |
| session     | `session/attach.rs`（attach 请求 `AttachRequest` 在 `session/attach_request.rs`）      | `cmd-attach-session.c`      |
| session     | `session/list.rs`                                                                      | `cmd-list-sessions.c`       |
| client      | `client/detach.rs`（含 suspend-client）                                                | `cmd-detach-client.c`       |
| client      | `client/switch.rs`                                                                     | `cmd-switch-client.c`       |
| client      | `client/refresh.rs`（直接访问 pane UI 颜色与 control client 操作，短借用后分派）          | `cmd-refresh-client.c`      |
| client      | `client/list.rs`                                                                       | `cmd-list-clients.c`        |
| client      | `client/lock.rs`（含 lock-session、lock-client）                                       | `cmd-lock-server.c`         |
| window      | `window/new.rs`                                                                        | `cmd-new-window.c`          |
| window      | `window/kill.rs`（含 unlink-window）                                                   | `cmd-kill-window.c`         |
| window      | `window/rename.rs`                                                                     | `cmd-rename-window.c`       |
| window      | `window/move.rs`（模块 `r#move`，含 link-window）                                      | `cmd-move-window.c`         |
| window      | `window/swap.rs`                                                                       | `cmd-swap-window.c`         |
| window      | `window/select.rs`（含 next/previous/last-window）                                     | `cmd-select-window.c`       |
| window      | `window/rotate.rs`                                                                     | `cmd-rotate-window.c`       |
| window      | `window/resize.rs`                                                                     | `cmd-resize-window.c`       |
| window      | `window/respawn.rs`                                                                    | `cmd-respawn-window.c`      |
| window      | `window/list.rs`                                                                       | `cmd-list-windows.c`        |
| window      | `window/find.rs`                                                                       | `cmd-find-window.c`         |
| window      | `window/layout.rs`（含 next/previous-layout）                                          | `cmd-select-layout.c`       |
| pane        | `pane/split.rs`（含 new-pane）                                                         | `cmd-split-window.c`        |
| pane        | `pane/kill.rs`                                                                         | `cmd-kill-pane.c`           |
| pane        | `pane/join.rs`（含 move-pane）                                                         | `cmd-join-pane.c`           |
| pane        | `pane/break_out.rs`                                                                    | `cmd-break-pane.c`          |
| pane        | `pane/swap.rs`                                                                         | `cmd-swap-pane.c`           |
| pane        | `pane/select.rs`（含 last-pane）                                                       | `cmd-select-pane.c`         |
| pane        | `pane/resize.rs`                                                                       | `cmd-resize-pane.c`         |
| pane        | `pane/respawn.rs`                                                                      | `cmd-respawn-pane.c`        |
| pane        | `pane/capture.rs`（含 clear-history；直接保留 mode screen，在原序列化点读取 history clock） | `cmd-capture-pane.c`        |
| pane        | `pane/pipe/pipe.rs`（请求生命周期 `OwnedPipePaneRequest` 在 `pane/pipe/owned_pipe_pane_request.rs`） | `cmd-pipe-pane.c`           |
| pane        | `pane/list.rs`                                                                         | `cmd-list-panes.c`          |
| pane        | `pane/send_keys.rs`（含 send-prefix）                                                  | `cmd-send-keys.c`           |
| buffer      | `buffer/set.rs`（含 delete-buffer）                                                    | `cmd-set-buffer.c`          |
| buffer      | `buffer/paste.rs`                                                                      | `cmd-paste-buffer.c`        |
| buffer      | `buffer/save.rs`（含 show-buffer）                                                     | `cmd-save-buffer.c`         |
| buffer      | `buffer/load.rs`（完成回调直接存储/报告、发布 selection、释放 client pin、继续队列）     | `cmd-load-buffer.c`         |
| buffer      | `buffer/list.rs`                                                                       | `cmd-list-buffers.c`        |
| key         | `key/bind.rs`                                                                          | `cmd-bind-key.c`            |
| key         | `key/unbind.rs`                                                                        | `cmd-unbind-key.c`          |
| key         | `key/list.rs`                                                                          | `cmd-list-keys.c`           |
| option      | `option/set.rs`（含 set-window-option、set-hook）                                      | `cmd-set-option.c`          |
| option      | `option/show.rs`（含 show-window-options、show-hooks）                                 | `cmd-show-options.c`        |
| environment | `environment/set.rs`                                                                   | `cmd-set-environment.c`     |
| environment | `environment/show.rs`                                                                  | `cmd-show-environment.c`    |
| mode        | `mode/copy.rs`（含 clock-mode）                                                        | `cmd-copy-mode.c`           |
| mode        | `mode/choose_tree.rs`（含 choose-client/buffer、customize/switch-mode、display-panes） | `cmd-choose-tree.c`         |
| prompt      | `prompt/command.rs`                                                                    | `cmd-command-prompt.c`      |
| prompt      | `prompt/confirm.rs`                                                                    | `cmd-confirm-before.c`      |
| prompt      | `prompt/history.rs`（含 clear-prompt-history）                                         | `cmd-show-prompt-history.c` |
| display     | `display/message.rs`                                                                   | `cmd-display-message.c`     |
| display     | `display/menu.rs`（含 display-popup）                                                  | `cmd-display-menu.c`        |
| flow        | `flow/if_shell.rs`（`IfShellCompletions` 按 `IfShellKey` 拥有分支状态，`IfShellState::release` 显式释放 client → else → if） | `cmd-if-shell.c`            |
| flow        | `flow/run_shell/run_shell.rs`（状态 `RunShellState` 在 `flow/run_shell/run_shell_state.rs`；owner 存储 `RunShellRegistry` 在 `flow/run_shell/run_shell_registry.rs`，由 `flow/run_shell/run_shell_store.rs::RunShellStore` 持有，经 `RunShellStore::with_registry_mut` 借用） | `cmd-run-shell.c`           |
| flow        | `flow/source_file.rs`（直接解析、入队与读文件，glob 委托 `src/platform/glob.rs`；完成续接的 pin 记录 `SourceFiles` 由 `SourceFileKey` 显式消费或取消） | `cmd-source-file.c`         |
| flow        | `flow/wait_for.rs`                                                                     | `cmd-wait-for.c`            |
| server      | `server/kill.rs`（含 start-server）                                                    | `cmd-kill-server.c`         |
| server      | `server/access.rs`                                                                     | `cmd-server-access.c`       |
| server      | `server/list_commands.rs`                                                              | `cmd-list-commands.c`       |
| server      | `server/messages.rs`                                                                   | `cmd-show-messages.c`       |

## 局部约束

- 解析、目标解析、队列生命周期与命令效果保持分离；命令处理函数常跨入其他领域，应使用这些领域现有的
  API。
- `table/registration.rs` 的唯一有序 catalogue 声明绑定身份、规格 static、执行函数和列表顺序；`CommandSpec`
  只持命令名、别名、参数元数据、flag 与目标规格，不持执行函数。修改命令时保持整条注册契约与原 92 项顺序。
- 解析与参数序列化保留原始字节、引号和分组。避免 UTF-8 往返转换；改动这些路径时检查 parser/argument
  测试。
- 队列 item 可能借由回调或延迟完成而活得比最初的命令调用更久。改动生命周期行为前，先在
  `src/queue/{queue_item,queue_store}.rs`、`queue/queues.rs` 中追踪队列所有权、取消和延迟完成。
- 命令名、别名、目标选择、输出、错误和退出状态属于用户可见兼容性；修改时遵循上级指南的固定基线与验证规则。
