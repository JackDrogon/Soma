# Tty 领域

## 概览

`tty/` 包含终端输出与 capability 处理。 这些模块按职责归组，但仍属同一 crate，直接交换领域类型。
terminfo 数据查找与参数展开由独立 crate `soma-terminfo` 提供。

## 定位

| 关注点 | 位置 |
| --- | --- |
| TTY 门面与模块装配（子目录 `mod.rs` 同样只做装配）；共享测试 fixture | `mod.rs`、`client_tty/mod.rs`、`draw/mod.rs`、`driver/mod.rs`、`keys/mod.rs`；`test_support.rs` |
| 可见区投影的纯函数 `position_is_visible`、`project_ranges`（mux 可见区间 → `DrawingRanges`）；writer 输出编排（`ScreenOutput` 实现、路由执行、client placement、window offset deadline）在 `src/ui/screen_dispatch.rs` | `dispatch.rs` |
| TTY owner `Tty` 与完整 inherent 实现（含 cell/属性、光标/模式输出与 pane 清除/绘制、私有颜色解析/属性添加/光标形状发射阶段；行绘制 `LineDrawArea`/`LineDrawRun` 与 padding/wrap/cell-choice/run-flush 阶段，复用原单个 byte buffer；probe 专用 `Tty::census`），以及组合结构 `TtyAttributes`、`TtyCursor`、`TtyRegion`、`TtyDeadlines`、`TtyNative`、`TtyColourWriter`、`TtyMouseDrag`；deadline 显式借 `DeadlineState`，恢复快照显式借 tparm `Variables` | `client_tty/tty.rs` |
| retained client 遍历与 coverage 编排 | `src/app/resource_census.rs::census_ttys` |
| 每个 client 的终端状态 `ClientTerminal`（identify 报告的 TERM 名/类型/caps/ttyname、feature 掩码、拥有的 `Tty` 与 written/discarded 计数），由 `Client` 聚合根按值组合；`output_parts` 供输出 split-borrow，`clear_identity` 只清身份不碰 `Tty` | `client_terminal.rs` |
| 单 client 终端的纯部分：恢复计划 `tty_restore_plan`、查询时钟 `request_time`、查询常量与 debug 日志 `tty_create_log`（收 `&TtyState`）；start/resize/features/stop/close/查询与 timer 编排归 `src/server/client_terminal.rs`；分派目标选择 `TtyClientSelection` | `client_tty/tty_client.rs`；`client_tty/prepared_tty_dispatch.rs` |
| TTY 命令上下文 `TtyCommandContext`（含行/区域裁剪 `ClippedSpan`、`PreparedTtyDispatch`）；命令 enum `TtyCommand`/`TtyOutputCommand` 与执行 | `client_tty/tty_command_context.rs`；`client_tty/tty_command.rs` |
| TTY 输出队列/计量 `TtyOutput`；输出上下文 `TtyOutputContext`/`TtyEffects`/`OverlayClip`；输出边界选项 `TtyOutputOptions` | `client_tty/tty_output.rs`；`client_tty/tty_output_context.rs`；`client_tty/tty_output_options.rs` |
| 光标外观快照 `TtyScreenMode`、相对移动的私有 row-motion 判定；viewport：全值输入 `ViewportInput`、纯 `TtyViewport::compute`（fitting/pan/cursor 三步）与只写 Tty 字段的条件提交，采样与 client 提交在 `src/server/terminal_viewport.rs`；pane 默认颜色与样式规则在 `src/format/pane_styles.rs` | `client_tty/tty_cursor.rs`；`client_tty/tty_viewport.rs` |
| TTY 颜色能力与选择 `ColourCapabilities`、颜色输出 trait `ColourWriter`；overlay 可见区间遍历 `TtyClip` | `client_tty/colours.rs`、`client_tty/colour_writer.rs`；`client_tty/tty_clip.rs` |
| 原生传输生命周期 `TtyNativeLifecycle`；传输 `TtyTransport`（私有完成 chunk 释放、wake/read/write 服务阶段）与只收 `Tty` 的 native 状态步骤 `TtyDriver`（requested start/stop、commit、quiescing、restore plan、finish stop）；start prepare/commit、stop admission、restore prepare 与 barrier cleanup 的编排归 `src/server/tty_lifecycle.rs`，任务准入归 app driver | `client_tty/tty_native.rs`；`client_tty/tty_driver.rs` |
| TTY capability（`TtyCode`、`TermCaps`、override；`tty_term_create` 只收具体 `TermDiscoveryInput`（terminal-features/overrides、COLORTERM 原始字节）并返回 `TermDiscovery`；私有 snapshot 加载、必需能力校验、VT100/RGB 推断与 COLORTERM 分类）；终端特性 `TermFeature`；ACS 表与反向映射 | `term.rs`；`features.rs`；`acs.rs` |
| 绘制源 `DrawingSource` 与 packed-line 快照 `TtyDrawingScreen` | `draw/drawing_source.rs`、`draw/tty_drawing_screen.rs` |
| 终端恢复 `TtyRestore`（不持根：只持 tparm 变量的 `rc::Weak` 数据视图与建立时 fallback）、传输事件/输出 chunk（`TtyDriverEvent`、`TtyOutputChunk`）、termios/尺寸/非阻塞 | `driver/tty_restore.rs`、`driver/tty_transport.rs`、`driver/terminal_modes.rs` |
| 无根终端解码 `TtyKeys`：具体 tables/deadlines 与 terminal 数据步骤（私有 query/mouse/extended 解码；emulator 返回的拥有型 clipboard capture 在 `OSC52_QUERY` 复查前走普通同步 buffer 路径），prepare/partial-expiry/take 返回 typed reply/key，不做 client 事件或 drain；拥有型 `TerminalKeyInput` 保留 `Rc<[u8]>`；`KeyTrie`；`MouseEvent`；解析结果 `ParseResult` | `keys/tty_keys.rs`、`terminal_key_input.rs`；`keys/key_trie.rs`；`keys/mouse_event.rs`；`keys/parse_result.rs` |
| TTY 静态 key 定义：raw、xterm 模板/修饰参数与 terminfo 表 | `keys/tables.rs` |
| client 侧 terminfo 快照 `Database`、私有有界 regular-file candidate 读取与参数展开 | 独立 crate `crates/soma-terminfo/src/{database,tparm}.rs`；crate 根别名 `crate::terminfo` |
| 角色本地 tty 状态 `TtyState`：终端身份列表、debug tty log、共享 tparm 变量（唯一强 owner 为私有 `Rc<Variables>`，对外只给借用或弱数据视图；由 `CoreState` 按值持有） | `tty_state.rs` |

