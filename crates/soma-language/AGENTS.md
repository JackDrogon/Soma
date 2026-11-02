# soma-language

纯命令语言：参数值与参数语法、命令规格与身份、命令树。它不含执行函数、根状态、队列、配置或格式求值；解析机器在
`soma-parser`，执行在 `soma-command`。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `arg_string.rs`、`arg_value.rs` | 参数词（短词内联、长词共享）与参数值 |
| `args.rs`、`args_copy_frame.rs` | `Args`：flag 与位置参数；按模板复制参数 |
| `argument_parse_spec.rs`、`flag_rules.rs` | 参数规格与 flag 扫描；静态模板派生的 flag 位掩码 |
| `command.rs`、`cmd_list.rs` | 单条命令；不可变共享的命令列表与打印缓存 |
| `command_spec.rs`、`command_id.rs` | 不含执行函数的命令规格；命令身份 |
| `catalogue/` | 按命令家族的规格目录、共用参数规则与 usage，以及目录注册 |
| `command_printer.rs` | 参数、命令与列表共用的打印器 |
| `command_words.rs` | 命令单词的转义、拼接与模板替换 |
| `cmd_parse_flags.rs`、`list_group_issuer.rs` | 解析 flags；列表组号签发器 |
| `target.rs`、`number.rs` | 目标种类、查找 flags 与解析出的目标；按 tmux 参数规则解析数字与百分比 |

## 设计约束

- language 不依赖 parser，也不依赖任何持状态的上下文；执行函数不进入目录。
- 命令规格每条只定义一次；共用规则只定义一次，由各家族引用。
- 保留原始字节、命令块的共享身份、列表打印缓存与组号的 DFS 顺序；深树用迭代复制与析构。
