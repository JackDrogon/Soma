# soma-turn

单个角色的回合边界工具：共享本回合的墙钟采样，用统一的 fence 与唤醒注册承接待处理工作，按回合起点的截止数量消费队列，
在 safe point 处理延迟回收，并按阶段运行任务。依赖标准库、`async-task` 与 `soma-slots`，不提供事件循环；
角色 driver 决定何时运行回合，任务只在创建它们的线程运行与析构。

## 公开接口

| 项 | 作用 |
|---|---|
| `TurnClock` | 发布并读取本回合共享的墙钟采样 |
| `PendingWork` | 待处理工作的关闭 fence 与唤醒注册 |
| `TurnQueue<T>` | 按固定截止数量消费的 FIFO；消费期间入队的工作留到下一回合 |
| `DeferredFrees<T>` | 入队后唤醒角色，在安全回合边界消费回收请求 |
| `release_queue::ReleaseQueue<T>` / `ReleaseSender<T>` | guard 析构经弱发送端提交释放事实并唤醒；角色在回合边界 FIFO 应用，析构不重入角色状态 |
| `Phase` | 调用方命名的阶段索引，不含领域阶段常量 |
| `Spawner` | 可克隆且 `Send + Sync` 的任务入口；任务创建仍在 driver 线程 |
| `Scheduler` | driver 独占的家阶段 FIFO；每阶段配额；`spawn_io_loop` 启动的读写循环每回合至多运行一次 |
| `Scope` | 任务的取消所有权；关闭或丢弃即取消，future 在后续调度时析构；调度器已析构时立即释放 |
| `task_census::live_tasks` | 仅供诊断，在 `soma_internal_resource_probe` cfg 下统计本线程仍存在的任务 future，包含已取消但尚未析构的 future，不含已完成的任务 |
| `Conditions` / `CondRef` | 状态记录之外的条件表与非持有引用；先检查状态再等待 |
| `completion::completion<T>` / `Completer<T>` / `Completion<T>` | 单线程单次结果：领域持完成端，命令等待 `Option<T>`；完成端未发送即丢弃返回 `None`，等待端丢弃放弃结果 |
| `wake_set::WakeSet<K>` | key 的 waker 只去重记录唤醒并通知 driver；driver 按首次唤醒次序取走 key，自行 poll owner |

```rust
use soma_turn::deferred_frees::DeferredFrees;
use soma_turn::pending_work::PendingWork;

let pending = PendingWork::default();
let frees = DeferredFrees::default();
frees.push("first", &pending);
let mut remaining = frees.turn_cutoff(8);
frees.push("next turn", &pending);
assert_eq!(frees.pop(&mut remaining), Some("first"));
assert_eq!(frees.pop(&mut remaining), None);
let mut remaining = frees.turn_cutoff(8);
assert_eq!(frees.pop(&mut remaining), Some("next turn"));
```

阶段调度示例（同一示例在 crate rustdoc 中作为 doctest 验证）：spawn 顺序不决定跨阶段的运行顺序。
driver 每回合先调用 `begin_turn`；任务只持有 `Spawner`，因此可以在 `drain` 期间继续 spawn。

```rust
use std::cell::RefCell;
use std::rc::Rc;

use soma_turn::scheduler::{Phase, Scheduler};
use soma_turn::scope::Scope;

let mut scheduler = Scheduler::new(2);
let spawner = scheduler.spawner();
let mut scope = Scope::default();
// The caller and its thread-local tasks share only the observation log.
let order = Rc::new(RefCell::new(Vec::new()));
for (phase, name) in [(Phase::new(1), "later"), (Phase::new(0), "first")] {
    let task_order = Rc::clone(&order);
    spawner.spawn(&mut scope, name, phase, async move {
        task_order.borrow_mut().push(name);
    });
}
scheduler.begin_turn();
assert_eq!(scheduler.drain(Phase::new(0), 8), 1);
assert_eq!(*order.borrow(), ["first"]);
assert_eq!(scheduler.drain(Phase::new(1), 8), 1);
assert_eq!(*order.borrow(), ["first", "later"]);
```

## 测试

```sh
just test-lib          # 含 -p soma-turn
```

各项的契约与可运行示例见 rustdoc，维护约束见 [AGENTS.md](AGENTS.md)。
