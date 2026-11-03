# soma-job

后台 shell 命令（上游 `job.c`）：job 表、子进程输出的传输与背压、结束报告。启动子进程用 `soma-child` 的 `spawn_shell`；
命令该在什么环境、用哪个 shell 跑由 server 决定，job 的输出交给谁由 command 决定。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `job.rs` | `Job` 记录（持有流的 `Handle<Fd>` 与任务作用域；输出留在流的输入里，`take_output`/`take_lines` 取走）、`JobFlags`（tmux `JOB_*`）、通知订阅 `JobNotifications`、交付 `JobDelivery` 与报告处理结果 `JobStep` |
| `job_completion.rs` | `JobCompletion` future 与 `JobOutcome`；job 和唯一等待者共享的私有完成槽，只存结果与 waker，不持有 registry、任务作用域或根状态 |
| `job_registry.rs` | 角色的 `JobRegistry`：按 `JobId` 存取、登记子进程并开流、`await_completion` 订阅完成等待、`prepare_report` 应用报告、`child_stopped`、关闭与 `job_kill_all`、完成与释放、`job_summaries` |
| `job_launch.rs` | `admit_launch` 与 `JobLaunch::run`（上游 `job_run`）：fork 子进程，父端经资源表以 `Pipe` 或 `Pty` 类打开，均持 `Handle<Fd>` |
| `job_session.rs` | `JobSession`：读者上报 `Output` 与 `Ended`，子进程等待上报 `Reaped`，`run_until_finished` 用 `join` 等两者后上报 `Finished`；写者在输入写完后半关写方向（非 `KEEPWRITE`）；`JobReport` 队列 |
| `job_requests.rs` | `JobRequests`：借用之外提出、下个回合应用的 job 请求（目前只有关闭） |
| `test_fixtures.rs` | 私有测试夹具：收 SIGCHLD、自带调度器与资源表的 `JobFixture` |

## 设计约束

**边界**
- job 只认 `JobId`。谁启动了它、完成后该释放什么，由 command 的 `JobOwners` 按 `JobId` 记录和分派；`JobStep::Released`
  只交回被销毁的 `JobId`。不要把上层的 owner 种类、session 或格式化输出放回本 crate。
- 环境、`default-shell` 校验、home 回退与是否改 `SHELL` 在 server 的 `job_launch` 里解析成 `ShellCommand`；这里只按
  `JobFlags` 决定传输：socket 还是终端、stderr 去向、写端是否保持打开、关闭时是否等待。
- pid 是 `u32`，状态是 `soma-child` 的 `WaitStatus`；发信号经 `soma-child::child_signal`，不直接调 rustix。
- `show-messages -J` 的行格式在 handlers，这里只给 `JobSummary` 事实。

**生命周期**
- 准入、启动与开流在同一个同步 role turn 内完成，不 await，不执行领域回调；启动失败统一返回 `None`。
- job 的流在角色共享的资源表里，读写循环与会话在 role 的 job 阶段运行；会话只上报，不碰 job 记录，role 的 job pass 同步派发。
- 开流时在资源表登记 `ChildWait`，信号阶段只向 `Io::complete_wait` 交付退出状态；停止事件走 `child_stopped`，不完成等待。
- 正常完成由会话里的 `join` 等子进程回收与流结束，再上报一次 `Finished`，不逐回合轮询 job。`Ended`/`Reaped` 只更新状态、pid 与原始退出状态；完成交付后才释放 job（同时关流）。
- 启动后在同一步调用 `await_completion(id)`，用单个完成等待替代 complete 通知；未知 job 或已有存活等待者时返回 `None`。future 丢弃不取消 job，完成槽只剩 job 持有时视为无订阅，可以重新订阅。
- 完成结果只由 job pass 的 `prepare_report` 发布：`Finished` 取走尚未消费的全部输出与原始 wait status，`Cancelled` 发布取消；发布后释放 job 并交回 `Released(id)`，不再交付 complete。waker 在完成槽借用结束后唤醒。
- 关闭（`job_free`）当场给子进程 SIGTERM 并关流、取消任务，上报一次 `Cancelled`，由 job pass 交还 owner；取消任务的析构注销子进程等待。交付 complete 期间关闭仍只释放一次。
- 输入只入队不等待（上游 bufferevent 写）；输出留在流里，不复制到 job 记录。
- `JobId` 不复用，所以交付的恢复与完成的复核只按 ID 判断 job 是否还在。

## 测试

job 的启动契约在私有子进程里跑，并装上 fork 后分配陷阱（crate 根的 `ForkAwareTestAllocator`）；用例由
`SOMA_JOB_SPAWN_CASE` 选中。同一测试进程里的多个 job 并行运行，按 pid 等待子进程，不收任意子进程。
