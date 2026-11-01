# soma-parser

命令语言的解析机器（上游 `cmd-parse.y`）：词法、语法、显式帧栈与可恢复的挂起协议。语言值与规格在 `soma-language`；
根状态、格式求值与输出不进入解析机器。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `lexer.rs` | 词法：原始字节、引号与转义、环境展开、buffer/file 输入 |
| `grammar.rs` | 语法：单 token lookahead、显式语法帧、条件与赋值时序 |
| `context.rs` | 构建：DFS 构建、别名续接、列表分组与逐组诊断 |
| `parse_tree.rs` | 扁平 arena 的解析树 |

## 设计约束

- 需要外部信息时挂起，由调用方回答后继续：`NeedFormat`（条件词）、`NeedAlias`（命令入口）、`EmitDiagnostic`（原逐组输出点）。
  parser 不保存根、求值闭包或输出回调；回答挂起的同步薄驱动在 `soma-command` 的 parser 入口。
- 环境只在实际读写时短借，不跨挂起持有借用。
- 保留原始字节、行号、分组、错误与深树的迭代析构语义。
