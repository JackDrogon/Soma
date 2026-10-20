# Parser 上下文

命令语言的解析机器，对应固定 tmux 基线的 `cmd-parse.y`；生产代码只依赖 `language`、`kernel`、`platform`、`text`。
语言值与命令规格目录归 `src/language/`，不反向依赖 parser；根状态与外部求值不进入解析机器。

## 文件地图

| 文件 | 内容 |
| --- | --- |
| `mod.rs` | 模块装配与出口 |
| `lexer.rs` | `Lexer`、`Source`：原始字节、引用/转义、环境展开与 buffer/file 输入特化 |
| `grammar.rs` | `Parser`、`GrammarState`：单 token lookahead、显式语法帧、条件分支与赋值时序 |
| `context.rs` | `Context`、`Builder`：纯输入状态、DFS 构建、别名续接、列表分组与逐组诊断 |
| `parse_tree.rs` | `ParseTree`：flat arena、argv 分隔、别名拼接与调试遍历 |

## 边界

- `NeedFormat` 在条件词处挂起；调用方回答后才读取下一个 token。
- `NeedAlias` 在命令入口挂起；调用方读取活别名并完成别名语法解析，再恢复构建与 alias guard。
- `EmitDiagnostic` 在原逐组输出点挂起；调用方同步输出后回复，再推进下一条命令或交付列表。
- `src/command/parser/entry.rs` 保留同步薄驱动，回答以上挂起并写回 flags/line；parser 不保存根、求值闭包或输出回调。
- 环境只在实际读取/赋值时短借，不跨挂起持有借用守卫；保留原始字节、行号、分组、错误与深树迭代析构语义。
