# 决策：候选的主判据改为同会话交错的 12 轮短参数 `load-real`，计数块只解释机制

- 状态：采纳
- 日期：2026-10-06
- 决定者：实现者按 Oracle 复核与用户“尽量快速迭代”的要求决定
- 涉及代码：[计时块脚本](../../../scripts/perf/parser-pipeline/common/blocks.sh)、[块间汇总](../../../scripts/perf/parser-pipeline/common/blocks.py)、[对照脚本](../../../scripts/perf/parser-pipeline/common/compare.sh)、[计数脚本](../../../scripts/perf/parser-pipeline/common/perf-stat.sh)

## 背景

流水线主题后期的候选效应只有 1% 到 3%。之前每个候选只有 1 到 2 个 ABBA 计数块，判定规则是“两个 B 都快于两个 A”，
分辨不了这种量级；同时旧的 Criterion 主判据一轮约 49 s、8 轮约 6.5 分钟，迭代慢。用户要求：“尽量快速迭代，不要过度thinking”。
测量环境和协议的完整演变见[方法](../method.md)。

## 可选方案

| 方案 | 证据 | 优点 | 代价 / 风险 |
| --- | --- | --- | --- |
| 保持 ABBA 极值规则 | 历史打包计数表 | 便宜 | 小效应几乎永远判不出 |
| ABBA/BAAB 交替成块，块间区间；长参数 Criterion 8 轮 | [A/A 计数块](../../../scripts/perf/parser-pipeline/method/data/counterbalanced-calibration/parse)、[A/A Criterion 轮](../../../scripts/perf/parser-pipeline/method/data/counterbalanced-calibration/crit/rounds.tsv)：解析 cycles 块间 SD 0.42%；load SD 0.30% / 0.74% | 统计上站得住 | 每候选约 6.5 分钟 |
| 并行配对：A、B 同时跑在不同 CCX，每轮交换 | [并行配对 A/A](../../../scripts/perf/parser-pipeline/method/data/parallel-pair-calibration/load/rounds.tsv)：全部块 SD 5% 到 10%，筛选后仍约 0.74% / 1.57%（工作记录摘要） | 一轮约 4 s | 两核各受不同干扰，噪声比串行差两倍以上 |
| 串行、交替先后、只测 `load-real`、短参数 12 轮 | [短协议 A/A](../../../scripts/perf/parser-pipeline/method/data/short-protocol-calibration/load/rounds.tsv)：SD 0.59% / 0.50%，区间 [−0.44%, +0.31%] / [−0.17%, +0.46%]；[阳性对照](../../../scripts/perf/parser-pipeline/build-flag-mask-and-menu-cursor/data/flag-mask-and-quiet-print/short-analysis.txt) 与长协议方向一致 | 约 1.5 分钟，区间半宽约 ±0.4% | 只看 load；阶段组与计数要单独补测 |

## 决定与理由

采用最后一种。参数为 `--sample-size 10 --warm-up-time 0.5 --measurement-time 1`，12 轮，奇数轮先基线、偶数轮先候选，
每轮一个对数比，均值与 95% t 区间判定；保留与不确定的门槛事先登记（见[方法](../method.md)的采纳与否决标准）。
机制证据（阶段组、计数块、IBS）只在需要解释时补测，也用短参数。起决定作用的证据是短协议 A/A 的噪声与阳性对照：
在 flag 掩码上，91 s 的短协议得到 −1.08% / −0.59%，与 6.5 分钟长协议的 −1.01% / −0.60% 判定相同。

并行配对模式被否决并从脚本删除，数据保留作反面材料。配套改动：sha256 每个输出目录只算一次（之前抢锁时让块超时）、
调用方整块持锁、只按外部原因剔除块（sibling 超过 50‰、计数被缩放、数据缺失）。

## 后果

- 收益：每个候选的主判据从约 6.5 分钟降到约 1.5 分钟；能分辨约 1% 的 load 变化。
- 代价：主判据只覆盖 `load-real` 两档，print、copy、drop 的回退要靠补测才能发现；单核、单布局。
- 对使用方的影响：无；只影响开发时的测量流程。

## 什么情况下值得重新考虑

- 换了测量机器、CPU 厂商或代际，或机器上的共享负载变化：先重做 A/A，噪声变化就重定样本量。
- 候选的预期效应小于约 0.5%：12 轮的区间半宽不够，需要事先登记更多轮。
- 候选主要影响 print、copy、drop，或会把成本挪到 load 以外：主判据要换成对应阶段组。
- 需要排除布局影响时：对基线与候选各做几个布局变体，当前协议没有。
- 机器能提供两个干扰相同的隔离核（例如独占整台机器）：可以重新评估并行配对。
