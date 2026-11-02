# soma-child

子进程（上游 `job.c`、`spawn.c`、`cmd-pipe-pane.c` 里 fork 与 exec 的部分，`server.c` 的 `waitpid` 部分）：fork 前把子进程要用的
一切准备好，在终端、socket pair 或 pipe 上启动它，之后回收它、给它发信号。调用方拿到 pid 和描述符；这里不知道子进程是做什么的。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `shell_spawn.rs` | `ShellCommand`（`shell -c command`、cwd 与 home 回退、环境、是否改 `SHELL`）与 `spawn_shell`：socket pair 或终端上的 shell 命令 |
| `pty_spawn.rs` | 在自己的终端上启动程序：`PtySpawnData` 与 `fork_pty` |
| `pipe_spawn.rs` | pipe 两端的命令：`PipeSpawnData` 与 `fork_pipe` |
| `process_environment.rs`、`prepared_*.rs`、`child_envp.rs`、`exec_string.rs` | fork 前准备：环境快照、argv、shell argv0、PATH 候选与 exec 变体、envp 视图 |
| `exec.rs`、`exec_signal_state.rs` | 子进程侧的 exec 与失败分类；子进程的信号复位与掩码 |
| `wait_status.rs` | `WaitStatus`（保留原始值，tmux 对外暴露它）与 `reap_child` |
| `child_signal.rs` | `ChildSignal` 与给子进程或其进程组发信号 |
| `spawn_probe.rs` | 只在 `usdt-probes` feature 下编译：spawn probe 的种类编号 |
| `test_fixtures.rs` | 私有测试夹具：fork 测试子进程、信号与环境快照 |

## 设计约束

**边界**
- 只管「启动、回收、发信号」这几个原语，不认识 pane、job 或命令；谁拥有子进程、拿退出状态做什么都在调用方。
- 对外的 pid 一律是 `u32`（与 `std::process::Child::id()` 一致），状态是 `WaitStatus`；rustix 的 `Pid`、`Signal` 只在本 crate 内部，
  不出现在公开签名里。新增的进程原语也照此办理。
- 本进程自己的角色（daemon、信号处置、进程标题）在 `soma-proc`，不放这里。

**fork/exec**
- argv/envp 指针表、PATH 候选与 shell 回退参数都在 fork 前准备好；子进程只借用已准备的值，逐个 `execve`，失败立即
  `_exit`，不分配、不加锁、不 panic、不回到 Rust 运行时。
- PATH 取自子进程的 envp，未设置时用 `/bin:/usr/bin`；搜索语义对齐 glibc `execvp`，ENOEXEC 回退到 `/bin/sh`。改这些
  规则要对照基线并补 exec 一致性用例。
- `unsafe` 只在 fork、描述符接线、信号复位、exec 与 `_exit` 这一圈，每块写 `// SAFETY:`；子进程入口（`*_child_exec`）
  不出本 crate。

**回收与信号**
- `reap_child` 不阻塞地收一个已退出或已停止的子进程；没有子进程（`ECHILD`）与「暂无变化」都返回 `None`。
- `WaitStatus` 的判定（`exit_code`、`term_signal`、`stop_signal`、`is_terminal_stop`）对齐 C 的 `W*` 宏，包括 core dump
  位与 `WIFCONTINUED`；调用方不再手写位运算。

## 测试

fork 与 exec 的测试在私有子进程里跑，并装上 fork 后分配陷阱（crate 根的 `ForkAwareTestAllocator`）；子进程用例由
`private_child` 以环境变量选中，测试入口名写在 `test_fixtures.rs` 与各文件的 `CHILD_TEST` 里。
