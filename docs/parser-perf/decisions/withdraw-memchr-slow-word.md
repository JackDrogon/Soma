# 决策：撤回慢路径词的 NUL 与 `=` 合并扫描

- 状态：撤回（首版与一个调整版）
- 日期：2026-10-06
- 决定者：实现者按保留规则决定，主线程复核
- 涉及代码：`src/command/parser/lexer.rs::{read_word, Token::word, is_assignment}`、`src/command/bytes.rs::truncated_at_nul`（实验均未保留）

## 背景

输入源单态化与构建侧交接改动之后的解析 op 归因（IBS）显示，NUL 与 `=` 的逐字节扫描闭包每次解析约 1.42M op（采样归因，工作记录，原始采样未入库）：慢路径词组装后
`truncated_at_nul` 从头找 NUL，`Token::word` 的 `is_assignment` 再从头找 `=`，跨块普通词还有一次 `find`。
候选原意是改用 memchr，或在拼装时顺带记录。

## 可选方案

| 方案 | 证据 | 优点 | 代价 / 风险 |
| --- | --- | --- | --- |
| 直接调用 memchr（经 bstr） | [实验总报告](../../../scripts/perf/parser-pipeline/experiments/withdraw-statement-frame-skip/data/grammar-candidates/report.md)中“去掉两次独立字节扫描”一节 | 现成依赖 | 本机 memchr 经全局 `AtomicPtr` 做运行时 CPU 分派，引入新的分派调用路径；仓库约定不做运行时分派 |
| 拼装时用 `std::simd` 每 16 字节同时比较 NUL 与 `=`，单遍记录（首版） | 同上；[计数](../../../scripts/perf/parser-pipeline/experiments/withdraw-memchr-slow-word/data/counter-runs.tsv) | 一次扫描代替两次 | 改动了所有普通词的 token 返回组织 |
| 找到首个边界即停，小型 Token 构造加 `#[inline]`（调整版） | 同上；[计时](../../../scripts/perf/parser-pipeline/experiments/withdraw-memchr-slow-word/data/assembled-word-marks/assembled-word-marks-adjust-criterion-parse/point-estimates.tsv) | 减少首版额外指令 | 仍违反多个门限 |
| 不做 | | | |

实现没有直接调 memchr：有界复用检索后选了现成的 `std::simd`，不新增依赖、`unsafe` 或运行时分派。

## 决定与理由

两版都撤回。有效 ABBA 的 cycles 均值变化（实测，计数）：

| 版本 | synthetic 解析 | default 解析 | long-args 解析 | blocks 解析 | load |
|---|---:|---:|---:|---:|---:|
| 首版 | +0.87% | +0.81% | +26.3% | +5.8% | +2.1% |
| 调整版 | −0.45% | −1.29% | +11.2% | +3.8% | +1.8% |

原因：合并扫描改动了 token 的返回组织，影响到所有普通词；而它本来只能省下慢路径词的约 1.4M op。调整版只在 default 上满足“两个候选侧都快于两个基线侧”，
synthetic 有一侧更慢，load 也违反“不慢且无大于 2% 的回归”。

缺口：原 marks 补丁因字节 fixture 触发拼写检查未入库；`.text` 尺寸处理表在同目录。

## 后果

- 收益：无；保留语义测试 `lexer::file_input::assembled`。
- 教训：只省冷路径的改动不能改热路径的返回形状。见[lexer 主题](../topics/lexer-bulk-copy-and-bitmap.md)。

## 什么情况下值得重新考虑

- 负载中慢路径词（含转义、引号、展开）占比明显升高，1.4M op 成为主要开销。
- 能把记录限定在慢路径内、普通词的 token 返回完全不变的实现（用反汇编与指令计数确认普通词路径逐字节相同）。
- 仓库决定接受运行时 CPU 分派，可以直接复测 memchr。
