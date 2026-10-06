# Parser Criterion 基准

`parser` 是独立的 `harness=false` Cargo bench target，对比冻结的 OLD 表驱动解析器（`table`）与
当前生产递归下降解析器（`descent`）。`lex-grammar-ast` 组只测 lexer、grammar 与拥有型 AST 的创建；
另有当前生产命令树的 build、print、template-copy、final-drop 分阶段组。所有组都不执行命令，
不启动 server、PTY、socket 或角色任务；不需要 bwrap，也不连接开发者的 server。
所有构建与运行输入均来自仓库正式目录，不读取 `_ref` 中的 pin、脚本、快照或源码。

## 运行

从仓库根运行，使用 `rust-toolchain.toml` 的工具链和默认 `target/`：

```sh
just bench-parser --no-run                         # 编译，不运行
just check-parser-bench                           # 快速类型检查
just bench-parser -- lex-grammar-ast --test          # 原有 14 项纯 parser smoke
just bench-parser -- '^(build|print|copy|drop)-current/' --test # 21 项生命周期 smoke
just bench-parser -- '^(load|build|print|copy|drop)-real/' --test # 10 项真实负载 smoke
just bench-parser -- --noplot                      # 完整 Criterion 测量
just bench-parser -- blocks2499 --noplot            # Criterion filter：只测原 parser 这一对
```

wrapper 原样透传 Cargo 参数与 `--` 后的 Criterion 参数；对应的原生命令为
`cargo bench --locked --bench parser [--no-run] [-- <Criterion 参数>]`。
`test=false` 不把它加入默认测试选择；显式 `--all-targets` 的 Cargo 测试即使选择 bench，也使用
Criterion 的测试模式而非长时间测量。普通产品构建不编译 OLD fixture。

默认输出为项目内 `_ref/tmp/parser-criterion/`，不是 `target/criterion/`。可用绝对路径
`SOMA_CRITERION_OUT` 指定一次新的输出目录；保留正式证据时使用主题的 `evidence/` 子目录。
完整测量与 smoke 应分开目录，失败或中断后换新目录，不覆盖首次失败：

```sh
SOMA_CRITERION_OUT="$PWD/_ref/tmp/parser-smoke-1" \
  timeout --signal=TERM --kill-after=2s 230s just bench-parser -- --test
SOMA_CRITERION_OUT="$PWD/_ref/tmp/parser-full-1" \
  timeout --signal=TERM --kill-after=2s 230s just bench-parser -- --noplot
```

不硬编码 CPU，不修改 governor、优先级或全局设置。需要 affinity 时，由调用者先核对允许的
cpuset、物理核与 SMT sibling，然后以 `taskset -c "$CPU" just bench-parser -- --noplot` 显式指定。
该 affinity 会传给 benchmark 线程；实际 `Cpus_allowed_list` 写入 `preflight.txt`。
测量时避免并行编译和回归，记录工具链、源码/二进制身份、CPU、governor 与精确参数；比较方法见
[性能手册](../docs/perf.md)。无完整原始报告，不声称性能提升。

## 纯 parser 计时契约（保持不变）

- Criterion 固定 **0.8.2**，仅启用 `cargo_bench_support` 和 `html_reports`；关闭默认的额外 features。
  bench profile 与普通 release 一致：`opt-level=3`、thin LTO、`codegen-units=1`。
- 默认 30 samples、1 秒 warmup、2 秒 measurement、95% CI；Criterion 对慢负载可能延长采样。
  CLI 允许覆盖这些参数，覆盖后属于另一次测量配置。
- Core 在计时外调用现有 `CoreState::new()`：POSIX 时间 locale、空环境，仅设置
  `HOME=/home/bench`。纯解析不创建需 `CoreOwner` 清理的角色资源，没有额外 app helper。
- 输入固定 `bench.conf:1`，两边均用 `PARSE_ONLY|NO_ALIAS`。赋值仍校验但不改变环境；
  `%if` 格式展开仍属于 grammar 动作。build 阶段的命令查找、别名展开和 CmdList 创建全部排除。
