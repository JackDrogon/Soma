# soma-terminfo

terminfo 查找与参数展开；使用入口和查找规则见 [README](README.md)。本文件只讲内部布局与局部约束。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `src/database.rs` | 数据库查找、`LoadError` 与 typed capability 查询 |
| `src/tparm.rs` | 参数展开与跨调用变量 |

## 局部约束

- `terminfokit` 只负责二进制解码与能力元数据，不采用它的数据库搜索或参数解释器。
- TTY 的 features、overrides、padding 剥除与能力快照发送由调用方拥有；本 crate 不引入 TTY owner、根状态或用户错误表示。
- client 按自己的 `TERM` 与环境读取能力，经 identify 消息把快照发给 server；server 不读取自己的 `TERM`。

## 测试归属

- 数据库与参数展开的单元测试与实现同文件；固定 ncurses fixture 在 `tests/fixtures/`，普通测试不链接 ncurses。
- 复用缓冲区的零分配组合测试在 `crates/soma-tty/src/term.rs`，使用 `soma-tty` 测试构建声明的计数分配器。
- 上述 `tests/` 与 `crates/` 路径相对于仓库根。
