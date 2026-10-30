# Language 上下文

纯命令语言的值、参数语法与命令树操作；生产代码只依赖 `kernel`、`platform`、`text`。
不持有执行函数、根状态、队列、配置、格式求值或 UI/mux 类型。

## 文件地图

| 文件 | 内容 |
| --- | --- |
| `mod.rs` | 模块装配与类型出口 |
| `arg_string.rs` | `ArgString`：23 字节内联词与长词共享存储 |
| `arg_value.rs` | `ArgValue`：词、空值与共享命令块；文本缓存借用与 kind 校验 |
| `args.rs` | `Args`：按字节排序的 flag、位置参数、数字读取；`copy_with_template(issuer, widths, words)` 直接借组号签发器与宽度表 |
| `argument_parse_spec.rs` | 参数规格、位置 kind、flag 扫描与数量校验 |
| `flag_rules.rs` | 静态 template 派生的 flag 位掩码 |
| `args_copy_frame.rs` | 参数模板复制的显式帧与块边续接 |
| `command_printer.rs` | 参数、单条命令与列表共用的迭代打印器 |
| `command_spec.rs` | 无执行函数的 `CommandSpec`、条目 flags 与纯目标规格 |
| `command_id.rs` | `CommandId`：不含 handler 的命令身份 |
| `catalogue/{buffer,client,display,flow,key,mode,pane,prompt,server,session,window}.rs` | 按命令家族保存唯一规格 static；家族内按注册顺序排列，执行函数不进入目录 |
| `catalogue/{argument_rules,usage}.rs` | 共用的纯参数接受规则、usage 常量；menu/if-shell 的位置规则分别跟随各自家族规格 |
| `command.rs` | `Command`：规格、参数、来源、组号与解析 flags |
| `cmd_list.rs` | `CmdList`：不可变共享身份、打印缓存、迭代复制/析构与列表打印 flags；`new(issuer, widths)`、`start_group(issuer)`、`copy_with_template(issuer, widths, words)` |
| `cmd_parse_flags.rs` | 命令与配置解析共享的纯 flags |
| `list_group_issuer.rs` | role 本地列表组号签发器，保留 wrapping 规则 |
| `test_support.rs` | 本 crate 与上层测试的夹具（`cfg(any(test, feature = "test-support"))`）：`LanguageFixture`（组号签发器与宽度表）、按 argv 解析的 `parse_command`、按规格直接构造的 `command_from_spec`、`take_group`，以及 crate 私有命令族的规格重导出 |

## 边界

- 词法、语法、帧栈与挂起协议归 `src/parser/`；本上下文只提供语言值与规格目录，不反向依赖解析机器。
- 注册顺序前 48 项规格及其纯参数规则已归 `catalogue/`；其余 static 暂留 handler，仍是语言类型的值，不构成反向依赖。共享规则只定义一次，尚未搬移的 `switch-mode` 也引用语言目录的接受规则。
- 完整 92 项的唯一有序绑定、目录查找与执行 match 仍在 `command/table/registration.rs`，随后续目录迁移统一收口；不建只含已搬移子集的第二张查找表。共用 usage 常量定义在语言目录，command 的现有出口只重导出它们。
- 根上下文解析入口归 `command/parser/entry.rs`，目录解析追加归本目录 `catalogue/registration.rs::append_parsed`（`src/parser/` 直接调用）。config 与 key bindings 直接持 `Rc<CmdList>`，没有 erased 值。
- format 展开自由函数、`CommandLayoutArguments` 及 prepared client pin 留 `command/args/`，copy-spec 转换在
  `command/interaction/mode/copy/copy_argument_spec.rs`；command 不为 language 类型增加 impl，mode 回调直接收 `Args`。
- 保留原始字节、block 的 `Rc` 身份、列表打印缓存、DFS 组号顺序及深树迭代析构，不为移层改变用户可见语义。
