# src/events

事件订阅、typed notification payload、hooks 与 monitor 订阅。本文件只补充本目录的局部约束。

## 文件地图

| 文件 | 内容 |
| --- | --- |
| `mod.rs` | 模块装配与 re-export |
| `event_registry.rs` | `EventRegistry`：sink 存储，`generation` 与 `dispatch_depth` 决定派发可见性；`EventSink` 存封闭的 `SinkKind`（`Control`、`HookEvent`、`HookMonitor(key)`、`WaitFor(QueueItemId)`，以及只在测试构建可构造的 `Probe`）；同步游标 `begin_dispatch`/`next_sink`/`finish_dispatch`；sink 身份 `EventSinkKey` 定义在 `src/kernel/model_key.rs`（queue 的 wait-for 只存这个值），generation 只由本 registry 签发和解释 |
| `events_borrow.rs` | `EventsBorrow<'a>`：events 生产代码的唯一借用包（字段私有：一份 `MonitorBorrow` 加 dispatch、hook monitor 注册表；`formats()`、`clients()`、`mux()`、`queue()`、`turn_clock()` 沿主干投影），只在 `CoreState::events_borrow()` 装配；events 不点名根。只读模型的 payload 构造收更窄的 `MuxBorrow`，client-key 校验收 `&ClientState` |
| `events.rs` | `Events` 视图（只持 `&EventDispatchState`，不能取回根）：注册（`add_sink(name, SinkKind)`，C `events_add_sink`）、移除与游标；派发执行在 `src/server/event_dispatch.rs::fire`（C `events_fire`），events 自身不派发；具体 registry 输入的 `register_hook` 是 hook 注册唯一规则，`Events::add_hook` 委托它；测试探针 `probe` 是一对互斥模块（`cfg(any(test, feature = "test-support"))`）：生产版 `Probe` 为空枚举，测试版 `Probe` 只存类型擦除的观察者（`Probe::new`、`get::<T>()`），events 不点名 server；带 server 输入的 `EventContext`、构造 `sink(closure) -> SinkKind` 与运行入口在 `src/server/test_support.rs::probe`，由 server `fire` 执行（不给 `Events` 加测试方法） |
| `payload/mod.rs` | 模块装配与 re-export |
| `payload/notification.rs` | `Notification` typed 事件（client 事件的 target 由调用方经 client 求出后传给 `NotificationData::for_client`，events 不读 client；session-change 发布在 `src/server/client_session.rs`） |
| `payload/notification_data.rs` | `NotificationData`：一次事件的值与目标、名字排序与 walk；私有 `PayloadItem`、`PayloadValue`（有名条目与其值，对象只存 key）与 `PayloadTarget`（session/window/pane key 与当场采样的 `window_index`）。载荷不 pin 对象：生产载荷都是构造后立即 `fire`、返回前 drop，派发期间没有 sink 同步销毁对象（`mux.md` §8 第 1 条） |
| `payload/window_notifications.rs` | pane/window notification 构造，只返回 `Notification`，由调用方经 server `fire` 派发（输入通知接收 server 执行器解析的 target 与 emulator 采样事实）、活动 pane、移动与 mode/prompt 变化适配（`PaneModeNotification`、`PanePromptNotification`） |
| `hooks/mod.rs` | 模块装配与 re-export |
| `hooks/hooks.rs` | `Hooks` 视图（全部 impl：`run`、`insert_event`、选项选择、`add_monitor`/`with_monitor_options`）与 `HookMonitorSpec`；私有 `HookData`（一次触发的目标快照、展开/原点解析，产出按 option 序的 `HookInvocation { anchor, state, steps: Insert | Report }`，插入与报错由 `src/server/hook_invocations.rs::execute` 执行）、`HookActions`/`HookAction`（记录一次触发并快照命令）；queue 事实（目标、client、NO_HOOKS、running）直接读 `QueueStore`；`hooks_event`、`hooks_valid_event_name` |
| `hooks/hook_options.rs` | `HookOptionTarget`：被监视 hook 选中的全局或本地 option store |
| `hooks/hook_monitor.rs` | `HookMonitor<'a>`：按 option 租约的 `HookMonitorKey` 从注册表借出的元数据视图（kind/id/format 与当前 set key） |
| `hooks/hook_monitor_state.rs` | `HookMonitorState`（注册表独占，不共享、无弱根）、唯一释放入口 `release_hook_monitor(EventsBorrow, OptionMonitor)`（C `hooks_monitor_free`：取出记录 → 先 `Events::remove_sink` 后 `MonitorRef::remove` → drop 记录）；monitor report 的载荷构造 `hooks_monitor_notification`（C `hooks_monitor_cb` 的构造部分，返回 `Option<Notification>`，由 `src/server/monitor_reports.rs` 派发）与 sink `hooks_monitor_hook`（返回 `Option<HookInvocation>`；载荷标记只存 key，查不到即空操作） |
| `hooks/hook_monitor_registry.rs` | `HookMonitorRegistry`：events 拥有的 hook 监视注册仓库（`HookMonitorKey` → `HookMonitorState`），根持有；shutdown 由根按注册表顺序逐个显式释放 |
| `monitor/mod.rs` | 模块装配与 re-export |
| `monitor/monitor_set.rs` | `MonitorSet`：一个 client/session 的订阅与 timer，存封闭的接收方 `MonitorRecipient`（`Control` 或 `HookMonitor(HookMonitorKey)`，不存回调）；`MonitorItems`：按名字字节序存放的订阅；`monitor_create_client`（隐含 `Control`）、`MonitorSet::for_session`（隐含 `HookMonitor`） |
| `monitor/monitor_borrow.rs` | `MonitorBorrow`：扫描与订阅操作的具体借用（字段私有：一份 `FormatBorrow` 加 monitor 仓库；`clients()`、`mux()` 投影），由根 `CoreState::monitor_borrow()` 唯一装配 |
| `monitor/monitor_item.rs` | `MonitorItem`：单个订阅及其历史 |
| `monitor/monitor_ref.rs` | `MonitorRef`（只借 `MonitorBorrow`，不持根）：注册/移除、动态目标解析、generation sweep 和 deadline arm；扫描 `reports(now)`（C `monitor_timer`）用 `gen` 块逐条产出拥有型 `MonitorChange`（带接收方），`yield` 就是 C 调回调的点，调用方交付完才取下一条，之后照旧重查订阅、context 与 link；私有 `MonitorContext`（展开身份）、`MonitorLink`（winlink 快照）、`MonitorObservation`、`MonitorEntity` |
| `monitor/monitor_targets.rs` | `MonitorTargets`、`MonitorTargetKey`、`MonitorTarget`：按 `(id, idx)` 排序的目标历史存储 |
| `monitor/subscription.rs` | `MonitorSubscription`、`MonitorTargetKind` 与解析入口 `monitor_parse` |
| `event_monitor_state.rs` | `EventMonitorState`：monitor set 的 owner 存储，按值放在 `SlotMap<MonitorKey, MonitorSet>`（`CoreState.monitors`，经 `with_monitors_mut` 借用） |
| `test_support.rs` | 给本 crate 与别的 crate 测试用的夹具（`cfg(any(test, feature = "test-support"))`）：`EventsFixture`（`FormatFixture` 加 monitor set、sink registry、hook 监视三个仓库；`borrow()` 按根的方式装配 `EventsBorrow`，不派发）；只为测试转调 `pub(crate)` 项的函数按类型分组（`event_monitor_state`、`event_registry`、`monitor`、`notification_data`、`hooks`），定义在各项旁的 `test_hooks` |
| `monitor/test_support.rs` | monitor 测试共用的 `key`、`walked_names`、`visited`（仅 `cfg(test)`） |

