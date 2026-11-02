# soma-timer

定时器的纯数据记录表：没有事件循环、不持有 `Sleep`、不读时钟。每个领域用自己的种类与 owner 建一张表，所有表共用角色唯一的
同刻次序分配器；等待由调用方统一做，到期记录按 `(到期时刻, 次序)` 取出。只依赖标准库。

## 公开接口

| 项 | 作用 |
|---|---|
| `TimerKind` | 领域定义的定时器种类，带 `Owner` 类型与「种类属于哪个 owner」的规则 |
| `Deadlines<K>` | 一张记录表：布设、取消、转移、按 owner 清除、`next_due`、按修订截止点 `pop_due` |
| `DispatchOrders`、`DeadlineDispatchOrder` | 角色唯一的同刻次序分配器与它签发的次序 |
| `DueDeadline<K>`、`DeadlineRevision` | 到期记录（owner、种类、修订）；布设的修订号与一轮的截止点 |
| `TimerTable<K>`、`Timers<'a, K>` | 放进 `RefCell` 的表；表加次序分配器加本轮时刻的布设视图 |
| `TurnTime` | 本轮采样的单调时刻，布设的到期时刻从它算 |

```rust
use std::time::{Duration, Instant};

use soma_timer::deadlines::{DispatchOrders, TimerKind};
use soma_timer::timer_table::{TimerTable, Timers};
use soma_timer::turn_time::TurnTime;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Owner(u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Blink,
}

impl TimerKind for Kind {
    type Owner = Owner;

    fn belongs_to(self, _owner: Owner) -> bool {
        true
    }
}

let table = TimerTable::<Kind>::default();
let orders = DispatchOrders::default();
let turn = TurnTime::new(Instant::now());
let timers = Timers::new(&table, &orders, turn.now());
timers.arm(Owner(1), Kind::Blink, timers.new_order(), timers.now() + Duration::from_millis(500));

// The driver sleeps until the earliest due time across every table, samples the turn, then pops.
let due_at = table.records().borrow().next_due().unwrap();
turn.sample(due_at);
let cutoff = table.records().borrow().revision_cutoff();
let due = table.records().borrow_mut().pop_due(turn.now(), cutoff).unwrap();
assert_eq!((due.owner, due.kind), (Owner(1), Kind::Blink));
```

## 测试

```sh
just test-lib          # 含 -p soma-timer
```

各项的契约与可运行示例见 rustdoc；为什么定时器拆成按领域的表、由 driver 统一等待，见
[计划 §5](../../plans/crate-decoupling.md)，维护约束见 [AGENTS.md](AGENTS.md)。
