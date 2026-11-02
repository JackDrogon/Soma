# Parser 基准测量契约

本文规定 parser Criterion 基准的计时边界、负载、预检与冻结基线；运行入口见 [benches/README.md](../benches/README.md)。

## 运行边界与证据

`parser` 是独立的 `harness=false` Cargo bench target，对比冻结的 OLD 表驱动解析器（`table`）与
当前生产递归下降解析器（`descent`）。`lex-grammar-ast` 组只测 lexer、grammar 与拥有型 AST 的创建；
另有当前生产命令树的 build、print、template-copy、final-drop 分阶段组。所有组都不执行命令， 不启动
server、PTY、socket 或角色任务；不需要 bwrap，也不连接开发者的 server。
所有构建与运行输入均来自仓库正式目录，不读取 `_ref` 中的 pin、脚本、快照或源码。

wrapper 原样透传 Cargo 参数与 `--` 后的 Criterion 参数；对应的原生命令为
`cargo bench --locked --bench parser [--no-run] [-- <Criterion 参数>]`。 `test=false`
不把它加入默认测试选择；显式 `--all-targets` 的 Cargo 测试即使选择 bench，也使用 Criterion
的测试模式而非长时间测量。普通产品构建不编译 OLD fixture。

默认输出为项目内 `_ref/tmp/parser-criterion/`，不是 `target/criterion/`。可用绝对路径
`SOMA_CRITERION_OUT` 指定一次新的输出目录；保留正式证据时使用主题的 `evidence/` 子目录。
完整测量与 smoke 应分开目录，失败或中断后换新目录，不覆盖首次失败。

不硬编码 CPU，不修改 governor、优先级或全局设置。需要 affinity 时，由调用者先核对允许的
cpuset、物理核与 SMT sibling，然后以 `taskset -c "$CPU" just bench-parser -- --noplot` 显式指定。 该
affinity 会传给 benchmark 线程；实际 `Cpus_allowed_list` 写入 `preflight.txt`。
测量时避免并行编译和回归，记录工具链、源码/二进制身份、CPU、governor 与精确参数；比较方法见
[性能手册](perf.md)。无完整原始报告，不声称性能提升。

## 纯 parser 计时契约（保持不变）

- Criterion 固定 **0.8.2**，仅启用 `cargo_bench_support` 和 `html_reports`；关闭默认的额外
  features。 bench profile：`opt-level=3`、thin LTO、`codegen-units=1`。2026-10-29（LIA-277）起 bench 是各上下文 crate 的
  普通依赖方（不再经 `#[path]` 把全部源码编成单 crate）。当前根由 `parser/bench_core.rs` 的 `BenchCore`
  经公开构造函数装配同一 `CommandBorrow`。thin LTO 下跨 crate 内联不如整体优化，**此前的 bench 数据与之后的不可混算**；profile 不改。
- 默认 30 samples、1 秒 warmup、2 秒 measurement、95% CI；Criterion 对慢负载可能延长采样。 CLI
  允许覆盖这些参数，覆盖后属于另一次测量配置。
- Core 在计时外调用 `BenchCore::new()`：POSIX 时间 locale、空环境，仅设置
  `HOME=/home/bench`。纯解析不创建需角色 owner 清理的资源，没有额外 app helper。
- 输入固定 `bench.conf:1`，两边均用 `PARSE_ONLY|NO_ALIAS`。赋值仍校验但不改变环境； `%if`
  格式展开仍属于 grammar 动作。build 阶段的命令查找、别名展开和 CmdList 创建全部排除。
- `iter_batched_ref` 的 setup 创建 context 和 buffer source，routine 只调用纯解析入口，返回 **拥有型
  `Ast(Vec<ParseCommand>)` wrapper**。不是命令数，不在 `map` 中丢掉 AST。 `BatchSize::PerIteration`
  每批只有一个返回树，避免积累大量深树。
- Criterion 0.8.2 的 `src/bencher.rs:333–343` 先 `measurement.end(start)`，再销毁 output/input；
  因此返回 AST 的 Drop 不计时。grammar 内部临时语义值与未选分支的正常生命周期仍在计时内。
