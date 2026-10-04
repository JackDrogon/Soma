# UI 领域

## 概览

`ui/` 实现交互窗口模式（copy、tree、buffer、client、customize、clock
等）、prompt、menu、popup、状态栏与屏幕重绘。

## 文件地图

| 关注点                                                                                                                              | 位置                                                                        |
| ----------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------- |
| 各窗口模式实现                                                                                                                      | `window_*.rs` 或模式子目录中的静态 `WindowModeDescriptor` 与 `ModeCtx` 回调 |
| 树形列表 facade、状态与回调契约（`TreeMode` trait）；`ModeTree` 完整实现                                                            | `mode_tree/mod.rs`、`state.rs`；`tree.rs`                                   |
| 树节点所有权 `TreeItems`、可见行与光标 `TreeCursor`                                                                                 | `mode_tree/items.rs`、`navigation.rs`                                       |
| 树绘制、帮助、prompt、搜索（`TreeSearch`）与按键视图                                                                                | `mode_tree/draw.rs`、`help.rs`、`prompt.rs`、`search.rs`、`keys.rs`         |
| customize 状态、行快照 `CustomizeItem` 与显示选择                                                                                   | `window_customize/state.rs`、`item.rs`、`presentation.rs`                   |
| customize options、key bindings 与环境视图；owner                                                                                   | `window_customize/options.rs`、`keys.rs`、`environment.rs`；`owner.rs`      |
| customize 绘制、editor、命令与生命周期                                                                                              | `window_customize/draw.rs`、`editor.rs`、`commands.rs`、`lifecycle.rs`      |
| copy mode facade 与兼容重导出                                                                                                       | `window_copy/mod.rs`                                                        |
| copy/view mode 私有组合状态、构造与跨状态算法、单元测试 fixture                                                                     | `window_copy/state.rs`                                                      |
| copy mode 专用编排上下文 `CopyCtx`（完整实现；不扩展共享 `ModeCtx`）                                                                | `window_copy/context.rs`                                                    |
| copy mode 枚举值类型                                                                                                                | `window_copy/value_types.rs`                                                |
| copy/view mode descriptor、backing clone/resize、init、teardown 与 key table                                                        | `window_copy/mode.rs`                                                       |
| copy mode 行样式、行号与重绘                                                                                                        | `window_copy/render.rs`                                                     |
| copy mode backing screen 的唯一写所有权与重入渲染只读共享                                                                           | `window_copy/backing.rs`（`CopyBacking`）                                   |
| copy mode 搜索、匹配标记与搜索单元测试                                                                                              | `window_copy/search.rs`                                                     |
| copy-pipe job 启动、延迟回调与 session pin 生命周期                                                                                 | `window_copy/job.rs`                                                        |
| copy-owned `GridText` 借用视图、grid/line 文本与 POSIX regex 操作及测试                                                             | `window_copy/grid_text.rs`                                                  |
| copy mode 命令表、参数上下文与分派                                                                                                  | `window_copy/commands.rs`                                                   |
| copy mode `CopyCursor` 的位置、历史偏移、首选列与完整移动实现；移动命令入口                                                         | `window_copy/movement.rs`                                                   |
| copy mode `CopySelection` 的端点、单位、矩形与鼠标拖动完整实现；选择命令入口                                                        | `window_copy/selection.rs`                                                  |
| copy mode 滚动、整页/半页与自动刷新                                                                                                 | `window_copy/scroll.rs`                                                     |
| copy mode `CopyJumpState`、字符跳转目标与 mark 的拥有型状态及完整实现                                                               | `window_copy/jump.rs`                                                       |
| copy mode `CopyOutput`、选区字节提取与输出命令入口                                                                                  | `window_copy/copy_out.rs`；剪贴板/paste 编排在 `context.rs`                 |
| 命令 prompt、短借用输入编排 `PromptInput`、只读绘制投影 `PromptDrawing`；历史存储与根上的持久化/插入视图（`core.prompt_history()`） | `prompt.rs`、`prompt_history.rs`；`prompt_history_view.rs`                  |
| prompt 创建值与选项构造；正常/命令模式外观的零值契约                                                                                | `prompt_options.rs`（`PromptOptions`）；`prompt_look.rs`（`PromptLook`）    |
| 状态栏与拥有型活动 screen；根上的状态栏、消息、prompt 重绘视图 `StatusView` 与 prompt 输入值                                        | `status.rs`；`status_view.rs`、`status_prompt_spec.rs`                      |
| pane、边框、仅持 registry key 的 scene：`ScreenRedraw` 视图；`WindowBorder` 视图                                                    | `screen_redraw.rs`；`window_border.rs`                                      |
| 覆盖层                                                                                                                              | `menu.rs`、`popup.rs`                                                       |

## 局部约束

- `WindowModeDescriptor` 定义在 `../mux/window/mode_descriptor.rs`，其静态地址用于识别模式。`init`
  经 `ModeCtx::install_state` 安装 `Rc<RefCell<T>>`，pane 条目以 `ModeState`
  持有状态；`ModeStateScreen` 提供 screen 投影。回调经 `ModeCtx::state::<T>()`
  取得状态，借用不得跨越会重入该模式的操作；入口与重入分派分别见 `../mux/window/mode_context.rs` 和
  `../mux/window/modes.rs`。
- `free` 在模式 reset
  时执行，但条目存储可能比正在运行的回调活得更久。不要在回调中途假设状态已经释放，也不要在 `free`
  之后再访问它。
- tree、buffer、client、customize 这类列表模式走 `mode_tree/` 的 `TreeMode` 回调，调用时机与 C
  的可选回调一致；新增列表行为优先放进 `TreeMode` 实现，而不是复制框架代码。
- tree、client 和 switch 的列表项保留 registry key
  或拥有型快照，不持有对象地址；旧排序入口的地址须在任何格式回调之前转成 key。tree 和 switch
  的窗口行仍按所属 session 中的窗口 index 重新解析，以保留同 index 替换窗口后的选择语义。client
  列表项持有一个 registry pin，`Rc` 快照共享这个 pin，最后一个列表项释放时归还。
- prompt 的 `PromptCallbacks` 和 menu 的完成回调由各自状态持有；prompt 输入以 `Option<&[u8]>`
  同步借用传递，`None` 表示取消，空字节串仍是有效输入。`mode_tree/` 则经 `TreeMode`
  调用模式实现。copy mode 的管道命令通过 `cmdq_get_callback1`
  延迟执行。改这些路径时要追踪回调数据的所有权与释放时机，不能借用短生命周期的模式状态。
- 绘制分层：`screen_redraw.rs` 负责 pane 内容、边框和 scene，`status.rs` 负责状态行、消息和 prompt
  行，menu/popup 作为 client 覆盖层叠在最上面（设置 prompt
  会先清除覆盖层）。改一层时不要顺带重绘另一层的职责。
