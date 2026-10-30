# Mux 领域

## 概览

`mux/` 持有 session、window、pane、winlink 与布局模型，以及 spawn、resize、alerts 和命名逻辑。

## 文件地图

| 关注点 | 位置 |
| --- | --- |
| 模块装配与重导出（子目录 `mod.rs` 同样只做装配） | `mod.rs`、`layout/mod.rs`、`session/mod.rs`、`spawn/mod.rs`、`window/mod.rs` |
| 公开 ID（`SessionId`/`WindowId`/`PaneId`） | `ids.rs` |
| 选项的实时读门面：`OptionViews<'a>{mux, globals}`（`CoreState::option_views()` 装配，Copy，不持根、不快照）按 owner 短借 registry 或 global cell，每次读取现查父链（pane → 当前 window → global-window；window → global-window；session → global-session）；`OptionView` 是完整读协议（继承读取、`number`/`string`/`command`、样式解析与 literal 缓存、动态名字 `find_text`），读闭包不得重入 | `options/option_views.rs`、`options/option_view.rs`（`options/mod.rs` 装配） |
| 代际 registry `ModelRegistry`、window link/pin 操作、winlink 读视图 `WinLinks`；保留 detached pane 的 `pane_storage_keys()` 快照入口（各类 `*Key` 在 `src/kernel/model_key.rs`） | `model_registry.rs` |
| 同一 registry 借用内的目标关系导航 `TargetNavigator`（`ModelRegistry::targets()`；`session_target`、`winlink_target`、`session_window_target`、`window_target`、`winlink_pane_target`、`pane_target`、`default_target`、`mouse_target`）与 session 偏好 `SessionChoice` | `target_navigator.rs` |
| mux 状态段 `MuxState`（`CoreState` 按值持有）：registry cell、非持有 marked target 与有效性/匹配/设置规则、alert 状态；`borrow_registry` 是与 `MuxBorrow::with_registry` 同规则（拒绝嵌套共享借用）的短查询入口 | `mux_state.rs` |
| 非持有标记快照 `MarkedTarget`：保留 partial/stale key 与初始/清空 index 的区别，不引用 command 查找策略 | `marked_target.rs` |
| 共享 owner 容器与 link/pin 计数；代际 slot 存储 | `src/kernel/owners/`；`crates/soma-slots/`（经 `kernel::slots` 重导出） |
| `Session` 聚合根、`SessionTime`、winlink 顺序/相邻查询（上游 `session.c`） | `session/session.rs` |
| `SessionGroup` 状态与成员操作（上游 `session.c`） | `session/session_group.rs` |
| 根上的 session 门面 `Sessions`（`Sessions::new(mux)`：创建数据步骤 `register_session`/`finish_session_creation`（中间的 ui 状态缓存更新由 `src/server/session_lifecycle.rs::create_session` 编排）、pin/unpin、回收数据步骤 `take_reclaimable_session`（检查与日志后交回 owner，编排在 `src/server/session_lifecycle.rs`）、活动/锁定（到期判定 `due_lock_session`，锁定用例在 `src/server/session_lock.rs`）、查找、renumber 的数据步骤（编排与旧 link 释放在 `src/server/session_links.rs::renumber_windows`）、theme/history 扇出；不发通知的数据步骤 `link_window`、`commit_current`、`retire`、`clear_history`、`remove_history`、`clear_link_alerts`、`take_links`）；按排序条件取相邻 session（`session_adjacent`，`switch-client -n/-p`）。attach/detach/destroy/选择用例在 `src/server/session_links.rs` | `session/sessions.rs` |
| group 数据门面 `SessionGroups`（只持 `MuxBorrow`：`ensure`、`add_member`、`remove_member`、`copy_link_alerts`、`remap_current_and_history`）；registry 的 session 成员提交视图 `SessionRecordsMut`。成员增删通知与同步用例在 `src/server/session_groups.rs` | `session/session_groups.rs` |
| registry 的 session 查询视图 `SessionRecords`（`registry.session_records()`） | `session/session_records.rs` |
| session、winlink 与 pane 的纯排序键和快照；session 排序查询 `sort_get_sessions` 直接借用 `MuxState`，不读取 `CoreState` | `sort.rs`（共享排序值与 rank 排序在 `src/kernel/sort.rs`；其余查询入口暂留 `src/ui/sort.rs`） |
| `Window` 聚合根（菜单与边框 cell 缓存已移到 `ui::WindowUi`；`scrollbar_mode/position` 与 `redraw_scene_generation` 仍是模型字段）、顺序/选择/几何/zoom 查询、命名 deadline 与布局 offset；坐标目标 `CoordinateTarget`、`Direction`、zoom 布局快照 `ZoomState` | `window/window.rs` |
| window/pane/winlink 模型 flags（`PaneFlags`、`WindowFlags`、`WinLinkFlags`）；REDRAW、DROP、STYLECHANGED、THEMECHANGED 属于 emulator 的 `ScreenFlags`，不在 mux 位集中 | `window/flags.rs`；`src/emulator/pane_screens.rs` |
| 滚动条模式准入 `PaneScrollbarMode`、组合几何输入 `PaneScrollbarModes`、可见/悬停 `ScrollbarFacts` 及 deadline 序号均由 pane 模型持有；边框状态行规则 `PaneStatus::for_pane` 收调用方采样的 `PaneModeFacts`（zoomed 且首个 mode 隐藏状态行时为 Off） | `window/pane.rs`；`window/appearance.rs` |
| 根上的 window 领域视图 `Windows`（创建数据步骤 `register_window`/`finish_window_creation` 与存储回收 `reclaim_window_storage`（编排在 `src/server/window_lifecycle.rs`）、resize 数据步骤 `commit_size`/`commit_pixels`（编排在 `src/server/window_resizes.rs::resize_window`）、重画以 `MuxEffects` 失效记录交回调用方（`clear_link_flags`、`redraw_floating_pane`）、link 绑定/解绑数据步骤 `bind_link`、`bind_new_link`（新 link，不释放）、`unbind_link`，命名数据步骤（准入快照、debounce、时间/CHANGED 提交、名字比较、改名提交），respawn 推进（FIFO 耗尽只清 owner 状态，生命周期 pin 由 command 经 server 释放），销毁数据步骤 `prepare_destroy`、`clear_destroyed_layout`、`take_destroyed_panes`、`reclaim_window_storage`，`pane_at` 坐标命中与私有 `contains_point`）及对应测试；引用释放、link 移除与销毁编排在 `src/server/window_lifecycle.rs`，显式改名在 `src/server/window_name.rs::set_window_name`；选择与 zoom 只留数据步骤（`admit_active_pane`、`commit_active_pane`、`commit_lost_pane`、`ordered_neighbours`、`remove_pane_order`、`zoom_target`、`save_zoom_layout`、`create_zoom_overlay_cell`、`lower_floating_zoom_target`、`set_zoomed`/`is_zoomed`、`save_zoom_overlay_geometry`、`restore_zoom_layout`、`restore_floating_zoom_stacking`、`record_zoom_target`/`take_zoom_target`），编排在 `src/server/{pane_selection,window_zoom}.rs`；自动改名用例在 `src/server/window_name.rs` | `window/windows.rs` |
| registry 的 window/pane-order 读写视图 | `window/window_registry.rs`、`window/window_registry_mut.rs` |
| `Pane` 定义、构造与自身行为（模型字段、`scrollbar_style`；屏幕由 `emulator::PaneScreenStore` 按 key 持有，不保留委托访问器；搜索显式接收 base screen，scrollbar/几何显式接收备用屏事实；PTY resize、`full_geometry`、已解析 theme 的报告字节写入（颜色/theme 解析在 `src/server/pane_presentation.rs`）；mode/prompt/外观在 `ui::pane::PaneUi`，mux 只收调用方采样的 `PaneModeFacts` 值；进程状态、endpoint/offset、resize FIFO 与输出代数/时间在同槽 `process::pane::{PaneProcess, PaneIo}`，经 M/P 联合借用；`queue_resize` 先入 I 队列再提交 M 尺寸）；`PanePendingLifecycle` | `window/pane.rs` |
| pane 编排视图 `Panes`（`Panes::new(mux)`：添加与销毁、focus 数据步骤（`focus_window`、`queue_focus_report`、`commit_focus`；规则 `Pane::should_focus` 的 client 输入值 `PaneClientFacts` 在 `pane.rs`，编排在 `src/server/pane_focus.rs`）、scrollbar deadline 与 redraw、theme 报告的清 pending/写 IO 数据步骤、paste、resize、respawn、生命周期动作队列与逐 pane 关闭屏障步骤（需要续接的 respawn/pipe 请求交回调用方，销毁 pane 的剩余 FIFO 由 `take_destroyed_pane_lifecycle` 交回）；编排 `dispatch_lifecycle` 在 `src/command/pane_lifecycle.rs`）；按键只提供 `accepts_application_input` / `synchronized_panes` 查询，路由归 command；输出解析仅保留 `take_input` / `commit_input_activity` / `restore_input` 步骤，解析编排与 endpoint 回调归 server | `window/panes.rs`；`src/command/interaction/pane_input.rs`；`src/server/{pane_input,pane_endpoint}.rs` |
| pane 按键输入纯值 `PaneKeyInput`（client/key/mutable mouse），不再定义 mode dispatch 端口 | `pane_input_modes.rs` |
| registry 的 pane 查询 / 提交视图 | `window/pane_records.rs`、`window/pane_records_mut.rs` |
| pane/window close set 与 window 待处理生命周期（`PaneCloseSet`、`WindowCloseSet`、`WindowPendingLifecycle`） | `window/pane_close_set.rs`、`window/window_close_set.rs`、`window/window_pending_lifecycle.rs` |
| pane stdin/输入请求 `PaneInputRequest` 归 command，直接使用 client 文件读取与队列，不保留 `PaneInputClient` 端口 | `src/command/pane/pane_input_request.rs` |
| `WinLink` 定义与自身操作；Session 侧的 winlink map/stack 类型；registry 的 winlink 写视图 `WinLinksMut` | `window/win_link.rs`；`window/links.rs`；`window/win_links_mut.rs` |
| 布局值类型 `LayoutGeometry`、`LayoutCellKind` | `window/layout_types.rs` |
| pane 状态栏/scrollbar/边框外观值（`PaneStatus`、`ScrollbarMode`、`PaneBorderLines`）；可见区间 `VisibleRange`，菜单区域由调用方在计算点传入 | `window/appearance.rs`；`window/visible.rs` |
| 数据借用包 `MuxBorrow`（mux、process、deadlines、config globals、screens、widths，加 runtime 的 `DeferredFrees` 与 `PendingWork`，共八段，无 `&dyn`；`defer_free` 入队并唤醒）与 registry/process/screens 的借用顺序规则（`with_registry*`、`with_pane_process*`；根上没有同名方法）；门面 `Panes`、`Windows`、`Sessions`、`Alerts` 只持 `MuxBorrow`，mux 生产代码不依赖 app | `mux_borrow.rs`；装配 `src/app/core.rs::mux_borrow` |
| mode 框架（`WindowModeDescriptor`、`ModeId`、`ModeState`、`ModeCtx`、`Modes`、`WindowModeEntry`） | `src/ui/mode/descriptor.rs`、`src/ui/mode/id.rs`、`src/ui/mode/state/mode_state.rs`、`src/ui/mode/mode_ctx.rs`、`src/ui/mode/modes.rs`、`src/ui/mode/window_mode_entry.rs` |
| pane prompt 短借用视图 `PanePrompts`；共享 prompt 身份 `PanePrompt`（开/关用例在 `src/command/prompt/command.rs`、`src/server/pane_prompt.rs`） | `src/ui/pane/prompt.rs` |
| window/pane notification payload 构造 | `src/events/payload/window_notifications.rs` |
| 颜色分量枚举 | `src/kernel/theme.rs` |
| 布局树 `LayoutTree`、私有节点存储 `LayoutNodes`、纯树 tiled split `LayoutSplit`、pane 几何编排与 resize/spread（上游 `layout.c`）；resize 规则 `LayoutResizeRules`；布局修复的数据步骤 `PaneFixPolicy`（窗口级快照、单 pane `commit_pane_origin` → `PaneFix::finish`）与 `layout_invalidate_scene`；layout 函数的树步骤 `step_layout_{init,assign_pane,close_pane,spread_out,resize_layout,resize_pane,resize}`（收 `MuxBorrow`，只改树，不修 pane、不发通知、不重画）与 resize-pane-to 的变化量查询 `layout_resize_pane_to_change`；split 的 cell 分配拆成 `parse_{tiled,floating}_split` 与 `allocate_{tiled,floating}_split`，中间的 zoom 策略由 command 调 `server::window_zoom::push_zoom_for_split`。编排全部在 `src/server/layout_fix.rs`，mux 不再有修 pane 的旧函数 | `layout/layout_tree.rs`；`layout/layout_resize_rules.rs` |
| 自定义布局 `CustomLayout` 的 v1/v2 parser、候选验证、根提交、z-order/history 数据步骤与序列化 `layout_dump`；应用编排在 `src/server/custom_layout.rs`（上游 `layout-custom.c`） | `layout/custom.rs` |
| 预设 `PresetLayout` 的排列与选择（上游 `layout-set.c`）：树步骤 `step_layout_set_select -> PresetSelection::{Recorded, Arranged}`（`ArrangedPreset::{trace_root_size, record}`）与 next/previous 的索引选择，不持根；修 pane、窗口 resize、通知与重画在 `src/server/layout_fix.rs::set_select` | `layout/preset_layout.rs` |
| spawn 的数据：请求策略 `SpawnFlags`（布局也用）；respawn 请求 `OwnedRespawnRequest`（冻结输入 `RespawnInputs`，`pin` 一处取得 session/window pin，`into_pins` 交给 command 显式归还，没有 `Drop`）与目标复查。editor 取消句柄与完成槽在 ui（`src/ui/pane/editor_completion.rs`）；spawn 行为（`SpawnContext`、`spawn_window`、`spawn_pane`、respawn 的 prepare/commit、editor 打开）在 `src/command/spawn/` | `spawn/flags.rs`；`spawn/owned_respawn_request.rs` |
| window 尺寸上限 `WINDOW_MINIMUM`/`WINDOW_MAXIMUM`（`Window` 的不变量）；按 client 尺寸与策略决定 window 尺寸的 `WindowResizes`、`ClientSizes`、`default_window_size` 是 server 用例 | `window/window.rs`；`src/server/window_resizes.rs`（策略枚举 `WindowSizePolicy` 在 `src/kernel/option_choices.rs`） |
| 告警数据与规则步骤 `Alerts`：flags、FIFO 队列与 silence deadline、`reset_session_alerts`、逐 link 的规则判定（状态失效与 alert notice 作为有序效果追加）、`mark_alerted`、finish/出队；投递编排在 `src/server/alerts.rs` | `alerts.rs` |
| 有序效果缓冲 `MuxEffects`（`MuxEffect::{Notice, Invalidate}`、封闭 `MuxNotice`）：步骤只追加、按记录序由 `src/server/mux_effects.rs::flush` 执行，未清空即 drop 在 debug 下断言失败，有意丢弃用 `discard` | `mux_effects.rs` |
| mux 唯一共享 fixture 入口（`cfg(any(test, feature = "test-support"))` 的 `pub mod`，别的 crate 的测试经 `test-support` feature 使用）：无根夹具 `MuxFixture`（emulator 夹具 + mux 状态段；模型只用 mux 数据步骤建，不注册 UI、不展开格式、不发通知）与收 `MuxBorrow` 的 helper；末尾按定义类型分组的转调模块（`model_registry`、`window`、`pane`、`layout_tree`、`session` 等），每个只调用同名 `pub(crate)` 项，原项可见性不变；读私有字段的转调写在定义处的 `test_hooks` 里。本 crate 的测试在 soma-mux 自己的 lib 测试目标里运行，只用本层与下层；断言上层用例效果的测试放在定义该用例的上层文件 | `test_support.rs` |

