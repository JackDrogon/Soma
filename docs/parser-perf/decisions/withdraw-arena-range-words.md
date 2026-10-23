# 决策：撤回“解析树里的词只存字节区间、构建时再物化”（原型与调整版）

- 状态：撤回
- 日期：2026-10-06
- 决定者：按预先登记的保留规则（此类挪成本的候选要求 load 均值至少 −5%、区间上界低于 −2.5%）
- 涉及代码：`src/command/parser/{lexer,grammar,tree}.rs`、`src/command/arg_string.rs`（实验补丁，已撤回，主树无残留）

## 背景

解析树里每个词都是 24 B 的 `ParseArgument`，lexer 先构造字符串、语法搬两次、构建器再取走。想法是解析时只记录词在输入里的
字节区间（`ParseArgument` 24 → 16 B、`Token` 32 → 12 B，都没有 drop glue），把字符串的构造推迟到构建时一次完成。
这是一次算法层的“改中间表示”尝试（思路见 [上限与算法改进](../limits-and-algorithms.md)），Oracle 预计解析可快 12~22%。
它没有独立主题，数据写在本页。

## 可选方案与数据

全部为 Criterion 块间交错，变化为对数比均值与 95% 区间。

| 方案 | 解析 default / synthetic / long-args | build-real default / synthetic | load-real default / synthetic |
|---|---|---|---|
| 原型（8 轮中 7 轮有效） | −13.36% / −11.10% / −14.27% | +9.44% / +14.12% | **−1.20%** [−2.16%, −0.22%] / **−1.36%** [−2.79%, +0.08%] |
| 调整版：短词在 `values` 槽内原地写，长词由 lexer 直接建最终串（8/8 有效） | +6.84% / +5.67% / +35.58% | +5.73% / +5.64% | +3.64% [−0.88%, +8.36%] / +1.67% [−6.11%, +10.09%] |

证据：[原型的有效复测](../../../scripts/perf/parser-pipeline/experiments/withdraw-arena-range-words/data/range-word-prototype/crit-r2-analysis.txt)、
[原型补丁](../../../scripts/perf/parser-pipeline/experiments/withdraw-arena-range-words/data/range-word-prototype/a3.patch)、
[原型 build 计数](../../../scripts/perf/parser-pipeline/experiments/withdraw-arena-range-words/data/range-word-prototype/stat-build-analysis.txt)、
[调整版计时](../../../scripts/perf/parser-pipeline/experiments/withdraw-arena-range-words/data/in-place-materialization/criterion-analysis.txt)、
[调整版补丁](../../../scripts/perf/parser-pipeline/experiments/withdraw-arena-range-words/data/in-place-materialization/a3b.patch)、
[调整版报告](../../../scripts/perf/parser-pipeline/experiments/withdraw-arena-range-words/data/in-place-materialization/report.md)。

更正：原型最早的报告首段只有 1 轮有效、结论为“不确定”。那组 8 轮里 7 轮因与另一实验抢锁、外层 timeout 58 s 太短而作废，
属外部原因；锁空闲后用同一对冻结二进制另起一组完整 8 轮（外层 75 s，1 轮 sibling 176‰ 剔除），上表用的是这组 7 轮有效数据。
调整版的两个 load 区间都跨 0，只能说“未达晋级线”，**不能写成确定的退化**。

## 决定与理由

两版都撤回，方向结束。按用户“你别急着撤回啊，你应该对比分析为啥没有提升啊，哪里消耗变多了，哪里变少了啊”，撤回前做了归因：

- 原型：解析侧收益与预计相符，但成本几乎原样挪到 build。build 采样里 `Context::build` 自身占比 8.5% → 12.4%，其中约 42%
  落在物化后把返回值临时搬进 `values` 的几条指令；memmove 2.2% → 3.9%，因为长词先拷进字节区间再拷进最终 `Rc` 存储，多一次拷贝
  （实测，采样归因；原始采样未入库）。
- 调整版：反汇编确认那次 24 B 搬运和长词二次拷贝都消失了，build 回退从 +9~14% 缩到约 +5.7%；但混合存储让每个词多一次分类调用
  和标签判断，解析反转为变慢，long-args +35.6%，计数块 cycles +4.07%、指令 +4.68%（实测，计数 + 代码比对）。
- 更深一层（推断）：原型把解析树缩小一半，load 只降约 1.3%，说明中间树的内存流量不是大头；该省的是交接时的转发停顿，
  这条线索后来引向 [词直接写入待定栈](adopt-direct-word-sink.md)。

## 后果

- 收益：无。留下的是对“中间树内存流量不是瓶颈”的实测证据。
- 代价：两个实验周期；主树无代码残留。

## 什么情况下值得重新考虑

- 负载以超长词为主（长词二次拷贝的占比变大，或构建侧能零拷贝复用输入缓冲）。
- 构建侧能在不增加每词分类的前提下直接写最终槽（例如结果类型不再需要 `Rc` 共享存储）。
- 中间树的 L2 缺失在新的负载或 CPU 上成为可测的主因。