- `iter_batched_ref` 的 setup 创建 context 和 buffer source，routine 只调用纯解析入口，返回
  **拥有型 `Ast(Vec<ParseCommand>)` wrapper**。不是命令数，不在 `map` 中丢掉 AST。
  `BatchSize::PerIteration` 每批只有一个返回树，避免积累大量深树。
- Criterion 0.8.2 的 `src/bencher.rs:333–343` 先 `measurement.end(start)`，再销毁 output/input；
  因此返回 AST 的 Drop 不计时。grammar 内部临时语义值与未选分支的正常生命周期仍在计时内。
- **保留真实生产日志实现**：不打开 logfile，但每个普通 disabled-log 检查仍在两边计时内。
  这是不同于历史 pin-only `log_enabled=false` 的**新配置**，不能混算旧的 log-elided 数字。
  2026-10-05 起该检查从 logger 锁改为原子标志读取；此前记录的两边数字含锁开销，不与之后的运行混算。
- 所有预检、比较、输出与深树 Drop 在显式 **32 MiB** 线程上、计时外运行。每个 timed parse
  出错都会中止，不静默测错误路径。拓扑比较不渲染深树，也不在 mismatch 时打印深树。

## 负载与预检

| 名称 | 输入 |
| --- | --- |
| `default-bindings308` | 从仓库 `src/config/key_bindings.rs` 编译时嵌入并提取 DEFAULT_BINDINGS，断言实际 308 条，合成一个配置 buffer |
| `example_tmux.conf` | 仓库冻结的上游示例配置 |
| `synthetic10k` | 历史生成器的约 10k 行分布：绑定、赋值、注释、续行和 `%if`；不截断末块 |
| `blocks2499` | 2499 层 `{ }`，预检明确断言 2500 commands、2499 blocks、最大深度 2499 |
| `inline-if9996` | 9996 层单行 `%if` |
| `multiline-if4998` | 4998 层多行 `%if` |
| `long-args9996` | 一个命令与 9996 个参数 |

每次运行在 Criterion 开始前检查全部七个负载：两个 AST 的词字节、命令参数数、块数与嵌套拓扑
必须相同且非空；记录负载字节数、命令数、块数与深度到 `preflight.txt`。这个微基准不替代产品兼容性验收。

## 命令树生命周期组

这些组不与 `lex-grammar-ast` 合并，也不与 OLD 表驱动 fixture 比较：它们只调用当前生产实现。
三档名称为 `shallow64`、`medium512`、`deep2499`，深度分别为 64、512、2499。
每层是 `confirm-before { … }`，leaf 是 `send-keys literal`（copy 组为 `send-keys template%1`）。
根再放同组的 `send-keys tail` 与不同组的 `send-keys end`，共 depth+3 commands、depth blocks。
使用单参数父命令是为了让带参数 leaf 在 2499 层仍是合法源文本：`bind-key x` 链加 leaf 参数
会触碰已有 grammar 栈上限。原 parser 的 `blocks2499` 负载不变。

| 组 / filter | 计时内容 | 排除内容 |
| --- | --- | --- |
| `build-current/` | 私有 adapter 调用真实 `Context::build`，消费 raw AST，返回拥有型 `CmdList`；包括命令查找、参数处理、分组与普通 disabled-log 检查（日志关闭时生产代码不再遍历 raw AST 记录日志） | lexer/grammar、输入/context 准备、返回 `CmdList` 析构 |
| `print-current/` | 不变树的真实 `CmdList::print`，返回拥有型字节 Vec | 树构建、输出 Vec 析构、树析构 |
| `copy-current/` | 不变模板树的真实 `copy_with_template`，将 `%1` 替换为 `replacement`，返回拥有型 `CmdList` | 树与替换词准备、返回树析构、源树析构 |
| `drop-current/` | `drop(root)`，实际唯一最后一个 `Rc<CmdList>` 释放整棵树 | 每次新建树的 bottom-up setup；不是仍有其他 owner 的 clone drop |

