# Format 域

## 概览

`format/` 负责 `#{...}` 格式展开、样式化绘制与宽度裁剪，以及它依赖的 JSON、模糊匹配和正则替换辅助。

## 定位

| 关注点 | 位置 |
| --- | --- |
| 门面、模块声明与 re-export；`FORMAT_*` 限值常量 | `mod.rs` |
| 借用型展开器 `Expander` 完整实现与递归状态 `FormatExpandState`、`ExpandFlags`；同文件的借用型协作者 `FormatLookup`（变量/选项查找与 pane 搜索）、`ReplacementExpander` 与 `Replacement`（条件选择、modifier 执行与累计 flags；私有阶段区分直接值、循环、比较、表达式与展开/尺寸变换）、`ModifierParser`（名称识别后扫描参数）、`FormatModifier`、`ModifierFlags`、`ArithmeticExpander` 与 `ArithmeticOperator`、`LoopExpander` 与选项行快照 `FormatLoopOption`；入口 `format_single_from_target`、`format_handle_cycle_due`、`ordered_pane_keys` | `expander.rs` |
| `FormatTree` 完整实现：构造（首参为 `FormatBorrow`，树不持根、不带类型参数）、`expand_single`、目标、默认值、entries/lazy 缓存、遍历与合并；`FormatFlags`、`FormatContext`、构建树时的 queue item 来源 `FormatQueueItem` | `format_tree.rs` |
| format 自有借用包 `FormatBorrow`（字段私有：一份 `ClientBorrow` 加 format job/start 仓库、paste buffer、time locale、启动时间、socket 路径、style links 与 object-safe 端口 `PanePresentationAccess`；mux、屏幕、选项门面 `options()`、client 仓库等经 `clients()`/`mux()` 投影；child 树复制同一包，app 经 `CoreState::format_borrow()` 以 `FormatBorrowInit` 构造）；queue item 的 client、target、鼠标与合并 formats 经具体 `queue_store` 现读（合并规则唯一定义在 `src/queue/queue_item.rs::format_entries`）；verbose 诊断交给树上调用方装的 `FormatDiagnostics<'a>` sink（唯一生产装配点 `display-message -v`），在原诊断点同步调用、子树继承。树的 `job_client` 只是非拥有 key，不 pin client：树借根，活不过一次同步调用，client 只在 driver 的 deferred-free 边界回收 | `format_borrow.rs` |
| pane 默认颜色与样式规则 `PaneStyles`（C `tty_default_colours`）：消费 STYLECHANGED、先发布基色再展开 window-active-style/window-style（递归 `#{pane_bg}` 读到刚发布的基色），按 active 合成 cell 与 dim；format 回调、server 呈现、ui 重绘直接调用 | `pane_styles.rs` |
| caller entry 值类型 `FormatEntry`、`StringCallback`、字节边界与 entries 回归测试 | `format_entry.rs` |
| 读取 session 选项的 grid 单词入口 `format_grid_word`（文本算法在 `src/emulator/grid/mod.rs`） | `format_lookup.rs` |
| format callback 读取 ui 自有 pane 呈现的保留边界端口 `PanePresentationAccess`（decision 006；实现方 `ui::pane_ui_state::PaneUiState`，根只装配引用）：mode facts/summary、search、可见屏、lazy copy/view 值、copy 文本、mode defaults 与排序用标题比较；所需下层数据（registry、屏幕仓库、选项、`start_time_seconds`）由 format 作参数传入。`PaneModeValue`、`PaneModeSummary`、`PaneModeKind`、`PaneDefaultTargets` 与三个 list-mode 默认模板常量（ui descriptor 引用）同在此文件；目标推导与 window defaults 在 `format_tree.rs`，pane 排序在 `expander.rs::ordered_pane_keys` | `pane_presentation_access.rs` |
| callbacks 模块装配 | `callbacks/mod.rs` |
| builtin 表 `FORMAT_TABLE`、`format_table_get`、条目 `BuiltinEntry` 与回调种类 `BuiltinCallback`；共享浮点辅助 `append_fixed_float` 与 logging/浮点兼容测试 | `callbacks/format_table.rs` |
| server、主机、用户与配置 callbacks | `callbacks/server.rs` |
| client 与 client TTY callbacks | `callbacks/client.rs` |
| session 与 session group callbacks | `callbacks/session.rs` |
| window 与 winlink callbacks | `callbacks/window.rs` |
| pane、进程、布局与 mode callbacks | `callbacks/pane.rs` |
| screen、grid、光标与终端模式 callbacks | `callbacks/screen.rs` |
| mouse 事件、命中区域与文本 callbacks | `callbacks/mouse.rs` |
| paste buffer callbacks | `callbacks/buffer.rs` |
| jobs 模块装配与 re-export | `jobs/mod.rs` |
| 任务缓存身份：scope `FormatJobScope` 与 tag `FormatTag` | `jobs/cache_identity.rs` |
| 跨展开任务缓存 `FormatJob`、任务状态 `FormatJobState`、任务命令与输出的共享字节 `OwnedFormatBytes`；只作用于缓存的状态步骤（cwd 选择、closed、retire、tidy、shutdown、client 解绑）；launch/update/complete 接线归 `src/command/format_jobs.rs`，process 的释放事实由 command 显式调用 `format_job_closed_for_key` | `jobs/format_job.rs` |
| format job 的 owner 存储与 scope/tag/命令字节索引 `FormatJobRegistry`（由 `FormatJobStore` 持有，经 `FormatJobStore::with_registry[_mut]` 借用） | `jobs/format_job_registry.rs` |
| 角色本地 format job 缓存存储 `FormatJobStore`（由 `CoreState` 原位按值持有） | `jobs/format_job_store.rs` |
| 待启动 format job 的 FIFO、请求 ID issuer 与入队错误 `PendingEnqueueError`（`FormatStartState::try_enqueue` 先读 `runtime::PendingWork` 的 shutdown fence，拒绝时不耗 serial、不改 FIFO、不唤醒；`FormatBorrow` 以具体 `starts`/`pending` 引用携带） | `format_start_state.rs` |
| 借用型 `JobExpander`（命令展开 → cache_entry/refresh_job → 借用外 apply_request → 输出展开），私有调度选择 `RequestAction` | `jobs/job_expander.rs` |
| 格式字节语法与分隔扫描（`has_format`、`format_skip_bytes`、`format_true`） | `syntax.rs` |
| shell/style quoting | `quoting.rs` |
| 本地日历 `LocalTime`、ctime 字节边界、时间格式与相对时间 | `time.rs` |
| 按时间远近选择格式的时间戳 `PrettyTime` | `pretty_time.rs` |
| callback value 构造辅助 | `value.rs` |
| callback 逐项拼接的列表值 `JoinedValue` | `joined_value.rs` |
| draw 模块装配与宽度/裁剪入口的受限重导出 | `draw/mod.rs` |
| `#[...]` 样式绘制、segment/list 合成与 mouse ranges；具体绘制输入 `FormatDrawInputs`（style 超链接表与本次临时屏资源）；共享 hash scanner；私有只读扫描输入 `DrawScan` 与策略位集 `ScanOptions`、`FormatDrawState`（逐字节绘制、样式/list/range 转移、完成后合成与发布）、`FormatDrawOutput`（segment 合成与 range 平移）、`FormatDrawRange`（mouse span）与临时 screen 槽位 `DrawSegment`；remain-on-exit 的 released 展开与绘制入口 `draw_exit` | `draw/drawing.rs`（`format_draw`、`format_leading_hashes`、`draw_exit`） |
| 方框边框与标题绘制 `BoxDrawing`，显式接收同一 `FormatDrawInputs` | `box_drawing.rs` |
| 样式行与 ranges 输出的值类型 `StyleLine`、`StyleRanges` 在 kernel（client 持有 status 行表，format 鼠标回调经 client 读取）；绘制写入调用方给的 `StyleRanges` | `src/kernel/style_line.rs`；`draw/drawing.rs` |
| 格式列宽与左右裁剪 | `draw/width.rs`（私有；`format_width`、`format_trim_*` 经 `draw/mod.rs` 受限重导出） |
| JSON 解析与查询 | `json/mod.rs`（`PARSE_DEPTH_MAX` 限深）、`json/parser.rs`（`parse` 与 token 类型）、`json/node.rs`（`Node`、`find`） |
| 模糊匹配与高亮列；私有 `fuzzy_highlight_columns` 在组评分之后投影裁剪后的列位图 | `fuzzy.rs`（`fuzzy_match`、`FUZZY_*` 权重） |
| POSIX regex 匹配边界与正则替换 | `regsub.rs`（`regex_matches`、`regsub`） |
| 测试共享的空树、lazy source 与子进程断言 | `test_support.rs`（仅 `cfg(test)`） |

