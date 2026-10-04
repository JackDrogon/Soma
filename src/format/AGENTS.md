# Format 域

## 概览

`format/` 负责 `#{...}` 格式展开、样式化绘制与宽度裁剪，以及它依赖的 JSON、模糊匹配和正则替换辅助。

## 定位

| 关注点 | 位置 |
| --- | --- |
| 门面、模块声明与兼容重导出 | `mod.rs` |
| 借用型展开器 `Expander`、递归状态与完整实现 | `expand.rs` |
| 值类型、flags 与兼容常量 | `types.rs` |
| `FormatTree` 完整实现：构造、显式 root/key 的 `expand_single`、目标、默认值、entries/lazy 缓存、遍历与合并 | `tree.rs` |
| caller entry 值类型、字节边界与 entries 回归测试 | `entries.rs` |
| 借用型 `FormatLookup`、变量/选项查找与 pane 搜索 | `lookup.rs` |
| builtin 表、共享浮点辅助与 logging/浮点兼容测试 | `callbacks/mod.rs` |
| server、主机、用户与配置 callbacks | `callbacks/server.rs` |
| client 与 client TTY callbacks | `callbacks/client.rs` |
| session 与 session group callbacks | `callbacks/session.rs` |
| window 与 winlink callbacks | `callbacks/window.rs` |
| pane、进程、布局与 mode callbacks | `callbacks/pane.rs` |
| screen、grid、光标与终端模式 callbacks | `callbacks/screen.rs` |
| mouse 事件、命中区域与文本 callbacks | `callbacks/mouse.rs` |
| paste buffer callbacks | `callbacks/buffer.rs` |
| 跨展开任务缓存与生命周期、借用型 `JobExpander` | `jobs.rs` |
| 借用型 `LoopExpander`：对象、选项、环境循环与周期帧 | `loops.rs` |
| 借用型 `ReplacementExpander`：条件选择与 modifier 执行 | `replace.rs` |
| 格式字节语法与分隔扫描 | `syntax.rs` |
| 展开主流程、logging 与 queue-target/no-job 入口 | `expand.rs` |
| `FormatModifier`、借用型 `ModifierParser`、匹配与 quoting | `modifiers.rs` |
| 纯值 `ArithmeticOperator` 与借用型 `ArithmeticExpander` | `arithmetic.rs` |
| 本地日历 `LocalTime`、ctime 字节边界、时间格式与相对时间 | `time.rs` |
| callback value 构造辅助 | `value.rs` |
| 读取 session 选项的 grid 单词入口 | `text.rs`（`format_grid_word`；文本算法在 `terminal/grid.rs`） |
| `#[...]` 样式绘制、宽度、左右裁剪 | `draw.rs`（`format_draw`、`format_width`、`format_trim_*`） |
| JSON 解析与查询 | `json.rs`（`json_parse`、`json_find`，`PARSE_DEPTH_MAX` 限深） |
| 模糊匹配与高亮列 | `fuzzy.rs`（`fuzzy_match`、`FUZZY_*` 权重） |
| POSIX regex 匹配边界与正则替换 | `regsub.rs`（`regex_matches`、`regsub`） |
| 测试共享的空树、lazy source 与子进程断言 | `test_support.rs`（仅 `cfg(test)`） |

## 测试定位

- 测试留在被测文件的单一 `#[cfg(test)] mod tests` 内，不从 callback 表集中查找。
- caller entry 与 lazy/reentry 测试在 `entries.rs`；遍历与合并测试在 `tree.rs`；展开字节边界在
  `expand.rs`；truth 与分隔扫描在 `syntax.rs`；quoting 在 `modifiers.rs`；value 边界在 `value.rs`。
- grid word/line/hyperlink、grid fixture 与长值增长测试在 `terminal/grid.rs::tests::text`；job 生命周期与隔离 shutdown 测试在 `jobs.rs`。
- config list 测试在 `callbacks/server.rs`；start-command list 测试在 `callbacks/pane.rs`；logging 与
  fixed-float 对照仍在 `callbacks/mod.rs`，其中 logging 测试覆盖 `expand.rs` 的日志兼容入口。
- 跨测试文件复用的 fixture 只放在 `test_support.rs`。子进程过滤路径必须跟随测试的最终模块路径，
  父测试使用 `assert_child_started` 检查子输出确实包含 `running 1 test`，不能只检查退出码。

## 局部约束

- 区分三类状态：`FormatTree` 是一次展开的上下文（变量与 lazy 回调），`Expander` 借用树，`FormatExpandState` 只保存递归深度、时间与 flags，不存树地址；`FormatJob` 是跨展开存活的任务缓存。不要把后者的生命周期绑到前两者上。
- `Expander` 与 `FormatTree` 的固有方法分别只放在 `expand.rs` 与 `tree.rs`；其他操作通过短生命周期借用型对象组合，不拆散固有 impl，也不为包装对象增加堆分配。
- lazy 回调只算一次并缓存到条目的 `value`；回调先拷出函数指针和 key，释放条目借用后以 `&mut FormatTree` 调用，返回后再按 key 查找条目。
- builtin 每次读取都重新计算，不进入 caller lazy 缓存；时间 builtin 的 `Some(0)` 仍是值。
- callback 的目标字段通过 `FormatTree::with_*` 短共享借用读取；闭包内只读取字段或调用纯方法。
  选项查询、格式展开、mode callback、事件与 I/O 必须在闭包返回后执行，先拷出 key 或拥有型输入。
- `format_job_update`/`format_job_complete` 按 key 写回输出，并在结束任务借用后按 client key 标记状态栏重绘。任务命令与输出共享不可变字节；client 解绑清空 key，迟到回调仍由任务 key 重查。不得改变关闭、重启与 owner 回收顺序。
- 对象循环先在一个 registry 借用内排序并快照 child keys，释放借用后才构造 child、补默认值与展开；选项、环境循环也先取拥有型快照，不能让借用跨过回调。
- 展开与任务命令按原始字节处理（`OwnedFormatBytes`），不要为方便改成 UTF-8 字符串往返。
- `draw.rs` 的宽度与裁剪走 `format_width`、`format_trim_left`、`format_trim_right`；修改时对照终端单元宽度、宽字符与样式标记的现有测试和固定基线。
- `regsub.rs` 保留 tmux 按字节的反向引用规则；`fuzzy.rs` 的权重常量影响匹配结果排序，改动要核对调用方的用户可见结果。
- `json.rs`、`fuzzy.rs`、`regsub.rs` 都以字节切片和拥有型值处理，不在展开主流程里混用其他表示。
