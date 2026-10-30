# UI 领域

## 概览

`ui/` 实现交互窗口模式（copy、tree、buffer、client、customize、clock
等）、prompt、menu、popup、状态栏与屏幕重绘。

## 文件地图

| 关注点 | 位置 |
| --- | --- |
| pane 可见屏的唯一选择规则：已初始化 mode 屏优先，否则 base；`VisibleScreens<'a>`（只借 `MuxState`、`PaneUiState`、`PaneScreenStore`，由 `ServerBorrow::visible_screens()` 装配）提供 `visit`/`read`/`write`/`take`，registry 存活检查先于借屏幕；下层上下文经根委托或各自端口使用，不 import ui | `pane/visible_screen.rs` |
| 模块装配与重导出（各子目录 `mod.rs` 同样只做装配） | `mod.rs`、`mode/mod.rs` 及 `mode/*/mod.rs`、`overlay/mod.rs`、`pane/mod.rs`、`prompt/mod.rs`、`redraw/mod.rs`、`status/mod.rs` |
| 模式框架：纯元数据 `WindowModeDescriptor` 与 callback 参数（init/key/command 的行为签名归 command）；值身份 `ModeKind`（VIEW 回调 resize/update/style_changed/formats/free/key_table 是它的封闭 match）、实例身份 `ModeId`；`ModeCtx { ui: UiBorrow, input: ModeBorrow, id }` callback API（不持根，`ui()`/`input()` 取数据；command 的回调从自己的调用栈收根）；mode 栈数据步骤（进入 `mark_entered`，退出 `release_current` → `mark_exited` → 纯数据 `finish_exit -> ModeExit`，ModeExit 携带 kill-on-exit 的 pane，由调用方结算）与重入分发视图 `Modes`（持 `UiBorrow`）；copy/view mode 自建的 paneless 解析器经 `UiBorrow::with_paneless_input` 借输入；只存 kind/状态的 `WindowModeEntry`。进入/退出编排在 `src/server/pane_mode.rs`，init/command/key 分派在 `src/command/interaction/mode/` | `mode/descriptor.rs`、`mode/kind.rs`、`mode/id.rs`、`mode/mode_ctx.rs`、`mode/modes.rs`、`mode/window_mode_entry.rs` |
| 模式实时借用束 `ModeBorrow`（字段私有：一份 `UiBorrow` 加 `WriterBorrow`；pane UI、mux、全局配置、bindings、根身份、宽度/字符表、style links、events、locale、formats、client pin 借用束 `client::ClientPins`、选项门面与 screen 资源都是 `ui` 的投影；只经作用域访问器 `UiBorrow::with_mode` 借出，`ModeCtx` 在作用域内构造与使用；在使用点以 `prompt_borrow()` 组合 prompt 输入，不递归保存借用束；screen 初始化时现读 extended-keys）；`ModeCtx` 暂存该束与未迁移 callback 的根借用 | `mode/mode_borrow.rs`；装配 `src/app/core.rs` |
| 模式切换效果：`Modes` 的进入/退出步骤只改栈与 pane 标志，不请求 client 重画、不派发事件——C `window_pane_set_mode`/`window_pane_reset_mode` 尾部的“边框 → 状态行 → pane-mode-entered/exited → pane-mode-changed”由 server `pane_mode.rs` 执行；布局修复、zoom 与 unzoom 不在 ui——VIEW `free` 返回 `ModeFreed`（`unzoom`、display-panes 的整窗重画请求与 `released_pin`），由 server 的唯一结算步骤（`reset_pane` 与 pane 销毁路径 `window_lifecycle.rs::free_pane_modes` 共用）先请求重画、再 unzoom、再释放 pin；kill-on-exit 只经 `ModeExit` 交给 server 结算 | `mode/modes.rs`；`src/server/pane_mode.rs`、`src/events/payload/window_notifications.rs` |
| `ModeState` 与 screen 投影 `ModeStateScreen` | `mode/state/mode_state.rs`、`mode/state/mode_state_screen.rs` |
| 模式框架测试 fixture | `mode/test_support.rs` |
| ui 层夹具（`cfg(any(test, feature = "test-support"))`）：`UiFixture`（events 夹具 + ui 借用包的全部仓库；format 查询看本夹具的 `PaneUiState`）；window/pane/session 创建与 resize、布局修复按 server 用例的 ui 及下层步骤复现（不派发通知），与 server 用例的等价由 `src/server/pane_create.rs` 的对照测试证明；client 记录加 view 的注册 `register_client`（根 `app::test_support::clients` 转调）；ui 版 `PaneFixture`、`MessageFixture`、`ScreenOptions`、`render`（与根同名夹具等价，由 `src/app/test_support.rs` 的对照测试证明）。ui 的单元测试在 soma-ui 自己的测试二进制里跑，只用本层与下层夹具；上层测试要用的 ui 非 `pub` 项，在定义处写 `test_hooks` 转调，经父模块逐级转发，在本文件末尾按类型分组（`menu_state`、`pane_ui`、`client_view`、`mode_entry`、`mode_tree` 等） | `test_support.rs` |
| buffer、client、clock、switch 模式状态与行 | `mode/buffer/{buffer_mode_state,buffer_mode_item}.rs`、`mode/client/{client_mode_state,client_mode_item}.rs`、`mode/clock/{clock_mode,glyphs}.rs`、`mode/switch.rs` |
| client 行 pin：`ClientModeState.rows: Vec<ClientPin>` 是唯一 owner（`ui.md` §0 第 19 条，C `window_client_build`/`window_client_free`）——重建先释放上一轮全部 pin，再在过滤前为每个 attached 候选 retain；teardown 在 tree close 之后释放；行 `ClientModeItem` 与其 `Rc` 快照只存 key，无 `Drop` | `mode/client/client_mode_state.rs`、`mode/client/client_mode_item.rs` |
| tree 模式状态 `WindowTreeModeState` 与行 `WindowTreeItem` | `mode/tree/window_tree_mode_state.rs`、`mode/tree/window_tree_item.rs`、`mode/tree/test_support.rs` |
| display-panes 状态、格式与 VIEW 生命周期；编号、preview 捕获、临时边框位图 `BorderMap` 与缩放/裁剪图层写入；同文件单测（上游 `window-panes.c`）；`WindowPanesFlags`。选择命令的 prepared owner `queue::PreparedCommand` 由 `DisplayPanesModeState` 持有（C `window_panes_modedata`）；free 把其中的 `ClientPin` 经 `ModeFreed.released_pin` 交回，调用方在 unzoom 之后、restore-next 与通知之前释放（C `window_panes_free` 序）；init/key/deadline 与实例化在 `src/command/interaction/mode/panes.rs` | `mode/panes/display_panes_mode_state.rs`、`mode/panes/panes_view.rs`；`mode/panes/flags.rs` |
| 树形列表回调契约（`TreeMode` trait）；`ModeTree` facade 组合无回调 `TreeModel`，提供 build/rebuild、绘制与行/页/tag/展开的模型步骤（`TreeKeys`）；按键、prompt、搜索与命令提交的编排在 `src/command/interaction/mode/list/`；节点 `TreeItems`、光标 `TreeCursor`、逐候选搜索 `TreeSearch`、tag/filter 与独立 screen/身份存储归模型 | `mode/list/tree_mode.rs`、`mode/list/mode_tree.rs`；`mode/list/tree_model.rs` |
| 树绘制、帮助、行枚举、节点身份、preview 策略、pane 身份与 fixture | `mode/list/{tree_draw,tree_help,tree_item,nodes,preview,pane_identity,test_support}.rs` |
| tree 队列续接的精确 share 仓库：入队时存原 `ModeTree` share，执行或取消时以 `TreeContinuationKey` 取出一次 | `mode/list/tree_continuations.rs`（`TreeContinuations`） |
| customize 状态 `CustomizeModeState`（含绘制、环境与 key 视图）、行快照 `CustomizeItem`、显示选择 `CustomizePresentation` | `mode/customize/customize_mode_state.rs`、`mode/customize/customize_item.rs`、`mode/customize/customize_presentation.rs` |
| customize 选项解析、变更判定与快照，环境值预览写入；owner 与 option 快照。init、key 输入、prompt/editor 与提交编排在 `src/command/interaction/mode/customize/` | `mode/customize/customize_options.rs`、`customize_environment.rs`；`customize_owner.rs`、`scope_owner.rs`、`option_snapshot.rs` |
| customize VIEW 生命周期（teardown、resize、update） | `mode/customize/lifecycle.rs` |
| copy/view mode 私有组合状态 `CopyModeState`、backing screen 唯一写所有权 `CopyBacking`、`CopyJumpState` | `mode/copy/copy_mode_state.rs` |
| copy mode 的屏幕写入与滚动条几何视图（`ScrollbarDrag` 等纯几何值） | `mode/copy/copy_view.rs` |
| copy mode 枚举值类型 | `mode/copy/interaction.rs` |
| copy/view mode 元数据、backing clone/resize、teardown、size 变化与 key table（VIEW 路径）；共用 init `window_copy_common_init`、view mode 的 init `window_copy_view_init` 与追加 `window_copy_add`（C `window_copy_vadd`）；copy mode 的 init、命令表、`window_copy_cmd_*`、deadline 与拖动在 `src/command/interaction/mode/copy/` | `mode/copy/mode.rs` |
| copy mode 行样式、行号与重绘 `CopyRenderState` | `mode/copy/copy_render_state.rs` |
| copy mode 搜索 `CopySearch`、模式 `CopySearchPattern`、匹配标记与测试 | `mode/copy/copy_search.rs`、`mode/copy/copy_search_pattern.rs` |
| copy-owned `GridText` 借用视图、grid/line 文本与 POSIX regex 操作及测试 | `mode/copy/grid_text.rs` |
| copy mode 移动 `CopyCursor`、选择 `CopySelection`、跳转 `CopyJump` 的模型部分 | `mode/copy/copy_cursor.rs`、`mode/copy/copy_selection.rs`、`mode/copy/copy_jump.rs` |
| copy mode 屏幕滚动写入（`scroll_copy_mode_screen`、`scroll_copy_pane`） | `mode/copy/scroll.rs` |
| copy mode 测试 fixture | `mode/copy/test_support.rs` |
| 命令 prompt `Prompt`（不存闭包、不点名根）与共享身份 `PromptIdentity`（`identity.rs`：存活、续接数据、等待 item、freed；记录与在途的 `PromptFire` 共享）。状态转换：`free` 标死亡 → 调用方续接 `waiting_item` → `PromptContinuation::release`（在途则只标记，由 `finish_input` 交回后释放）；裸 `Drop` 标死亡并丢弃数据与 item（shutdown、mode 内 prompt）；`finish_input` 放回原身份，owner 当前才设 `closed`。续接数据是封闭纯数据枚举 `PromptContinuation`（`continuation.rs`：CommandPrompt、Confirm、Switch、Tree*、Customize*；测试钩子 `Probe` 同 `events::probe` 形状），输入策略在 `src/command/prompt/`；短借用输入编排 `PromptInput`（触发点返回 `PromptFire`，不执行回调）、只读绘制投影 `PromptDrawing`（以 `FormatBorrow` 与宽度表 prepare，实时重查目标存活；调用方在展开后装配 `FormatDrawInputs` 再 draw）、布局 `PromptLayoutData`、`PromptKind`、`PromptFlags` | `prompt/prompt.rs`、`prompt/identity.rs`、`prompt/continuation.rs`、`prompt/prompt_input.rs`、`prompt/prompt_drawing.rs`、`prompt/prompt_layout_data.rs`、`prompt/prompt_kind.rs`、`prompt/prompt_flags.rs` |
| prompt 创建、更新与编辑实时借用束 `PromptBorrow`（字段私有：一份 `FormatBorrow` 加 history、pane UI；widths/characters/globals/mux/buffers 是 `formats` 的投影；命令名补全直接读 `language` 目录（`visit_command_names`）；由 `UiBorrow::prompt()` 无采样装配，alias 与 limit 在补全/accept 原点读取）；短借用输入视图暂以 `PromptInput::new(core, input, access)` 装配，编辑/鼠标/按键使用 input，根仅用于旧 callback ABI | `prompt/prompt_borrow.rs`；装配 `src/app/core.rs` |
| 消息日志存储 `MessageLog`（`UiBorrow::message_log` 借出；show-messages 的条目、回绕序号与 C 的 `message-limit` 裁剪；唯一写入口 `add` 在写入点读 limit 与时间，ui 状态消息与 command 队列直接写） | `status/message_log.rs` |
| prompt 历史存储（`UiBorrow::history` 借出）与持久化/插入视图 `PromptHistoryView`（只借 `&PromptHistory`；limit、history-file 与惰性 home 由调用方在操作原点给） | `prompt/history.rs`；`prompt/history_view.rs` |
| prompt 创建值与选项构造 `PromptOptions`；正常/命令模式外观的零值契约 `PromptLook` | `prompt/options.rs` |
| pane prompt 短借用视图 `PanePrompts`（持 `UiBorrow`）、共享身份 `PanePrompt`；释放时只清除仍匹配的身份元数据，续接数据按 `PromptIdentity` 状态表释放；ui 只有数据步骤：自由函数 `prompt_option_scope(formats, client)`（在清理旧 prompt 之前采样 client 的 option 作用域，list 模式的 prompt 也用它）、`install`、`key`（交回关闭判定）；client 的存活与顶行判断在使用点经 `FormatBorrow` 现读，
不派发事件——打开（采样 → 清理 → 安装 → opened）在 command `prompt/command.rs::set_pane_prompt`，关闭（取走 → free → 重画 → 未销毁才 closed）在 `src/server/pane_prompt.rs::clear_prompt` | `pane/prompt.rs` |
| 状态栏与拥有型活动 screen `StatusLine`；状态栏/消息 deadline `status_handle_deadline` 与 format 循环动画到期 `format_handle_cycle_due`（C `format_cycle_callback`：没有 message 与 prompt 才请求状态栏重画）；根上的状态栏、消息、prompt 重绘视图 `StatusView`（私有阶段：格式展开、脱离存储绘制（status 与 client 的区间表同时取出放回）、共享 base-status 拷贝、prompt owner 创建；`set_prompt` 返回 `PromptAutoAccept`，由 command 调用方入队；`clear_prompt` 在 view 借用内取走 prompt、借用外 `free(core)`，存活才恢复 tty/重画/弹屏）与 prompt 输入值 `StatusPromptSpec` | `status/status_line.rs`；`status/view.rs`、`status/prompt_spec.rs` |
| pane、边框、仅持 registry key 的 scene：`ScreenRedraw` 视图与 `PaneDrawStyle`；构建快照 `SceneWindow`，私有几何采集、pane 标记、span 合并与 status/menu/sync/layer 重绘阶段；scene 值 `RedrawScene`；`WindowBorder` 视图与 pane-status target/border/storage/commit 阶段；边框状态行命中查询 `window_pane_status_get_range`（采样 mode → mux `PaneStatus` 与文本列几何 → ui 边框范围） | `redraw/screen_redraw.rs`；`redraw/scene.rs`；`redraw/window_border.rs` |
| 覆盖层：菜单 `Menu`（私有 label-fitting 与 keyboard-navigation 阶段）、`prepare_menu` owner 准备与菜单安装/关闭的数据步骤 `prepare_window_menu`、`install_menu`、`take_menu`（焦点、scene 失效与重画编排在 `src/server/window_menu.rs`）；`menu_key` 返回 `MenuKeyOutcome`（选中命令行时为 `Submit(MenuSubmission)`，由 command 调用方入队后关闭菜单；选中带续接的项为 `Continue { continuation, index, key }`，由 command `settle_menu_key` 执行后按关闭处理；`Redraw` 表示保持打开、调用方请求菜单重画）；`MenuState` 持续接数据 `MenuContinuation`（`TreeMenu { tree, client, line }`；测试钩子 `Probe` 同 `events::probe` 形状），菜单释放时 `cancel`（TreeMenu 直接丢弃）、显式接收 `FormatDrawInputs` 的菜单绘制与同文件测试；popup `PopupState` | `overlay/menu.rs`、`overlay/menu_state.rs`、`overlay/menu_draw.rs`；`overlay/popup.rs` |
| 每个 window 的表现状态 `WindowUi`（已安装菜单、上次菜单位置、边框 inside/outside cell），按 `WindowKey` 存在 `CoreState` 的伴随表，经 `UiBorrow::with_window_ui[_mut]` 短借用；`menu_area` 由调用方在可见区计算点采样；记录随 window 模型的创建与存储回收由 `src/server/window_lifecycle.rs` 注册/退役（根存储访问器在 `src/app/core.rs`） | `window_ui.rs` |
| 每个 pane 的表现状态 `PaneUi`：scrollbar 上次绘制的滑块位置、last theme、control 报告颜色、默认 cell/dim 缓存、边框 cell 缓存与边框状态行、mode 栈（`mode_order`/`mode_entries`，声明在 prompt 之前）、pane prompt 与其 `PanePrompt` 身份/绘制列、copy-mode 记忆搜索、editor 一次性完成槽（与 mode 持有的取消句柄共享；临时文件归 `process::pane::EditorFile`）。scrollbar 几何准入由 `Modes` 在栈改变后提交 mux，deadline 序号与可见/悬停只存于 mux pane。按 `PaneKey` 存在 `CoreState` 的伴随表，经 `core.with_pane_ui[_mut]` 短借用，随 pane 创建与存储回收由 `src/server/{pane_create,window_lifecycle}.rs` 注册/退役；mode/prompt owner 经 `take` 移出借用后再跑 free/`on_free` 回调。可见屏（mode 屏或 base）在 app 端口与 redraw 的逐 span 采集里实时选择；重绘样式按 pass 取一次快照 `PaneDrawStyle`。mode 事实由 `PaneUi::mode_facts` 给出（唯一采样 `FormatBorrow::pane_mode_facts`）；format 的呈现读取由伴随仓库 `PaneUiState`（`pane_ui_state.rs`）直接实现 `format::PanePresentationAccess`（decision 006：copy 查询短借 `PaneUi` 克隆当前 copy 状态 `Rc` 后在借用外计算，不经 `ModeCtx`），同步输出资格由 `screen_dispatch.rs` 直接读 `PaneUi` | `pane/pane_ui.rs`；端口实现 `pane_ui_state.rs`；设计 `_ref/progress/ddd-architecture/evidence/p2/pane-ui-design.md` |
| editor 完成续接数据 `EditorContinuation`（`BufferEdit`、`CustomizeEdit`、copy 输出用的 `Discard`；测试钩子 `Probe`），共享槽由 pane ui 与取消句柄共享；`close` 只清理仍存活 mode 的 editor 锁存（业务在 command `deliver_editor`）；mode 持有的无路径取消句柄 `SpawnEditorState`、`spawn_cancel_editor`（取出并丢弃，不 close） | `pane/editor_completion.rs` |
| 每个 client 的表现状态 `ClientViewState`（状态栏 screen、消息、prompt、overlay、redraw scene、标题与 status/message deadline 序号；下层要读的 status 行区间表、theme、theme colours、redraw 计费、format 循环 deadline 序号在 `Client`）；按 `ClientKey` 存在 `CoreState` 的伴随仓库 `ClientViewStore`，经 `with_client_view[_mut]` 与联合借用 `with_client_and_view_mut`（client → view 序）短借用，创建与退役由 `src/server/client_lifecycle.rs` 配对；prompt/overlay owner 经 `take_*` 移出借用后再跑回调或 drop | `client_view.rs`、`client_view_store.rs` |
| ui 生产代码的唯一借用包 `UiBorrow<'a>`（Copy；字段私有：一份 `EventsBorrow` 加 pane/window ui 伴随、client view 伴随、prompt 历史、消息日志、emulator 状态、hyperlinks、mode 实例计数；`monitors()`、`formats()`、`clients()`、`mux()`、`hook_monitors()` 沿主干投影），只在 `CoreState::ui_borrow()` 经 `UiBorrowInit` 装配；写屏/mode/prompt 借用与 screen 资源的唯一组装 `with_writer`、`with_pane_writer`、`with_mode`、`prompt`、`screen_resources`（根同名方法只委托）；ui 伴随表的短借用入口 `with_{window,pane,client_view}_ui[_mut]`。非 mode 视图（`ScreenDispatch`、`StatusView`、`ScreenRedraw`、`WindowBorder`、`PanePrompts`、菜单与状态行自由函数）收它，不持根；`Modes` 只为构造 `ModeCtx` 暂持根（MAUI-3b） | `ui_borrow.rs` |
| 写屏输出编排 `ScreenDispatch<'a>`（持 `UiBorrow`）：栈上的 `ScreenOutput` 实现，由 `UiBorrow::with_writer` 构建，只收 pane 目标（detached 写屏与写屏自身的规则在 emulator `WriterDispatchState`）；执行 `DrawingContext` 的 `ClientRoute` / `RedrawRoute`（唯一 pane selector、pane/sync 重绘）、私有 client placement 快照与 window-link 判定、同步输出资格、window offset deadline 的 arm/disarm（到期用例归 `src/server/terminal_viewport.rs`）；`send_prepared` 经 `client::ClientOutput` 扇出。过渡期持根（`tty.md` §0 第 10 条），M-APP 换具体分段 | `screen_dispatch.rs` |
| 排序名称解析与非 session 对象的查询入口（client 列表序直接读 `ClientState` 调 `client::sort::client_ranks`）；session 排序由调用方直接调用 mux | `sort.rs`；session 查询在 `src/mux/sort.rs`；纯值、rank 排序与泛型引擎在 `src/kernel/sort.rs`，对象比较器在各自领域的 `sort.rs` |
| 重绘与 tree 模式的 marked target 查询/设置：直接调用 mux，不设 UI 标记端口 | `redraw/screen_redraw.rs`、`mode/tree/window_tree_mode_state.rs`；`src/mux/mux_state.rs` |

