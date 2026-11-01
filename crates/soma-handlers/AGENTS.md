# soma-handlers

各命令的 handler（上游 `cmd-*.c`）与把它们装进队列的执行表 `table::EXECUTOR`。它位于命令层最上面：依赖
`soma-command` 的队列核心与 `soma-interaction` 的控制器，只被组合根依赖。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `table/` | 执行表：`registration.rs` 有序注册命令身份到 handler 的穷举分派；`file_events.rs` 分派命令的文件回调；`mod.rs` 的 `EXECUTOR` 绑定这两者与 interaction 的续接、prompt 交付；`effects/` 只放测试，断言命令效果在队列与交互规则上的体现 |
| `session/`、`client/`、`window/`、`pane/`、`buffer/`、`key/`、`option/`、`environment/`、`mode/`、`prompt/`、`display/`、`flow/`、`server/` | 命令 handler，按聚合分组；一个文件对应上游一个 `cmd-*.c`，同文件的别名命令放在一起 |
| `jobs.rs` | job 事件按 owner 分派 |
| `pane_lifecycle.rs` | pane 关闭屏障的每轮 pass，以及排队的 respawn、pipe 请求 |

## 设计约束

- 命令的有序注册只在 `table/registration.rs` 一处：身份、规格、执行函数与列表顺序一起绑定，保持上游的注册顺序。
  `CommandSpec` 不持执行函数，规格只在 language 中定义一次。
- handler 跨入其他领域时用该领域现有的 API；交互规则调用 `soma-interaction`，不在 handler 里复制。
- 命令名、别名、目标选择、输出、错误与退出状态都是用户可见兼容性。
- 测试默认用私有 `test_fixtures::mock::EXECUTOR`（只把 `kill-server`、`wait-for` 换成替身，其余走生产分派）；
  需要别的行为时测试自己声明不可变的 `static Executor`。
