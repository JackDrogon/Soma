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
- `OptionEntry` 被调用方按指针持有，store 用 Box 保存它；改容器或删除路径时确认没有悬挂指针。
- `KeyTable` 以裸指针交给 client、mode 和进行中的分发，地址必须稳定，释放由引用计数决定（`key_bindings_unref_table`），可能晚于它离开表列表。取表加引用，用完归还。
- `KeyBinding` 也用 Box 保地址；`command_list` 是 `Rc<CmdList>`，重新绑定后已排队的命令仍会跑完。默认绑定快照只在 reset 时恢复，已有默认的键保持原值。
- `cfg.rs` 里 `cfg_finished`、`cfg_client`、`cfg_files` 等仍是全局可变状态；加载顺序、`CMD_PARSE_QUIET`/`CMD_PARSE_PARSEONLY` 语义和错误汇总后的显示时机都是用户可见行为。
- 默认按键脚本里的格式串属于 `format/` 语义，改动时两边一起验证。
