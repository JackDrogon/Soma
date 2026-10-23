# 扁平解析树与 arena

> 一句话结论：把 grammar 产出的递归解析树改成“一次解析一个命令 arena、一个参数 arena，命令与块只记区间”，
> 纯解析快 17~31%、load 快 12~14%、每命令 malloc 从 2.89 次降到 1.22 次；之后按 Buffer 输入长度预留两个 arena，
> 再省下扩容拷贝。两项均已落地。

## 为什么做

- 触发观测：在 grammar 单语句命令集合改成 `SmallVec` 内联之后，load 每命令仍有约 2.9 次 malloc，来源是每条命令的
  `words: Vec<ParseArgument>`、每个块的 `Vec<ParseCommand>` 和每个块固有的 `Rc<CmdList>`（实测：分配计数，
  [合并前一版的分配表](../../../scripts/perf/parser-pipeline/lexer-bulk-copy-and-bitmap/data/bulk-copy-and-split-build-stacks/alloc-per-command.txt)
  为 3.69 次，grammar 内联后 2.89 次的数字只在工作记录里，未核实）。用户的约束是“不要做使用 glibc 的 malloc/free 的假设”，
  所以判断标准是分配调用次数与触达内存，不是“malloc 很快所以无所谓”。
- 当时考虑过内存池（用户原话：“这里的内存池我是允许全局和thread local的，因为这是必须要的才能达成目标”）。
  但解析和构建是两遍式：build 要等整份输入解析完才开始，逐节点的 `Vec` 在同一次解析里不会被释放，池子无从复用。
  根治办法是让节点本来就不单独分配。
- 负载：配置文件与默认按键绑定（`default-bindings308`、`synthetic10k`），以及深嵌套块（`blocks2499`）。
  权重与来源见[业务模型](../workload-model.md)。

## 原理（为什么有效）

- 基础理论：[arena 与逐节点分配](../fundamentals.md)、[分配次数与触达内存](../fundamentals.md)、
  [递归与显式栈](../fundamentals.md)。
- 改变了什么：递归树的每个节点各有一个堆缓冲，节点数正比于命令数与块数；扁平树只有两个只增不减的 `Vec`，
  分配次数变成按容量倍增的 O(log n) 次，节点之间没有指针，析构是两次整段释放，不再递归。
  待定词和待定命令先压进两个 LIFO 栈，命令结束时整段搬进 arena，块用区间表示。
- 运行前预测（工作记录）：纯解析和 load 都会快，分配次数降到只剩产物本身（每块一个 `Rc<CmdList>`、长词的共享存储、根列表扩容）。
  对立假设：省掉的 malloc 很便宜，收益落在噪声里。分配计数和纯解析计时都支持前者。
- arena 预留：扁平化之后，真正反复扩容的是两个 arena。按输入长度预留（命令 `len / 32`、参数 `len / 6`）不会少多少指令，
  省的是倍增扩容时的整段拷贝，以及拷贝触达的新缓存行。所以预测是“cycles 和 L1D 缺失下降，指令几乎不变”。
  这一点来自否决的反面实验：先预留两个 LIFO 栈没有用，见[否决预留两个 LIFO 栈](../decisions/reject-reserving-lifo-stacks.md)。
- 适用条件：预留只对 `Source::Buffer` 生效（长度已知）；File 输入边读边增长，没有预留。
  比例 `len / 32`、`len / 6` 是按当时配置负载估的经验值；词特别密或特别稀的输入会多留或少留，只影响扩容次数，不影响正确性（推断）。

## 做法（怎么做）

- 代码：[tree.rs](../../../src/command/parser/tree.rs) 的 `ParseTree { commands, arguments, root }`，
  `ParseCommand { line, words: Range<usize> }`，`ParseArgument::Commands(Range<usize>)` 表示块；
  别名展开得到的 arena 一次重定位后并入构建用的 arena，拼接时核对别名的末条命令是否占着参数尾部，否则搬到尾部。
  递归的 raw-tree `Drop` 删除。
- 预留：[grammar.rs](../../../src/command/parser/grammar.rs) 的 `Parser::new` 在 Buffer 输入时对 `commands` 和
  `arguments` 分别 `reserve(length / 32)`、`reserve(length / 6)`。
- 之后的“词直接写入待定栈”（提交 `6cf4b83`）也触及 `grammar.rs` 和 `tree.rs`，属于
  [交接处的转发停顿](store-forwarding-handoffs.md)，本篇不展开。
- 验证：新增 grammar `ranges`、`discard`、`empty_branch` 与 tree `splice`、`alias_blocks`、`parse_order` 测试，
  `raw_ast_drop` 增加 10,000 层遍历；对旧表驱动实现做差分，8 个 seed 共 475,320 次比对 0 不一致
  （[差分摘要](../../../scripts/perf/parser-pipeline/overall/data/differential/flat-arena/seed-1/summary.txt)，其余 seed 同目录）。
  当时的全量门禁结果是工作记录摘要，原始报告已删除。
- 复现：基线与候选的构建、交错计时和计数步骤见[维护须知](../maintenance.md)；本主题的计时用 `compare.sh`，计数用 `perf-stat.sh`，
  用法见[证据归档说明](../../../scripts/perf/parser-pipeline/README.md)。

## 数据

扁平树对它的前一版（grammar 单语句集合已内联、lexer 已整段拷贝），同会话交错，Criterion point，AMD EPYC 7R13，CPU 7：

