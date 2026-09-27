# process 领域

## 模块地图

| 关注点 | 位置 |
| --- | --- |
| exec 预备与执行：argv/envp、PATH 候选、执行失败分类、ENOEXEC 回退 | `exec.rs` |
| job 生命周期：环境变体、shell 选择、`fork`/`fdforkpty`、回收 | `job.rs` |
| job I/O 驱动：读写配额、`JobControl`（Running/Close/Handoff）、背压与终止原因 | `job_driver.rs` |
| pane 子进程：termios 继承、`closefrom`、exec 或 `_exit` | `pane.rs` |
| peer 进程与信号掩码：`tmuxproc`、`tmuxpeer`、`proc_send`、census | `proc.rs` |
| exec 一致性、OOM 矩阵、多线程 fork 测试 | `mod.rs` 的 `tests` |

## fork/exec 边界

- argv/envp 指针表、PATH 候选及 shell 回退参数在 fork 前由 `PreparedExec` 准备；子进程逐个尝试 `execve` 并按实际 errno 分类，失败后立即 `_exit`，不分配、不加锁、不回到 Rust 运行时。
- 预备失败（`PreparationError`）必须在父进程侧报告，不能留到子进程里 panic。多线程 fork 与分配器陷阱测试守的就是这条线。
- PATH 取自子进程的 envp，不是调用方环境；未设置时用固定的 `/bin:/usr/bin`，空项表示 cwd，相对项在 `chdir` 之后求值。
- 搜索语义对齐 glibc `execvp`：EACCES 继续并记住，ENOENT/ESTALE/ENOTDIR/ENODEV/ETIMEDOUT 继续，其余立即返回；超长项跳过。
- ENOEXEC 回退到 `_PATH_BSHELL`，原始 argv 保持不变。改这些规则要先对照固定基线并补 `exec_conformance` 用例。

## 生命周期与驱动

- job 输出按 `JOB_READ_QUANTUM` 分块，经有界 channel 交付；写端受背压暂停时不能丢字节，也不能饿死反向流。
- `Handoff` 要先排空再交出描述符；`Close` 记为 `Cancelled`。终止原因来自真实 I/O 错误，不做合并或吞掉。
- 子进程回收与 job/PTY 描述符生命周期跨越本目录与 `src/app/driver.rs`；pane/window 之间的共享关系在 `src/mux/`，改动时追踪两侧清理顺序。