## 局部约束

- 两套标识不要混用。`$n`/`@n`/`%n` 这类公开 ID 是用户可见契约，出现在目标选择、格式和 control mode
  输出里；`src/kernel/model_key.rs` 的 `*Key` 是带 generation 的内部 registry
  键，只在进程内用来拒绝过期引用，不能输出给用户或拿来推导 ID。
- window 通过 `WindowOwners` 记两种计数：`links` 对应 winlink（同一 window 可链接进多个
  session），`pins` 对应 `window_add_ref` 这类临时引用。两者都归零前 registry
  拒绝删除（`WindowRemoveError::InUse`）。改链接或销毁路径时，retain/release 与 pin/unpin 必须成对。
- unlink 一个 winlink 不等于销毁 window。最后一个链接释放后仍需确认没有 pin，显式 kill 也要尊重其他
  session 持有的链接。
- link/pane 顺序与索引查询使用 `Session`/`Window` 的 key 方法；涉及关系、alerts、group
  或计数的查询使用 `ModelRegistry`。
- pane 几何和方向查询使用 `Pane::full_geometry`、`Window::adjacent_pane`；坐标命中使用
  `Windows::pane_at`。`pane_at` 与 `Windows`/`Panes` 的 border/status 查询会读取继承选项，不得在 registry
  借用中调用；focus/zoom 的状态借用必须在布局、通知和重绘前结束。
