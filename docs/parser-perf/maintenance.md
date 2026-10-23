# 维护须知与操作指南

给要改
parser、命令树或日志开关的维护者：哪些写法是测出来的，不能随手“整理”掉；改完以后怎么证明没变慢、没改行为。
每处写法只写一句原因和改掉的后果，数据在链接的主题里。

本页内容截至提交 `6cf4b83`（词直接写入待定栈）。行号会漂移，以函数名为准。

### 当前源码导航

2026-10-08 的 command 搬移只更新模块布局与共享测试接线；下文历史测量、算法与计时契约不变。

| 本页原文件名                | 当前位置                                                                                      |
| --------------------------- | --------------------------------------------------------------------------------------------- |
| `arg_string.rs`             | [args/string.rs](../../src/command/args/string.rs)                                            |
| `arguments.rs`              | [args/mod.rs](../../src/command/args/mod.rs)                                                  |
| `cmd.rs`                    | [table.rs](../../src/command/table.rs)                                                        |
| `parser/descent.rs` adapter | `src/command/parser/mod.rs::tests::benchmark_adapter`；唯一共享出口为 `command::test_support` |

共享出口提供 `ParserInput`、`ParserAst`、`ParserBuildInput`、`ParserNode` 与 bottom-up 的
`parse_command`；有界深树测试共用 `run_deep_stack`。私有访问实现仍与被测代码同文件， `parse`
仍只返回 raw AST，`build` 消费预先准备的 AST，不能混合计时边界。

## 代码里的性能写法

### 解析：lexer 与语法

