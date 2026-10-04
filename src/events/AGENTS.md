# src/events

事件订阅、typed notification payload、hooks 与 monitor 订阅。本文件只补充本目录的局部约束。

## 文件地图

| 文件              | 内容                                                                                          |
| ----------------- | --------------------------------------------------------------------------------------------- |
| `mod.rs`          | `EventRegistry`、`EventSink`、`EventContext`；`generation` 与 `dispatch_depth` 决定派发可见性 |
| `events.rs`       | `Events` 视图：注册、移除、`fire`                                                             |
| `payload.rs`      | `NotificationData`、`PayloadItem`/`PayloadValue`、`PayloadTarget` 的 pin 与释放               |
| `hooks.rs`        | `Hooks` 选项选择与 `run`、`HookMonitor` 的 subscription 视图与 `HookMonitorCleanups`         |
| `hook_actions.rs` | `HookActions`：记录一次触发并快照命令                                                         |
| `monitor.rs`      | `MonitorSet`/`MonitorKey`、`MonitorChange`、订阅与 deadline 检查                              |

## 派发不变量

- 一次 fire 按注册顺序调用 sink；fire 期间新增的 sink 由 generation 戳排除，本次不调用。
- fire 期间移除的 sink 之后被跳过但仍可读，只在最外层 fire 返回（`dispatch_depth` 归零）时 drop。
- 调用回调前先克隆其 `Arc` 并结束 registry 借用；回调可重入 registry，绝不在借用内调用或 drop sink。
- hook-event 成员资格是 registry 内的 `SinkRole::HookEvent` 项，不另建列表。

## Payload

- 条目按名字排序存放，外部只能按名字或 walk 读取，不读结构体字段。
- 以 `_` 开头的条目（如 `_cmdq_item`、`_hooks_monitor`）供派发器自用，`is_public` 把它们排除在公开
  walk 外。
- `PayloadTarget` 持有 `Weak<CoreState>`，drop 时只在根仍存活时解除 session/window/pane 引用。
- 读 pinned 对象字段要在 registry 借用仍有效时完成。

## Hooks 与 monitor

- hook 命令在 option 借用内只做快照，执行发生在借用结束之后；需解析的原始字节同样延后解析。
- hook 产生的队列状态带 `QueueStateFlags::NO_HOOKS`，防止 hook 递归触发 hook。
- `HookMonitor` 经 `Weak` 引用根和 state；晚于根释放时不得借用已死的根，shutdown 要清空 sink、set 与
  deadline。
- `MonitorSet` 在外部只以 `MonitorKey` 命名，`ModelRegistry` 持有 `Box`；`MonitorRef::remove`
  在 registry 借用结束后释放 owner、订阅和保留的 session。
- monitor 回调允许移除或销毁自身；被取出的对象在 registry 借用之外 drop。

## 测试导航

- 单元测试与实现相邻，位于各文件的 `#[cfg(test)]`
  模块：`mod.rs`、`events.rs`、`payload.rs`、`hooks.rs`、`monitor.rs`。
- 重入、延迟 drop 与派发顺序用例集中在 `mod.rs`；`DropWitness` 用来观察 sink 何时真正 drop。
- 改动根释放顺序时参照 `hooks.rs` 中 monitor 晚释放与 shutdown 清理的用例。
