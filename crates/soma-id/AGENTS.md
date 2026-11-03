# soma-id

让各上下文互相指认对象、又不必互相依赖的身份：带代际的 registry key 与 tmux 打印的公开 ID。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `model_key.rs` | 跨上下文的 typed key（`SessionKey` 等）、client pin、hook 监视与 event sink 身份、续接的 release key |
| `pane_id.rs`、`mux_id.rs` | 公开的 `%n`、`$n`、`@n` |
| `root_id.rs`、`identity.rs`、`queue_item.rs`、`log_key.rs` | 角色根身份、job 身份、队列 item 身份与完成结果 `QueueFlow`（Normal、Stop）、日志里的对象名 |
| `mode_instance.rs` | pane 上一个 mode 实例的身份，不随同一 pane 后来的 mode 复用；持有它不保活 mode |
| `resolved_target.rs` | 目标查找解析出的身份快照（tmux `struct cmd_find_state`），队列、标记目标与按目标执行的命令共用 |

## 设计约束

- 公开 ID 与内部 `*Key` 是两套标识：key 带 generation，只由签发它的 registry 解释，不输出给用户。
- 不可 Clone、无 `Drop` 的 pin 与 release key 只能被所属 owner 消费一次。
- 日志中的对象名只来自 key，不用地址。
- `QueueFlow` 只表达命令完成后的结果；future 是否等待由队列内部判断，不是跨上下文的命令返回值。
