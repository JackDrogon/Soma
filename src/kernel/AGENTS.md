# kernel 共享内核

多上下文共享的领域值与策略；纯文本计算在 `crates/soma-text/src/`，配置解释在 `src/config/`。

| 关注点                         | 位置                                                                |
| ------------------------------ | ------------------------------------------------------------------- |
| 模块装配与重导出（子目录 `mod.rs` 同样只做装配） | `mod.rs`、`colour/mod.rs`、`environment/mod.rs`、`key/mod.rs`、`owners/mod.rs`、`utf8/mod.rs` |
| 共享错误 `Error`/`Result<T>`、`Code` 与各错误族（`MuxError`、`CommandError` 等） | `error.rs` |
| 几何、属性、样式与 theme | `geometry.rs`（`Point`、`Size`、`Rect`）、`attributes.rs`、`style.rs`（`Style`，directive 解析与 `apply_base_defaults` 基础 cell 恢复）、`style_line.rs`（绘制产出的行缓存 `StyleLine` 与 mouse 区间 `StyleRanges`）、`theme.rs`（`ColourComponent`、终端上报的 `ClientTheme`） |
| 颜色值与编码 `Colour`；调色板 `ColourPalette`；xterm 调色板与最近色算法；X11 颜色名表（稳定入口仍为 `Colour` 的方法） | `colour/colour.rs`；`colour/colour_palette.rs`；`colour/palette_conversions.rs`；`colour/x11_colours.rs` |
| style 内超链接存储 `StyleHyperlinkStore` | `style_hyperlink_store.rs` |
| wire-level client 状态/启动 flags 的类型 `ClientFlags`（值仍由 `client::Client` 持有，唯一位集） | `client_flags.rs`                                                   |
| 跨层呈现失效值 `Invalidation`（window borders、status、带 client flags 的 window 刷新），由上层有序执行 | `invalidation.rs` |
| 按键值、常量与名称表（`Key`、`KeyType`）；按键名称解析/打印算法；`CharacterTable` | `key/key.rs`；`key/key_names.rs`；`packed_char.rs` |
| 队列按键事件纯值 `KeyEvent`：client/key/mouse 与共享原始字节（终端输入转换留 client） | `key_event.rs` |
| 跨上下文目标身份快照 `ResolvedTarget`（`EMPTY` 无 index、`ZEROED` 的 index 为 0）；查找策略值 `FindFlags` 与目标种类 `TargetKind` | `target.rs` |
| 环境 `Environment` 与条目视图 `EnvironmentEntryView` | `environment/environment.rs`、`environment/environment_entry_view.rs` |
| 命名与排序策略（`SortCriteria`、`SortOrder`） | `name.rs`、`sort.rs` |
| job 身份 `JobId`（资源身份 `ResourceId`、`IoEpoch`、`PhysicalOffset` 已归 `crates/soma-runtime/src/identity.rs`） | `identity.rs` |
| 命令参数与布局选项共用的数字/百分比解析（`parse_number`、`parse_percentage`，拒绝原因 `NumberRefusal`） | `number.rs` |
| 代际键与 slot 存储：kernel 内路径 `kernel::slots` 只重导出 std-only 的 `crates/soma-slots`（`Key`、`SlotMap`、`CompanionSlots`；生产代码不写出 `CompanionError`，测试经 `kernel::test_support::CompanionError`——只有 kernel 与 runtime 可依赖 soma-slots；runtime 也直接依赖它） | `slots.rs` |
| 日志里的对象名：可选 key 按 C `%p` 的形状打印（`0x…`/`(nil)`），对象身份只来自 key，不用地址（设计 `docs/slots-design.md` §6） | `log_key.rs`（`LogKey`） |
| 跨上下文 typed 模型 key 与唯一编码宏 | `model_key.rs`（`model_key!`、`SessionKey`…`FormatJobKey`，含 job 拥有者 `RunShellKey`、`IfShellKey`；只由签发它的 registry 解释） |
| client keep-alive pin `ClientPin`：`#[must_use]`、不可 Clone、无 `Drop`；只由 client registry 签发（`client::ClientPins::retain` 等），由 `client::ClientPins::release`（`ClientView::release_pin` 委托它）消费，关机随仓库整体析构 | `model_key.rs` |
| hook 监视注册身份 `HookMonitorKey`（`model_key!`，events 的 `HookMonitorRegistry` 签发；config 的 `OptionMonitor` 租约只包它） | `model_key.rs` |
| event sink 身份 `EventSinkKey(u32)`：events registry 签发的 generation，不是 slot 代际模型 key；只由 events 构造与解释 | `model_key.rs` |
| 队列续接的 release key：不可 Clone、`#[must_use]` 的 `SourceFileKey`、`CopyJobKey`、`TreeContinuationKey` 各包一个可复制的代际 lookup id（`SourceFileId`…），只能被所属 owner 消费一次 | `model_key.rs` |
| 命令队列项身份 `QueueItemId`（非零、永不复用；分配器在 `src/queue/queue_item.rs`） | `queue_item.rs`                                                     |
| pane 输出缓冲的模加消费偏移 `PaneBufferOffset`（pane 与 control 消费者共享；按 `usize` 回绕，不同于 `PhysicalOffset`） | `pane_buffer_offset.rs` |
| pane 表现状态的模型侧投影 `PaneModeFacts`（不存入模型） | `pane_mode_facts.rs` |
| 带保留计数的 owner 表（值按值存放；无计数的表直接用 `slots::SlotMap`） | `owners/pinned_owners.rs`（`PinnedOwners`、`PinError`）、`owners/window_owners.rs`（`WindowOwners`，link 与 pin）、`owners/use_count.rs`（唯一的计数增减规则） |
| 调用侧 UTF-8 日志/fatal 包装 | `utf8/width_table_ext.rs`（`WidthTableExt`）、`utf8/utf8_char_ext.rs`（`Utf8CharExt`）、`utf8/diagnostics.rs` |
| kernel 测试 fixture（`cfg(any(test, feature = "test-support"))`：别的 crate 的测试经 dev-dependency 打开 `soma-kernel/test-support` 使用；`pack` 代替只在 crate 内可见的 `CharacterTable::pack`；该 feature 同时打开 model key 的 `from_parts`） | `test_support.rs` |

