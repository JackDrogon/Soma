# Command 领域

## 概览

`command/` 包含命令参数处理、命令定义与解析、队列执行，以及每个命令一个实现模块。它直接与
app、config、control、format、mux、process 和 UI 领域协作；这是模块边界，不是隔离层。

## 定位

| 关注点                                                  | 位置                                                                         |
| ------------------------------------------------------- | ---------------------------------------------------------------------------- |
| 参数值与 flag                                           | `arguments.rs`                                                               |
| 命令元数据与通用结果类型                                | `cmd.rs`                                                                     |
| 文本/配置命令解析                                       | `cmd_parse.rs`                                                               |
| 目标状态与解析；借用 registry 的目标选择                | `cmd_find.rs`；`target_finder.rs`（`TargetFinder`）                          |
| 队列存储、回调与 item 句柄；借用根状态的编排            | `cmd_queue.rs`；`command_queues.rs`（`CommandQueues`）                       |
| 队列与预备命令的 client pin；弱根清理 token             | `cmd_queue.rs`（`RetainedClient`）；`arguments.rs`（`PreparedCommandState`） |
| wait-for 命令与状态；借用根状态的 wait channel 编排     | `cmd_wait_for.rs`；`wait_channels.rs`（`WaitChannels`）                      |
| 选项命令的作用域与选项存储选择（`SelectedOptionStore`） | `option_target.rs`                                                           |
| 单个命令的行为                                          | `cmd_*.rs`                                                                   |
| 在格式展开前复制的菜单与 popup 定位输入                 | `cmd_display_menu.rs`（`DisplayPosition`）                                   |
| 自有的 prompt 命令状态与独立的队列释放 token            | `cmd_command_prompt.rs`（`CommandPromptState`、`PromptRelease`）             |

## 局部约束

- 解析、目标解析、队列生命周期与命令效果保持分离；命令处理函数常跨入其他领域，应使用这些领域现有的
  API。
- `cmd.rs` 中的 `CMD_TABLE`
  绑定命令名、别名、参数元数据、flag、处理函数和列表顺序。修改命令时保持整条注册契约。
- 解析与参数序列化保留原始字节、引号和分组。避免 UTF-8 往返转换；改动这些路径时检查 parser/argument
  测试。
- 队列 item 可能借由回调或延迟完成而活得比最初的命令调用更久。改动生命周期行为前，先在
  `cmd_queue.rs` 中追踪队列所有权、取消和延迟完成。
- 命令名、别名、目标选择、输出、错误和退出状态属于用户可见兼容性；修改时遵循上级指南的固定基线与验证规则。
