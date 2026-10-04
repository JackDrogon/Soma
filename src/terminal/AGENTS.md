# Terminal 领域

## 概览

`terminal/` 包含终端输入解码、屏幕/grid 状态、终端输出与 capability
处理。这些模块按职责归组，但仍属同一 crate，直接交换领域类型。

## 定位

| 关注点                                                                     | 位置                                                                                          |
| -------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------- |
| pane 输入门面与集成的序列解析器差分测试                                    | `input/{mod,parser_tests}.rs`                                                                 |
| `InputParser`（私有状态、完整 inherent impl）、转移表、deadline 与状态测试 | `input/parser.rs`                                                                             |
| 解析器自有的收集器：参数、有界序列字节、字符串载荷                         | `input/{params,sequence_bytes,string_buffer}.rs`                                              |
| `TextAssembler`：字节打印与分块 UTF-8 组装                                 | `input/text.rs`                                                                               |
| C0、ESC、CSI、DCS、APC、OSC 分派器（借用解析器的视图）                     | `input/{c0,esc,csi,dcs,apc,osc}.rs`                                                           |
| 输入 SGR 属性与终端模式                                                    | `input/{sgr,modes}.rs`                                                                        |
| OSC 调色板/默认颜色与剪贴板                                                | `input/{colours,clipboard}.rs`                                                                |
| pane 输入入口与解析器绑定                                                  | `input/pane.rs`                                                                               |
| `ReplyQueue` 有序请求存储；reply 效果及其测试                              | `input/reply_queue.rs`；`input/reply.rs`                                                      |
| `InputContexts` driver registry                                            | `input/contexts.rs`                                                                           |
| 共享输入测试 fixture                                                       | `input/test_support.rs`                                                                       |
| 按键输入与 UTF-8 值/宽度                                                   | `input_keys.rs`、`utf8.rs`、`utf8_combined.rs`                                                |
| OSC 8 超链接 registry                                                      | `hyperlinks.rs`                                                                               |
| grid 存储与访问；单词、行文本与 hyperlink URI 提取；私有 view 子模块        | `grid.rs`（`word_at`、`line_text`、`hyperlink_uri`；`grid_view.rs` 为 `grid::view`）、`grid_reader.rs` |
| 屏幕状态                                                                   | `screen.rs`、`attributes.rs`、`colour.rs`、`style.rs`                                         |
| screen writer 门面与导出                                                   | `screen_write/mod.rs`                                                                         |
| screen writer 共享测试 fixture                                             | `screen_write/test_support.rs`                                                                |
| `ScreenWriter` 与 `WriterState` 及完整 writer 实现（含线、方框、同步输出启动） | `screen_write/writer.rs`                                                                      |
| `WriterScreen`：写者所有权转移与重入边界释放                              | `screen_write/writer_screen.rs`                                                               |
| writer 目标类型与回调契约                                                  | `screen_write/target.rs`                                                                      |
| `CollectBuffer`/`WriteLine` 收集；`FlushState` 发射；收集的滚动状态        | `screen_write/{collect,flush,scroll_state}.rs`                                                |
| `TtyDispatch`：上下文构建、client 分派与重绘                               | `screen_write/tty_dispatch.rs`                                                                |
| 同步输出的结束、到期与 pane 脏行                                           | `screen_write/synchronized_output.rs`                                         |
| screen writer 消息解码                                                     | `screen_write/message.rs`                                                                     |
| 边框与方框的字符表、cell 样式辅助                                          | `screen_write/border.rs`                                                                      |
| 菜单绘制（临时；之后迁往 `ui/menu.rs`）                                    | `screen_write/menu.rs`                                                                        |
| TTY 门面与共享测试 fixture                                                 | `tty/mod.rs`                                                                                  |
| TTY owner、组合结构与完整 inherent 实现（含 cell/属性、光标/模式输出与 pane 清除/绘制） | `tty/tty.rs`                                                                                  |
| TTY 命令上下文（含行/区域裁剪 `ClippedSpan`）、命令 enum 与执行            | `tty/{context,commands}.rs`                                                                   |
| TTY 输出队列/计量、光标/区域缓存与属性缓存                                 | `tty/{output,cursor,attributes}.rs`                                                           |
| TTY 颜色选择/输出；overlay 可见区间遍历 `TtyClip`                          | `tty/{colours,clip}.rs`                                                                       |
| TTY deadline 等级、终端请求与生命周期输出                                  | `tty/{deadlines,requests,lifecycle}.rs`                                                       |
| TTY capability 代码、pane 样式、viewport 快照与原生传输状态                | `tty/{code,defaults,viewport,native}.rs`                                                      |
| TTY capability、绘制源 `DrawingSource` 与快照、传输 driver、特性、按键、ACS 表与反向映射 | `tty_term.rs`、`tty_draw.rs`、`tty_driver.rs`、`tty_features.rs`、`tty_keys.rs`、`tty_acs.rs` |
| client 侧 terminfo 查找与参数展开                                          | `terminfo/mod.rs`、`terminfo/tparm.rs`                                                        |

## 局部约束

- 终端与 capability 数据按字节处理。保持分块 UTF-8 与转义序列行为；不要让有损文本转换进入终端输出。
- 解析/输入、屏幕状态与 TTY 渲染职责保持分离；沿用现有模块所有权，不要另建并行的终端框架。
- screen writer 测试放在各实现文件的 `#[cfg(test)] mod tests` 中；共享 screen/options fixture 只放在
  `screen_write/test_support.rs`。collect transcript 测试留在 `screen_write/collect.rs`。
- TTY 命令使用带借用 cell/字节载荷的 `TtyCommand<'_>` 和同步预备分派。收集到的字节必须在 client
  回调前脱离其 screen 借用；组合进 `WriterState` 的 `FlushState`
  持有可复用的发射缓冲。输出处理函数保持短暂的终端借用，直到 client-output 上下文被拆分。
- TTY 实现模块是 `tty/tty.rs` 的子模块，因此自有状态只对终端 owner
  及其实现可见。`TtyOutput`、`TtyCursor`、`TtyAttributes` 和 `TtyDeadlines`
  在各自定义旁持有私有状态和完整实现；不要在这些文件中添加 inherent `impl Tty`
  片段。目录外仍被直接访问的遗留字段保留，直到其调用方一起迁移。
- 输入解析器的生命周期、deadline 与 reply 测试放在各自实现旁；跨族的序列解析器差分语料留在
  `input::tests::sequence_parsers`。共享 reply 捕获只放在 `input/test_support.rs`。
- 输入分派直接借用 `InputParser`。其余 pane、调色板、client 与 writer-target
  指针边界不得跨事件、registry 重入、命令或 TTY 写入持有 pane 借用。
- `terminfo/` 是 client 侧数据查找与 capability 展开，不是原生 ncurses 依赖，也不是 server
  侧数据库查找。其契约与 fixture 见 [`tests/README.md`](../../tests/README.md)。
- 终端行为变更遵循上级指南的固定基线与真实 PTY 验证要求；仅靠单元测试不能确立交互兼容性。