- **保留真实生产日志实现**：不打开 logfile，但每个普通 disabled-log 检查仍在两边计时内。
  这是不同于历史 pin-only `log_enabled=false` 的**新配置**，不能混算旧的 log-elided 数字。
  2026-10-05 起该检查从 logger 锁改为原子标志读取；此前记录的两边数字含锁开销，不与之后的运行混算。
- 所有预检、比较、输出与深树 Drop 在显式 **32 MiB** 线程上、计时外运行。每个 timed parse
  出错都会中止，不静默测错误路径。拓扑比较不渲染深树，也不在 mismatch 时打印深树。

## 负载与预检

| 名称                  | 输入                                                                                                        |
| --------------------- | ----------------------------------------------------------------------------------------------------------- |
| `default-bindings308` | 从仓库 `crates/soma-config/src/key_bindings/key_bindings.rs` 编译时嵌入并提取 DEFAULT_BINDINGS，断言实际 308 条，合成一个配置 buffer |
| `example_tmux.conf`   | 仓库冻结的上游示例配置                                                                                      |
| `synthetic10k`        | 历史生成器的约 10k 行分布：绑定、赋值、注释、续行和 `%if`；不截断末块                                       |
| `blocks2499`          | 2499 层 `{ }`，预检明确断言 2500 commands、2499 blocks、最大深度 2499                                       |
| `inline-if9996`       | 9996 层单行 `%if`                                                                                           |
| `multiline-if4998`    | 4998 层多行 `%if`                                                                                           |
| `long-args9996`       | 一个命令与 9996 个参数                                                                                      |

每次运行在 Criterion 开始前检查全部七个负载：两个 AST 的词字节、命令参数数、块数与嵌套拓扑
必须相同且非空；记录负载字节数、命令数、块数与深度到
`preflight.txt`。这个微基准不替代产品兼容性验收。

## 命令树生命周期组

这些组不与 `lex-grammar-ast` 合并，也不与 OLD 表驱动 fixture 比较：它们只调用当前生产实现。
三档名称为 `shallow64`、`medium512`、`deep2499`，深度分别为 64、512、2499。 每层是
`confirm-before { … }`，leaf 是 `send-keys literal`（copy 组为 `send-keys template%1`）。
根再放同组的 `send-keys tail` 与不同组的 `send-keys end`，共 depth+3 commands、depth blocks。
使用单参数父命令是为了让带参数 leaf 在 2499 层仍是合法源文本：`bind-key x` 链加 leaf 参数 会触碰已有
grammar 栈上限。原 parser 的 `blocks2499` 负载不变。

| 组 / filter      | 计时内容                                                                                                                                                                        | 排除内容                                                       |
| ---------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------- |
| `build-current/` | bench adapter 驱动公开的 `Builder::step`，消费 raw AST，返回拥有型 `CmdList`；包括命令查找、参数处理、分组与普通 disabled-log 检查（日志关闭时生产代码不再遍历 raw AST 记录日志） | lexer/grammar、输入/context 准备、返回 `CmdList` 析构          |
| `print-current/` | 不变树的真实 `CmdList::print`，返回拥有型字节 Vec                                                                                                                               | 树构建、输出 Vec 析构、树析构                                  |
| `copy-current/`  | 不变模板树的真实 `copy_with_template`，将 `%1` 替换为 `replacement`，返回拥有型 `CmdList`                                                                                       | 树与替换词准备、返回树析构、源树析构                           |
| `drop-current/`  | `drop(root)`，实际唯一最后一个 `Rc<CmdList>` 释放整棵树                                                                                                                         | 每次新建树的 bottom-up setup；不是仍有其他 owner 的 clone drop |

print/copy 的不变源树每项只建一次；drop 每次 setup 建新树。构建都经公开的 `registration::append_parsed`、
`CmdList::new/start_group` 自底向上完成，不反复做深层源解析。 各组用
`BatchSize::PerIteration`；build 用 `iter_batched_ref`，其余用 `iter_batched`， Criterion 0.8.2
在停止计时后销毁返回值，避免把结果积累成多棵大树。 每操作有一对 timer
调用，极短时间需考虑此开销；setup 虽不计时，仍影响采样墙钟与分配器状态。

print 有 `plain`、`escaped`、`no-groups`、`escaped-no-groups` 四种模式（共 12 项）。
**嵌套列表始终用空 print flags**；`ESCAPED` 只改变当前列表的分隔符，不对嵌套输出重复转义，
没有指数转义负载。根的同组/异组分隔符使 `NO_GROUPS` 与 `ESCAPED` 都有可观察差异。

