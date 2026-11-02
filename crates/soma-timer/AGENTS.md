# soma-timer

角色定时器的纯数据表（上游 `evtimer` 去掉事件循环的部分）：种类、记录表与角色共享的同刻次序分配器。使用入口见
[README](README.md)；本文件只讲内部布局与局部约束。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `deadlines.rs` | `TimerKind`、`Deadlines<K>`、`DueDeadline<K>`、`DeadlineRevision`、`DeadlineDispatchOrder`、`DispatchOrders` |
| `timer_table.rs` | `TimerTable<K>`（记录表放进 `RefCell`）与 `Timers<'a, K>`（表、次序分配器加回合时刻，供 owner 布设） |
| `turn_time.rs` | `TurnTime`：本轮采样的单调时刻（墙钟在 `soma-runtime` 的 `TurnClock`） |

## 设计约束

- 只有数据，只依赖标准库：不持有 `Sleep`，不读时钟，时间类型是 `std::time::Instant`。等待由 app 的 driver 统一做；
  布设的到期时刻从调用方传入的回合时刻（`Timers::now()`）算，见 [计划 §5](../../plans/crate-decoupling.md)。
- 不出现领域词；种类与 owner 由各领域定义。
- 派发顺序是 `(到期时刻, 次序)`；次序由角色唯一的 `DispatchOrders` 分配，多表合并后的顺序才与单表一致。