## 局部约束

- `WindowModeEntry` 只保存 `ModeKind` 与实例/呈现状态；九个生产 `WindowModeDescriptor` 只提供
  name/flags 等元数据（list-mode 默认模板是 format 常量，见 `src/format/pane_presentation_access.rs`），静态地址不再决定身份。回调按调用方所在层分：被 command 以下调用的 VIEW 回调是
  `mode/kind.rs` 里 `ModeKind` 的封闭 match，留 ui；解释输入的 init/command/key 由 `src/command/interaction/mode/dispatch.rs`
  按 kind 选择。ui 可以向下调 mux 与 events，不调 command/client/server；退出时要杀 pane 只经 `ModeExit` 交回调用方。
  测试模式走 probe 形状：`ModeKind::Probe(ModeProbe)` 生产不可构造（`descriptor.rs` 的 `probe` 模块按构建切换），回调槽在测试 `ModeFixture`
  （自引用 static，`&FIXTURE.descriptor` 当描述用），`ModeKind` 与 `WindowModeDescriptor` 各只有一份生产定义。`init` 经
  `ModeCtx::install_state` 安装 `Rc<RefCell<T>>`，pane 条目以 `ModeState`
  持有状态；`ModeStateScreen` 提供 screen 投影。回调经 `ModeCtx::state::<T>()`
  取得状态，借用不得跨越会重入该模式的操作；重入分派见 `mode/modes.rs`。
