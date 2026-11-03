# soma-ui

窗口模式、prompt、菜单与 popup、状态栏与屏幕重绘，以及 pane、window、client 的表现状态（上游 `window-*.c`、
`mode-tree.c`、`status.c`、`menu.c`、`screen-redraw.c`）。ui 持有模型与 VIEW 回调；解释输入的 init、command、key 与
prompt 策略在 `soma-command`，进入/退出模式与关闭 prompt 的编排在 `soma-server`。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `ui_borrow.rs` | ui 生产代码的唯一借用包 `UiBorrow`，也是写屏、mode、prompt 借用的唯一组装点 |
| `mode/` | 模式框架（描述符、`ModeKind`、`ModeCtx`、mode 栈 `Modes`、`ModeState`）与各模式的状态和 VIEW 回调 |
| `mode/list/` | 列表模式的公共框架：`TreeMode` 回调契约、`ModeTree` 与无回调的 `TreeModel`、绘制与帮助；有序工作由 interaction 的队列任务持有原模式 share |
| `mode/{copy,tree,buffer,client,customize,panes,clock}/`、`mode/switch.rs` | 各模式的状态、行与 VIEW 生命周期 |
| `prompt/` | 命令 prompt：共享身份、续接数据、输入编排、绘制投影、历史与选项 |
| `status/` | 状态栏与它的视图、消息日志、状态 prompt 规格 |
| `redraw/` | pane、边框与 scene 的重绘 |
| `overlay/` | 菜单与 popup 覆盖层 |
| `pane/` | 每个 pane 的表现状态 `PaneUi`、pane prompt、可见屏选择、editor 完成槽 |
| `window_ui.rs`、`window_ui_state.rs` | 每个 window 的表现状态与伴随表 |
| `client_view.rs`、`client_view_store.rs` | 每个 client 的表现状态与伴随仓库 |
| `pane_ui_state.rs` | pane UI 伴随表，实现 format 的呈现查询端口 |
| `format_draw.rs` | 把展开后的 `#[...]` 样式文本画到屏幕：对齐 list、mouse range 与光标列（上游 `format-draw.c`；宽度与裁剪在 format） |
| `screen_dispatch.rs` | emulator `ScreenOutput` 端口的实现：把写屏输出路由给 client |
| `box_drawing.rs`、`sort.rs` | 方框边框与标题绘制；非 session 对象的排序查询 |
| `ui_timer.rs` | 呈现层的定时器（window 偏移、时钟与 display-panes 模式、copy mode 拖动与刷新），在 ui 自己的表里 |

## 设计约束

- **依赖方向**：ui 可以向下调 mux 与 events，不调 command、client 用例或 server；需要上层结算的结果（退出时杀 pane、
  `free` 返回的重画、unzoom 与释放 pin）作为值交回调用方。
- **表现状态在伴随表里**：`PaneUi`、`WindowUi`、`ClientViewState` 按模型 key 存放，随模型由 server 注册与退役；
  mode、prompt、overlay 的 owner 先移出借用，再跑 free 或回调。
- **模式**：`WindowModeEntry` 只存 kind 与实例状态；VIEW 回调是 `ModeKind` 上的封闭 match。回调经 `ModeCtx` 取状态，借用不跨越
  会重入该模式的操作；`free` 之后不再访问状态。新增列表行为放进 `TreeMode` 实现，不复制框架代码。
- 列表项只存 registry key 或拥有型快照，不存对象地址；窗口行按所属 session 中的 index 重新解析。
- prompt 与菜单的续接是封闭的纯数据，不存闭包；执行或取消各释放一次，不借用短生命周期的模式状态。
- **绘制分层**：`redraw/` 负责 pane 内容、边框与 scene，`status/` 负责状态行、消息与 prompt 行，`overlay/` 叠在最上面；
  改一层时不顺带重绘另一层。
