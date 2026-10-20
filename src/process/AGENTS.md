# process 领域

## 模块地图

| 关注点 | 位置 |
| --- | --- |
| 模块装配与重导出 | `mod.rs`、`pane/mod.rs` |
| fork 前环境快照、PWD/变量变体与纯准备测试（`ProcessEnvironment`、`PreparedEnvironment`）；稳定 envp 指针表 `ChildEnvp` | `process_environment.rs`、`prepared_environment.rs`；`child_envp.rs` |
| exec 预备：argv 表 `PreparedArgv`/`ChildArgv`、shell argv0 `PreparedShellArgv0`、PATH 候选与 ENOEXEC 回退表 `PreparedExec`、子进程 signal state `ExecSignalState` | `prepared_argv.rs`、`prepared_shell_argv0.rs`、`prepared_exec.rs`、`exec_signal_state.rs` |
| exec 执行与执行失败分类（`SearchErrorAction`） | `exec.rs` |
| job 生命周期：`Job`、`JobState`、数据订阅 `JobNotifications`（update/complete 是否交付，不存回调）；只带 key 的拥有者标签 `JobOwner`、同步交付 `JobDelivery`（Update/Complete，由 `command::jobs` 按 owner 分派）与须显式分派的释放事实 `JobReleased`（Drop 只记日志） | `job.rs` |
| job 启动：`JobSpec` 为上层准备请求；`admit_launch` 返回不登记资源的单次 `JobLaunchPermit`，app 原点调用 server 准备后将具体 `JobLaunch` 交 `launch`；私有阶段准备环境/PATH/exec 变体 → `spawn_prepared`/`fork_transport`（PTY 用 `platform::pty`）→ fork 后只读登记事实 `JobAdmission` → `admit_job`/`register_endpoint`；子侧 `job_child_environment` 只选择预构造环境；`JobTransport` 按准备写队列/探写 → biased readiness → wake 分派驱动配额与背压，读发布与写进度分别在 `read_ready`、`report_write_progress` | `job_launch.rs` |
| job I/O 事件与控制：`JobControl`（Running/Close）、`JobDriverEvent`、终止原因 `JobTerminalCause`、`JOB_READ_QUANTUM` | `job_transport.rs` |
| process 层 I/O 借用块 `ProcessIo<'a>`：内嵌 `runtime::IoContext`，加 `Process`、`JobRegistry`、job 事件 sender；`launch_job` 在此。client 消息/创建与 command 的 job 事件收它；`server::ServerIo` 内嵌它 | `process_io.rs` |
| 每个角色的 job 所有者 `JobRegistry`（请求 `JobRequest`、回收、census）；update 的 `prepare_event` 先追加 input 再取订阅并产 delivery，借用外由 command 交付后经 `finish_update` 恢复给同一未取消 owner；`drive_job` 在 transport quiesce 后返回 `JobReleased`，启动失败以 `JobLaunchFailure` 返回同一事实 | `job_registry.rs`；`job_launch.rs` |
| pipe-pane 子进程 bootstrap `PipePaneSpawnData`；exec 一致性测试（`tests::exec_conformance`） | `pipe_pane_spawn_data.rs` |
| pane 子进程：termios 继承、`close_range`、exec 或 `_exit`（`PaneSpawnData`） | `pane/pane_spawn_data.rs` |
| pane 进程状态 `PaneProcess`（spawn 身份 argv/shell/cwd/pid/tty；原始 wait status、dead time、wait item、pipe PID；OSC 133 提示/命令时间、运行状态与结果，emulator 同步直借更新）；退出/死亡与 `Pane.flags` 联动的写入由 mux 在 M/P 联合借用内调用 | `pane/pane_process.rs` |
| pane 进程伴随表：`PaneProcessRegistry`（`CompanionSlots<PaneKey, PaneProcessRecord>`，只按 `PaneKey`，不铸 key） | `pane/pane_process_registry.rs` |
| pane 字节流 `PaneIo`：PTY/pipe `NativeEndpoint`、modular 输出/pipe offset 与 base offset、ingress take/restore、未读量与 pipe 转发、PTY resize FIFO（`PaneResizes`；单项 `PaneResize` 在 `pane/pane_resizes.rs`）与 resize deadline 序号、输出代数与最后输出时间；与 `PaneProcess` 同槽（record 字段顺序 `process` → `io`），需要 app `IoContext` 的 open/service/close 编排留在调用方 | `pane/pane_io.rs` |
| editor 临时文件唯一所有者 `EditorFile`（路径 + pid，按采样长度读原始字节，`Drop` 尽力 unlink）；完成回调槽在 `ui::pane::PaneUi` | `pane/editor_file.rs` |
| peer 进程与信号掩码：`Process`（按值归 driver 的 `IoState`）、`Peer`、census；具体数据步骤 `read_peer`/`next_frame`、`begin_dispatch`/`finish_dispatch`、`check_version`、`write_peer`（`PeerWrite`）/`end_peer`、`drain_outbox` 与 lost-client 身份复核；逐 peer 读帧/同步派发/写入编排在 app driver；发送端 `PeerSender::send` | `process.rs`；`peer_sender.rs`；`src/app/driver.rs` |
| 私有 IPC 协议身份：消息标签 `MessageType`、协议版本 `PROTOCOL_VERSION`（锁定的 `tests/e2e/check-identify-lifecycle.py` 按路径读取版本） | `protocol.rs` |
| 父侧预构造、多线程 fork 与分配器陷阱测试辅助（`ForkAwareTestAllocator` 等） | `test_support.rs` |

