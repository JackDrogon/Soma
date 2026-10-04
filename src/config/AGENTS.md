# Config 域

## 概览

`config/` 负责选项 schema 与选项树、按键表与绑定、按键名解析，以及启动配置文件加载。

## 定位

| 关注点 | 位置 |
| --- | --- |
| 选项 schema 类型与方法 | `options/schema.rs`（`OptionDef`、`OptionKind`、`OptionScope`、`OptionFlags`） |
| 静态选项表、默认值与别名 | `options/table.rs`（`OPTIONS_TABLE`、`OPTION_NAME_ALIASES`） |
| 选项树与 schema 继承范围 | `options/store.rs`（`OptionStore`） |
| 单个选项条目 | `options/entry.rs`（`OptionEntry`） |
| 选项值、数组与文本转换 | `options/value.rs`（`OptionValue`、`OptionArrayItem`） |
| 选项名解析与匹配 | `options/name.rs` |
| 按所有者读取选项、名字查找与继承样式 | `options/owner.rs`（`OptionOwner`、`OptionView`，完整 impl） |
| 选项错误 | `options/error.rs`（`OptionError`、`OptionMatchError`） |
| 按键表、绑定、默认绑定 | `key_bindings.rs`（`KeyTable`、`KeyBinding`、默认 `bind` 脚本） |
| 按键名与键码互转 | `key_string.rs` |
| 配置文件加载与错误汇总 | `cfg.rs`（`start_cfg`、`load_cfg_from_buffer`、`cfg_add_cause`） |

## 局部约束

- `OPTIONS_TABLE` 的顺序是用户可见的：`show-options` 列表与名字前缀匹配都依赖它。增删或移动条目要对照固定 tmux 的 `options-table.c`，默认值、范围、scope 与说明文字一起核对。
- 选项父链由 `OptionOwner` 在读取时解析；pane 的父级取它当前所在的 window，pane 移动后继承必须随之改变。`OptionStore::inherits` 只描述创建本树条目时采用的全局 schema scope，不缓存父级对象。
- `OptionStore` 以 `Box<OptionEntry>` 保存条目；调用方只短借用 `&OptionEntry`，不跨回调或 store 修改持有。
- `KeyTable` 以 `Rc` 共享：名字表与 client、mode、进行中的分发各持一个 `KeyTableRef`，表可能晚于它离开名字表才释放。
- `KeyBinding` 用 Box 保存；`command_list` 是 `Rc<CmdList>`，重新绑定后已排队的命令仍会跑完。默认绑定快照只在 reset 时恢复，已有默认的键保持原值。
- 配置加载状态（完成标志、错误汇总、等待项、quiet、文件列表）在根的 `ConfigState`，cfg client 在 `CoreState`；加载顺序、`CmdParseFlags::QUIET`/`PARSE_ONLY` 语义和错误汇总后的显示时机都是用户可见行为。
- 默认按键脚本里的格式串属于 `format/` 语义，改动时两边一起验证。