print/copy 的不变源树每项只建一次；drop 每次 setup 建新树。构建都经真实 `Command::parse`、
`CmdList::new/append/start_group` 自底向上完成，不反复做深层源解析。
各组用 `BatchSize::PerIteration`；build 用 `iter_batched_ref`，其余用 `iter_batched`，
Criterion 0.8.2 在停止计时后销毁返回值，避免把结果积累成多棵大树。
每操作有一对 timer 调用，极短时间需考虑此开销；setup 虽不计时，仍影响采样墙钟与分配器状态。

print 有 `plain`、`escaped`、`no-groups`、`escaped-no-groups` 四种模式（共 12 项）。
**嵌套列表始终用空 print flags**；`ESCAPED` 只改变当前列表的分隔符，不对嵌套输出重复转义，
没有指数转义负载。根的同组/异组分隔符使 `NO_GROUPS` 与 `ESCAPED` 都有可观察差异。

每次运行都在 timer 外做原 parser 预检及生命周期预检（即使 filter 排除了某组），
TRACE 明确记录 commands、blocks、最大深度、四种打印结果、模板替换、源树不变与逐层唯一引用；
另写 `lifecycle-preflight.txt`。深树不在断言失败时展开打印。
仍使用显式 **32 MiB** benchmark 线程，使修复前递归实现可测；这是测量适配，不是产品栈安全证明。
不开 logfile、不覆盖全局 logger、不移除生产 disabled-log 检查。
默认仍为 30 samples、1 秒 warmup、2 秒 measurement、95% CI。

### 真实负载组

深链只覆盖每层成本；宽而浅的真实配置由每命令、每词成本主导。`bench_real` 对 `default-bindings308`
（958 commands）与 `synthetic10k`（26,632 commands）各测五组，树由真实 parser 建，输入同上
（`bench.conf:1`、`PARSE_ONLY|NO_ALIAS`），共 10 项：

| 组 / filter | 计时内容 | 排除内容 |
| --- | --- | --- |
| `load-real/` | `CmdList::parse_config`：lexer、grammar、build，到返回 `Rc<CmdList>` | input clone、返回树析构 |
| `build-real/` | 同 `build-current/`，作用于真实配置的 raw AST | lexer/grammar、返回树析构 |
| `print-real/` | 不变树的 `CmdList::print`（plain） | 树构建、输出与树析构 |
| `copy-real/` | 不变树的 `copy_with_template`（替换词 `replacement`） | 树构建、返回树与源树析构 |
| `drop-real/` | 唯一最后一个 `Rc<CmdList>` 的 `drop` | 每次新建树的 setup |

计时外预检记录源字节数、递归计数的命令数（含嵌套块）、print 字节数、copy 后命令数与最终释放，写入
`lifecycle-real-preflight.txt`；copy 命令数必须等于源树。部分默认绑定含 `%%`，模板替换后 print
字节可能不同，因此不比较 print 字节。smoke：`'^(load|build|print|copy|drop)-real/' --test`。

### 有界 BEFORE / AFTER

先用 `just bench-parser --no-run` 编译，再将输出中给出的 executable 复制为不可写的冻结副本，
记录 SHA-256、源文件身份、工具链、CPU/SMT/governor 和命令。测量直接调用冻结副本，
必须显式加 `--bench`；这样产品编辑或 Cargo 重编译不会替换正在测量的对象。
原始 estimates/sample JSON、stdout/stderr 和失败均保留；每次使用全新 `SOMA_CRITERION_OUT`。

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

