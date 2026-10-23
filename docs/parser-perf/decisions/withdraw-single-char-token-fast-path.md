# 决策：撤回单字符 token 快路径

- 状态：撤回
- 日期：2026-10-06
- 决定者：实现者按保留规则决定，主线程复核
- 涉及代码：`src/command/parser/lexer.rs` 的 token 分派（实验未保留，生产代码与实验前逐字节相同）

## 背景

自有小字节串落地后，纯解析 profile 显示每个 token 都走一次通用的逐字节读取与输入源分派。想法是：没有转义时，
`\n`、`;`、`{`、`}` 这类单字符 token 直接从位图或首字节取，不走 `read_continued_character`。

## 可选方案

| 方案 | 证据 | 优点 | 代价 / 风险 |
| --- | --- | --- | --- |
| 首字节匹配后直接返回 token（新的第二套分派） | [批量读词实验报告](../../../scripts/perf/parser-pipeline/experiments/withdraw-batch-plain-words/data/grammar-word-loop/report.md)的单字符段 | | 纯解析 cycles +2.2% |
| 只绕过 `read_continued_character`，复用既有分派 | 同上；[计数](../../../scripts/perf/parser-pipeline/experiments/withdraw-single-char-token-fast-path/data/counter-runs.tsv) | 每 token 省约十条指令 | 收益小于布局波动 |
| 不做 | | | |

## 决定与理由

撤回。复用分派版的实现者报告：synthetic 纯解析 cycles −2.1%，long-args +1.9%，反向顺序复测 long-args 仍 +1.8%（实测，计数）。
主线程两轮 ABBA（同机 sibling 空闲）：−0.6% 与 +1.9%，方向不一致，在噪声内。这类 token 只占少数，能省的约十条指令被布局波动淹没。
保留规则要求两个核心负载上候选都稳定更快，未满足。

缺口：一次重新检查的首侧原始 CSV 因文件标签触发拼写检查未入库，归档的打包计数不能单独重构完整的那次 ABBA。

## 后果

- 收益：无；留下钉住契约的回归测试（lexer `byte_tokens`、`word_roles` 等）。
- 教训：要降的是所有 token 的单位开销，不是少数 token 的特例路径。见[lexer 主题](../topics/lexer-bulk-copy-and-bitmap.md)。

## 什么情况下值得重新考虑

- lexer 入口的每 token 固定开销（栈帧、callee-saved 寄存器）先被压下来，单字符 token 的十条指令在总量中占比变大。
- 负载中单字符 token 比例明显升高（例如大量 `;` 分隔的单行命令）。
- 在布局噪声更小的机器上能稳定分辨 1~2% 的变化。