每次运行都在 timer 外做原 parser 预检及生命周期预检（即使 filter 排除了某组）， TRACE 明确记录
commands、blocks、最大深度、四种打印结果、模板替换、源树不变与逐层唯一引用； 另写
`lifecycle-preflight.txt`。深树不在断言失败时展开打印。 仍使用显式 **32 MiB** benchmark
线程，使修复前递归实现可测；这是测量适配，不是产品栈安全证明。 不开 logfile、不覆盖全局
logger、不移除生产 disabled-log 检查。 默认仍为 30 samples、1 秒 warmup、2 秒 measurement、95% CI。

### 真实负载组

深链只覆盖每层成本；宽而浅的真实配置由每命令、每词成本主导。`bench_real` 对 `default-bindings308`
（958 commands）与 `synthetic10k`（26,632 commands）各测五组，树由真实 parser 建，输入同上
（`bench.conf:1`、`PARSE_ONLY|NO_ALIAS`），共 10 项：

| 组 / filter   | 计时内容                                                             | 排除内容                  |
| ------------- | -------------------------------------------------------------------- | ------------------------- |
| `load-real/`  | `CmdList::parse_config`：lexer、grammar、build，到返回 `Rc<CmdList>` | input clone、返回树析构   |
| `build-real/` | 同 `build-current/`，作用于真实配置的 raw AST                        | lexer/grammar、返回树析构 |
| `print-real/` | 不变树的 `CmdList::print`（plain）                                   | 树构建、输出与树析构      |
| `copy-real/`  | 不变树的 `copy_with_template`（替换词 `replacement`）                | 树构建、返回树与源树析构  |
| `drop-real/`  | 唯一最后一个 `Rc<CmdList>` 的 `drop`                                 | 每次新建树的 setup        |

计时外预检记录源字节数、递归计数的命令数（含嵌套块）、print 字节数、copy 后命令数与最终释放，写入
`lifecycle-real-preflight.txt`；copy 命令数必须等于源树。部分默认绑定含 `%%`，模板替换后 print
字节可能不同，因此不比较 print 字节。smoke：`'^(load|build|print|copy|drop)-real/' --test`。

### 有界 BEFORE / AFTER

先用 `just bench-parser --no-run` 编译，再将输出中给出的 executable 复制为不可写的冻结副本， 记录
SHA-256、源文件身份、工具链、CPU/SMT/governor 和命令。测量直接调用冻结副本， 必须显式加
`--bench`；这样产品编辑或 Cargo 重编译不会替换正在测量的对象。 原始 estimates/sample
JSON、stdout/stderr 和失败均保留；每次使用全新 `SOMA_CRITERION_OUT`。

下面在仓库根执行，`BIN`、`RUN`、`CPU` 必须先设为已冻结二进制、全新绝对路径和已核对允许的 CPU：

```sh
env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS \
  timeout --signal=TERM --kill-after=2s 230s just bench-parser --no-run
SOMA_CRITERION_OUT="$RUN/smoke" timeout --signal=TERM --kill-after=2s 230s \
  taskset -c "$CPU" "$BIN" --bench '^(build|print|copy|drop)-current/' --test
SOMA_CRITERION_OUT="$RUN/build" timeout --signal=TERM --kill-after=2s 230s \
  taskset -c "$CPU" "$BIN" --bench '^build-current/' --noplot --save-baseline before
SOMA_CRITERION_OUT="$RUN/print" timeout --signal=TERM --kill-after=2s 230s \
  taskset -c "$CPU" "$BIN" --bench '^print-current/' --noplot --save-baseline before
SOMA_CRITERION_OUT="$RUN/copy" timeout --signal=TERM --kill-after=2s 230s \
  taskset -c "$CPU" "$BIN" --bench '^copy-current/' --noplot --save-baseline before
SOMA_CRITERION_OUT="$RUN/drop" timeout --signal=TERM --kill-after=2s 230s \
  taskset -c "$CPU" "$BIN" --bench '^drop-current/' --noplot --save-baseline before
```

