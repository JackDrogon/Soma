# soma-mux

session、window、pane、winlink 与布局的模型（上游 `session.c`、`window.c`、`layout*.c`）。mux 只做数据步骤：
改模型、返回结果或追加效果；通知、重画、UI 记录与跨领域编排都在调用方（主要是 `soma-server`）。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `model_registry.rs` | 代际 registry `ModelRegistry`：只存 mux 实体，window 的 link/pin 计数 |
| `mux_state.rs` | `CoreState` 按值持有的 mux 状态段：registry、marked target、alert 状态 |
| `mux_borrow.rs` | 数据借用包 `MuxBorrow` 与 registry/process/screens 的借用顺序；门面 `Sessions`、`Windows`、`Panes`、`Alerts` 只持它 |
| `mux_effects.rs` | 有序效果缓冲 `MuxEffects`：步骤只追加通知与失效，由调用方按记录序执行 |
| `target_navigator.rs`、`marked_target.rs` | registry 内的目标关系导航；非持有的标记目标快照 |
| `session/` | `Session` 聚合根、session group、门面 `Sessions`/`SessionGroups` 与 registry 视图 |
| `window/` | `Window`、`Pane`、`WinLink` 聚合，门面 `Windows`/`Panes`，registry 视图、close set、外观值与 flags |
| `layout/` | 布局树 `LayoutTree`、resize 规则、自定义布局与预设布局 |
| `options/` | 选项的实时读门面：按 owner 现查父链（pane → window → global） |
| `spawn/` | spawn 的数据：请求 flags 与 respawn 请求；spawn 行为在 `soma-command` |
| `alerts.rs` | 告警的数据与规则步骤；投递编排在 server |
| `sort.rs` | session、winlink、pane 的排序键与快照 |
| `environment.rs`、`emulator_settings.rs` | session 环境；pane 屏幕所需的已解析设置 |

## 设计约束

- **两套标识不混用**：`$n`/`@n`/`%n` 公开 ID 是用户契约，出现在目标、格式与 control 输出里；`soma-kernel` 的 `*Key`
  带 generation，只在进程内拒绝过期引用，不输出给用户，也不用来推导 ID。
- **window 生命周期**：`links` 计 winlink（一个 window 可链接进多个 session），`pins` 计临时引用，两者都归零 registry 才允许
  删除。unlink 不等于销毁；改链接或销毁路径时 retain/release、pin/unpin 必须成对。
- **借用与效果**：registry、process、screens 按 `mux_borrow.rs` 规定的顺序联合借用，先借的后放。需要重画或通知的步骤
  收 `&mut MuxEffects` 追加记录，调用方在原效果点立即 flush；借用结束后才做布局、通知与重画。
- **mux 不读 UI、不展开格式**：需要 mode 事实的规则由调用方采样后传入；UI 记录与模型 storage 的配对、格式展开都在 server。
- **pane 的三份记录**：模型、process 记录、屏幕记录在同一联合借用内一起注册、一起取出，借用外按 server 规定的次序释放。
- **布局树**由所属 window 独占：`LayoutNodeKey` 只对签发它的树有效；布局变化后让 scene 失效。
- client 不在 `ModelRegistry` 里；需要联合查询时经 client 的借用包同时借两边，mux 不导入 `ClientRegistry`。

## 验证

生命周期与布局的真实 PTY 契约在 `tests/e2e/lifecycle-contracts.sh` 与 `tests/e2e/layout-contracts.sh`；改 link/pin、kill、
detach 或布局时先跑对应脚本。
