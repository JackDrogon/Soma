# soma-command

命令执行的核心：队列执行、目标查找、解析驱动、配置加载，以及命令启动后稍后完成的工作（上游 `cmd-queue.c`、`cmd-find.c`、
`cfg.c`）。纯语言值与规格在 `soma-language`，解析机器在 `soma-parser`，队列数据在 `soma-queue`。各命令的 handler 在
`soma-handlers`，交互控制器在 `soma-interaction`；核心只经 `Executor` 的四个绑定调用它们，不依赖这两个 crate。
command 不依赖 app：生产代码只持借用包 `CommandBorrow`，不点名根。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `command_borrow.rs` | 命令侧生产代码的唯一借用包 `CommandBorrow`，携带组合根装好的 `Executor` |
| `queue/` | 队列执行 `cmdq_next`、执行绑定 `Executor`、handler 上下文 `CmdCtx`、item 句柄、队列自有续接、命令侧角色状态 |
| `target/` | 目标查找：查找状态、字节语法、registry 选择、选项作用域 |
| `parser/` | 解析的同步薄驱动：回答 parser 的挂起 |
| `configuration/` | 配置加载、启动屏障与 cause 输出 |
| `args/` | 参数的格式展开、布局适配与预备命令的行为 |
| `pending/` | 命令启动后稍后完成的工作及其 owner 仓库：run-shell、if-shell、source-file、文件操作、copy job、pane 输入；job 的 owner 对照表 `JobOwners` 与启动、释放 |
| `wait/` | wait-for channel 的编排 |
| `format_jobs.rs` | format job 的启动与输出接线 |

## 设计约束

- 核心不认识具体命令：命令只按 `CommandId` 交给 `Executor` 的 command 绑定，owner 续接、文件事件、prompt 输入同样经
  `Executor` 回到上层。需要新的上行回调时扩展 `Executor`，不让核心依赖上层 crate。
- 解析、目标查找、队列生命周期与命令效果分开；跨入其他领域时用该领域现有的 API。
- 解析与参数序列化保留原始字节、引号和分组，不做 UTF-8 往返。
- 队列 item 可能借回调或延迟完成而比命令调用活得久；改生命周期前先追踪 `soma-queue` 与 `queue/queues.rs` 里的所有权、
  取消与延迟完成。未执行的续接在原释放点显式取消，各由其 owner 释放。
- 稍后完成的工作只记 owner key，不存闭包；client pin、session pin 等由所属 owner 在终态点显式释放。
- job 本身只认 `JobId`：带 owner 的 job 经 `pending::jobs::start` 启动并记进 `JobOwners`，job 被销毁时由
  `release_job` 取出 owner 再释放；启动失败把 owner 交回调用方，报告错误后再 `release`。
- 本 crate 的测试用私有 `test_fixtures::mock::EXECUTOR`，它不绑定真实 handler；测试需要的命令行为由测试自己的不可变
  `static Executor` 提供。断言真实命令效果的测试放在 `soma-handlers`。
