# soma-turn

单个角色的回合工具与任务调度：回合时钟、待处理工作的 fence 与唤醒、分批队列、safe point 回收、阶段调度、作用域与条件。使用入口见
[README](README.md)；本文件只讲内部布局与局部约束。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `turn_clock.rs` | `TurnClock`：每回合共享的墙钟采样 |
| `pending_work.rs` | `PendingWork`：待处理工作的关闭 fence 与唤醒注册 |
| `turn_queue.rs` | `TurnQueue<T>`：按回合起点的截止数量分批消费的 FIFO |
| `deferred_frees.rs` | `DeferredFrees<T>`：在安全回合边界消费的回收请求 |
| `release_queue.rs` | `ReleaseQueue<T>` 与弱发送端 `ReleaseSender<T>`：guard 析构提交释放事实，角色在回合边界应用 |
| `scheduler.rs` | `Phase`、`Spawner`、`Scheduler`：按家阶段排队，读写循环（`spawn_io_loop`）每回合至多运行一次 |
| `scope.rs` | `Scope`：任务的取消所有权，清理完成的任务句柄 |
| `task_census.rs` | 诊断 cfg 下按线程计数仍存在的任务 future；普通构建不包装 future |
| `condition.rs` | `Conditions`、`CondRef`：与状态记录分离的 level-triggered 条件等待 |
| `completion.rs` | `completion`、`Completer<T>`、`Completion<T>`：单线程单次完成源；发送端丢弃返回 `None`，接收端丢弃放弃结果 |
| `wake_set.rs` | `WakeSet<K>`：按首次唤醒次序去重记录 key，锁外唤醒 driver，由 driver 排空并 poll owner |
| `test_fixtures.rs` | 私有测试夹具：基于 `std::task::Wake` 的唤醒计数器 |

## 设计约束

- 依赖标准库、`async-task` 与 `soma-slots`。
- 不出现 Soma 领域词；工作内容与 owner 由调用方定义。
- 任务只在创建它们的单个线程运行与析构；`Spawner` 可共享，调度器只由角色 driver 持有。
- 调度器析构时释放仍持有的每个 future；析构后收到的 runnable 也立即在 inbox 锁外释放，不再入队。
- 不决定何时运行回合；角色 driver 在每回合先调用 `begin_turn`，再按自己定义的阶段次序与配额调用 `drain`。
- 唤醒只入队；释放 inbox 锁或条件表借用之后再唤醒，不在通知或作用域关闭时执行任务。
