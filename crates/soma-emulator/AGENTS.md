# soma-emulator

终端输入解析与屏幕状态（上游 `input.c`、`screen.c`、`screen-write.c`）：把 pane 程序的输出字节解析成 grid 与
屏幕的变化，并经 `ScreenWriter` 写屏。grid 存储与超链接仓库在 `soma-grid`，终端渲染在 `soma-tty`，可见屏的选择与 UI 在 `soma-ui`。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `input/` | 输入解析：`InputParser` 状态机、各转义族的分派、参数与字符串收集、UTF-8 组装、SGR、reply 队列 |
| `screen/` | `Screen`、选择区、默认光标样式、进度条 |
| `screen_write/` | `ScreenWriter` 写屏：写者所有权、写屏目标、收集与同步输出脏行、边框字符表 |
| `writer_borrow.rs`、`writer_dispatch_state.rs` | writer 的借用束；属于写屏本身的派发规则 |
| `screen_output.rs`、`drawing_context.rs` | 写屏输出端口 `ScreenOutput`（实现在 ui）；绘制上下文与重绘路由 |
| `input_borrow.rs` | 解析器的借用束 |
| `pane_presentation_query.rs` | 解析器在转义分派点同步查询呈现状态的端口（实现在 server） |
| `pane_screen_store.rs`、`pane_screens.rs` | 按 `PaneKey` 存放每个 pane 的屏幕、状态屏、调色板、脏位与 parser 句柄 |
| `pane_facts.rs`、`pane_settings.rs` | 调用方采样的 pane 事实；构造 pane 屏幕所需的设置 |
| `input_effects.rs`、`input_notifications.rs`、`invalidation.rs` | 解析产生的有序效果与通知，由 server 在批末执行；mux 也用的呈现失效请求 |
| `emulator_state.rs`、`emulator_settings.rs` | 角色本地的 parser registry 与缓冲策略；全局设置 |
| `keys.rs` | 按键与鼠标编码成给应用的字节 |
| `style_links.rs`、`screen_resources.rs`、`screen_owner.rs` | 样式链接、写屏所需的共享资源、屏幕所有权 |
| `reply_output.rs` | 终端应答的出口端口 `ReplyOutput`（实现在 server，写到 pane 的终端） |
| `shell_marks.rs` | pane 的 OSC 133 shell 标记：提示符与命令的起止时刻、退出码，只由该 pane 的解析器写 |
| `drawing_source.rs` | `tty_draw_line()` 需要的只读屏幕事实，来自活屏或派发快照 |
| `option_choices.rs` | emulator 解释的选项取值：extended keys、剪贴板、passthrough、光标样式 |
| `x11_colour.rs` | 带 tmux 诊断的终端颜色规格解析入口 |
| `emulator_timer.rs` | emulator 的定时器（输入解析超时、输入请求、同步输出），在 emulator 自己的表里 |

## 设计约束

- 终端数据按字节处理：保持分块 UTF-8 与转义序列的行为，有损文本转换不进入终端输出。
- 解析、屏幕状态与 TTY 渲染职责分开；沿用现有模块所有权，不另建并行的终端框架。
- emulator 不依赖 ui 与 server：需要呈现状态或输出时经本 crate 定义的端口（`PanePresentationQuery`、`ScreenOutput`、
  `ReplyOutput`），由上层在栈上实现后传入。
- emulator 不持有 I/O：应答在到期时刻经 `ReplyOutput` 写出（解析中、请求完成、超时、取消或释放时），不做成返回值。
- 解析可能因 alternate-screen 切换而挂起，由 server 修复布局后续跑；其余效果进入有序缓冲，批末执行。
- 借用束只在作用域内有效，不跨事件、重入、命令或 TTY 写入持有 pane 借用；跨阶段只保留拥有型状态。
- 交互兼容性要用真实 PTY 验证，单元测试不够。