- spawn 上下文保存 session/winlink/pane key；argv/cwd/shell 保持原始字节所有权，只有调用 process API
  时才建立 C string 视图。respawn 请求准备与执行显式借用 `&CoreState`；请求持有的 session/window pin 没有 `Drop`，
  消费点经 `into_pins` 交给 command `release_respawn_pins` 显式释放（先 window 后 session，shutdown 整体析构不释放）；先校验 key 与 window
  index，再结束借用并执行进程、布局和通知操作。
- mux 不注册、不退役 UI 记录：window/pane 的 UI 记录与模型 storage 的配对在 server（`src/server/{window_lifecycle,pane_create}.rs`）。
  `register_window` 在 bind/index 后返回 key，server 立即注册 `WindowUi`，再调 `finish_window_creation`（活动与日志）；
  `reclaim_window_storage` 只检查并取出 owner 交回，server 先退役 `WindowUi` 再 drop owner。server `destroy_window` 在布局清除后、pane 销毁前
  取走并丢弃已安装菜单（ui `take_menu`，cancel 在借用外执行）；server `resize_window` 在 mux `commit_size` 之后、`commit_pixels` 之前调 ui `resize_window_menu`。
- mux 不直接请求重画：需要重画的步骤收 `&mut MuxEffects` 追加 `Invalidation`，调用方在原效果点立即 `server::mux_effects::flush`。
- pane 创建分两步（编排在 `src/server/pane_create.rs::add_pane`）：`Panes::register_pane` 定锚点、建 pane 并登记 process/screens 记录，返回 `NewPane`
  （server 随即注册 `PaneUi`）；`Panes::finish_pane` 收已展开的滚动条 `Style` 与 server 在调用前装配的 `ScreenResources`（base 屏用它、status 屏用其克隆），按原序设样式、palette、base/status 屏、默认光标、标题，再插入 pane 顺序并使 scene 失效。mux 不展开格式。
