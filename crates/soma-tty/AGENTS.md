# soma-tty

终端输出、capability 与终端输入解码（上游 `tty.c`、`tty-term.c`、`tty-keys.c`、`tty-features.c`）。terminfo 数据查找
与参数展开在独立 crate `soma-terminfo`；单 client 终端的生命周期编排在 `soma-server`。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `client_tty/tty.rs` | TTY owner `Tty` 与它唯一的 inherent 实现：cell、属性、光标、模式与行绘制 |
| `client_tty/` 其余 | 输出队列与上下文、TTY 命令、光标与 viewport、颜色能力与写出、overlay 裁剪；`tty_native.rs` 是终端流的生命周期（启动、挂起、关闭与恢复计划），`tty_output.rs` 把输出交给流的 `Port` |
| `client_terminal.rs` | 每个 client 的终端状态：identify 报告的身份、feature 与拥有的 `Tty` |
| `term.rs`、`features.rs`、`acs.rs` | capability 发现与覆盖、终端特性、ACS 表 |
| `keys/`、`terminal_key_input.rs` | 终端输入解码：key trie、静态 key 表、解析结果；拥有型输入 |
| `driver/` | 终端恢复（`TtyRestore`：经 `Port::with_fd` 按序写出恢复字节并还原 termios）、termios 与尺寸 |
| `tty_state.rs`、`term_id.rs` | 角色本地 tty 状态：终端身份列表、调试日志、共享 tparm 变量 |
| `tty_timer.rs` | client 终端的定时器（按键、启动、剪贴板与阻塞），在 tty 自己的表里 |

## 设计约束

- 终端与 capability 数据按字节处理，保持分块 UTF-8 与转义序列的行为，有损转换不进入终端输出。
- 解析、屏幕状态与渲染职责分开，不另建并行的终端框架。
- `impl Tty` 只在 `client_tty/tty.rs` 一处；只被 `Tty` 使用的组合结构与它同文件，各自持私有状态。
- TTY 命令借用 cell 与字节载荷同步派发；收集到的字节在 client 回调前脱离屏幕借用。
- 输入解码显式借宽度表与字符表，绘制快照只持字符表，与源 grid 共享字符身份。
- `soma-terminfo` 是 client 侧的数据查找，不是 ncurses 依赖，也不在 server 侧查库。
- 终端流在角色资源表里；`Tty` 只持流的句柄与生命周期状态，读写循环与读写会话由 app 的 `TtySession` 在 `TTY` 阶段运行，
  启动与停止由 server 的 `TtyLifecycle` 每回合推进。tty 不 spawn 任务，也不碰 fd，除了恢复步骤里经 `Port::with_fd` 的系统调用。
- 交互兼容性要用真实 PTY 验证，单元测试不够。