| 用例 | 前一版 | 扁平树 | 变化 |
|---|---:|---:|---:|
| 纯解析 synthetic10k | 9.784 ms | 8.125 ms | −17.0% |
| 纯解析 default-bindings308 | 358.6 µs | 287.8 µs | −19.7% |
| 纯解析 blocks2499 | 642.3 µs | 442.0 µs | −31.2% |
| load synthetic10k | 18.57 ms | 16.26 ms | −12.5% |
| load default-bindings308 | 692.6 µs | 597.2 µs | −13.8% |
| build synthetic10k / default | 8.494 ms / 320.1 µs | 7.763 ms / 302.1 µs | −8.6% / −5.6% |
| 深链 build（2499 层） | 818.4 µs | 730.2 µs | −10.8% |
| load 每命令 malloc | 2.89（工作记录，未核实） | 1.22 | |

证据：[计时 point 表](../../../scripts/perf/parser-pipeline/flat-parse-tree-arena/data/flat-arena/compare/point-estimates.tsv)、
[分配计数](../../../scripts/perf/parser-pipeline/flat-parse-tree-arena/data/flat-arena/alloc-per-command.txt)。
结论强度：实测（配对计时，单会话一轮，进程内区间；分配计数）。

按输入长度预留 arena，每次调用的计数（synthetic10k，`(run − base) / probe 次数`，本次从打包计数复算）：

| 指标 | 未预留 | 预留两个栈 | 预留两个栈 + arena |
|---|---:|---:|---:|
| 纯解析 cycles:u | 31.17M | 31.26M | 29.83M（−4.3%） |
| 纯解析 instructions:u | 91.61M | 91.58M | 91.33M（−0.3%） |
| 纯解析 L1D 缺失 | 0.35M | 0.34M | 0.26M（−26%） |
| load cycles:u | 60.74M | 61.93M | 59.57M（−1.9%） |
| load L1D 缺失 | 0.92M | 0.95M | 0.76M（−18%） |
| load 每命令 realloc（default） | 0.16 | 0.15 | 0.13 |

证据：[打包计数](../../../scripts/perf/parser-pipeline/flat-parse-tree-arena/data/counter-runs.tsv)（file 列前缀
`arena-reservation/stat-parse/`、`arena-reservation/stat-load/`）、
[预留栈的分配](../../../scripts/perf/parser-pipeline/flat-parse-tree-arena/data/arena-reservation/alloc-v1.txt)、
[预留 arena 的分配](../../../scripts/perf/parser-pipeline/flat-parse-tree-arena/data/arena-reservation/alloc-v2.txt)。
行级 profile 显示 memmove 每迭代 6423 → 5444 kcycles，减少的正是 arena 倍增扩容的整段拷贝
（[memmove 调用方](../../../scripts/perf/parser-pipeline/flat-parse-tree-arena/data/arena-reservation/lines/memmove/callers.txt)；
减少量的数字来自工作记录，未从归档复算）。结论强度：实测（计数）；机制归因为实测（采样归因）。

Criterion 两轮交错（[预留 arena 的计时](../../../scripts/perf/parser-pipeline/flat-parse-tree-arena/data/arena-reservation/compare-arena-reservation-rounds/point-estimates.tsv)）：
纯解析两轮都更快（default −3.7% / −6.6%，synthetic 两轮均为负），load 一轮 +2.6%、一轮 −3.2%，方向不一致。
计时上 load 的收益在噪声内，采纳依据是计数。另有两份并行绑同一 CPU 跑出的计时已作废，归在
[方法数据](../../../scripts/perf/parser-pipeline/method/data/concurrent-timing-invalid/INVALID-concurrent-compare-arena-reservation/summary.tsv)，不用于结论。

## 影响与取舍

- 收益：解析侧的逐节点分配全部消失，剩下的分配是产物本身。深嵌套块受益最大，因为块越多，原来的每块 `Vec` 越多。
- 代价：别名拼接要做一次区间重定位，并检查“末条命令占参数尾部”这个不变量；`ParseArgument` 多了 `Empty` 状态，
  表示值已被 builder 取走。预留在小输入上会多占一点内存（`len / 6` 个 24 B 槽，推断）。
- 决定：[采用扁平解析树](../decisions/adopt-flat-parse-tree.md)。arena 预留随同落地；预留两个栈的做法被否决，
  见[否决预留两个 LIFO 栈](../decisions/reject-reserving-lifo-stacks.md)。

## 本篇的弯路与失败

| 尝试或判断 | 结果 | 原因 | 教训（问题类与防线） |
|---|---|---|---|
| 先用内存池解决剩余的每命令分配 | 没做 | 两遍式解析里节点在同一次解析内不释放，池无从复用 | 先看对象的生命周期，再选池还是 arena |
| grammar 单语句命令集合改 `SmallVec` 内联 | malloc 3.69 → 2.89，纯解析稳定 +1.8%（工作记录，未核实） | 内联宽元素加重搬运 | 只看分配次数会漏掉搬运成本；采纳时同时看计时 |
| 预留两个 LIFO 栈 | 指令不变，load 约 +1.5% | 两个栈在第一条命令就到峰值，之后一直复用 | 先确认谁在反复扩容，再决定预留谁；反过来预留 arena 才有效 |
| 两组 compare 并行绑同一 CPU | 数据作废 | 两个进程抢同一核 | 计时一律持 CPU 锁串行；见[方法](../method.md) |
| 只看 Criterion 判断 arena 预留 | load 两轮方向相反 | 收益约 2%，与噪声同量级，且指令不变 | 小收益用计数（cycles、L1D 缺失）和行级 profile 定案 |
