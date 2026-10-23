# 正确性问题与测量记录错误

性能工作中途发现的正确性问题、性能缺陷，以及测量记录里写错的数字和口径。每项写现象、影响、处理状态、对性能的影响和证据。
修复的设计与完整数据在链接的主题里，这里只写结论。

## 代码问题

| 问题 | 现象 | 影响 | 状态 | 修复对性能的影响 | 证据 |
| --- | --- | --- | --- | --- | --- |
| 深嵌套 `{ }` 递归栈溢出 | 2 MiB 线程栈下，14 项深嵌套测试 3 项通过、11 项以 `stack overflow` 中止；构建、打印、复制、原始树释放、最后引用释放都会溢出。递归下降重写当时记为“已知既有问题”，C 版同样递归 | 恶意或生成的配置可让 server 崩溃；测试只能放在 8 MiB 线程里绕开 | 已修，随栈安全提交（提交号见[总览](README.md)），14/14 通过（实测） | 构建与打印大幅变快（下两行）；复制有常数回退，2499 层中心估计约 +10%（实测） | [栈基线](../../scripts/perf/parser-pipeline/explicit-stack-traversal/data/stack-baseline.txt)、[修复后验证](../../scripts/perf/parser-pipeline/explicit-stack-traversal/data/validation.md)、[生命周期计时](../../scripts/perf/parser-pipeline/explicit-stack-traversal/data/lifecycle.csv)、[显式栈遍历](topics/explicit-stack-traversal.md) |
| 构建随深度超线性 | 日志关闭时 `ParseCommand::log` 仍递归遍历子树，每层重复遍历并复制前缀 | 2499 层构建约 0.79 秒（实测） | 已修，同一提交 | 2499 层构建 785,700 → 1,028.9 µs（实测，同会话重放） | 同上 |
| 深嵌套打印超线性 | 每层把内层重新打印一遍 | 2499 层打印约 22 ms（实测）；差分因此只比较顶层打印 | 已修，同一提交 | 2499 层 plain 打印 22,151 → 183.45 µs（实测） | 同上 |
| 日志关闭检查仍加锁 | `log_enabled()` 每次加解 logger 互斥锁；日志宏参数本身已短路 | 纯性能问题，不影响输出 | 已修（`9cbc40c`），改原子标志，写入仍锁内复核 | 没有独立 A/B，收益未核实 | [日志关闭检查](topics/disabled-log-check.md) |

**更正**：早期说明写“转义模式还逐层再转义”。`CmdListPrint::ESCAPED` 只改变当前列表的分隔符，子块用空 flags，不存在逐层转义
（代码比对）。超线性只来自逐层重打内层。

## 门禁里的不稳定失败

| 现象 | 影响 | 状态 | 证据 |
| --- | --- | --- | --- |
| `diff-screenwriter` 在两次全量验收里首次失败（一次 exit 1、一次 exit 3）：`sync-split` 的 42 字节 TTY 输出内容相同、顺序不同；基线自比三次一致；同一二进制在新目录单独重跑通过 | 当次 `--report` 不是 PASS，按入口规则记 FLAKY | 未修，parser 改动不触及终端输出路径；推断为主机高负载（loadavg 约 24）下的渲染时序竞态，未证实 | 工作记录摘要，原始报告已删除 |
| `diff-smoke` 在另一主题（磁盘写入）的验收里稳定失败，后来通过 | 与 parser 无关；记录在此只为说明这段时间门禁结果的背景 | 不属于本工作 | 工作记录摘要，原始报告已删除 |

两类失败都保留了首次证据再重跑，没有改测试。之后输入源单态化所在的合并状态、构建侧算法改动之后的合并状态、
词直接写入待定栈三次全量验收均为 PASS（前两次明确记“无 flaky”；工作记录摘要，原始报告已删除）。

## 测量记录错误

每条都已在对应主题标“更正”。问题类与防线见[弯路复盘](retrospective.md)。

