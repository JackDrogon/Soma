# 边解析边构建：Oracle 复核结论（2026-10-06，静态核查，未跑差分）

结论：**可行，但要按下列修正实施**。普通命令的查找与参数检查可以提前做；原方案漏了两条契约：
已读完的命令仍可能被后续语法动作删除（连同它的构建错误）；`PARSE_ONLY` 也执行构建。
采用“可回滚的预构建 + 按原深度优先顺序发布”，不要把别名结果插入已完成的 `CmdList`。

## 已核实不构成问题的点

- `cmd_get_alias` 读 `command-alias` 选项的字面值，`cmd_find` 读静态命令表；赋值只调用 `Environment::put`
  （`src/environment/mod.rs:119`）。待解析输入里的 `set-option` 不执行，改变不了本次解析的别名表。
- 八个生产参数回调只读参数与位置或改本次调用的局部游标，没有环境或选项副作用
  （例 `cmd_set_option_args_parse` `src/command/cmd_set_option.rs:84`、`cmd_display_menu_args_parse`
  `src/command/cmd_display_menu.rs:69`）。足以支持“纯预构建”，不支持提前执行别名解析或冗长打印。

## 必须保留的语义（护栏）

1. 构建结果和错误都服从语法回滚：`missing ; X=1 ; send-keys ok` 必须成功，因为单独的赋值语句会删掉此前整个 `;`
   列表（C `cmd-parse.y:417`、Rust `grammar.rs:697 add_command`）。不能用“永久的全局首错 + 此后停止构建”；错误随其
   作用域被删后，后续命令要恢复构建。
2. 条件的最终选择不等于 `in_taken_scope()`：较早 `%if` 已选中时，后面的 `%elif 1` 仍会读出命令，但最终被
   `Condition::step`（`grammar.rs:780`）删除；其错误、预构建列表、打印也要删除。赋值仍按现有 `assign` 的作用域标志
   （`grammar.rs:315`）执行。
3. 主输入解析失败优先，但不继续越过实际解析失败点：预构建错误不阻止后续源输入的赋值与 `%if`；主输入的 lexer、
   语法、环境变量长度、栈深度错误胜出；仍在首个解析错误处停止（C 入口 `cmd-parse.y:1053` 直接返回，不构建）。
4. 别名必须在其任何块被构建之前识别：空展开直接返回，不构建调用者的块；非空展开先把额外词接到最后一条命令，再在
   `NO_ALIAS` 下构建整个展开（C `cmd-parse.y:780-817`）。
5. 只按保留下来的深度优先顺序决定构建错误与副作用：普通父命令先构建所有块，再查命令、检查参数（C `:834-864`）。
   别名文本里的语法错误属于外层的构建阶段失败，不压过更早的构建错误。
6. 分开记录语法行、构建游标与 lexer 游标：原始命令行是命令结束时 lookahead 所在行（`grammar.rs:627`）；构建从该行
   开始，但子块构建会推进它，且父命令不恢复（`tree.rs:562`）。分组用原始命令行；`Command.line`、构建错误、冗长打印
   前缀与返回的 `input.line` 用相应构建游标；主输入解析失败时保留 lexer 游标。空块不改变构建游标。
7. `PARSE_ONLY` 不是不构建：`parse_source`（`mod.rs:168`）无条件构建；它只禁止赋值生效，由 config 调用层
   （`src/config/cfg.rs:246`）禁止入队。基准正是 `PARSE_ONLY | NO_ALIAS`（`benches/parser/support.rs:112`），若跳过构建
   会把删掉的测试目标误报为加速。
8. 冗长打印输出“到失败点为止”的事件：主输入语法失败不打印；主输入成功但构建失败时，此前已结束的组仍打印，失败所在的
   未结束组不打印；含嵌套列表、别名自身的打印与空别名导致的空行（现有 `verbose_queue` 测试 `tree.rs:1422` 已固定）。
9. 深度与销毁：保留 grammar 的 Bison 等效栈计数（`grammar.rs:247`）；事务、延后节点、打印记录不得形成新的递归 Drop 链，
   沿用显式帧与 `CmdList` 的迭代释放（`cmd.rs:347`）。

## 推荐机制

- 别名展开的顶层命令并入调用点的当前组（C `cmd_list_append_all` 重写被追加顶层命令的组号；Rust `append_all`
  `cmd.rs:258` 相同），嵌套块的组不变。只记“插入下标”不够。
- 共享构建规则，不强求共享遍历循环：两条路径都调用 `CmdList::parse_append`（`cmd.rs:225`），共享 `ListBuilder` 的
  分组与打印逻辑；grammar 与解析树遍历只是不同的输入调度器。
- 把检查点扩展到全部预构建状态：在现有 `CommandScope::discard`（`grammar.rs:121`）边界一起回滚已构建命令、候选错误、
  行状态与打印事件，不回滚已执行的赋值。
- 槽位表达 Ready / Deferred / Failure，保留原始命令行与完成后的构建游标；解析成功后按深度优先顺序消费，到第一个保留的
  Failure 停止。别名命令及其整个参数子树保持原始形式；未完成的子块令父命令也延后。组装只追加。