AFTER 按同一命令重建、冻结新 binary，并把 `RUN` 改为另一全新目录、`before` 改为 `after`；
保留相同编译器、bench profile、CPU、workload、样本策略与超时。不要让候选运行写入 BEFORE 目录。
若阶段超时，保留该目录及退出状态，下一次换新目录并按 `^build-current/deep2499$` 等单项 filter
拆开；不能静默减少 samples 或把未完成项说成通过。只有双边完整原始报告才可声称提升。

## 文件与冻结基线

下列文件路径相对于 `benches/`：

- `parser.rs`：独立 crate root，直接引用生产领域模块；没有复制生产实现，也不公开库内部 API。
- `parser/support.rs`：负载、预检、Criterion 配置与计时 routine；本地 `ParserInput`/`ParserAst`、
  `ParserBuildInput` 与 `ParserNode` 适配公开的 `soma_parser` 解析及构建协议，保持两阶段计时边界。
- `parser/lifecycle.rs`：独立分阶段组、bottom-up 树准备与计时外字节/拓扑/ownership 预检。
- `parser/bench_core.rs`：bench 自有的生产存储装配根；使用公开构造函数及生产 executor、event sink 表，
  不依赖其他 crate 的私有夹具，不给生产类型添加测试方法或扩大可见性。
- `parser/table.rs`：OLD 的独立 adapter。两边 topology 遍历刻意独立，以核对不同 AST 表示。
- `parser/fixtures/cmd_parse_table.rs`：仅在 bench crate 编译的冻结 OLD Rust 实现，不是产品后端。
  `parser/fixtures/example_tmux.conf`：编译时嵌入的冻结示例。

### SHA-256 记录

以下保留各适配检查点的身份记录；其中“当前”指对应检查点，不代表今天的文件哈希。

OLD 来源是重写前的 Soma 表驱动解析器，沿用固定 tmux
`e880cf63e0a9fe095d7c5d313761520fb1a8653c`（`next-3.9`）契约；迁入前原 fixture 的 SHA-256 为
`fbda2f7d0fb0e44050d852f245604178434b4b77d3c3d122a1428c005432ee33`。 迁入适配仅包括：复用当前
flags/input 类型、`queue_item → item` 与 `fs → target` 接线， 把冲突的 `impl CmdList` 改为未调用的
fixture-local `TableCmdList`，注册独立 adapter，
删除旧产品测试模块并移除一处阶段编号注释。lexer、九张表、parse skeleton 与 reductions 不变； 未优化
parser 或 CmdList，未改日志。保留未调用的旧构建函数，是为了不在冻结实现中混入算法整理。
后续不要把新算法或性能改动回填到 OLD；需要刷新基线时另作显式决定并记录身份。

迁入后的 OLD fixture SHA-256：`1e435569a6899d944fef8d776b44c99d41393ab9a619d1f584247b78c3c27e7a`。
2026-10-05 `Command::parse` 改收共享且已在 NUL 处截断的文件名后，fixture 未调用的旧 `build` 内
仅把该调用点适配为先截断再建 `Rc`（原截断语义不变，lexer/表/归约未动），SHA-256 变为
`1dee54112bfc2af1f4563d580b0cead4adbea90dbf65e5b7893830209ad36cda`。 2026-10-05 参数词改用
`ArgString`、打印缓存移入 `CmdList` 后，fixture 仅适配生产类型的字符串构造与 `Commands` 匹配（自有
`ParseArgument`、lexer/表/归约未动），SHA-256 变为
`66979a9a055fb93d8aa2743952a3c03f281aa5427ce7fe211bb5f6b3df5c5476`。 同日生产 build
改为按行开新组、删除 `CmdList::move_from` 后，fixture 两处 `move_from` 调用改为 `append_all` 加
`start_group`（每行仍是独立且互不相同的组，lexer/表/归约未动），SHA-256 变为
`39ec9093339186879294f0651455e0cb56198c3202d43f1f81422196eb7b29c4`。 2026-10-06 `Command::parse`
改为接收 `&mut [ArgValue]` 并移出参数值后，fixture 仅把这一调用点改为传 `&mut values` （该 `values`
之后不再读取，lexer/表/归约未动），SHA-256 变为
`662817178dfe7c783f8a3ef944f4b1c4855b20feaf10f7bbcf3143fa3fcad487`。 同日生产 build
改为在列表槽内原地解析，单独解析一条命令只剩测试与基准使用，`Command::parse` 因此移为测试支持函数
当时的测试专用 `parse_command` 转调（参数与规则不变）；fixture
仅把这一调用点改为调用该函数（lexer/表/归约未动）， SHA-256 变为
`5e9f000e785faea0d6065cada4af099b9e7bc2831407708f410e7e0342577cc3`。 2026-10-08 P1
共享内核搬移仅做机械路径适配，算法与九张表不变；当前 SHA-256 为
`6cde0b06c50cba9b39186998f13ecc2492ffb082ec6c9180947c8798493845eb`。 示例来自同一固定 tmux 的
`example_tmux.conf`，保留 Nicholas Marriott 的 public-domain 声明，
SHA-256：`0ab7c28342180d485434c3d8e286508a1e1c87ac9a2c8f2dc78bcf477a2de437`。