- `Pane::new` 按 resize → sync → scrollbar 顺序分配三个 deadline 序号，第三个保存在 pane 模型。pane 回收：`take_reclaimable_pane` 检查 pin 并同借用取出
  model/process/screens 交回 `ReclaimedPane`（pin 非零返回 `None`），释放次序由 server `reclaim_pane` 执行。mux 不读 ui：需要 mode 事实的规则（`pane_status`、`commit_pane_origin`）
  收调用方在原读点经 `FormatBorrow::pane_mode_facts` 采样的 `PaneModeFacts`；paste 的 mode 闸门在 command `pane_input::paste`，mux `Panes::paste` 只管 application 准入与同步扇出；同步 peer 的 mode 过滤由调用方传谓词
  （`synchronized_panes(source, mode_active)`，借用结束后按 pane 顺序过滤，C `TAILQ_EMPTY(&loop->modes)`）。
- mode 栈改变后、初始化或 teardown 回调之前，`Modes` 将几何准入提交到 `Pane::set_scrollbar_mode`；scrollbar 可见/悬停更新经 mux 步骤，滑块上次绘制位置仍只属于 UI。几何、布局、鼠标与 redraw 读取同一模型事实。
- pane 的进程记录同样配对：`register_pane` 在同一联合借用内建 pane 后立即注册
  `PaneProcessRecord`；`take_reclaimable_pane` 在同一联合借用内与 `remove_pane` 一起取出记录，借用外丢弃。mux 直接读写
  `process::pane::PaneProcess`（mux → process 合法，不建端口）；未注册 fixture 在读点按空 pane 默认值回答，不分配。
