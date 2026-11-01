# soma-kernel

多个上下文共享的领域纯值与策略：几何、错误、颜色与样式、按键、typed key、owner 计数容器。kernel 不持状态、不做 I/O；
纯文本算法在 `soma-text`，代际存储在 `soma-slots`，选项解释在 `soma-config`。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `error.rs`、`error/` | 唯一的用户可见错误 `Error`/`Result`、`Code` 与各上下文的错误族 |
| `model_key.rs` | 跨上下文的 typed key（`SessionKey` 等）、client pin、hook 监视与 event sink 身份、续接的 release key |
| `geometry.rs`、`attributes.rs`、`style.rs`、`theme.rs`、`border.rs`、`cell.rs` | 几何、属性、样式、theme、边框与 cell 值 |
| `style_line.rs` | 绘制产出的样式行与 mouse 区间 |
| `colour/` | 颜色值、调色板、xterm 最近色算法与 X11 颜色名 |
| `key/`、`key_event.rs`、`mouse.rs` | 按键值与名称、队列按键事件、鼠标值 |
| `packed_char.rs`、`utf8/` | packed 字符身份与字符表；UTF-8 值、宽度与日志诊断包装 |
| `target.rs` | 目标身份快照、查找策略与目标种类 |
| `owners/` | 带 link/pin 计数的 owner 表，唯一的计数增减规则 |
| `environment/` | 环境与条目视图 |
| `name.rs`、`sort.rs`、`number.rs` | 命名规则、排序值与引擎、数字与百分比解析 |
| `client_flags.rs`、`option_choices.rs`、`invalidation.rs` | client wire flags、选项枚举值、跨层呈现失效值 |
| 其余单文件 | 各自一个小值类型：`identity.rs`、`queue_item.rs`、`pane_id.rs`、`mux_id.rs`、`log_key.rs` 等 |

## 设计约束

- 公开 ID 与内部 `*Key` 是两套标识：key 带 generation，只由签发它的 registry 解释，不输出给用户。
- 不可 Clone、无 `Drop` 的 pin 与 release key 只能被所属 owner 消费一次。
- 字符表与宽度表是两份独立的共享表：按键名、选项渲染与 packed 操作只借字符表，宽度诊断只借宽度表。
- 日志中的对象名只来自 key，不用地址。
