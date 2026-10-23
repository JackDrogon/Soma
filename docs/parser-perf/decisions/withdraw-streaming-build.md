# 决策：撤回“边解析边构建”（保语义原型实测退化）

- 状态：撤回
- 日期：2026-10-06
- 决定者：按预先登记的保留规则；设计经 Oracle 复核
- 涉及代码：`src/command/parser/{grammar,tree,mod}.rs`、`src/command/cmd.rs`（实验补丁，已撤回）

## 背景

用户问：“为啥之前不使用边解析编构件呢，现在是如何做的，详细距离说明”。想法是语法每读完一条命令就立刻构建成 `Command`，
省掉中间解析树的写入、读回和析构。这是算法层的“单趟化”尝试（见 [上限与算法改进](../limits-and-algorithms.md)），
没有独立主题，数据写在本页。

**更正**：最初的记录写的是“边解析边构建会改变错误与赋值时机，不做”，即以语义为由直接排除。当时认为会破坏两条语义：
语法错误优先于构建错误；别名文本里的赋值要在全文解析后才执行。这只说明“直接流式”不行，没有往延后处理去设计。
Oracle 复核后给出了保语义的设计，同时指出还漏了两条：已读完的命令可能被后续语法动作删掉（例如 `missing ; X=1 ; send-keys ok`
必须成功，单独的赋值语句会删掉前面整个 `;` 列表），以及 `PARSE_ONLY` 也执行构建。于是实际做了原型并测量。
设计复核原文：[Oracle 复核](../../../scripts/perf/parser-pipeline/experiments/withdraw-streaming-build/data/streaming-prototype/oracle-review.md)。

## 可选方案与数据

| 方案 | 证据 | 结果 |
|---|---|---|
| 保持“先建解析树，再构建” | 现状 | 基线 |
| 保语义的流式构建：仅在 `NO_ALIAS` 且不带 `VERBOSE` 时启用；命令结束即 `parse_append`，结果与候选错误挂在活动列表上，随 `CommandScope::discard` 回滚；子块完成时带回列表、构建游标与错误 | 11 个语义测试先在原路径上通过；定向 462/462；差分 475,320 次 0 不一致 | load-real **+21.63%** [+21.03%, +22.23%] / **+25.25%** [+24.55%, +25.96%]，12/12 轮有效 |

同一对冻结二进制的计数块：

| 负载 | 指令 | cycles | 转发停顿 | op 队列空 |
|---|---:|---:|---:|---:|
| load-real synthetic | **−1.43%** | +19.9% | +121% | +82% |
| 只测解析树（不走新路径） | +11.3% | +32.9% | +217% | +31% |
| build-real | +6.4% | +14.6% | +85% | +12% |

证据：[实验报告](../../../scripts/perf/parser-pipeline/experiments/withdraw-streaming-build/data/streaming-prototype/report.md)、
[Criterion 汇总](../../../scripts/perf/parser-pipeline/experiments/withdraw-streaming-build/data/streaming-prototype/crit-summary.txt)、
[逐轮表](../../../scripts/perf/parser-pipeline/experiments/withdraw-streaming-build/data/streaming-prototype/crit/rounds.tsv)、
[打包计数](../../../scripts/perf/parser-pipeline/experiments/withdraw-streaming-build/data/counter-runs.tsv)、
[分配计数对照](../../../scripts/perf/parser-pipeline/experiments/withdraw-streaming-build/data/streaming-prototype/alloc-stream.txt)、
[补丁](../../../scripts/perf/parser-pipeline/experiments/withdraw-streaming-build/data/streaming-prototype/stream.patch)、
[差分摘要](../../../scripts/perf/parser-pipeline/experiments/withdraw-streaming-build/data/streaming-prototype/diff/seed-1/summary.txt)。

## 决定与理由

撤回。归因（实测 + 推断）：

- 退化来自共用语法的代码生成：语法主循环不再内联进 `Context::parse`（独立出约 9.7 KB 的 `read_input`，采样占比 10.6% → 21.5%）；
  语法帧 64 → 104 B（两条路径都背着对方的检查点），转发停顿翻倍以上。只测解析树、根本不走新路径的基准也慢了 33%，就是证据。
  帧宽来自报告里的反汇编观察，完整机器码未保留。
- 更根本的是指令只少 1.43%：中间树的写入与读回、构建器的取词与压栈，被检查点、活动列表状态与子块元数据等量换掉了。
  按当时的 op 归因，中转本身只占 load 约 6~8%，词从待定栈到 `Args` 的那次搬运无论如何都在；即使两条路径静态专门化、
  代码生成回到基线，上限也只有约 −5~8%，达不到门槛，完整支持别名与冗长打印还要再加一套事务化机制。
- 实验前估计的 −15~25% 错在把“仍然要做的搬运”和“中间树的 L2 缺失”算成可省成本。字节区间原型把树缩小一半 load 只降约 1.3%，
  已说明中间树的内存流量不是大头（见 [撤回词改存字节区间](withdraw-arena-range-words.md)）。

反过来得到的线索：帧从 64 B 变宽到 104 B 就让解析慢 33%，提示“缩小帧”可能有空间；随后先测量，结果否定（见
[否决缩小语法帧](reject-grammar-frame-shrink.md)），真正的热点是 token 交接。

## 后果

- 收益：无。留下 11 个语义测试的设计与差分证据。
- 代价：一个实验周期。

## 什么情况下值得重新考虑

- 语法与构建能静态分成两套实例且共用部分不再加宽帧（需先估算上限是否超过门槛）。
- 负载以超大单个配置为主，中间树的峰值内存成为约束（当前没有测峰值字节）。
- 别名与冗长打印的语义允许更简单的回滚模型。
