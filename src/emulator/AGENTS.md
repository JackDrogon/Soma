# Emulator 领域

## 概览

`emulator/` 包含终端输入解码、屏幕/grid 状态。 这些模块按职责归组，但仍属同一
crate，直接交换领域类型。

## 定位

| 关注点 | 位置 |
| --- | --- |
| 模块装配与重导出（各子目录 `mod.rs` 同样只做装配） | `mod.rs`、`grid/mod.rs`、`input/mod.rs`、`input/parser/mod.rs`、`screen/mod.rs`、`screen_write/mod.rs` |
| `PaneScreenStore`：按 `PaneKey` 代际存放 `PaneScreens`；base 屏幕槽、状态屏、调色板、同步输出脏行与 deadline 序号、parser handle，以及 emulator 自有 `ScreenFlags`（REDRAW、DROP、STYLECHANGED、THEMECHANGED）；脏状态同步读写，不随效果缓冲延后；`PaneSettings` 构造必填；模型签发/回收时与 process 同点注册/取出 | `pane_screen_store.rs`、`pane_screens.rs` |
| 转义序列分派点的同步呈现边界端口 `PanePresentationQuery`（`BOUNDARY_PORTS`，design `target.md` §3.3）：control/style 前景、背景、theme、default cell、last theme 提交、OSC 52 中途取可见屏 `take_visible_screen`，以及 client 请求的选择/链接（按 parser 队列顺序同步提交）；由 server 的栈上适配器 `src/server/pane_presentation.rs::PanePresentation` 实现，emulator 不 `use ui` | `pane_presentation_query.rs` |
| `InputParser`（私有状态、完整 inherent impl）、`InputDeadlineState`、`SavedCursor` 与跨族集成测试；不可克隆的注册凭证 `InputParserHandle`，拥有者以 `release(self, InputBorrow)` 显式注销，不持根回指、析构无跨仓库效果 | `input/parser/input_parser.rs`；`input/parser/input_parser_handle.rs` |
| parser 的具体借用束 `InputBorrow`（emulator/writer/process/buffer 状态引用与唯一 `&dyn PanePresentationQuery`，由 `ServerBorrow::with_input(pane, f)` 在栈上装配适配器后借出，不持根、不外泄）；paneless 解析器（`InputOwner::default()`，无 pane）用 `InputBorrow::paneless`，内部私有 `PanelessPresentation` 每个方法 `unreachable!`——不变式：全部呈现查询都在 `parser.pane_key()` 守卫后或依赖只在有 pane 时创建的 request；普通打印宽度直接借当前 screen grid 的共享表 | `input_borrow.rs` |
| 调用方采样的 `PaneFacts`（pane ID、位置、尺寸、window key/尺寸/pixels、mode 是否激活），alternate-screen 修复后刷新；palette、脏位与 parser handle 直接借屏幕仓库；OSC 133 命令状态直接读写 process | `pane_facts.rs`、`input/parser/input_state.rs` |
| 拥有型输入通知 `InputNotice` / `InputCommandFacts`（含 buffer 增删名字）；用例持有的有序 `InputEffects` / `InputEffect`（notice、bell、rename、失效），server 批末执行；alternate-screen 布局以 `Suspend` 让出，不是批末效果 | `input_notifications.rs`、`input_effects.rs`；执行器 `src/server/input_effects.rs` |
| 解析器状态、动作、转移表与 C0/ESC/CSI/DCS/APC/OSC 分派视图（`InputState`、`InputAction`、`C0Dispatch`…`ApcDispatch`、`OscDispatch`）；私有 path、RIS、shell 生命周期、winops 参数消费与 title-pop 阶段 | `input/parser/input_state.rs` |
| ESC/CSI 命令类型、查表与 dispatch_selection 测试（`EscCommand`、`CsiCommand`） | `input/parser/sequence.rs` |
| 输入 cell、终端模式（含私有 theme-update 提交阶段）、请求身份与字符串终止符（`InputCell`、`InputModes`/`DecMode`、`InputRequest`、`InputTerminator`） | `input/parser/{input_cell,input_modes,input_request,input_terminator}.rs` |
| OSC 调色板/默认颜色与剪贴板请求（`ColourRequests`、`ClipboardRequests`）；OSC 52 selection 先经 `PanePresentationQuery::take_visible_screen` 取可见屏，再 `ScreenWriter::start_pane` 同步输出，buffer 直接借仓库同步增删，通知进入有序缓冲 | `input/parser/colour_requests.rs`、`input/parser/clipboard_requests.rs` |
| reply 效果及其测试（`InputReply`、`ReplyDispatch`）；`ReplyQueue` 有序请求存储；`input_request_reply` 返回拥有型 clipboard capture，由 tty 在 query 复查前同步存储 | `input/parser/reply_dispatch.rs`；`input/reply_queue.rs` |
| pane 解析步骤与解析器绑定（`input_parse_buffer`、`input_reset_pane`）；解析返回已消费字节与 `Suspend::AlternateScreen`，parser 保留同序列待续 mode 参数，server 修复后刷新 `PaneFacts` 再续跑；paneless `input_parse_screen` 不挂起且效果为空 | `input/parser/{pane,input_parser,input_modes}.rs`；`src/server/pane_input.rs` |
| 解析器自有的收集器：参数（`InputParams`、有界 `SequenceBytes`）、字符串载荷 `InputStringBuffer` | `input/params.rs`、`input/input_string_buffer.rs` |
| `TextAssembler`：字节打印与分块 UTF-8 组装；输入 SGR 属性 | `input/text_assembler.rs`；`input/sgr.rs` |
| `InputContexts` driver registry | `input/input_contexts.rs` |
| 角色本地 emulator 状态 `EmulatorState`：parser registry、输入身份、parser 缓冲策略与可 unwind 的分派租约（由 `CoreState` 按值持有）；全局 `EmulatorSettings`（含 `buffer_limit`）由上层同步维护 | `emulator_state.rs`、`emulator_settings.rs` |
| emulator 唯一共享 fixture 入口（`cfg(any(test, feature = "test-support"))` 的 `pub mod`，别的 crate 的测试经 `test-support` feature 使用）：无根夹具 `EmulatorFixture`/`default_settings`；inline 子模块 `input`（语料/reply 与钩子）、`screen_write`（`render` 等）、`grid`（`standalone_grid`）；以及给别的 crate 的测试转调 `pub(crate)` 步骤的有名字函数（`grid`、`screen`、`pane_screens`、`screen_write`、`screen_output`、`hyperlinks`、`input` 子模块，每个只调用同名项，原项可见性不变）。只给本 crate 测试用的项 `#[cfg(test)]` | `test_support.rs` |
| 按键与鼠标编码给应用的字节（`InputKeyOutput`，含私有无修饰字符直写阶段）；UTF-8 值/宽度 | `keys.rs`；`crates/soma-text/src/utf8/`、`crates/soma-text/src/width/`，静态诊断在 `src/kernel/utf8/` |
| Key 与 grid 共用的 packed 字符编码和角色内字符驻留表 | `src/kernel/packed_char.rs`（`PackedUtf8Char`、`CharacterTable`） |
| `codepoint-widths` 默认宽度与用户覆盖刷新 | `src/config/widths.rs`；共享宽度表经 `MuxBorrow::widths` 借用 |
| OSC 8 超链接 registry（`Hyperlinks`、`HyperlinkStore`） | `hyperlinks.rs`；`HyperlinkStore` 只长期持 `Rc<WidthTable>` |
| `Grid` 存储、历史、dump、reflow 与 `wrap_position`，单词/行文本/hyperlink URI 提取（私有 `GridCells`）、私有 SGR attribute 编码阶段及语料测试 | `grid/grid.rs` |
| grid cell 与行表示（`Cell` 含 `apply_fill`、`PackedCell`、`Line`、`ExtendedCell`、`Osc133Marks`） | `grid/cell.rs`、`grid/packed_cell.rs`、`grid/line.rs` |
| copy-mode 在 grid 上的光标移动 `GridReader`；输出范围的私有 prompt 查找、末行定位阶段 | `grid/grid_reader.rs` |
| 屏幕状态 `Screen`、`TabStops`、`WriteLine`、光标与模式、reflow 与生命周期测试；共享属性/颜色/样式 | `screen/screen.rs`；`src/kernel/attributes.rs`、`src/kernel/colour/`、`src/kernel/style.rs` |
| 选择区与 `ModeKeys`、默认光标样式、OSC 9;4 进度条 | `screen/selection.rs`、`screen/default_cursor.rs`、`screen/progress.rs` |
| `ScreenWriter`（只持 `WriterBorrow`，全部构造/恢复入口显式接收该借用束）、无 host 泛型的 `WriterState` / `WriterDispatchState` 与完整 writer 实现（含线、方框、同步输出启动、组合字符/Hangul jamo 合并）；`CollectBuffer`、`FlushState`、`CollectedScroll` 及其测试 | `screen_write/screen_writer.rs`；`writer_dispatch_state.rs` |
| writer 的 Copy 借用束 `WriterBorrow`：具体 screen/emulator/deadline 仓库引用与 `ScreenOutput` 边界端口（不含呈现端口，可见屏由调用方经 ui 选好后 `start_pane`）；`HistoryClock` 与可选 `PaneFacts` 是本次用例的值，不跨 turn 保留；只经作用域访问器 `UiBorrow::{with_writer, with_pane_writer}` 借出（借用束不出作用域，writer 在作用域内 `finish`，跨阶段只留 `WriterState`），输入路径经 `with_input_borrow`；scrollbar redraw 由 `redraw_scrollbar` 依 `PaneFacts` 直接写屏幕脏位，alternate-screen 布局归 server | `writer_borrow.rs`；装配 `src/app/core.rs` |
| 无 host 泛型的 `DrawingContext` / `DrawingFacts`，重绘路由 `RedrawRoute` 与 client 路由 `ClientRoute`；writer 经 `&dyn ScreenOutput` 派发的 object-safe 输出端口，只为 pane 目标调用（安装 pane 样式与路由、同步资格、遮挡、原点、可见区、offset deadline、client 扇出与重绘）；可见区成员判断 `position_is_visible` 与裁剪前奏 `clip_window_span`（mux `window_visible_ranges` 复用）是本文件的纯函数 | `drawing_context.rs`；`screen_output.rs` |
| 写屏派发状态 `WriterDispatchState`：C `screen-write.c` 里属于写屏本身的规则在这里执行，不经端口——detached 目标（`wp == NULL`）的全部分支、`initctx` 骨架与初始化回调、光标钳制、`should_draw_lines`（读屏幕仓库）、遮挡结果的 writer 内缓存 | `writer_dispatch_state.rs` |
| `WriterScreen`：写者所有权转移与重入边界释放；base 屏直接经 `PaneScreenStore` 按原 key 取还，不持根、不保留仓库借用 | `screen_write/writer_screen.rs` |
| writer 目标 `WriterTarget` 与无 host 的纯初始化器 `InitDrawingContext`；popup 目标 `PopupWriterTarget` | `screen_write/target.rs`；`screen_write/popup_writer_target.rs` |
| 收集项 `CollectItem`；同步输出脏行 `DirtyRows` / `SyncScroll`；同步输出结束与到期入口只收 `WriterBorrow`，tracker、redraw/drop 状态直接借屏幕仓库，身份和几何读取本次用例的 `PaneFacts` | `screen_write/collection.rs`；`screen_write/dirty_rows.rs`；`screen_write/synchronized_output.rs` |
| screen writer 消息解码 `MessageUnits` | `screen_write/message_units.rs` |
| 边框与方框的字符表 `BorderTable`、cell 样式辅助 | `screen_write/border.rs` |
| 不在 emulator 子树：`ScreenOutput` 的实现 `ScreenDispatch`（由 `ui::UiBorrow::with_writer` 在栈上构建，经它输出的 writer 测试在其 `tests::screen_writer`）；UI 菜单绘制；方框绘制测试在 `src/format/box_drawing.rs` | `src/ui/screen_dispatch.rs`；`src/ui/overlay/menu_draw.rs` |