- pane 的屏幕记录与四个 dirty 位由 `PaneScreenStore` 持有：`Pane::new` 显式接收已解析的 `PaneSettings`，`register_pane` 用 M/P/S 联合借用同点注册；`take_reclaimable_pane` 同点取出三者，server 在借用外依次 free status/base → retire UI → drop process → drop model → 释放 parser → drop screens；普通 M/S 入口先借 M 后借 S、先放 S 后放 M。
- client 不在 `ModelRegistry` 里：需要 client 与模型联合查询时经 `ClientBorrow::with_registry_and_clients[_mut]`
  同时借 `ModelRegistry` 与 `client::ClientRegistry`（先借 M 后借 C，先放 C 后放 M）；`Pane` 需要遍历 client 的方法
  接收显式 `&ModelRegistry` 与惰性泛型 client 迭代器工厂，mux 不导入 `ClientRegistry`。
- resize 的 client 遍历先在一个 M/C 联合借用中复制尺寸、flags 和关系，再由纯
  `ClientSizes::calculate` 按策略计算；尺寸应用与通知在借用结束后执行。同一 resize pass
  复用快照缓冲，不改变手动尺寸、control limits 与延迟通知时机。
- pane prompt 的数据由 `Rc` 共享，回调通过 prompt 身份重新核对当前 owner；释放与输入回调都在
  registry 借用结束后执行，根只作为借用或独立清理令牌传递。pane 输入回调接收显式 root 与 client
  key，不再经过 status callback 的旧指针边界。