| 错误 | 正确说法 | 证据 |
| --- | --- | --- |
| 递归下降的手写计时把不同计时边界放在一张表里：`parse_config` 含构建与返回列表释放，“仅语法”在函数内释放 AST | 两者不能直接比较；正式数字以 Criterion 的纯解析组为准 | [计时说明](../../scripts/perf/parser-pipeline/recursive-descent-rewrite/data/measurement.md)、[递归下降重写](topics/recursive-descent-rewrite.md) |
| 默认按键绑定写成“319 次 `CmdList::parse`” | 结果明确为 308/308，标签写错，数值不改 | [手写计时](../../scripts/perf/parser-pipeline/recursive-descent-rewrite/data/hand-timed.txt) |
| 命令查找哈希的收益写成 33.58 → 27.50 ms | 首个数字来自另一个会话的二分查找对照；同会话对二分版基线是 synthetic load −15.76% | [哈希确认对照](../../scripts/perf/parser-pipeline/command-lookup-hash/data/hash-confirmation/compare/point-estimates.tsv)、[命令查找哈希](topics/command-lookup-hash.md) |
| 流水线工作记录的“最终”整体 2× 表 | 它只覆盖到扁平解析树检查点；没有初始基线对最新主树的同会话端到端表，各步增量不能连乘冒充实测 | [扁平树检查点](../../scripts/perf/parser-pipeline/overall/data/flat-tree-checkpoint/compare-real/point-estimates.tsv) |
| 显式栈后复制回退写成“首版 +34%” | 359.6 → 461.4 µs 为 +28.31%；+34% 没有独立原始数据，未核实 | [内联栈实验历史](../../scripts/perf/parser-pipeline/experiments/withdraw-inline-copy-stack/data/history.md) |
| 分配削减写“复制持平（±7%）”“构建再快 14~20%” | 前者只是中心估计量级，不能称统计等价；后者是跨会话中心估计，只作描述 | [分配削减计时说明](../../scripts/perf/parser-pipeline/command-tree-allocation-cuts/data/measurement.md) |
| 字节区间词原型的旧报告只有 1 个有效轮、结论“不确定” | 后续正式实验 7 个有效轮：load −1.20% / −1.36%，未达晋级线 | [区间词原型分析](../../scripts/perf/parser-pipeline/experiments/withdraw-arena-range-words/data/range-word-prototype/crit-r2-analysis.txt) |
| 区间词调整版写成“两档 load 确定退化” | +3.64% / +1.67%，两档区间都跨 0，只能说未达晋级线 | [原地物化分析](../../scripts/perf/parser-pipeline/experiments/withdraw-arena-range-words/data/in-place-materialization/criterion-analysis.txt) |
| 词直接写入待定栈只引用 pin 树的 −3.11% / −3.04% | 主树是不同二进制：−3.66% / −3.85%；两组各自成立，不互相覆盖 | [主树汇总](../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/direct-word-sink/crit-main-summary.txt)、[pin 汇总](../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/direct-word-sink/crit-summary.txt) |
| 6 事件的 `perf stat` 读数当作精确计数 | NMI watchdog 占一个计数器，旧数据 running 约 83%，是缩放估计；效应量远大于误差的结论不变 | 归档 `counter-runs.tsv` 保留缩放列；[方法](method.md) |
| 两组计时并行绑同一 CPU | 数据作废，之后脚本持锁并拒绝并发 | [作废的并发计时](../../scripts/perf/parser-pipeline/method/data/concurrent-timing-invalid) |
| 两个实现者在同一工作树并发构建 | 冻结的二进制互相包含对方的半成品（sha256 相同）；受影响的计时与布局数据不用于结论，指令数结论仍成立 | 工作记录摘要，原始二进制未入库 |
| “构建基线只有 SSE2” | 本机全局 Cargo 配置带 `target-cpu=native`，全部 bench 二进制实际是 Zen 3 AVX2 代码；仓库自身不设 target-cpu | [适用范围](scope.md) |
| 栈安全主题写“全局 / thread_local 内存池被禁止” | 用户随后明确允许；最终不用池是设计判断，见[内存池决策](decisions/defer-memory-pool-and-output-arena.md) | 用户原话见[弯路复盘](retrospective.md) |
| 递归下降主题写“输入源是封闭的两种，不引入 trait” | 历史决定；之后为单态化引入了 `CharacterSource` | [输入源单态化](topics/source-monomorphization.md) |
