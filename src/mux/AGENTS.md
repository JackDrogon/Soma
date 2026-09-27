# Mux 领域

## 概览

`mux/` 持有 session、window、pane、winlink 与布局模型，以及 spawn、resize、alerts 和命名逻辑。

## 文件地图

| 关注点 | 位置 |
| --- | --- |
| 公开 ID（`SessionId`/`WindowId`/`PaneId`） | `mod.rs` |
| 代际 registry、各类 `*Key`、window link/pin 计数 | `model.rs` |
| session、session group、当前/上一个 winlink | `session.rs` |
| window、pane、winlink、`WindowMode` trait 与 mode 描述符 | `window.rs` |
| 布局树 `LayoutTree`、拆分与 resize | `layout.rs`；自定义布局串与预设分别在 `layout_custom.rs`、`layout_set.rs` |
| 新建 session/window/pane | `spawn.rs` |

## 局部约束

- 两套标识不要混用。`$n`/`@n`/`%n` 这类公开 ID 是用户可见契约，出现在目标选择、格式和 control mode 输出里；`model.rs` 的 `*Key` 是带 generation 的内部 registry 键，只在进程内用来拒绝过期引用，不能输出给用户或拿来推导 ID。
- window 通过 `WindowOwners` 记两种计数：`links` 对应 winlink（同一 window 可链接进多个 session），`pins` 对应 `window_add_ref` 这类临时引用。两者都归零前 registry 拒绝删除（`WindowRemoveError::InUse`）。改链接或销毁路径时，retain/release 与 pin/unpin 必须成对。
- unlink 一个 winlink 不等于销毁 window。最后一个链接释放后仍需确认没有 pin，显式 kill 也要尊重其他 session 持有的链接。
- 布局树由所属 window 独占：`window.layout_root()` 返回的 `LayoutNodeKey` 只能用于签发它的那棵 `LayoutTree`。布局变化后要让屏幕 scene 失效（`redraw_invalidate_scene`）。
- 生命周期与布局的真实 PTY 契约分别由 `tests/e2e/lifecycle-contracts.sh` 和 `tests/e2e/layout-contracts.sh`（`just layout-contracts`）覆盖；改 link/pin、kill、detach 或布局时先跑对应脚本。