| 写法                                                                                                                    | 位置                                                                                                                                       | 原因                                                                                           | 改掉的后果                                                                                   | 证据                                                                                                           |
| ----------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------- |
| `Token` 只带种类，1 字节；词由 lexer 直接追加到语法的待定栈                                                             | [lexer.rs](../../src/command/parser/lexer.rs) 的 `Token`、`append_word`；[grammar.rs](../../src/command/parser/grammar.rs) 的 `read_token` | lookahead 再带 24 B 以上的词，每个 token 就要在交接处写入再宽读，触发转发停顿                  | 解析的转发停顿和 load 时间回到改动前（实测）                                                 | [交接处的转发停顿](topics/store-forwarding-handoffs.md)、[决策](decisions/adopt-direct-word-sink.md)           |
| `append_word` 标 `#[inline(always)]`，用 `Vec::push_mut` 取刚追加的槽                                                   | `lexer.rs` 的 `append_word`                                                                                                                | 槽位准备留在 lexer 里，不必再 `last_mut` 查一次尾部；这个小函数必须内联，否则多一次调用帧      | 不内联时多一层序言与尾声；改用 `last_mut` 多一次尾部查询（推断）                             | 同上                                                                                                           |
| 窗口构造 `ArgString::from_window_into` 标 `#[inline(never)]`                                                            | [args/string.rs](../../src/command/args/string.rs)                                                                                         | 词在最终槽内分段写好，调用方不再整块读回；不内联的边界让调用方看不到分段写入，避免把它复制出来 | 内联后调用方会把分段写入的词再搬一遍；自有小字节串的两版内联构造都更慢（实测）               | [参数值表示](topics/argument-value-representation.md)、[交接处的转发停顿](topics/store-forwarding-handoffs.md) |
| `ArgString`：最多 23 字节内联，长度字节兼作枚举标签（niche），整体 24 B                                                 | `arg_string.rs` 的 `Repr`、`InlineLen`、`INLINE_LENGTHS`                                                                                   | `ArgValue`、`ParseArgument`、`Option<ArgValue>` 都不再多一个标签字，包装时不额外写标签         | 尺寸回到 32 B，每次包装多一次标签写和宽读（实测）                                            | [参数值表示](topics/argument-value-representation.md)、[决策](decisions/adopt-own-small-byte-string.md)        |
| `peek` 是 `#[inline]` 快路径，lookahead 为空才调用 `#[inline(never)]` 的 `fill_lookahead`                               | `grammar.rs` 的 `peek`、`fill_lookahead`                                                                                                   | 大多数 `peek` 命中已读 token，不该付 lexer 大栈帧的序言与尾声                                  | 每个 token 多付两三次大帧进出；把 `fill_lookahead` 也内联会把 lexer 复制进每个调用点（推断） | [交接处的转发停顿](topics/store-forwarding-handoffs.md)                                                        |
| 64 字节块位图分类（`std::simd::u8x64`），常见查询只剩移位加 `trailing_zeros`                                            | `lexer.rs` 的 `ByteBlock::classify`、`BlockCache::run_length`；跨块走 `#[inline(never)]` 的 `run_length_across`                            | 每字节只分类一次，成本摊到整块；块内查询必须小到能内联进每个 lexer 循环                        | 查询不内联或掩码读取被展开成逐 lane 分支时，位图版反而变慢（实测，首版即如此）               | [lexer 整段拷贝与位图](topics/lexer-bulk-copy-and-bitmap.md)、[决策](decisions/adopt-lexer-bitmap.md)          |
| 输入源是 `CharacterSource` trait，lexer 与语法按源类型单态化；File 入口 `parse_file` 标 `#[cold]` 与 `#[inline(never)]` | `lexer.rs` 的 `CharacterSource`；[mod.rs](../../src/command/parser/mod.rs) 的 `parse_characters`、`parse_file`                             | 热循环里不再每次 match 源类型；File 实例留在冷区，不挤进 Buffer 解析的热代码窗口               | 去掉 `#[cold]` 时 File 实例内联进入口，long-args 变慢（实测）                                | [输入源单态化](topics/source-monomorphization.md)、[决策](decisions/adopt-source-monomorphization.md)          |
| 扁平解析树：参数与命令各一个 arena，块记区间；按 Buffer 长度预留 arena（`length / 32` 个命令、`length / 6` 个参数）     | `grammar.rs` 的 `Parser::new`；[tree.rs](../../src/command/parser/tree.rs)                                                                 | arena 只增不减，每次扩容都复制已存内容；Buffer 的长度能预估规模                                | 去掉预留，arena 反复扩容；改成预留两个 LIFO 栈没有用（实测）                                 | [扁平解析树](topics/flat-parse-tree-arena.md)、[否决预留 LIFO 栈](decisions/reject-reserving-lifo-stacks.md)   |
| 解析树与构建都不递归：语法用显式帧栈，构建用 `BuildFrame` 栈                                                            | `grammar.rs`、`tree.rs` 的 `BuildFrame`                                                                                                    | 深嵌套 `{ }` 不能依赖线程栈大小                                                                | 深嵌套重新栈溢出（实测，修复前 2 MiB 栈下 11/14 失败）                                       | [显式栈遍历](topics/explicit-stack-traversal.md)、[正确性记录](correctness.md)                                 |

### 构建、打印、复制与析构

