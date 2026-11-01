# soma-process

子进程、PTY 与 job（上游 `job.c`、`spawn.c` 的进程部分、`proc.c`）：fork 前准备、exec、job 生命周期与 I/O，以及 pane
子进程的状态与字节流。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `process.rs` | 进程角色 `Process`：角色名、日志、进程标题、信号处置 |
| `process_environment.rs`、`prepared_*.rs`、`child_envp.rs`、`exec_string.rs` | fork 前准备：环境快照、argv、shell argv0、PATH 候选与 exec 变体 |
| `exec.rs`、`exec_signal_state.rs` | 子进程侧的 exec 与失败分类；子进程信号状态 |
| `job.rs`、`job_registry.rs` | job 记录与角色的 job owner |
| `job_launch.rs`、`job_transport.rs` | job 启动流程；job 的 I/O 驱动与事件 |
| `process_io.rs`、`process_state.rs` | process 层的 I/O 借用块；角色的 process 状态 |
| `pipe_pane_spawn_data.rs` | pipe-pane 子进程的启动数据 |
| `pane/` | pane 子进程：进程状态、字节流与 resize 队列、伴随表、启动数据、editor 临时文件 |

## 设计约束

**fork/exec 边界**
- argv/envp 指针表、PATH 候选与 shell 回退参数都在 fork 前准备好；子进程只借用已准备的值，逐个 `execve`，失败立即
  `_exit`，不分配、不加锁、不 panic、不回到 Rust 运行时。
- PATH 取自子进程的 envp，未设置时用 `/bin:/usr/bin`；搜索语义对齐 glibc `execvp`，ENOEXEC 回退到 `/bin/sh`。改这些
  规则要对照基线并补 exec 一致性用例。

**job**
- 启动的准入、准备与具体启动在同一个同步 role turn 内完成，不 await，不执行领域回调。
- 输出按配额分块，经有界 channel 交付；写端背压时不丢字节，也不饿死反向流。终止原因来自真实 I/O 错误，不合并、不吞掉。
- job 只记 owner 标签，不存回调；交付与释放事实由 `soma-command` 按 owner 分派，取消后不交付 complete。

**pane**
- pane 的进程记录与模型、屏幕记录同点注册、同点取出（编排在 mux 与 server）。
- 子进程回收与描述符生命周期跨本 crate 与 app driver；改动时追踪两侧的清理顺序。
