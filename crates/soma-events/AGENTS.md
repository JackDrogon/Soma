# soma-events

事件订阅、typed 通知载荷、hook 与 monitor 订阅（上游 `notify.c`、`hooks` 相关代码、monitor）。events 只注册 sink、
构造载荷和产出 hook 调用；派发执行在 `soma-server/src/event_dispatch.rs`，hook 命令的插入在 server。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `event_registry.rs` | sink 存储与派发游标；sink 是封闭的 `SinkKind`，不存回调 |
| `events.rs` | `Events` 视图：注册、移除 sink 与 hook 注册的唯一规则 |
| `events_borrow.rs` | events 生产代码的唯一借用包 `EventsBorrow` |
| `event_dispatch_state.rs`、`event_monitor_state.rs` | 派发状态；monitor set 的 owner 存储 |
| `payload/` | `Notification` typed 事件、载荷数据与 window/pane 通知的构造 |
| `hooks/` | `Hooks` 视图与一次触发的快照、hook 监视的状态、注册表与释放 |
| `monitor/` | monitor 订阅：订阅集合、单个订阅、目标历史、解析与扫描 |

## 设计约束

**派发**
- 一次 fire 按注册顺序调用 sink；fire 期间新增的 sink 由 generation 排除，本次不调用。
- fire 期间移除的 sink 之后被跳过但仍可读，最外层 fire 返回时才 drop。
- 游标每次只取下一个 sink 并结束 registry 借用；执行完一个才取下一个，sink 可以重入 registry。

**载荷**
- 条目按名字排序，外部只能按名字或游标读取；以 `_` 开头的条目供派发器自用，不进入公开 walk。
- 载荷只存 key，不 pin 对象，读字段时在读取点解析；生产者构造后立即派发。

**hook 与 monitor**
- hook 命令在 option 借用内只做快照，借用结束后、下一个 sink 之前同步编译；语法规则只在 `soma-parser`。
- hook 产生的队列状态带 `NO_HOOKS`，防止 hook 递归触发 hook。
- hook 监视的释放全部显式：config 交回的租约由调用方立即经 `release_hook_monitor` 释放。
- monitor 回调可以移除或销毁自身；被取出的对象在 registry 借用之外 drop。
