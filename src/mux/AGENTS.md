# Mux 领域

## 概览

`mux/` 持有 session、window、pane、winlink 与布局模型，以及 spawn、resize、alerts 和命名逻辑。

## 文件地图

| 关注点 | 位置 |
| --- | --- |
| 公开 ID（`SessionId`/`WindowId`/`PaneId`） | `mod.rs` |
| 代际 registry、各类 `*Key`、window link/pin 计数 | `model.rs` |
| session 模块 facade 与兼容重导出 | `session/mod.rs` |
| `Session`、`SessionGroup`、时间/标志值类型与简单访问器 | `session/session.rs` |
| session 创建、引用、销毁、活动时间与锁定 deadline | `session/lifecycle.rs` |
| session 查询、当前窗口、选择、链接与分离 | `session/selection.rs` |
| session group 查询、创建、成员增删与计数 | `session/group.rs` |
| session group 同步与窗口重新编号 | `session/sync.rs` |
| session 范围的 theme/history pane 扇出 | `session/panes.rs` |
| window 模块 facade 与兼容重导出 | `window/mod.rs` |
| window/pane 值类型、flags 与常量 | `window/types.rs` |
| `Window` 定义与简单访问器 | `window/state.rs` |
| `Pane` 定义与简单访问器 | `window/pane.rs` |
| winlink 类型与操作（临时，后续归位 `winlink.rs`） | `window/links.rs` |
| 布局树与 geometry 类型（临时，后续归位 `layout.rs`） | `window/layout_types.rs` |
| window/pane 顺序、索引与遍历 | `window/order.rs` |
| pane 几何、包含判断与方向查找 | `window/geometry.rs` |
| 活动 pane 选择与坐标目标选择 | `window/selection.rs` |
| pane focus 更新与活动 pane 重绘切换 | `window/focus.rs` |
| window zoom/unzoom 状态转换 | `window/zoom.rs` |
| window 创建、引用、销毁与命名 | `window/lifecycle.rs` |
| pane 创建、成员关系、引用、销毁与回收 | `window/pane_lifecycle.rs` |
| endpoint close barrier 与 pane/window close set | `window/close.rs` |
| pane/window respawn 请求与推进 | `window/respawn.rs` |
| pane 生命周期动作队列与 I/O turn 分发 | `window/dispatch.rs` |
| pane endpoint、buffer、resize 与 output fan-out | `window/io.rs` |
| pane parser、按键、paste 与 stdin file callback | `window/input.rs` |
| mode descriptor、callback 类型与参数（临时，后续归位 `ui/mode/`） | `window/mode.rs` |
| mode state 投影（临时，后续归位 `ui/mode/state.rs`） | `window/mode_state.rs` |
| mode callback context 与重入分发（临时，后续归位 `ui/mode/context.rs`） | `window/mode_dispatch.rs` |
| mode entry、stack 与切换（临时，后续归位 `ui/mode/stack.rs`） | `window/mode_stack.rs` |
| pane prompt 编排（临时，后续归位 `ui/pane_prompt.rs`） | `window/prompt.rs` |
| pane screen 搜索（临时，后续归位 `terminal/search.rs`） | `window/search.rs` |
| window/pane notification payload 构造（临时，后续归位 `events/payload.rs`） | `window/notifications.rs` |
| pane scrollbar 可见性、deadline 与 redraw | `window/scrollbar.rs` |
| pane/window 可见状态、flags、边框与状态栏外观 | `window/appearance.rs` |
| pane foreground/background 与 client theme | `window/theme.rs` |
| 布局树 `LayoutTree`、拆分与 resize | `layout.rs`；自定义布局串与预设分别在 `layout_custom.rs`、`layout_set.rs` |
| 新建 session/window/pane | `spawn.rs` |

## 局部约束

- 两套标识不要混用。`$n`/`@n`/`%n` 这类公开 ID 是用户可见契约，出现在目标选择、格式和 control mode 输出里；`model.rs` 的 `*Key` 是带 generation 的内部 registry 键，只在进程内用来拒绝过期引用，不能输出给用户或拿来推导 ID。
- window 通过 `WindowOwners` 记两种计数：`links` 对应 winlink（同一 window 可链接进多个 session），`pins` 对应 `window_add_ref` 这类临时引用。两者都归零前 registry 拒绝删除（`WindowRemoveError::InUse`）。改链接或销毁路径时，retain/release 与 pin/unpin 必须成对。
- unlink 一个 winlink 不等于销毁 window。最后一个链接释放后仍需确认没有 pin，显式 kill 也要尊重其他 session 持有的链接。
- 布局树由所属 window 独占：`window.layout_root()` 返回的 `LayoutNodeKey` 只能用于签发它的那棵 `LayoutTree`。布局变化后要让屏幕 scene 失效（`redraw_invalidate_scene`）。
- 生命周期与布局的真实 PTY 契约分别由 `tests/e2e/lifecycle-contracts.sh` 和 `tests/e2e/layout-contracts.sh`（`just layout-contracts`）覆盖；改 link/pin、kill、detach 或布局时先跑对应脚本。