2026-10-08 command 搬移前的 OLD fixture SHA-256 为
`3ba634c04f56cac8a84a67e14f8cedf82c284e1896bc5b898dbb34da69cbfcae`；更新 command 模块路径与
当时的 command 测试专用 `parse_command` 接线后的 SHA-256 为
`401f37b30401446b5148ac33589dd4e1a38d952713f397082862b3e399f77b24`。该检查点仅适配 command 路径，算法和表不变。

2026-10-08 UTF-8 字符类型迁入 `text`，OLD fixture 仅将第 10 行的 `Utf8Char` 导入改到新路径；
算法、九张表、归约与计时接线均不变。SHA-256 为
`580aac32166b2c0f9b58538caab674d4fb58e68f7ad4ac9a0ab7eaabc459ce89`。

2026-10-08 config 宽度接线检查点的 `just fmt` 后，当前 fixture SHA-256 实测为
`a04598aa91875e8c82aa2e4358b83ed1635eaf0abec2c47058b8fd6ef57fd0d3`；`Utf8Char` 的 text 导入现位于第
13 行。本检查点没有手工修改 fixture 或 benchmark。本轮开始未另外采集 fixture 哈希，
因此不把上述两个数字直接当作本轮前后算法差分；示例配置哈希仍为上文记录值。

2026-10-08 消费者收窄检查点中，fixture 内的 `ArgValue`、`FindState`、`FindFlags` 调用恢复使用已有
`use` 的短名，消除长路径导致的 match arm 包装。对照
`git show HEAD:benches/parser/fixtures/cmd_parse_table.rs`， 归一化已知模块路径、rustfmt
导入排序/空白及 `parse_command` 调用的尾逗号后，token 流一致， lexer、九张表与归约不变。当前
SHA-256： `0254f10f154ed75eda1c3320cd90725b5577868e8e04e3a6569217a72685a32e`。

2026-10-09 P2 Registry 波把 typed key 下沉 `kernel/model_key.rs`，fixture 仅将 `ClientKey` 导入从
`crate::mux::registry` 改到 `crate::kernel::model_key`（一行移位）；算法、九张表、归约与计时接线均不变。
SHA-256 为 `549449d3d2c72d43553fe4a87d23421de1724184d3c0f1c0bcbe3c8595d9d9f2`。

2026-10-14 P3 去泛型后 `cmd_get_alias` 改收调用方读出的 `command-alias` 有序快照，fixture 仅把唯一调用点改为
先读 `global_options().array_items(b"command-alias")` 再传入（与生产 `command/parser/context.rs` 同一写法）；
lexer、九张表、归约与计时接线均不变。适配前实测 SHA-256 为
`4fe3ec75ced1b4172ef285525f90980ca994d190b3f66ebf7fb31692b6f2a021`，适配后为
`682af39dea91e4c7f6abc4b2568413b69c0635baf3a23bcc4c501e9f0a4a3adb`。

2026-10-15 `CmdList::new` 改收 `&CommandState` 与 `&Rc<WidthTable>`、`start_group` 改收
`&CommandState` 后，fixture 仅机械适配 7 处构造实参与 2 处分组实参；签发组号的调用点、lexer、九张表、
parse skeleton、归约与计时接线均不变。适配前 SHA-256 为
`682af39dea91e4c7f6abc4b2568413b69c0635baf3a23bcc4c501e9f0a4a3adb`，适配后为
`f3644d07f65f0bf50f499a51720b05d5a9cdea3497044a66e14b513b7032d8b5`。