## fork/exec 边界

- argv/envp 指针表、PATH 候选及 shell 回退参数在 fork 前由 `PreparedExec` 准备；子进程逐个尝试 `execve` 并按实际 errno 分类，失败后立即 `_exit`，不分配、不加锁、不回到 Rust 运行时。
- 父侧预构造使用 Rust 默认的不可失败分配路径，OOM 直接 abort；子进程只借用已准备的值，不分配、不 panic。多线程 fork 与分配器陷阱测试守住这条边界。
- PATH 取自子进程的 envp，不是调用方环境；未设置时用固定的 `/bin:/usr/bin`，空项表示 cwd，相对项在 `chdir` 之后求值。
- 搜索语义对齐 glibc `execvp`：EACCES 继续并记住，ENOENT/ESTALE/ENOTDIR/ENODEV/ETIMEDOUT 继续，其余立即返回；超长项跳过。
- ENOEXEC 回退到 `platform::PATH_BSHELL`，原始 argv 保持不变。改这些规则要先对照固定基线并补 `exec_conformance` 用例。

## 生命周期与驱动

- job 启动不接 Host 或事实查询闭包；closing 准入先于 env/shell/home 读取，准入、server 唯一准备、具体数据启动在同一同步 role turn 内完成，不 await、不执行领域回调。format FIFO 与 copy queue callback 仍在原点触发启动，失败的 owner release 仍由调用方原序处理。
- job 输出按 `JOB_READ_QUANTUM` 分块，经有界 channel 交付；写端受背压暂停时不能丢字节，也不能饿死反向流。
- `Close` 记为 `Cancelled`。终止原因来自真实 I/O 错误，不做合并或吞掉。
- peer 分段只交付数据：wire/version、消息及 FD 所有权、身份与退役仍归 process；尚无完整 frame 不产生终止通知。每帧同步派发后才取下一帧，target 只恢复给原 epoch 的存活 peer。
- app driver 的 `service_peer`/`read_peer` 按原序调用具体步骤，并直接分派 client 角色或 server client 用例；`run_process`、`process_turn`、`flush_peer`、`shutdown_peers` 与 lost-client 复核由 driver 编排，不再通过 `PeerDispatch` 借用角色循环。process 保留 pending/exit/identity 查询、`shutdown_peer` 的 half-close/terminal 提交与 `retire_peers` 的资源关闭屏障，不执行角色派发或等待。
- job 的 update/complete delivery 沿用唯一 `JobOwner`，不 pin、不增加释放分派或 Drop 清理；registry 只收具体 `JobRegistry`/`IoResources` 数据，不收 I/O 块。complete 保持 join + terminal + reap → 一次交付 → 重查 → quiesce → finalize → `JobReleased` 的时点，取消不交付 complete。
- 子进程回收与 job/PTY 描述符生命周期跨越本目录与 `src/app/driver.rs`；pane/window 之间的共享关系在 `src/mux/`，改动时追踪两侧清理顺序。
