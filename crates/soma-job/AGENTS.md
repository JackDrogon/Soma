# soma-job

后台 shell 命令（上游 `job.c`）：job 表、子进程输出的传输与背压、结束报告。启动子进程用 `soma-child` 的 `spawn_shell`；
命令该在什么环境、用哪个 shell 跑由 server 决定，job 的输出交给谁由 command 决定。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `job.rs` | `Job` 记录、`JobFlags`（tmux `JOB_*`）、通知订阅 `JobNotifications`、交付 `JobDelivery` 与驱动结果 `JobDrive` |
| `job_registry.rs` | 角色的 `JobRegistry`：按 `JobId` 存取、传输事件、`job_check_died`、关闭与 `job_kill_all`、完成与回收、`job_summaries` |
| `job_launch.rs` | `admit_launch` 与 `JobLaunch`（`ShellCommand` 加 flags 与终端尺寸）、子进程启动后的资源准入、`JobTransport` 任务 |
| `job_transport.rs` | 有界的 job 事件路由与传输控制消息 |
| `job_io.rs` | `JobIo`：运行时设施与 job 表的短借用块 |
| `job_requests.rs` | `JobRequests`：借用之外提出、下个回合应用的 job 请求（目前只有关闭） |
| `test_fixtures.rs` | 私有测试夹具：`JobIoState` 与收 SIGCHLD 的 `JobFixture` |

## 设计约束

**边界**
- job 只认 `JobId`。谁启动了它、完成后该释放什么，由 command 的 `JobOwners` 按 `JobId` 记录和分派；`JobDrive::Released`
  只交回被销毁的 `JobId`。不要把上层的 owner 种类、session 或格式化输出放回本 crate。
- 环境、`default-shell` 校验、home 回退与是否改 `SHELL` 在 server 的 `job_launch` 里解析成 `ShellCommand`；这里只按
  `JobFlags` 决定传输：socket 还是终端、stderr 去向、写端是否保持打开、关闭时是否等待。
- pid 是 `u32`，状态是 `soma-child` 的 `WaitStatus`；发信号经 `soma-child::child_signal`，不直接调 rustix。
- `show-messages -J` 的行格式在 handlers，这里只给 `JobSummary` 事实。

**生命周期**
- 准入、启动与资源注册在同一个同步 role turn 内完成，不 await，不执行领域回调；启动失败统一返回 `None`。
- 正常完成要同时等到子进程回收与传输终止；完成交付先于传输 quiesce，交付期间的关闭会被记下，不再交付 complete。
- 输出按配额分块，经有界 channel 交付；写端背压时不丢字节，也不饿死反向流。终止原因来自真实 I/O 错误，不合并、不吞掉。
- `JobId` 不复用，所以交付的恢复与完成的复核只按 ID 判断 job 是否还在。

## 测试

job 的启动契约在私有子进程里跑，并装上 fork 后分配陷阱（crate 根的 `ForkAwareTestAllocator`）；用例由
`SOMA_JOB_SPAWN_CASE` 选中。同一测试进程里的多个 job 并行运行，按 pid 等待子进程，不收任意子进程。