- `CoreState` 直接分持 `Rc<WidthTable>` 与 `Rc<CharacterTable>`，不再有两表聚合。Key 名称、option
  渲染与 packed 操作只借字符表，Key 名称解析与 TTY 解码显式借两表；宽度诊断只借宽度表。
- 单元测试在 `soma-kernel` 自己的 lib 测试目标里运行（`just test-lib` 带 `-p soma-kernel`），只能用 kernel 与它的依赖。
- 单元测试留在实现文件末尾：packed 存储测试在 `packed_char.rs`，日志/fatal 与诊断包装契约在
  `utf8/` 的 `width_table_ext.rs`、`utf8_char_ext.rs`，两表的根组合及句柄生命周期在 `src/app/core.rs`；没有 kernel 根 fixture 出口。
- 纯 owner 容器测试在 `owners/` 各实现文件末尾（资源身份测试随类型在 `crates/soma-runtime/src/identity.rs`，slot 存储测试随实现在
  `crates/soma-slots/`；`identity.rs` 只剩没有专项测试的 `JobId`）；owner
  fixture 只使用 kernel 类型与测试本地 key，不依赖 mux 模型或 runtime。
- `codepoint-widths` 的 162 项默认策略、option parser 与就地更新均在 `src/config/widths.rs`；
  `utf8/` 不读取选项或持有 `CoreState`。
- text 不依赖 kernel；诊断包装保留原始日志字节、惰性格式化与 fatal 退出语义。