## 测试定位

- 测试留在被测文件的单一 `#[cfg(test)] mod tests` 内，不从 callback 表集中查找。
- caller entry 与 lazy/reentry 测试在 `format_entry.rs`；遍历与合并测试在 `format_tree.rs`；展开字节边界在
  `expander.rs`；truth 与分隔扫描在 `syntax.rs`；quoting 在 `quoting.rs`；value 边界在 `value.rs`。
- grid word/line/hyperlink、grid fixture 与长值增长测试在 `emulator/grid/mod.rs::tests::text`；job 生命周期与隔离 shutdown 测试在 `jobs/format_job.rs`，job 索引/stale key/owner 替换测试在 `jobs/format_job_registry.rs`。
- config list 测试在 `callbacks/server.rs`；start-command list 测试在 `callbacks/pane.rs`；logging 与
  fixed-float 对照在 `callbacks/format_table.rs`，其中 logging 测试覆盖 `expander.rs` 的日志兼容入口。
- 跨测试文件复用的 fixture 只放在 `test_support.rs`。子进程过滤路径必须跟随测试的最终模块路径，
  子进程统一经 `soma_test_harness::ChildTest` 启动，它会确认子进程恰好跑了 1 个测试，不能只检查退出码。

## 局部约束

- 区分三类状态：`FormatTree` 是一次展开的上下文（变量与 lazy 回调），`Expander` 借用树，`FormatExpandState` 只保存递归深度、时间与 flags，不存树地址；`FormatJob` 是跨展开存活的任务缓存。不要把后者的生命周期绑到前两者上。
- `Expander` 与 `FormatTree` 的固有方法分别只放在 `expander.rs` 与 `format_tree.rs`；其他操作通过短生命周期借用型对象组合，不拆散固有 impl，也不为包装对象增加堆分配。
- lazy 回调只算一次并缓存到条目的 `value`；回调先拷出函数指针和 key，释放条目借用后以 `&mut FormatTree` 调用，返回后再按 key 查找条目。
- builtin 每次读取都重新计算，不进入 caller lazy 缓存；时间 builtin 的 `Some(0)` 仍是值。
- callback 的目标字段通过 `FormatTree::with_*` 短共享借用读取；闭包内只读取字段或调用纯方法。
  选项查询、格式展开、mode callback、事件与 I/O 必须在闭包返回后执行，先拷出 key 或拥有型输入。
- `format_job_update`/`format_job_complete` 按 key 写回输出，并在结束任务借用后按 client key 标记状态栏重绘。任务命令与输出共享不可变字节；client 解绑清空 key，迟到回调仍由任务 key 重查。不得改变关闭、重启与 owner 回收顺序。
- 对象循环先在一个 registry 借用内排序并快照 child keys，释放借用后才构造 child、补默认值与展开；选项、环境循环也先取拥有型快照，不能让借用跨过回调。
- 展开与任务命令按原始字节处理（`OwnedFormatBytes`），不要为方便改成 UTF-8 字符串往返。
- `draw/mod.rs` 保留宽度与裁剪入口 `format_width`、`format_trim_left`、`format_trim_right`，实现与直接单测在私有 `draw/width.rs`；修改时对照终端单元宽度、宽字符与样式标记的现有测试和固定基线。
- `regsub.rs` 保留 tmux 按字节的反向引用规则；`fuzzy.rs` 的权重常量影响匹配结果排序，改动要核对调用方的用户可见结果。
- `json/`、`fuzzy.rs`、`regsub.rs` 都以字节切片和拥有型值处理，不在展开主流程里混用其他表示。
