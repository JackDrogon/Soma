# Config 域

## 概览

`config/` 负责选项 schema 与选项树、按键表与绑定、按键名解析，以及启动配置文件加载。

## 定位

| 关注点 | 位置 |
| --- | --- |
| 模块装配与 re-export | `mod.rs`、`options/mod.rs`、`options/value/mod.rs`、`key_bindings/mod.rs` |
| 选项种类与 schema 位集 | `options/schema.rs`（`OptionKind`、`OptionScope`、`OptionFlags`） |
| 单个选项定义及方法、别名解析 | `options/option_def.rs`（`OptionDef`） |
| 选项影响的 schema 位集；已提交名字的精确解析（表项 / 用户 / 未知，首个 NUL 截断） | `options/option_effects.rs`（`OptionEffects`）；`options/option_ref.rs`（`OptionRef`） |
| 静态选项表、默认值与别名 | `options/table.rs`（`OPTIONS_TABLE`、`OPTION_NAME_ALIASES`） |
| 选项树与 schema 继承范围；文本提交的私有 string 校验回滚、number/key 解析阶段 | `options/option_store.rs`（`OptionStore`、`OptionTextUpdate`、`set_string_from_text`、`set_number_from_text`、`set_key_from_text`） |
| 单个选项条目；命令值以已编译的 `Rc<CmdList>` 存放，提交 API 只收已编译的值（编译在调用方原点，`command/option/set.rs`、`command/target/options.rs`、`command/parser/entry.rs::parse_default`）；非命令值的文本转换与唯一提交规则留在这里 | `options/option_entry.rs`（`OptionEntry`）；`options/{option_store,option_def}.rs` |
| 选项值与文本转换；数组下标 | `options/value/option_value.rs`（`OptionValue`）；`options/value/array_key.rs`（`ArrayKey`） |
| hook 监视租约 `OptionMonitor`：只包 `HookMonitorKey`，`#[must_use]`、不可复制、无 `Drop`；`OptionStore::unset`/`remove` 交回被移除条目的租约，`take_monitors` 按名字序交回整个 store 的租约，释放由调用方经 events `release_hook_monitor` 执行（config 不调 events） | `option_monitor.rs`；`options/option_store.rs` |
| 数组条目 | `options/option_array_item.rs`（`OptionArrayItem`） |
| 选项名解析与匹配 | `options/option_name.rs`（`OptionName`） |
| 选项所有者与父链 | `options/option_owner.rs`（`OptionOwner`） |
| 角色全局配置：cfg client、三份 global options、global environment（由 `CoreState` 按值持有，各 cell 独立借出） | `config_globals.rs`（`ConfigGlobals`） |
| 选项解释叶子：每个文件导出它解释的选项名常量，只收调用方已取出的 entry/字节/数字（不收视图，config 不依赖 mux）——palette（`PANE_COLOURS`）、update-environment、cursor colour/style、pane 滚动条样式源（默认与值同一借用取出；展开归 `src/format/scrollbar_style.rs::expand_scrollbar_style`） | `palette.rs`、`environment.rs`、`cursor_colour.rs`、`scrollbar_style.rs` |
| 按所有者读取选项、名字查找与继承样式（父链现查当前 window） | `src/mux/options/`（`OptionViews`、`OptionView`）；根经 `CoreState::option_views()`、`options(owner)` 装配 |
| 名字到按键表的集合、默认 `bind` 脚本数据与分发（默认脚本的编译与入队在 `src/command/key/bind.rs::key_bindings_init`） | `key_bindings/key_bindings.rs`（`KeyBindings`、`key_bindings_dispatch`） |
| 按键表；单表拥有型排序快照与按键绑定比较器 | `key_bindings/key_table.rs`（`KeyTable`、`KeyTable::sorted_bindings`、`key_binding_order`；共享引擎在 `src/kernel/sort.rs`） |
| 单个绑定；按键表共享引用 | `key_bindings/key_binding.rs`（`KeyBinding`）；`key_bindings/key_table_ref.rs`（`KeyTableRef`） |
| 按键名与键码互转 | `src/kernel/key/` |
| 配置加载的数据：started/finished、按发生序的 causes、startup wait item、quiet、文件列表（`ConfigState`）；加载、startup 完成与 cause 输出用例在 `src/command/configuration/` | `config_state.rs` |
| `codepoint-widths` 默认策略、解析与就地刷新 | `widths.rs`（`update_widths`）；纯宽度表在 `crates/soma-text/src/width/` |
| 测试夹具：schema 默认值装进角色的三份全局树（`install_non_command_defaults(&ConfigGlobals)`）、清空数组默认值的新条目、startup wait 快照；`cfg(any(test, feature = "test-support"))`，上层测试经 dev-dependency 打开。按键表测试的 `BindingFixture`（`KeyBindings` + 列表状态 + 字符表）在 `key_bindings/key_bindings.rs` 的 `mod tests`。启动完成夹具 `finish_loading` 驱动 command 用例，在 `src/command/test_support.rs` | `test_support.rs` |

## 局部约束

- `OPTIONS_TABLE` 的顺序是用户可见的：`show-options`
  列表与名字前缀匹配都依赖它。增删或移动条目要对照固定 tmux 的
  `options-table.c`，默认值、范围、scope 与说明文字一起核对。
- 选项影响由 `OptionDef::effects` 在表项旁唯一声明；`OptionRef` 只精确解析已提交名字，不再次展开别名或前缀。
  用户选项只标记样式失效，未知名字没有条件影响；server 按固定上游顺序执行这些影响与无条件刷新。
- 选项父链在每次读取时由 `src/mux/options/option_views.rs` 解析；pane 的父级取它当前所在的 window，pane
  移动后继承必须随之改变。`OptionStore::inherits` 只描述创建本树条目时采用的全局 schema
  scope，不缓存父级对象。
- `OptionStore` 以 `Box<OptionEntry>` 保存条目；调用方只短借用 `&OptionEntry`，不跨回调或 store
  修改持有。
- `KeyTable` 以 `Rc` 共享：名字表与 client、mode、进行中的分发各持一个
  `KeyTableRef`，表可能晚于它离开名字表才释放。
- `KeyBinding` 用 Box 保存；`command_list` 是 `Rc<CmdList>`，列表只长期持宽度表，不持 packed
  字符身份；重新绑定后已排队的命令仍会跑完。默认绑定快照只在 reset 时恢复，已有默认的键保持原值。
- 配置加载状态（完成标志、错误汇总、等待项、quiet、文件列表）在根的 `ConfigState`，cfg client 在
  `ConfigGlobals`（`CoreState` 保留委托入口）；加载顺序、`CmdParseFlags::QUIET`/`PARSE_ONLY`
  语义和错误汇总后的显示时机都是用户可见行为。
- 默认按键脚本里的格式串属于 `format/` 语义，改动时两边一起验证。
- option 值/schema 渲染与 key-binding 日志只借 kernel 的 `CharacterTable`；命令列表已经持有
  自己的共享宽度表，config 不再借用两表聚合来打印值。
- `update_widths` 只借用选项树与持有者的 `WidthTable`，不访问根；默认策略先于按 key 排序的用户覆盖，
  非法项跳过，后项覆盖前项。启动与 option-change 调用方决定刷新时点，表就地替换以保留共享身份。
