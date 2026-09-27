# Config 域

## 概览

`config/` 负责选项 schema 与选项树、按键表与绑定、按键名解析，以及启动配置文件加载。

## 定位

| 关注点 | 位置 |
| --- | --- |
| 选项 schema、默认值、别名 | `options_table.rs`（`OPTIONS_TABLE`、`OPTION_NAME_ALIASES`、`OptionDef`） |
| 选项树、继承、数组与取值 | `options.rs`（`OptionStore`、`OptionParent`、`OptionEntry`） |
| 按键表、绑定、默认绑定 | `key_bindings.rs`（`KeyTable`、`KeyBinding`、默认 `bind` 脚本） |
| 按键名与键码互转 | `key_string.rs` |
| 配置文件加载与错误汇总 | `cfg.rs`（`start_cfg`、`load_cfg_from_buffer`、`cfg_add_cause`） |

## 局部约束

- `OPTIONS_TABLE` 的顺序是用户可见的：`show-options` 列表与名字前缀匹配都依赖它。增删或移动条目要对照固定 tmux 的 `options-table.c`，默认值、范围、scope 与说明文字一起核对。
- 选项树的父级按所有者命名（`OptionParent`），查找时才解析。`PaneWindow` 由 pane 当前所在的 window 决定，pane 移到别的 window 后继承随之改变；不要把父级缓存成固定地址。
- `OptionEntry` 被调用方按指针持有，store 用 Box 保存它；改容器或删除路径时确认没有悬挂指针。
- `KeyTable` 以裸指针交给 client、mode 和进行中的分发，地址必须稳定，释放由引用计数决定（`key_bindings_unref_table`），可能晚于它离开表列表。取表加引用，用完归还。
- `KeyBinding` 也用 Box 保地址；`command_list` 是 `Rc<CmdList>`，重新绑定后已排队的命令仍会跑完。默认绑定快照只在 reset 时恢复，已有默认的键保持原值。
- `cfg.rs` 里 `cfg_finished`、`cfg_client`、`cfg_files` 等仍是全局可变状态；加载顺序、`CMD_PARSE_QUIET`/`CMD_PARSE_PARSEONLY` 语义和错误汇总后的显示时机都是用户可见行为。
- 默认按键脚本里的格式串属于 `format/` 语义，改动时两边一起验证。
