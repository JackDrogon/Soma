# 决策：撤回复制路径的三项微调（精确容量、结构化 flag 复制、内联窗口 `%` 检测）

- 状态：撤回（三项都实现、测量后撤回；最终二进制与实验前逐字节相同）
- 日期：2026-10-06
- 决定者：按预先约定的保留规则由实现者判定，主线程审阅
- 涉及代码：[`src/command/arguments.rs`](../../../src/command/arguments.rs) 的 `ArgsCopyFrame`、`Args::set`；
  [`src/command/arg_string.rs`](../../../src/command/arg_string.rs)。生产代码已恢复原状，只留下 4 个语义回归测试
  （`copy_flags`、`copy_words`、`copy_groups`、`percent_scan`）

## 背景

复制原地构建落地后（见[构建、复制、析构遍历去掉中间列表与按值搬运](../topics/build-traversal-in-place.md)），
copy 的采样里分配约占 19%、SmallVec 溢出检查约 6.4%（工作记录摘要）。于是试了三项小改动。
保留规则：同一 filter 的 ABBA 里两次候选都要优于两次基线，且 load 等相邻负载不能有超过 2% 的退化；
只有通过的一项才成为下一项的基线。三项都没通过，所以都以同一个原状态为基线，各自就是独立增量。

证据目录：[复制候选报告](../../../scripts/perf/parser-pipeline/experiments/withdraw-copy-micro-optimizations/data/copy-candidates/report.md)，
所有 ABBA 表见 [ABBA 附表](../../../scripts/perf/parser-pipeline/experiments/withdraw-copy-micro-optimizations/data/copy-candidates/abba-tables.md)，
Criterion 见 [Criterion 附表](../../../scripts/perf/parser-pipeline/experiments/withdraw-copy-micro-optimizations/data/copy-candidates/criterion-tables.md)。
下文的 cycles 是同轮有效 ABBA 的均值变化（实测：计数，五事件无复用），只帮助分析，判定用的是逐次规则。

## 按源的精确容量构建

- 做法：复制时对 flags 和每个 flag 的值用 `reserve_exact` 预留到源的大小，其余逻辑不变。
- 数据：synthetic copy cycles +4.62%，default +3.59%；指令 +2.8%、误预测 +3.0%。分配计数只少了 realloc：
  default 122 → 117 次，synthetic 2,519 → 2,386 次，即每命令约 0.005 次；malloc 与 free 不变
  （[基线分配](../../../scripts/perf/parser-pipeline/experiments/withdraw-copy-micro-optimizations/data/copy-candidates/alloc-base.txt)、
  [候选分配](../../../scripts/perf/parser-pipeline/experiments/withdraw-copy-micro-optimizations/data/copy-candidates/alloc-k1.txt)，实测：调用计数，不假设分配器）。
- 原因：`accept` 从 200 B 长到 425 B，逐值路径上多了首值判断和容量读写，常驻成本远大于省下的极少数 realloc（实测：代码比对与计数）。
- 撤回。教训：减少分配次数不自动等于更快，先算省下的次数乘单价。

## 结构化 flag 复制

- 做法：源 flags 已按字节排序，复制时直接按源顺序追加 entry，不再对每个 occurrence 二分查找加插入。
- 数据：初版 synthetic +0.48%、default −0.58%，指令 −3.9%，但两个真实复制负载都没满足“两次候选都优于两次基线”，
  load 有一次候选回退超过 2%。唯一一次调整（建 entry 的函数不内联）变成 +3.75% / +3.17%，STLI +4.9%、op 队列空 +15.6%。
- 原因：初版把建 entry 的增长分支内联进逐值循环，`next_child` 2020 → 2458 B、栈帧 0xc8 → 0xf8；
  调整版缩小了函数，但每个 flag 多一次调用和游标回读。`Args::set` 本来只占约 2.5%，在 ≤2 项的 SmallVec 上二分与插入已经很便宜（工作记录摘要）。
- 撤回。教训：去掉一个算法步骤之前先看它在真实大小下的成本。

## 内联窗口的 SIMD/SWAR `%` 检测

- 做法：内联字符串用 `[0..16]`、`[7..23]` 两个重叠的 `u8x16` 窗口比较 `%`，合并掩码后按长度屏蔽；共享串仍用 slice `contains`。
- 数据：初版 synthetic +4.42%、default +4.23%，误预测 −27%，但 STLI +5.2%。调整版（先借源词扫描，用 `Cow` 只在替换时拥有新词）
  synthetic +1.18%、default 持平，Criterion synthetic 复制 +4.0%、shallow +3.1%。
- 原因：初版先克隆再扫描，16 B 尾窗口跨读刚写进栈的克隆字段，触发转发停顿；调整版的 STLI 降回 +0.47%，但仍未取得净收益
  （实测：计数与代码比对）。另外 copy-real 只有一个替换词，“每词扫 `%`”在该负载上本来就占比很小。
- 撤回。教训：宽读紧跟窄写会触发转发停顿，见 [store-to-load forwarding 与转发停顿](../fundamentals.md)。

## 决定与理由

三项全部撤回。copy 剩余的开销基本是产物本身：每块一个 `Rc<CmdList>`、每个值一次克隆（推断，依据工作记录里 copy 采样的分配来源）。
没有测过三项的组合，严格按“通过才成为下一步基线”执行，组合效果没有结论。
曾考虑的反向做法“未修改的子块直接 `Rc::clone` 共享”没有做，因为它改变可观察语义：每次复制都要发新组号。

## 后果

- 收益：无性能收益；留下 4 个复制语义测试。
- 代价：一次完整的实验周期。

## 什么情况下值得重新考虑

- 复制负载变成多替换词、长参数或大量 flag 值，`%` 扫描或 flag 插入的占比明显上升。
- 分配器变化使 realloc 单价显著变高（在目标分配器上用调用计数和计时复测）。
- 表示改变使克隆不再先写栈临时（例如原地克隆进目标槽），窗口检测的转发停顿可能消失。
