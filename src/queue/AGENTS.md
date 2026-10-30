# Queue 上下文

命令队列的状态机数据，对应固定 tmux 基线 `cmd-queue.c`（及 `cmd-wait-for.c`）的数据部分：共享状态、队列 owner、item 顺序、
item 记录与 batch、item 存储与生命周期、封闭续接值、wait-for 阻塞数据。它存在的原因是 hooks、format、mux、client、ui 都要读写 item 事实，而它们不能依赖 command。
生产代码只依赖 `language`、`kernel`、`platform`、`text`；不执行命令、不调用 handler、不读 client/mux 的实时状态。

## 文件地图

| 关注点 | 位置 | C 对应 |
| --- | --- | --- |
| 模块装配与 crate 内重导出 | `mod.rs` | 无 |
| 同一 command list 的各 item 共享的 queue flags、事件、当前目标（`ResolvedTarget` 与独立的 lookup `FindFlags`）与已解析格式字节 map；`new`/`copy` 的目标有效性由调用方判定 | `queue_state.rs`（`QueueState`、`QueueStateFlags`） | `struct cmdq_state`、`cmdq_new_state`、`cmdq_copy_state`、`cmdq_add_format(s)` |
| 预备命令的数据 `PreparedCommand`（保留的 `ClientPin`、块命令 list、命令字节、纯值解析来源 `PreparedOrigin`：parse flags/file/line/item/client 与 `ResolvedTarget` + `FindFlags`）；无 `Drop`，`take_pin` 交出 pin 由调用方经 `client::ClientPins` 释放；准备与实例化行为在 `src/command/args/prepared_command_state.rs` | `prepared_command.rs`（`PreparedCommand`、`PreparedOrigin`） | `arguments.c` 的 `args_command_state` |
| global/client 队列的 owner 身份（不访问 client 仓库） | `queue_owner.rs`（`QueueOwner`） | `cmd-queue.c` 的队列选择 |
| `QueueItemId` 的前后顺序与当前头项选择；不拥有 item、不执行效果，非空析构为错误 | `item_order.rs`（`ItemOrder`） | `struct cmdq_list`、`cmdq_free` |
| 队列到达时执行一次的封闭续接（15 个变体，只含 kernel 值；带资源的变体只携不可 Clone 的 release key，由所属领域 owner 释放） | `continuation.rs`（`Continuation`） | `cmdq_get_callback` 的各回调 |
| 一个队列 item：命令 list 下标或 take-once 续接、client/目标（kernel 的 `ResolvedTarget` 与 `FindFlags`）、组号、生命周期（Pending/Fired/Waiting）与延迟完成；queue 与 deferred 各持一个 kernel `ClientPin`，由取出步骤交还 command 显式释放，item 无 `Drop`；`QueueItemId` 分配器 | `queue_item.rs`（`QueueItem`、`QueueItemKind`、`ItemLifecycle`、`DeferredCompletion`、`allocate_queue_item_id`） | `struct cmdq_item`、`enum cmdq_type` |
| 尚未入队的 item 批次与两个构造 | `queue_item_batch.rs`（`QueueItemBatch`、`cmdq_get_command`、`cmdq_get_error`） | `cmdq_get_command`、`cmdq_get_error` |
| 队列顺序、item 所有权与执行序号、list 组号签发 `list_groups()`（`language::ListGroupIssuer`，command 与 events 共用）；“item 是否 current”的唯一规则 `is_current(id, client_is_active)`（client 活跃由调用方给出；与 client 活跃组合的规则在 `client::QueueAdmission::is_current`，command 与 events 都委托它）；`continue_item` 只解除等待；借用内只读写数据，移除的 owner 交调用方在借用外释放（由 `CoreState` 按值持有，字段紧挨 `command_state` 之前） | `queue_store.rs`（`QueueStore`） |
| wait-for 阻塞数据：命名 channel（waiters/lockers FIFO、locked、woken）与 event waiter（item、kernel `EventSinkKey`、名字/filter/verbose）；纯步骤返回调用方要 continue 的 item 与要移除的 sink（`into_release`），不调 events 或 command；`WaitState` 是根持有的 RefCell owner | `wait_for_state.rs`（`WaitForState`、`WaitChannel`、`WaitEventItem`）、`wait_state.rs`（`WaitState`） | `cmd-wait-for.c` 的 `struct wait_channel`、`struct wait_event_item` | `cmdq_append`/`cmdq_insert_after`/`cmdq_remove`/`cmdq_remove_group` 的数据部分 |

| 本 crate 与上层测试的夹具（`cfg(any(test, feature = "test-support"))`）：互不相同、无存储持有的 item 身份 `item_ids`，按准入同样方式造的未入队 item `allocate_item`，item 所执行命令的测试读取 `item_command`；`QueueStore`、`QueueItemBatch` 的 `items(_mut)` 用同一门控给上层测试见证存储 | `test_support.rs` | 无 |

## 局部约束

- 执行（`cmdq_next`、handler 分派、`CmdCtx`）以及续接的取出、分派与取消都在 `src/command/queue/`；本目录只存数据与做数据步骤，不执行也不释放领域资源。
  `FindState` 留在 command，与 item 的 kernel 目标值只在 command 边界转换（`FindState::from_target`、`snapshot`）。
- 准入（为每项取 client pin 再交 store）在 `src/client/queue_admission.rs`：queue 看不见 client。本目录只转移 pin，不签发也不释放。
- 新续接只加 `Continuation` 变体，不得引入函数槽、`Any` 或测试专用变体；带资源的变体携 `kernel/model_key.rs` 的 release key。
- 当前目标与 lookup flags 是两个独立的值；两次提交之间不得插入回调、IO 或重入点。
- 格式 map 只收拥有型字节；不导入 `FormatTree`，调用方在原点传入已解析条目，后写覆盖同名键。