| 写法                                                                                                                     | 位置                                                                            | 原因                                                                     | 改掉的后果                                                                               | 证据                                                                                                               |
| ------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------- | ------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------ |
| `CmdList::parse_append` 标 `#[inline(never)]`，作为命令事务边界：先压命令壳，再原地填参，失败时只移除这个槽              | [table.rs](../../src/command/table.rs)                                          | `Args` 与 `Command` 不再经 `Result` 按值搬两次；事务留在树遍历热循环之外 | 自动内联版前端队列空明显增加，load 有一档慢于基线（实测）                                | [交接处的转发停顿](topics/store-forwarding-handoffs.md)、[决策](decisions/adopt-in-place-handoffs.md)              |
| `ArgValue::parsed_as` 标 `#[inline(never)]`                                                                              | [args/mod.rs](../../src/command/args/mod.rs)                                    | 调用方整体移动值，不按字段重建                                           | 内联后编译器可能拆字段重拼，多出宽读（推断）                                             | 同上                                                                                                               |
| 命令查找：启动时用 `scan_table` 按原表序预算全名与别名，存进 `HashMap`（`SpellingHasher` 按 8 字节读）；缩写和拒绝才扫表 | `cmd.rs` 的 `SPELLINGS`、`registered_command`、`scan_table`                     | 几乎每次查找一次探测；`scan_table` 是语义唯一来源，哈希表只是它的缓存    | 退回线性扫描或二分查找，load 和 build 明显变慢（实测）；另写一套匹配规则会制造第二事实源 | [命令查找哈希](topics/command-lookup-hash.md)、[决策](decisions/adopt-command-hash-lookup.md)                      |
| flag 判定用模板派生的编译期掩码；菜单参数解析用 `&mut usize` 游标                                                        | `arguments.rs`                                                                  | 替代逐字符判定与模板线性查找；菜单回调从平方变成摊销常数                 | build 回到平方或线性查找（实测）                                                         | [构建侧算法](topics/build-flag-mask-and-menu-cursor.md)、[决策](decisions/adopt-build-algorithm-fixes.md)          |
| `print_group` 标 `#[cold]` 与 `#[inline(never)]`，“无队列项即返回”留在调用方                                             | `tree.rs`                                                                       | 冗长打印罕用，入口与出口开销不该落在每条命令上                           | 每条命令多一次调用开销（实测）                                                           | 同上                                                                                                               |
| 打印帧原地推进，转义用单遍 256 项类别表，安全 ASCII 词跳过 strvis                                                        | `arguments.rs` 的 `PrintFrame` 与转义函数                                       | 不再每个值 pop/push 宽帧                                                 | 打印回到两倍左右的耗时（实测）                                                           | [打印转义与帧](topics/print-escape-and-frames.md)、[决策](decisions/adopt-print-direct-escape.md)                  |
| 构建、复制、析构原地处理，不建中间列表；复制目标先追加再原地写参                                                         | `tree.rs`、`cmd.rs` 的 `ListCopy`                                               | 去掉按值搬运宽帧                                                         | build 和 copy 回退（实测）                                                               | [遍历原地处理](topics/build-traversal-in-place.md)、[决策](decisions/adopt-in-place-traversal.md)                  |
| `CmdList` 的 `Drop` 用 `pending` 显式栈迭代释放；打印、复制也用显式帧栈                                                  | `cmd.rs` 的 `impl Drop for CmdList`、`ListCopy`；`arguments.rs` 的 `PrintFrame` | 深嵌套块的最后一个引用释放不能递归                                       | 深嵌套析构、打印、复制栈溢出；旧打印每层重打内层，随深度超线性（实测）                   | [显式栈遍历](topics/explicit-stack-traversal.md)、[决策](decisions/adopt-explicit-stack-traversal.md)              |
| 预留用 `reserve`，不用 `reserve_exact`                                                                                   | `tree.rs` 构建器、`cmd.rs` 的 `ListCopy::new`、`arguments.rs` 的复制帧          | 保留几何增长，后续追加不必每次扩容                                       | `reserve_exact` 版回退；复制按源精确容量也更慢（实测，原始逐轮表缺失）                   | [分配削减](topics/command-tree-allocation-cuts.md)、[撤回复制三项](decisions/withdraw-copy-micro-optimizations.md) |

### 日志开关

| 写法                                                                                                    | 位置                           | 原因                                                         | 改掉的后果                                       | 证据                                                                                     |
| ------------------------------------------------------------------------------------------------------- | ------------------------------ | ------------------------------------------------------------ | ------------------------------------------------ | ---------------------------------------------------------------------------------------- |
| `log_enabled()` 读 `LOG_FILE_OPEN`（`AtomicBool`，Relaxed），只在持锁时写；`log_write` 仍在锁内复核文件 | [log.rs](../../src/app/log.rs) | 每个日志宏都会问一次，解析一条命令要问好几次；关闭时不该加锁 | 每次检查回到加锁解锁；没有单独计时，影响量未核实 | [日志关闭检查](topics/disabled-log-check.md)、[决策](decisions/adopt-atomic-log-flag.md) |

