# soma-config

选项 schema 与选项树、按键表与绑定、配置加载的状态，以及 `codepoint-widths`（上游 `options.c`、`options-table.c`、
`key-bindings.c`）。按 owner 读选项、沿父链继承的门面在 `soma-mux/src/options/`；配置加载用例在 `soma-command`。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `options/table.rs` | 静态选项表 `OPTIONS_TABLE`、默认值与别名 |
| `options/schema.rs`、`option_def.rs`、`option_effects.rs` | 选项种类、scope 与 flags；单个选项定义；选项改动的影响声明 |
| `options/option_store.rs`、`option_entry.rs`、`option_array_item.rs` | 选项树、条目与数组条目，文本提交的校验与解析 |
| `options/value/` | 选项值与文本转换、数组下标 |
| `options/option_name.rs`、`option_ref.rs`、`option_owner.rs` | 名字解析与匹配、已提交名字的精确解析、选项 owner 与父链 |
| `key_bindings/` | 按键表集合、单表、单个绑定与表的共享引用 |
| `config_globals.rs` | 角色全局配置：cfg client、三份全局选项树、全局环境 |
| `config_state.rs` | 配置加载的数据：完成标志、causes、startup 完成发送端、quiet、文件列表 |
| `option_monitor.rs` | hook 监视租约 `OptionMonitor` |
| `palette.rs`、`environment.rs`、`cursor_colour.rs`、`scrollbar_style.rs` | 选项解释叶子：只收已取出的值，不依赖 mux |
| `widths.rs` | `codepoint-widths` 的默认策略、解析与就地刷新 |
| `option_choices.rs`、`input_limit.rs`、`format_marker.rs` | 选项的枚举取值；`input-buffer-size` 的默认与下限；判断值是否含 `#{` |

## 设计约束

- **`OPTIONS_TABLE` 的顺序用户可见**：`show-options` 的列表与名字前缀匹配都依赖它。增删或移动条目要对照上游
  `options-table.c`，默认值、范围、scope 与说明一起核对。
- 选项的影响只在 `OptionDef::effects` 一处声明；执行顺序由 server 按上游决定。
- 选项父链在每次读取时现查（pane 移动后继承随之改变），`OptionStore` 不缓存父级对象。
- `OptionMonitor` 是不可复制、无 `Drop` 的租约：移除条目时交回调用方，由调用方经 events 释放；config 不调用 events。
- `KeyTable` 以 `Rc` 共享，可能晚于离开名字表才释放；重新绑定后，已排队的命令仍会跑完。
- 配置加载顺序、`QUIET`/`PARSE_ONLY` 语义与错误汇总的显示时机都是用户可见行为。
- 默认按键脚本里的格式串属于 format 语义，改动时两边一起验证。