2026-10-15 `FormatTree` 构造改收 format 自有的借用包 `FormatBorrow` 后，fixture 仅把 `%if` 求值处两处
`FormatTree::new`/`new_no_jobs` 的首个实参由 `core` 改为 `core.format_borrow()`（rustfmt 随之换行）；
lexer、九张表、parse skeleton、归约与计时接线均不变。适配前 SHA-256 为
`f3644d07f65f0bf50f499a51720b05d5a9cdea3497044a66e14b513b7032d8b5`，适配后为
`a764431b441e27cf5d7fbe9e320dc096d627dd8ce5b733863cc80b33a2472f37`。

2026-10-16 纯命令语言类型下沉 `language` 后，bench crate root 增加该生产模块，OLD fixture 仅将
`ArgValue`、`CmdList`、`CmdListPrint`、`Command`、`CmdParseFlags` 的导入改到新路径；lexer、九张表、
parse skeleton、归约及计时接线不变。适配前实测 SHA-256 为
`6202d6464328b08be7d48647e843d918583d40928995e01c48909de2c5483910`，适配后为
`f9e6a58a50f1fa905685e59ca8808e9248a44aa6f9f44196fb411a8ecd2331f5`。

2026-10-17 队列 item 存储与 batch 下沉 `queue` 后，OLD fixture 的 `cmdq_get_command` 导入从
`crate::command::queue` 改为 `crate::queue`，仅机械路径适配；lexer、九张表、parse skeleton、归约及计时接线不变。
适配前实测 SHA-256 为 `002d756fd9d9ff31f72e99ff61a151c3084db74081182a024d7dc1c702b45d77`，适配后为
`df4dc639a56b5f337574574b028e62aa08ad092961709210b6174e7469094079`。

2026-10-19 command 改收自有借用包 `CommandBorrow` 后，OLD fixture 仅把两处实参由 `core` 改为
`core.command_borrow()`（`CommandQueues::new` 与 `%if` 处的 `is_valid`，rustfmt 随之换行）；lexer、九张表、
parse skeleton、归约与计时接线均不变。适配前实测 SHA-256 为
`cded976a0dc249e6b7c1cbc4cb34e8d1053c30131a2abf721b4843d00e0c46dd`，适配后为
`7584f6b414c40748811bb5e64c869bb73d9e8ee90470e5b6418ecd8ff83b3824`。同日根上的别名访问器删除后，fixture 的 10 处队列调用点
改走 client 借用包（`core.client_borrow().queue` 等，局部绑定一次），算法与计时接线仍不变，SHA-256 变为
`ed5bdc8b9028cf0a18741fa66127b53e5508753fba750ea49182f3c0e0b190e7`。

2026-10-19 根上剩余别名访问器删除（MA-END）后，OLD fixture 仅把宽度表、全局选项/环境及 registry/client 调用点
机械改走对应借用包；lexer、九张表、parse skeleton、归约、日志与计时接线均不变。适配前实测 SHA-256 为
`ed5bdc8b9028cf0a18741fa66127b53e5508753fba750ea49182f3c0e0b190e7`，适配后（rustfmt 后）为
`c6811459be770b788144c6ffe1032513a59bcba2c6cc9bf19d80e324061bb90d`。

2026-10-20 字段封装（非 POD 结构字段一律私有）与 P4 拆 crate 后，OLD fixture 仅把对生产类型字段的直接读写改为
同名访问器调用、`LogBytes(..)` 元组构造改为 `LogBytes::new(..)`（字段不再跨 crate 可见）；lexer、九张表、parse
skeleton、归约、日志与计时接线均不变。适配前为上段记录的 `c6811459…`，适配后（rustfmt 后）实测 SHA-256 为
`a3a367c2abb2a0a23710e0c617f9ef44a476a08186446c313920d33e49a25fa3`。

2026-10-29 bench 改为普通依赖（LIA-277）后，OLD fixture 只改四处接线：根类型导入改为
`CommandFixture as CoreState`；`CommandQueues::item(..).print_fmt`、`FindState::is_valid`/`fill_from_client`
与三个 key 访问器（读 `snapshot()` 的同名字段）改调当时的 command 测试专用出口里同名的转调（这些项是 crate 私有的）。
lexer、九张表、parse skeleton、归约、日志与计时接线均不变。适配前实测 SHA-256 为
`35bbde68e8233b554256afa8c6c9e9053535609da10b2f5b5a0c57c838875ced`，适配后为
`905bfaa74eb4a3b736c4b946b8120960cd7fda043dac7cd4a26f13298c80688f`（rustfmt 前，以最终提交为准）。