- `free` 在模式 reset
  时执行，但条目存储可能比正在运行的回调活得更久。不要在回调中途假设状态已经释放，也不要在 `free`
  之后再访问它。
- tree、buffer、client、customize 这类列表模式走 `mode/list/` 的 `TreeMode` 回调，调用时机与 C
  的可选回调一致；新增列表行为优先放进 `TreeMode` 实现，而不是复制框架代码。
- tree、client 和 switch 的列表项保留 registry key
  或拥有型快照，不持有对象地址；旧排序入口的地址须在任何格式回调之前转成 key。tree 和 switch
  的窗口行仍按所属 session 中的窗口 index 重新解析，以保留同 index 替换窗口后的选择语义。client
  列表的 registry pin 由 `ClientModeState` 显式持有并在重建/teardown 点释放，列表项与快照只存 key（client 存储只在 driver 的 deferred-free 边界回收）。
- prompt 的续接数据存在其 `PromptIdentity`，menu 的完成回调由菜单状态持有；prompt 输入以 `Option<&[u8]>`
  同步借用传递，`None` 表示取消，空字节串仍是有效输入。`mode/list/` 则经 `TreeMode`
  调用模式实现。copy mode 的管道命令以 `Continuation::StartCopyJob`（携 `CopyJobKey`）延迟执行，请求发自
  `src/command/interaction/mode/copy/copy_ctx.rs`；tree 的 prompt accept / refresh 续接持 `mode/list/tree_continuations.rs` 里的精确 `ModeTree`
  share。改这些路径时要追踪 token 记录的所有权与释放时机（执行或取消各释放一次），不能借用短生命周期的模式状态。
- 绘制分层：`src/ui/redraw/screen_redraw.rs` 负责 pane 内容、边框和 scene，`src/ui/status/status_line.rs`
  负责状态行、消息和 prompt 行，menu/popup 作为 client 覆盖层叠在最上面（设置 prompt
  会先清除覆盖层）。改一层时不要顺带重绘另一层的职责。
