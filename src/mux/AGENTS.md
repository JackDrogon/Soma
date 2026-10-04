# Mux 领域

## 概览

`mux/` 持有 session、window、pane、winlink 与布局模型，以及 spawn、resize、alerts 和命名逻辑。

## 文件地图

| 关注点 | 位置 |
| --- | --- |
| 公开 ID（`SessionId`/`WindowId`/`PaneId`） | `mod.rs` |
| 代际 registry、各类 `*Key`、window link/pin 计数；保留 detached pane 的 `pane_storage_keys()` 快照入口 | `model.rs` |
| session 模块 facade 与兼容重导出 | `session/mod.rs` |
| `Session` 状态；`SessionGroup`；`SessionTime` | `session/session.rs`；`session_group.rs`；`time.rs` |
| 根上的 session 编排视图 `Sessions`（`core.sessions()`：创建、销毁、pin、活动/锁定、查找、选择、renumber、theme/history 扇出） | `session/sessions.rs` |
| 根上的 group 编排视图 `SessionGroups`（成员增删与同步） | `session/group.rs` |
| registry 的 session 查询 / 成员提交视图（`registry.session_records()` / `SessionRecordsMut::new(registry)`） | `session/records.rs` / `session/records_mut.rs` |
| 按排序条件取相邻 session（`switch-client -n/-p`） | `session/selection.rs` |
| window 模块 facade 与兼容重导出 | `window/mod.rs` |
| window/pane 值类型、flags 与常量；overlay 可见区间几何 `VisibleRanges` | `window/types.rs` |
| `Window` 定义、顺序/选择/几何/zoom 查询、命名 deadline 与布局 offset 操作 | `window/state.rs` |
| 根上的 window 编排领域视图 `Windows`（创建、resize、link/unlink、focus、zoom 与选择）及对应测试 | `window/windows.rs` |
| registry 的 window/pane-order 读写视图 | `window/window_registry.rs`、`window/window_registry_mut.rs` |
| `Pane` 定义、构造与自身行为（prompt/mode 查询、base-screen 搜索、PTY resize）；resize 队列 `PaneResizes` | `window/pane.rs`；`window/pane_resizes.rs` |
| 根上的 pane 编排视图 `Panes`（`core.panes()`，含添加与销毁 pane）；registry 的 pane 查询 / 提交视图 | `window/panes.rs`；`window/pane_records.rs`、`window/pane_records_mut.rs` |
| `WinLink` 定义与自身操作；Session 侧的 winlink 查询及 map/stack 类型 | `window/winlink.rs`；`window/links.rs` |
| registry 的 winlink 读写领域视图 | `window/winlinks.rs`、`window/winlinks_mut.rs` |
| 布局值类型与 `LayoutTree` 兼容重导出（geometry 仍有域外消费者） | `window/layout_types.rs` |
| pane 几何与 `Rect<i32>` 包含判断、resize/方向查询入口 | `window/geometry.rs` |
| 活动 pane 与坐标目标选择；坐标目标枚举 `CoordinateTarget` | `window/windows.rs`、`window/state.rs`；`window/selection.rs` |
| pane focus 更新与活动 pane 重绘切换 | `window/panes.rs`、`window/windows.rs` |
| window zoom/unzoom 编排；window/pane 布局快照操作与测试 | `window/windows.rs`；`window/state.rs`、`window/pane.rs` |
| window 拥有的 zoom 布局快照 `ZoomState` | `window/zoom_state.rs` |
| window 创建、引用、销毁与命名及对应测试 | `window/windows.rs` |
| pane 创建、成员关系、引用、销毁与回收及对应测试 | `window/panes.rs`、`window/pane_records_mut.rs` |
| endpoint close barrier 与 pane/window close set | `window/close.rs` |
| pane/window respawn 查询与测试；window respawn 推进 | `window/panes.rs`、`window/windows.rs`；`window/respawn.rs` |
| pane 生命周期动作队列与 key 快照 I/O turn 分发（`IoContext::dispatch_pane_lifecycle`） | `window/dispatch.rs` |
| pane endpoint、buffer、resize 与 output fan-out | `window/io.rs` |
| pane parser、按键、paste 与 stdin file callback | `window/input.rs` |
| `WindowModeDescriptor`、callback 类型与参数 | `window/mode_descriptor.rs` |
| `ModeId` 与 deadline 身份 | `window/mode_id.rs` |
| `ModeState` 与 screen 投影 | `window/mode_state.rs` |
| `ModeCtx` 与其完整 callback API | `window/mode_context.rs` |
| 根上的 mode stack 切换、初始化、reset 与重入分发领域视图 `Modes`（`core.modes()`）及对应测试 | `window/modes.rs` |
| `WindowModeEntry` 定义、初始化状态、dispatch 深度与退出标志 | `window/mode_entry.rs` |
| pane prompt 短借用视图 `PanePrompts`；共享 prompt 身份 `PanePrompt`（临时，后续归位 `ui/pane_prompt.rs`） | `window/prompt.rs` |
| window/pane notification payload 构造（临时，后续归位 `events/payload.rs`） | `window/notifications.rs` |
| pane scrollbar 可见性、deadline 与 redraw 及对应测试 | `window/pane.rs`、`window/panes.rs` |
| pane/window 可见状态、flags、边框与状态栏外观 | `window/appearance.rs` |
| pane foreground/background 与 client theme 及对应测试；颜色分量枚举 | `window/pane.rs`、`window/panes.rs`；`window/theme.rs` |
| 布局树 `LayoutTree`、拆分与 resize；私有节点存储 `LayoutNodes` | `layout.rs`；`layout_nodes.rs` |
| 自定义布局 `CustomLayout` 的解析、候选应用与序列化；预设 `PresetLayout` 的排列 | `layout_custom.rs`；`layout_set.rs` |
| 新建 session/window/pane | `spawn.rs` |
| client 尺寸快照；显式 root/key 的 window-size 策略与延迟 resize 视图 `WindowResizes` | `resize.rs` |
| 根上的告警视图 `Alerts`：告警调度与 per-session 投递 | `alerts.rs` |