### 已有的自动守护

这几条写法有测试守着，改动时测试会先红：

- `tree.rs` 的 `value_layout`：`ParseArgument`、`ArgValue` 为 24 B，`Token` 与 `Option<Token>` 为 1
  B。
- `arg_string.rs` 的 `layout`：`ArgString`、`ArgValue`、`Option<ArgValue>` 为 24 B。
- `cmd.rs` 的 `lookup_matches_scan`：哈希表对全部拼写及字节变体的答案与 `scan_table` 完全一致。
- `tree.rs`、`cmd.rs` 的 `deep_stack` 测试模块：深嵌套构建、打印、复制、析构不溢出。

内联边界（`#[inline(never)]`、`#[cold]`、`#[inline(always)]`）没有自动守护，见下文“回归门禁”。

## 操作指南

### 复现基线对比

1. 编译 bench：`just bench-parser --no-run`；冒烟用
   `just bench-parser -- '^(load|build|print|copy|drop)-real/' --test`。 负载与分组定义见
   [benches/README.md](../../benches/README.md)，负载来源见[业务模型](workload-model.md)。
2. 冻结两份 bench 二进制（复制出来并去掉写权限，记 sha256），之后只测冻结件。并行实验必须各自在 pin
   tree 里构建， 主树用 `just pin-tree <slice> <snapshot>` 建隔离树，`just agent-target <slice>`
   给子任务私有 target。
3. 主判据：12 轮短协议 load 计时块，奇偶轮交换先后顺序：

   ```sh
   C=scripts/perf/parser-pipeline/common
   for i in $(seq 1 12); do
     CRIT_ARGS='--sample-size 10 --warm-up-time 0.5 --measurement-time 1' \
       timeout --signal=TERM --kill-after=2s 230s bash $C/blocks.sh crit - "$i" <base-bin> <cand-bin> '^load-real/'
   done
   python3 $C/blocks.py <输出目录> --max-sibling 50
   ```

   `-` 表示默认输出根 `_ref/tmp/parser-perf/`，可用 `PARSER_PERF_OUT` 改。`blocks.py`
   按块的对数比给均值与 95% 区间， 只因外部原因（SMT sibling
   忙、超时）剔除块，并在输出里写明。协议的来历与噪声标定见[测量协议](decisions/measurement-protocol.md)
   与[方法](method.md)。
4. 机制证据按需：
   - 计数块：`blocks.sh stat <out|-> <seconds> <filter> <index> <base> <cand>`，ABBA/BAAB 交替，再用
     `blocks.py <out> --event cycles:u` 汇总。默认事件是 NMI watchdog
     占用后剩下的五个硬件计数器；多于五个会复用并打 WARN。
   - 单次交错对照：`compare.sh <out|-> a=<bin> b=<bin> <group-regex>...`，输出 `summary.tsv`。
   - 每迭代计数：`perf-stat.sh <out|-> <seconds> <filter> <label>=<bin>...`，用 `Context::parse` 的
     uprobe 归一化； print/copy/drop 组要设 `PROBE`。
   - 分配次数：`alloc.sh <bin> [out|-]`，需要先自行编译 `alloccount.c` 并设 `ALLOC_COUNT_SO`。它是
     Linux 上的调用计数工具， 不是峰值字节，也不假设特定分配器。
   - 行级 profile 与近似 top-down：`line-profile.py`、`topdown.py`；调用方归因用
     `brs-callers.py`。AMD Zen 3 的 BRS、IBS 用法见 [docs/perf.md](../perf.md) 的 AMD EPYC 一节。