- 预构建的块要携带完成元数据（行号、打印），不能冒充 argv 的 `ParseArgument::Value(ArgValue::Commands)`
  （`next_block` `tree.rs:545` 对它只搬值）。

## 首轮有界原型范围

- 改 `parser/{grammar,tree,mod}.rs`；确有需要时在 `cmd.rs` 加最小的 crate 私有检查点或消费接口。不动 `lexer.rs`、参数规则、
  命令注册表与上游参考。
- 只在入口已设置 `NO_ALIAS` 且未设置 `VERBOSE` 时启用流式构建，其余整次调用走原路径（不重解析）。必须支持块与 `%if`
  （`synthetic_config` 开头就是条件块，`benches/parser/support.rs:55`）。
- 留待后续：混合别名、冗长打印日志、argv 优化、debug 日志顺序。
- 热路径：`Commands::step` 只做很短的收尾调用，参数解析与发布、撤销结果的大事务放进 `#[inline(never)]` 的小函数（同现有
  `parse_append`）。待定词存储直接提供 `&mut [ArgValue]`，不经包装枚举再收集一个 `values` Vec，不做布局强转。
- 收益口径：删掉的中转时间减去新增的事务、调度与结果搬运时间；主指标是 `load-real`，辅以指令、分配与峰值内存。

## 最小语义测试集（期望由静态核查推导，先用固定 C 冻结；别名在调用 parser 前设置）

输入均为 `f.conf:1` 起、新的 core；`\n` 为真实换行。

| 场景 | 输入与期望 |
| --- | --- |
| 主输入错误优先、效果截止 | `missing-a\nX=after\n}\nY=late` → `f.conf:3: syntax error`；`X=after`，`Y` 未设，冗长无输出 |
| 构建错误后仍执行源赋值 | `missing-a\nX=after` → `f.conf:1: unknown command: missing-a`；`X=after`，`input.line=1` |
| 错误被语法删除 | `missing-a ; X=1 ; send-keys ok` → 成功，只有 `send-keys ok`；第一条换成 `bind-key x { missing-a }` 结果相同 |
| 分支最终选择与赋值 | `%if 1\nX=first\n%elif 1\nX=second\nmissing-a\n%endif\nsend-keys $X` → 成功，`send-keys second`，`X=second` |
| 外层假作用域 | `%if 0\n%if 1\nmissing-a\nX=changed\n%endif\n%endif\nsend-keys ok` → 成功，只有 `send-keys ok`，`X` 不变 |
| 别名跨阶段顺序 | 预设 `a=X=alias\nsend-keys $X`、`b=send-keys $X`；`a\nX=outer\nb\nsend-keys $X` → `send-keys alias ;; send-keys alias ;; send-keys outer`，最终 `X=alias` |
| 首错阻止后续别名效果 | 预设 `a=X=alias\nmissing-a`；`missing-first\na` → 首行错误，`X` 不变；`a\nmissing-after` → `f.conf:2: unknown command: missing-a`，`X=alias` |
| 空别名跳过调用者块 | 预设 `empty=`；`empty { X=inside\nmissing-inner\n}\nsend-keys $X` → 成功，只有 `send-keys inside` |
| `NO_ALIAS` 覆盖调用者块 | 预设 `a=bind-key x`、`b=send-keys ok`；`a { b }` → `unknown command: b`；`bind-key x { b }` 成功 |
| 组与额外词 | 预设 `a=send-keys a\nsend-keys b`；`send-keys p ; a x ; send-keys q\nsend-keys z` → `send-keys p ; send-keys a ; send-keys b x ; send-keys q ;; send-keys z` |
| 原始行与构建行不同 | `missing-parent {\nsend-keys ok\n}` → `f.conf:2: unknown command: missing-parent`；`bind-key x {\nsend-keys ok\n} ; send-keys tail` 父命令 line=2、tail line=3，同组 |
| 注释推进原始行 | `send-keys a # comment\nsend-keys b` → 两条命令同组 |
| 冗长部分输出 | `send-keys before\nmissing-a` → 先打印 `f.conf:1: send-keys before` 再报错；同一行 `send-keys before ; missing-a` → 无打印 |
| `PARSE_ONLY` 仍构建 | 初始 `X=before`，`PARSE_ONLY` 解析 `X=changed\nmissing-a` → 第二行 unknown command，`X=before` |
| 选项与回调边界 | `set-option -s command-alias[100] 'probe=send-keys ok'\nprobe` → 第二行 unknown command；`run-shell -C { send-keys ok }` 成功，无 `-C` 时 `f.conf:1: command run-shell: argument 1 must be "string"` |

深度：复用 `deep_stack`（`tree.rs:1048`）的 2499 层成功、深层构建错误、完整深子树后的语法错误、超限 `memory exhausted`。
比较项含 flags、最终 `input.line`、字节参数、组等价关系与两种打印形式，不比组号数值。