## 局部约束

- 终端与 capability 数据按字节处理。保持分块 UTF-8 与转义序列行为；不要让有损文本转换进入终端输出。
- 解析/输入、屏幕状态与 TTY 渲染职责保持分离；沿用现有模块所有权，不要另建并行的终端框架。
- `Line` 的 packed cell 存取只借 `CharacterTable`；消息测量与解码只借 `WidthTable`。Grid 分持两表，
  TTY drawing 快照只持字符表；复制、reflow 与备用屏克隆原句柄，宽度刷新就地更新共享表。
- 本 crate 的测试只用本 crate 与依赖（在 `soma-emulator` 自己的 lib 测试目标里运行）：detached 写屏与 paneless 解析用
  `EmulatorFixture`；断言上层用例效果（经 pane、client 或 `ScreenOutput` 实现输出）的测试放在定义该用例的上层文件
  （`src/server/pane_input.rs`、`src/ui/screen_dispatch.rs` 等），见[测试归位设计](../../docs/test-placement-design.md) §3。
- TTY 命令使用带借用 cell/字节载荷的 `TtyCommand<'_>` 和同步预备分派。收集到的字节必须在 client
  回调前脱离其 screen 借用；组合进 `WriterState` 的 `FlushState`
  持有可复用的发射缓冲。输出处理函数保持短暂的终端借用，直到 client-output 上下文被拆分。
- 输入测试放在被测实现文件末尾的 `#[cfg(test)] mod tests`
  中，不使用外置测试模块；各族冻结差分语料与各自 parser 同文件，跨族集成测试放在
  `input/parser/input_parser.rs`。共享语料辅助与 reply 捕获只放在 `test_support.rs` 的 `input` 子模块。
- 输入分派直接借用 `InputParser`。其余 pane、调色板、client 与 writer-target
  指针边界不得跨事件、registry 重入、命令或 TTY 写入持有 pane 借用。
- 终端行为变更遵循上级指南的固定基线与真实 PTY 验证要求；仅靠单元测试不能确立交互兼容性。