2026-10-31 crates 重组（LIA-573 W1）后 `command::table` 不再重导出 `cmd_get_alias`（命令表只绑定执行，别名查找本来就在
config），OLD fixture 只把这一行导入改为当时的 command 测试专用 `cmd_get_alias`（同一函数的转调重导出），rustfmt
随之调整导入次序；lexer、九张表、parse skeleton、归约、日志与计时接线均不变。适配前实测 SHA-256 为
`2167bd4164db24c7d26228180b807f2529c100c17b5e023ff84818fc6f22a3c2`，适配后（rustfmt 后）为
`23c38ef1ee3d4d1856908b11218a144739c2c53674c0d2e5bc4bd3b9fedea80b`。

2026-11-01 bench 移除私有测试入口依赖：根改为本地 `BenchCore`，OLD fixture 的单命令构建改走
`registration::append_parsed`，条件目标与输出改走公开 API；两边共享同一条件格式适配，AST 拓扑遍历仍独立。
仅接线变更，算法、lexer、九张表、parse skeleton、归约与日志不变。
适配前实测 SHA-256 为 `8494728341674745794b207d344d231203f4195760a11c4a3180daea44b05228`，
适配后（rustfmt 后）为 `1f15e44648a148e917f712c60ea6085963c62cfa2e9575aaa755ab2f4b9f86b3`。

2026-11-01 账户查询的 UID 参数改为标准库表示 `u32` 后，OLD fixture 仅在唯一的 `account::user_home`
调用处添加 `.as_raw()`；lexer、九张表、parse skeleton、归约、日志与计时接线均不变。
适配前 SHA-256 为 `1f15e44648a148e917f712c60ea6085963c62cfa2e9575aaa755ab2f4b9f86b3`，
适配后（rustfmt 后）为 `02dc25a7be4eec56fcd8e95e4af993e23188ba38eb8c7289afc275e8b15d771c`。

2026-11-01 kernel 拆成 `soma-error`、`soma-id` 等独立 crate（`plans/crate-decoupling.md` A2）后，OLD fixture 只把四行导入的
crate 前缀从 `soma_kernel` 改为 `soma_error`、`soma_id`，rustfmt 随之调整导入次序；lexer、九张表、parse skeleton、归约、
日志与计时接线均不变。适配前为上段记录的 `02dc25a7…`，适配后（rustfmt 后）为
`9194a13269da33bb52ef1424cdad3424d6082f97527e112d8632e36583f59eae`。

同日日志从 `soma-platform` 拆成独立的 `soma-log`（A3）后，OLD fixture 只把 `LogBytes` 导入与日志、fatal 宏的 crate 前缀从
`soma_platform` 改为 `soma_log`，rustfmt 随之调整导入次序；记录内容、lexer、九张表、parse skeleton、归约与计时接线均不变。
适配前为 `9194a132…`，适配后（rustfmt 后）为 `76510c01a95884ca3f38fdc2feb4f7ec9a3e7458574e1ae325eb1219b123d750`。

同日 `soma-kernel` 删除（C 阶段）后，OLD fixture 只把 `ResolvedTarget` 的 crate 前缀从 `soma_kernel` 改为 `soma_language`，
rustfmt 随之调整导入次序；其余均不变。适配前为 `76510c01…`，适配后（rustfmt 后）为
`ecd4c4bfc7ddf967e48445d3ca3c61ab51cf24fc7ba099863dd946604cb16b61`。

同日 `ResolvedTarget` 从 `soma-language` 移到 `soma-id`（D 阶段）后，OLD fixture 只把它的导入路径从
`soma_language::target` 改为 `soma_id::resolved_target`，rustfmt 随之调整导入次序；其余均不变。适配前为 `ecd4c4bf…`，
适配后（rustfmt 后）为 `ee0a79f9efd86b59305521fd8cfe8087cb5de8f0cb4fc79eed4a50cbf685affe`。