- `parser.rs`：独立 crate root，直接引用生产领域模块；没有复制生产实现，也不公开库内部 API。
- `parser/support.rs`：负载、预检、Criterion 配置与计时 routine。
- `parser/lifecycle.rs`：独立分阶段组、bottom-up 树准备与计时外字节/拓扑/ownership 预检。
- `parser/descent.rs`：通过生产 parser 的 `cfg(test)` 私有子模块加载，只拥有自己的 `Input`/`Ast`
  wrapper，以及独立的 raw-AST build 输入，不给生产类型添加测试方法，不扩大源字段可见性。普通 library tests 不调用它，
  `dead_code` 豁免仅用于这个子模块；bench root 仅允许未调用生产入口的 dead code 和 reexport imports。
- `parser/table.rs`：OLD 的独立 adapter。两边 topology 遍历刻意独立，以核对不同 AST 表示。
- `parser/fixtures/cmd_parse_table.rs`：仅在 bench crate 编译的冻结 OLD Rust 实现，不是产品后端。
  `parser/fixtures/example_tmux.conf`：编译时嵌入的冻结示例。

OLD 来源是重写前的 Soma 表驱动解析器，沿用固定 tmux
`e880cf63e0a9fe095d7c5d313761520fb1a8653c`（`next-3.9`）契约；迁入前原 fixture 的 SHA-256 为
`fbda2f7d0fb0e44050d852f245604178434b4b77d3c3d122a1428c005432ee33`。
迁入适配仅包括：复用当前 flags/input 类型、`queue_item → item` 与 `fs → target` 接线，
把冲突的 `impl CmdList` 改为未调用的 fixture-local `TableCmdList`，注册独立 adapter，
删除旧产品测试模块并移除一处阶段编号注释。lexer、九张表、parse skeleton 与 reductions 不变；
未优化 parser 或 CmdList，未改日志。保留未调用的旧构建函数，是为了不在冻结实现中混入算法整理。
后续不要把新算法或性能改动回填到 OLD；需要刷新基线时另作显式决定并记录身份。

迁入后的 OLD fixture SHA-256：`1e435569a6899d944fef8d776b44c99d41393ab9a619d1f584247b78c3c27e7a`。
2026-10-05 `Command::parse` 改收共享且已在 NUL 处截断的文件名后，fixture 未调用的旧 `build` 内
仅把该调用点适配为先截断再建 `Rc`（原截断语义不变，lexer/表/归约未动），SHA-256 变为
`1dee54112bfc2af1f4563d580b0cead4adbea90dbf65e5b7893830209ad36cda`。
2026-10-05 参数词改用 `ArgString`、打印缓存移入 `CmdList` 后，fixture 仅适配生产类型的字符串构造与
`Commands` 匹配（自有 `ParseArgument`、lexer/表/归约未动），SHA-256 变为
`66979a9a055fb93d8aa2743952a3c03f281aa5427ce7fe211bb5f6b3df5c5476`。
同日生产 build 改为按行开新组、删除 `CmdList::move_from` 后，fixture 两处 `move_from` 调用改为
`append_all` 加 `start_group`（每行仍是独立且互不相同的组，lexer/表/归约未动），SHA-256 变为
`39ec9093339186879294f0651455e0cb56198c3202d43f1f81422196eb7b29c4`。
2026-10-06 `Command::parse` 改为接收 `&mut [ArgValue]` 并移出参数值后，fixture 仅把这一调用点改为传 `&mut values`
（该 `values` 之后不再读取，lexer/表/归约未动），SHA-256 变为
`662817178dfe7c783f8a3ef944f4b1c4855b20feaf10f7bbcf3143fa3fcad487`。
同日生产 build 改为在列表槽内原地解析，单独解析一条命令只剩测试与基准使用，`Command::parse` 因此移为测试支持函数
`cmd::test_support::parse_command`（参数与规则不变）；fixture 仅把这一调用点改为调用该函数（lexer/表/归约未动），
SHA-256 变为 `5e9f000e785faea0d6065cada4af099b9e7bc2831407708f410e7e0342577cc3`。
示例来自同一固定 tmux 的 `example_tmux.conf`，保留 Nicholas Marriott 的 public-domain 声明，
SHA-256：`0ab7c28342180d485434c3d8e286508a1e1c87ac9a2c8f2dc78bcf477a2de437`。
