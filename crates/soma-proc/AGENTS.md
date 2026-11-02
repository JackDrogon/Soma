# soma-proc

本进程的角色（上游 `proc.c`）：启动与 daemon 化、本进程处理和忽略的信号、进程标题、日志开关与退出意图。
它启动的子进程归 `soma-child`；驱动角色的事件循环在 `soma-app`。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `process.rs` | `Process` 角色值（名字、原始信号掩码、退出请求）、`ROLE_SIGNALS`、`proc_fork_and_daemon` 与 `DaemonFork`、进程标题 |
| `self_signals.rs` | 本进程发给自己或父进程的信号：`terminate_self`（kill-server）、`stop_self`（client 挂起）、`hang_up_parent`（detach-kill） |

## 设计约束

- 只描述本进程自己；不认识 session、client 或 job。角色的信号接收器与派发在 app 的 driver，这里只给出要处理的信号表
  和要忽略的处置。
- 信号处置经 `soma-platform` 的 `set_signal_dispositions` 设置；子进程 exec 前的信号复位在 `soma-child`，两者共用这一原语，
  不各写一份 `sigaction`。
- 发给本进程或父进程的信号走 `self_signals`；发给子进程的走 `soma-child::child_signal`。上层不直接拿 rustix `Pid` 调 `kill`。
- daemon fork 是审计过的 `unsafe` 边界：fork 后两支各自只保留自己那一端 socket，子支不回到父支的状态。
- 进程标题保留上游两个 16 字节缓冲与按最后一个空格截断的规则。
