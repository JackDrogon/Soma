# UI 领域

## 概览

`ui/` 实现交互窗口模式（copy、tree、buffer、client、customize、clock 等）、prompt、menu、popup、状态栏与屏幕重绘。

## 文件地图

| 关注点 | 位置 |
| --- | --- |
| 各窗口模式实现 | `window_*.rs` 中定义的 mode descriptor 与 `impl WindowMode`（非每个文件都有） |
| 树形列表模式的公共框架 | `mode_tree.rs`（`TreeMode` trait） |
| copy mode | `window_copy.rs` |
| 命令 prompt 与历史 | `prompt.rs`、`prompt_history.rs` |
| 状态栏、消息、prompt 行 | `status.rs` |
| pane、边框、scene 的绘制 | `screen_redraw.rs`、`window_border.rs` |
| 覆盖层 | `menu.rs`、`popup.rs` |

## 局部约束

- `WindowMode` trait 和 `WindowModeDescriptor` 定义在 `src/mux/window.rs`。描述符是静态元数据，地址用来识别模式；每个 pane 条目的状态由 `init` 返回的 `Box<dyn WindowMode>` 持有。回调内用 `self`，回调外才用 `window_mode_state`。
- `free` 在模式 reset 时执行，但条目存储可能比正在运行的回调活得更久。不要在回调中途假设状态已经释放，也不要在 `free` 之后再访问它。
- tree、buffer、client、customize 这类列表模式走 `mode_tree.rs` 的 `TreeMode` 回调，调用时机与 C 的可选回调一致；新增列表行为优先放进 `TreeMode` 实现，而不是复制框架代码。
- prompt 的 `PromptCallbacks` 和 menu 的完成回调由各自状态持有；`mode_tree.rs` 则经 `TreeMode` 调用模式实现。copy mode 的管道命令通过 `cmdq_get_callback1` 延迟执行。改这些路径时要追踪回调数据的所有权与释放时机，不能借用短生命周期的模式状态。
- 绘制分层：`screen_redraw.rs` 负责 pane 内容、边框和 scene，`status.rs` 负责状态行、消息和 prompt 行，menu/popup 作为 client 覆盖层叠在最上面（设置 prompt 会先清除覆盖层）。改一层时不要顺带重绘另一层的职责。
