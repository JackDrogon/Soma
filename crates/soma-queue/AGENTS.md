# soma-queue

命令队列的状态机数据（上游 `cmd-queue.c`、`cmd-wait-for.c` 的数据部分）。它单独成 crate，是因为 hooks、format、mux、
client、ui 都要读写 item 事实，而它们不能依赖 `soma-command`。本 crate 不执行命令、不调 handler、不读 client 或 mux 的
实时状态。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `queue_store.rs` | 队列顺序、item 所有权、执行序号与列表组号签发 |
| `queue_item.rs`、`queue_item_batch.rs` | 一个 item（命令或续接、目标、生命周期）；未入队的 item 批次 |
| `queue_state.rs` | 同一命令列表的 item 共享的 flags、事件、当前目标与格式 map |
| `queue_owner.rs`、`item_order.rs` | global/client 队列的 owner 身份；item 的先后顺序 |
| `continuation.rs` | 队列到达时执行一次的封闭续接 |
| `prepared_command.rs` | 预备命令的数据 |
| `wait_for_state.rs`、`wait_state.rs` | wait-for 的命名 channel 与 event waiter |

## 设计约束

- 本 crate 只存数据、做数据步骤；执行、续接的分派与取消在 `soma-command/src/queue/`，准入（取 client pin）在
  `soma-client`。queue 只转移 pin，不签发也不释放。
- 新续接只加 `Continuation` 变体，不引入函数槽或 `Any`；带资源的变体只携 release key，由所属领域释放。
- 当前目标与查找 flags 是两个独立的值，两次提交之间不插入回调、I/O 或重入点。
- 格式 map 只收拥有型字节，后写覆盖同名键；queue 不依赖 format。