- 默认 window 尺寸由 `default_window_size` 接收显式根与 session/window/client key 并返回
  `WindowSize`；editor 完成的 mux 步骤 `Panes::finish_editor` 只在 M/P 联合借用内取走 process 侧 `EditorFile` 与 status/flags，
  UI 完成槽、字节交付与 unlink 次序在 `src/server/pane_editor.rs`；交给 mode 的 `SpawnEditorState`（`src/ui/pane/editor_completion.rs`）只是无路径取消句柄。
- selection/group 的数据步骤先提交 registry 状态、结束借用，再由 server 用例通知或刷新；group
  移除通知仍在成员删除前构造，group sync 的 linked 通知仍先于 alert flags 复制（`src/server/session_groups.rs`）。
- 布局树由所属 window 独占：`window.layout_root()` 返回的 `LayoutNodeKey` 只能用于签发它的那棵
  `LayoutTree`。布局变化后要让屏幕 scene 失效（`Window::bump_redraw_scene_generation`）。
- 自定义布局纯步骤不接收根：`layout_dump` 接收 `&MuxState`、已解析的 base index、window key 与
  unzoomed/格式选择并返回 `Option<BString>`；应用入口是
  `server::custom_layout::apply_custom_layout(&CoreState, WindowKey, &[u8])`，返回
  `crate::kernel::error::Result`（`MuxError::Layout*`）。tile 移除/插入接收 window key，规则在树借用前
  计算一次，递归不再查询 registry。
- pane 布局初始化、赋值、选择及 resize/spread 编排显式接收 `&CoreState` 和 registry
  key；先快照和提交几何，结束借用后再 resize 或投递通知。布局选择经 mux 自有的 `LayoutArguments`
  （`layout/layout_arguments.rs`，command 侧实现，按需惰性展开 flag 值）读取命令参数并返回
  `crate::kernel::error::Result`；`Window::remove_layout` 返回 detached pane keys，调用者在窗口借用结束后清理
  pane cells。没有 layout cell 的 pane 必须在读取 `pane-border-status` 前跳过；浮动 resize 的拒绝是 `MuxError` 的
  kind，前缀（`size`/`adjustment`）由命令层的 `CommandError` kind 加。
- 生命周期与布局的真实 PTY 契约分别由 `tests/e2e/lifecycle-contracts.sh` 和
  `tests/e2e/layout-contracts.sh`（`just layout-contracts`）覆盖；改 link/pin、kill、detach
  或布局时先跑对应脚本。