## 局部约束

- 两套标识不要混用。`$n`/`@n`/`%n` 这类公开 ID 是用户可见契约，出现在目标选择、格式和 control mode 输出里；`model.rs` 的 `*Key` 是带 generation 的内部 registry 键，只在进程内用来拒绝过期引用，不能输出给用户或拿来推导 ID。
- window 通过 `WindowOwners` 记两种计数：`links` 对应 winlink（同一 window 可链接进多个 session），`pins` 对应 `window_add_ref` 这类临时引用。两者都归零前 registry 拒绝删除（`WindowRemoveError::InUse`）。改链接或销毁路径时，retain/release 与 pin/unpin 必须成对。
- unlink 一个 winlink 不等于销毁 window。最后一个链接释放后仍需确认没有 pin，显式 kill 也要尊重其他 session 持有的链接。
- link/pane 顺序与索引查询使用 `Session`/`Window` 的 key 方法；涉及关系、alerts、group 或计数的查询使用 `ModelRegistry`。
- pane 几何和方向查询使用 `Pane::full_geometry`、`Window::adjacent_pane`；坐标命中使用 `Window::pane_at`。`pane_at` 与 `CoreState` 的 border/status 查询会读取继承选项，不得在 registry 借用中调用；focus/zoom 的状态借用必须在布局、通知和重绘前结束。
- spawn 上下文保存 session/winlink/pane key；argv/cwd/shell 保持原始字节所有权，只有调用 process API 时才建立 C string 视图。respawn 请求准备与执行显式借用 `&CoreState`，pin 的独立清理令牌用 `Weak<CoreState>` 在释放时升级一次；先校验 key 与 window index，再结束借用并执行进程、布局和通知操作。
- resize 的 client 遍历先在一个 registry 借用中复制尺寸、flags 和关系，再由纯 `ClientSizes::calculate` 按策略计算；尺寸应用与通知在借用结束后执行。同一 resize pass 复用快照缓冲，不改变手动尺寸、control limits 与延迟通知时机。
- pane prompt 的数据由 `Rc` 共享，回调通过 prompt 身份重新核对当前 owner；释放与输入回调都在 registry 借用结束后执行，根只作为借用或独立清理令牌传递。pane 输入回调接收显式 root 与 client key，不再经过 status callback 的旧指针边界。
- 默认 window 尺寸由 `default_window_size` 接收显式根与 session/window/client key 并返回 `WindowSize`；editor 完成由 pane key 取走状态，在 registry 借用结束后读取固定采样长度的原始字节并交付拥有型 `Vec<u8>`，失败仍交付空替换。
- selection/group 的修改先提交 registry 状态、结束借用，再通知或刷新；group 移除通知仍在成员删除前构造，group sync 的 linked 通知仍先于 alert flags 复制。
- 布局树由所属 window 独占：`window.layout_root()` 返回的 `LayoutNodeKey` 只能用于签发它的那棵 `LayoutTree`。布局变化后要让屏幕 scene 失效（`Window::bump_redraw_scene_generation`）。
- 自定义布局入口显式接收 `&CoreState`：`layout_dump` 接收 window key 与 unzoomed 选择并返回 `Option<BString>`，先快照 pane 元数据，再在短独占借用内序列化；`layout_parse` 接收 window key 与原始字节并返回 `crate::error::Result`（`MuxError::Layout*`）。tile 移除/插入同样接收 window key，规则在树借用前计算一次，递归不再查询 registry。
- pane 布局初始化、赋值、选择及 resize/spread 编排显式接收 `&CoreState` 和 registry key；先快照和提交几何，结束借用后再 resize 或投递通知。布局选择接收 `&Args` 并返回 `crate::error::Result`；清理 pane cell 的根借用沿 `Window::clear_layout` 显式传递。没有 layout cell 的 pane 必须在读取 `pane-border-status` 前跳过；浮动 resize 的拒绝是 `MuxError` 的 kind，前缀（`size `/`adjustment `）由命令层的 `CommandError` kind 加。
- 生命周期与布局的真实 PTY 契约分别由 `tests/e2e/lifecycle-contracts.sh` 和 `tests/e2e/layout-contracts.sh`（`just layout-contracts`）覆盖；改 link/pin、kill、detach 或布局时先跑对应脚本。
