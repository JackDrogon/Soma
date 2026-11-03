# soma-handlers

各命令的 handler（上游 `cmd-*.c`）与把它们装进队列的执行表 `table::EXECUTOR`。它位于命令层最上面：依赖
`soma-command` 的队列核心与 `soma-interaction` 的控制器，只被组合根依赖。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `table/` | 执行表：`registration.rs` 注册命令身份到同步或异步 handler 的穷举分派；`mod.rs` 的 `EXECUTOR` 绑定命令与 interaction 的续接、prompt 交付；`effects/` 只放测试，断言命令效果在队列与交互规则上的体现 |
| `buffer/load.rs` | async 流程等待文件读取后设置 buffer、检查并发送 selection；请求持有目标 client 的 RAII pin |
| `buffer/save.rs` | save-buffer 与 show-buffer 的 async 流程：直接打印或等待文件写入，完成错误由命令任务报告 |
| `flow/run_shell/run_shell.rs` | async 流程依次准备请求、等待领域定时器、启动并等待 job、打印；`-b` 将拥有请求与 RAII pin 的任务独立运行，不存后续工作的 owner |
| `flow/if_shell.rs` | async 流程在 exec 中选择 `-F` 分支或准备请求并启动 job，等待完成后入队分支；`-b` 独立运行回调，请求按 client、else、if 顺序提交 RAII pin 释放 |
| `flow/source_file.rs` | async 流程检查嵌套并展开路径、顺序等待文件读取；请求持 RAII client pin，完成任务排在 sourced commands 之后才退出 depth 并打印 causes |
| `flow/wait_for.rs` | async 流程在一个同步步骤里按参数分派；等待模式取得 channel、lock 或 event 的接收端后 `cx.wait`，事件打印与过滤仍在 sink 派发时执行 |
| `session/`、`client/`、`window/`、`pane/`、`buffer/`、`key/`、`option/`、`environment/`、`mode/`、`prompt/`、`display/`、`flow/`、`server/` | 命令 handler，按聚合分组；一个文件对应上游一个 `cmd-*.c`，同文件的别名命令放在一起 |
| `pane_lifecycle.rs` | pane 关闭屏障的每轮 pass；respawn、pipe 提交后先释放请求 pin、发送结果并立即排空被唤醒的命令队列，再推进生命周期 FIFO；命令普通 await 保持块打开 |
| `pane/pipe/owned_pipe_pane_request.rs` | pipe-pane fork 后的父端经角色资源表 `open_descriptor` 以 `Pipe` 类打开 |

## 设计约束

- 命令的有序注册只在 `table/registration.rs` 一处：身份、规格、执行函数与列表顺序一起绑定，保持上游的注册顺序。
  `CommandSpec` 不持执行函数，规格只在 language 中定义一次。
- handler 跨入其他领域时用该领域现有的 API；交互规则调用 `soma-interaction`，不在 handler 里复制。
- 命令名、别名、目标选择、输出、错误与退出状态都是用户可见兼容性。
- 测试默认用私有 `test_fixtures::mock::EXECUTOR`（只把 `kill-server`、`wait-for` 换成替身，其余走生产分派）；
  需要别的行为时测试自己声明不可变的 `static Executor`。
