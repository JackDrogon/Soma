# soma-error

全仓唯一的用户可见错误 `Error`/`Result`、`Code` 与固定的 tmux 措辞。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `error.rs` | `Error`、`Code`、`Message` 渲染与各上下文的错误族 |
| `error/bytes.rs` | 消息组装用的 `ByteWriter` |
| `error/sink_bytes.rs` | sink 看到的完整消息（截到首个 NUL），与对照 C 输出的逐字节测试 |

## 设计约束

- 只依赖 std、`bstr`、`xerror`、`soma-text`；字段是字节、数字、`io::Error`、装箱的 `Error` 或本 crate 定义的小枚举，不引用任何上下文的类型。
- 各上下文的错误族按 `plans/crate-decoupling.md` C 阶段回到所属 crate，经 `From` 进入 `Error`。