5. 用归档数据练手：README 里两条只读复算命令能直接跑，结果见
   [脚本冒烟记录](../../scripts/perf/parser-pipeline/method/data/script-smoke.txt)。

所有计时都绑同一个 CPU 并持 `_ref/tmp/bench-cpu<CPU>.lock`；同一 CPU
上不要同时跑两组计时，脚本会拒绝。
脚本用法与输出布局以[证据归档索引](../../scripts/perf/parser-pipeline/README.md)为准。

### 改动后的验证清单

| 步骤            | 命令                                                                                                         | 通过标准                                   |
| --------------- | ------------------------------------------------------------------------------------------------------------ | ------------------------------------------ |
| 格式与诊断      | `just fmt-check`；`just lint-files <改动文件>`                                                               | 退出 0                                     |
| parser 定向测试 | `just test-lib -E "'test(/command::/) \| test(/config::/) \| test(/deep_stack/)'"`                           | 全部通过，含布局、查找一致性、深嵌套测试   |
| 差分            | [差分工具说明](../../scripts/perf/parser-pipeline/common/parser-diff.md)：先 build-only，再逐 seed 跑 1 到 8 | 8 seed × 59,415 次，0 不一致               |
| transcript      | 定向测试里的 parser、command、argument 三份录制哈希                                                          | 哈希不变；要改哈希必须说明行为为什么允许变 |
| 性能            | 上节的 12 轮 load 计时块；需要时补计数块                                                                     | 区间完全落在预先登记的阈值内               |
| 全量验收        | `just verify --full`，按 [tests/README.md](../../tests/README.md) 分段跑，每段前台 ≤240 秒                   | 退出 0；首次失败保留，不覆盖               |

差分只比对 OLD 表驱动 parser 与当前 parser 共享的命令树、参数与打印器，不是对 C tmux
的独立重放，见[适用范围](scope.md)。 `diff-screenwriter`
在两次全量验收里首次失败、独立重跑通过，见[正确性记录](correctness.md)；遇到同类失败先保留首次证据，再新目录重跑。

### 回归门禁

已有：上节的布局测试、`lookup_matches_scan`、`deep_stack`、差分与 transcript。

建议（**尚未实现**）：

| 门禁             | 做法                                                                                                                               | 抓什么                                                                   |
| ---------------- | ---------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------ |
| 指令数阈值       | 用 `perf-stat.sh` 在固定负载上测每迭代指令数，超过登记值若干百分比就失败                                                           | 指令数稳定、与布局无关，能抓“多做了工作”的回退；抓不到转发停顿与布局回退 |
| 关键函数内联检查 | 对 bench 二进制跑 `nm -C`：`fill_lookahead`、`from_window_into`、`parse_append`、`parse_file` 必须有独立符号，`append_word` 不应有 | 内联边界被改掉；单靠计时很难在噪声里看出来                               |
| 栈帧宽度检查     | 反汇编里读 Buffer `fill_lookahead` 的栈预留与语法帧索引宽度                                                                        | 帧变宽导致每 token 的进出变贵                                            |

这些门禁依赖 perf 权限、固定工具链与冻结二进制，是否接入 `just` 由用户决定，见[路线图](roadmap.md)。

### 新增 benchmark

1. 先在[业务模型](workload-model.md)里写清它代表哪类负载和权重，没有权重的不进主判据。
2. 负载加在 `benches/parser/support.rs`；分阶段组放
   `benches/parser/lifecycle.rs`，计时外做字节、拓扑和 ownership 预检。
   不复制生产实现，也不把新算法回填进 OLD fixture（规则见
   [benches/README.md](../../benches/README.md)）。
3. 计时前先校验结果正确；至少加一个随机化输入的用例，避免分支预测偏差。
4. 用 `--test` 冒烟，再按上文对照新旧二进制；新组的 A/A 噪声要先测，再定晋级线。