## 派发不变量

- 一次 fire 按注册顺序调用 sink；fire 期间新增的 sink 由 generation 戳排除，本次不调用。
- fire 期间移除的 sink 之后被跳过但仍可读，只在最外层 fire 返回（`dispatch_depth` 归零）时 drop。
- 游标每次只取下一个 sink 的 `SinkKind`（克隆出来）并结束 registry 借用；server 执行完这一个才取下一个，sink 可重入 registry，绝不在借用内执行或 drop sink。
- hook-event 成员资格是 registry 内的 `SinkKind::HookEvent` 项，不另建列表。

## Payload

- 条目按名字排序存放，外部只能按名字、游标 `public_fields`（C `event_payload_first`/`_next`，逐项在读取点渲染）或 walk 读取，不读结构体字段。
- 以 `_` 开头的条目（如 `_cmdq_item`、`_hooks_monitor`）供派发器自用，`is_public` 把它们排除在公开
  walk 外。
- 载荷只存 key，读对象字段时在读取点经 registry 解析，并在借用内完成；载荷没有 `Drop` 副作用，也不持弱根。
- 新增载荷生产者必须构造后立即派发；若要在派发前释放被命名对象的最后引用，先停下来按 `mux.md` §8 第 1 条设计（`Reclaim`）。