## 局部约束

- 终端与 capability 数据按字节处理。保持分块 UTF-8 与转义序列行为；不要让有损文本转换进入终端输出。
- 解析/输入、屏幕状态与 TTY 渲染职责保持分离；沿用现有模块所有权，不要另建并行的终端框架。
- `keys/tty_keys.rs` 的 UTF-8/extended-key 解码显式借宽度表与字符表；trie 日志只借字符表。 `draw/tty_drawing_screen.rs` 的
  packed-line 快照仅持 `Rc<CharacterTable>`，保留与源 Grid 相同的字符身份。
- TTY 命令使用带借用 cell/字节载荷的 `TtyCommand<'_>` 和同步预备分派。收集到的字节必须在 client
  回调前脱离其 screen 借用；组合进 `WriterState` 的 `FlushState`
  持有可复用的发射缓冲。输出处理函数保持短暂的终端借用，直到 client-output 上下文被拆分。
- TTY 实现模块是 `client_tty` 的子模块，因此自有状态只对终端 owner
  及其实现可见。`TtyOutput`（`tty_output.rs`）以及只被 `Tty` 使用、与它同在 `tty.rs` 的 `TtyCursor`、
  `TtyAttributes`、`TtyDeadlines` 都在各自定义旁持有私有状态和完整实现；inherent `impl Tty` 只有 `tty.rs`
  一处，不要在其他文件添加片段。目录外仍被直接访问的遗留字段保留，直到其调用方一起迁移。
- `soma-terminfo` 是 client 侧数据查找与 capability 展开，不是原生 ncurses 依赖，也不是 server
  侧数据库查找。其契约与 fixture 见 [`tests/README.md`](../../tests/README.md)。
- 终端行为变更遵循上级指南的固定基线与真实 PTY 验证要求；仅靠单元测试不能确立交互兼容性。
