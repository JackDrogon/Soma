# 命令查找预计算哈希

> 一句话结论：启动时按原表序扫描，预算每个全名与别名的查找结果放进哈希表，查找时先探一次哈希；
> 与二分查找版同会话对照，load 两档快约 15%，build 快约 30%。状态：落地。哈希函数后来又改成定长读取，去掉变长拷贝。

## 为什么做

- 初始基线的 load 采样里，`memcmp` 占 9.91%，`cmd_find` 自身占 3.82%
  （[初始 load 采样摘要](../../../scripts/perf/parser-pipeline/overall/data/baseline/perf/load-flat.txt)，实测：采样归因）。
  BRS 调用方统计显示 `memcmp` 的调用方几乎只有 `cmd_find`（原始采样 `load-brs.data`，未入库；结论为工作记录摘要）。
- 原实现与 C 版一致：每次查找按表序线性扫全部命令，逐项比较别名、前缀和全名。配置文件里每条命令都要查一次，
  默认绑定 958 条、合成负载 26,632 条（[基线说明](../../../scripts/perf/parser-pipeline/overall/data/baseline/README.md)）。
- 对应负载：配置加载与按键绑定，见[业务模型](../workload-model.md)。

## 原理（为什么有效）

- 用到的基础理论：[哈希与比较次数](../fundamentals.md)。
- 线性扫描每次查找要做几十次字节比较；二分查找把比较降到对数级，但每次比较仍是一次 `memcmp` 调用，
  三次二分合计约 21 次调用（工作记录摘要，见[二分查找的记录摘录](../../../scripts/perf/parser-pipeline/experiments/reject-binary-search-lookup/data/record-summary.md)）。
  精确拼写哈希把常见情形（全名或别名）变成一次哈希加一次键比较。
- 语义不变的前提：哈希表的内容不是另写的规则，而是启动时对每个全名与别名调用原表序扫描 `scan_table` 得到的结果。
  缩写和拒绝（歧义、未知命令）仍走 `scan_table`，所以别名优先、前缀歧义、错误文本和候选顺序只有一个事实源。
- 运行前的预测：二分只能去掉部分比较，调用开销仍在；哈希应把 `cmd_find` 加 `memcmp` 的占比基本清掉。
  对立假设：瓶颈在命令表数据的缓存缺失而不在比较次数，那么换查找结构收益有限。二分只快约 2.6% 而哈希快约 15.8%，
  支持前者（实测：配对计时，单会话 point 对照）。
- 哈希函数：键是固定的命令名，不可信输入只能探测这些键，SipHash 的抗碰撞洪泛没有用处，只增加时间。
  于是用 FxHash 式的按 8 字节乘法混合（`SpellingHasher`）。
- 适用条件：配置里绝大多数命令写全名或别名。若负载大量使用缩写，查找会回落到扫表，收益消失（推断）。

## 做法（怎么做）

- 代码（[`src/command/cmd.rs`](../../../src/command/cmd.rs)）：
  - `SPELLINGS: LazyLock<HashMap<&[u8], &RegisteredCommand, BuildHasherDefault<SpellingHasher>>>` 在首次使用时，
    遍历 `CMD_TABLE` 的每个全名与别名，把 `scan_table(spelling)` 成功的结果插入表中。
  - `registered_command` 先查 `SPELLINGS`，未命中才 `scan_table`；`cmd_find` 只是它的薄包装。
  - `SpellingHasher::write` 用 `as_chunks::<8>()` 按定长 8 字节读入，尾部字节逐个移位拼成一个词，再混合。
    最初实现用 `copy_from_slice` 把变长尾部拷进临时数组，这次变长拷贝在 memmove 调用点统计里占 656 次，
    即全部 4,683 次的 14.0%（[memmove 调用点](../../../scripts/perf/parser-pipeline/flat-parse-tree-arena/data/arena-reservation/lines/brs-ibs/memmove-sites.txt)，
    实测：采样归因；该行内联链归属到 `SpellingHasher::write` 是工作记录摘要）。
- 测试：`lookup_matches_scan` 对所有全名、别名、前缀和若干拒绝情形比较 `cmd_find` 与 `scan_table` 的结果；
  哈希函数改定长读取时新增了与旧算法逐值对照的测试（长度 0 至 25、两种初始状态，工作记录摘要）。
- 复现与验证的通用步骤见[维护须知](../maintenance.md)；对照用的是同会话交错的 Criterion 入口。

## 数据

同会话交错，基线是二分查找加首次转义直写的版本，候选只多了哈希查找。AMD EPYC 7R13，单核，Criterion point 估计。

| 用例 | 二分查找版 | 哈希查找版 | 变化 |
|---|---:|---:|---:|
| load-real/synthetic10k | 32.640350 ms | 27.496492 ms | −15.76% |
| load-real/default-bindings308 | 1.213724 ms | 1.029233 ms | −15.20% |
| build-real/synthetic10k | 17.157540 ms | 11.875346 ms | −30.79% |
| build-real/default-bindings308 | 629.405 µs | 437.646 µs | −30.47% |

证据：[哈希确认对照](../../../scripts/perf/parser-pipeline/command-lookup-hash/data/hash-confirmation/compare/point-estimates.tsv)。
结论强度：实测（配对计时，单会话，只有进程内区间，没有轮间区间）。

**更正**：工作记录写的 “load 33.58 → 27.50 ms” 把两次对照拼在了一起。33.58 ms 是二分查找实验那次会话里的初始版本
（[二分查找对照](../../../scripts/perf/parser-pipeline/experiments/reject-binary-search-lookup/data/binary-search-and-direct-escape/compare/point-estimates.tsv)），
27.50 ms 来自另一次会话。哈希本身的效果以上表同会话的 −15.76% 为准，不要把跨会话首末值称作配对结果。

哈希函数改定长读取没有单独计时：它与 lexer 位图分类同批合测，见 [lexer 整段拷贝与位图分类](lexer-bulk-copy-and-bitmap.md)，
其收益不单独分摊（未核实单项效应）。

## 影响与取舍

- 收益：load 约 −15%，build 约 −30%。代价：一张首次使用时建的静态表（全名加别名；内存占用未核实）、一个自定义 hasher。
- 语义风险由“表内容由原扫描生成”和对照测试兜住。
- 决定见[采用命令查找哈希](../decisions/adopt-command-hash-lookup.md)，二分方案的否决见[否决二分查找命令表](../decisions/reject-binary-search-lookup.md)。

## 本篇的弯路与失败

| 尝试或判断 | 结果 | 原因 | 教训（问题类与防线） |
|---|---|---|---|
| 先做排序索引加二分查找 | load 只快约 2.6%（synthetic）、1.4%（default）；`cmd_find` 占比 3.8% → 5.9%，`memcmp` 9.9% → 6.6% | 比较次数降了，每次比较仍是一次库调用 | 降复杂度前先算常数：对数级的 `memcmp` 调用仍是热点。防线：方案先估“每次查找的调用次数”再动手 |
| 工作记录把哈希结果写成 33.58 → 27.50 ms | 混用了两次会话，夸大了收益 | 首末值取自不同对照 | 数字只取同一张对照表的两列；整理时以归档 point 表为准 |
| 实现者按指定写法用 `chunks_exact(8)` | Clippy 报警，实现者停下等决定 | 指定的 API 与 lint 门禁冲突 | 改成 `as_chunks::<8>()`，语义相同。委派时给出意图而非具体 API |
| 曾考虑前缀位图集合和显式 SIMD 键比较 | 未做 | 只惠及缩写与拒绝这些冷路径 | 优化前先看命中分布 |