## Hooks 与 monitor

- hook 命令在 option 借用内只做快照，执行发生在借用结束之后。需解析的原始字节由 `hooks/hooks.rs` 的本地薄驱动 `HookParser`
  在结束 option 借用之后、下一个 sink 之前同步编译（`NeedFormat` 用 hook 原点的 format 数据，`NeedAlias` 读 config，诊断在原点报告），
  不延后到队列执行；语法规则只在 `src/parser/`。
- hook 产生的队列状态带 `QueueStateFlags::NO_HOOKS`，防止 hook 递归触发 hook。
- hook 监视的释放全部显式（decision 004）：config 的 `OptionMonitor` 是不可复制、无 `Drop` 的租约；`OptionStore::unset`/`remove`/`take_monitors`
  把租约交回调用方，调用方在 store 借用结束后立即 `release_hook_monitor`（值先于监视释放，同 C `options_remove`）；session/window/pane 回收在 drop owner 前释放，
  shutdown 清空 sink、set 与 deadline。
- `MonitorSet` 在外部只以 `MonitorKey` 命名，`EventMonitorState` 的 `SlotMap` 按值持有它；`MonitorRef::remove`
  在 registry 借用结束后释放 owner、订阅和保留的 session。
- monitor 回调允许移除或销毁自身；被取出的对象在 registry 借用之外 drop。

## 测试导航

- 单元测试在 soma-events 自己的 lib 测试目标里跑，只用本层夹具 `EventsFixture` 与下层；与实现相邻，位于各文件的 `#[cfg(test)]`
  模块：`event_registry.rs`、`events.rs`、`payload/notification.rs`、`payload/notification_data.rs`、
  `hooks/hooks.rs`、`hooks/hook_monitor_state.rs`、`monitor/monitor_set.rs`、
  `monitor/monitor_targets.rs`、`monitor/subscription.rs`、`monitor/monitor_ref.rs`。
- hook 事件注册与 sink 延迟 drop 在 `event_registry.rs`；经 server `fire` 的派发顺序、重入与自移除用例在
  `src/server/event_dispatch.rs`，经命令队列执行 hook 命令的在 `src/command/queue/queues.rs`。
- monitor 排序与 sweep 单测在 `monitor/monitor_set.rs`、`monitor/monitor_targets.rs`，parser 在
  `monitor/subscription.rs`；动态值/策略、callback 重入、generation 与 deadline 单测在
  `monitor/monitor_ref.rs`。monitor 测试共用的 `key`、`walked_names`、`visited` 只定义在 `monitor/test_support.rs`。
- 改动根释放顺序时参照 `hooks/hook_monitor_state.rs` 中 monitor 晚释放与 shutdown 清理的用例。
