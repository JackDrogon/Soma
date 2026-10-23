# 决策：撤回连续普通词批量读取（grammar 侧逐词版与 lexer 侧循环版）

- 状态：撤回（两版）
- 日期：2026-10-06
- 决定者：实现者按保留规则决定，主线程复核与归因
- 涉及代码：`src/command/parser/{grammar,lexer}.rs`、`src/command/arg_string.rs`（实验均未保留）

## 背景

自有小字节串落地后，`long-args9996` 约 289 条指令/词（含每迭代的 setup 与 drop），大部分是每个词都要经历的
peek、shift、match 与 token 往返。想法：同一条命令里连续的普通词批量读取，不再逐词往返 grammar，同时保持栈高上限与行号语义。

## 可选方案

| 方案 | 证据 | 优点 | 代价 / 风险 |
| --- | --- | --- | --- |
| grammar 侧收词循环，lexer 把普通词直接追加进待定栈（仍逐词进出 lexer） | [grammar 侧报告](../../../scripts/perf/parser-pipeline/experiments/withdraw-batch-plain-words/data/grammar-word-loop/report.md) | long-args −23% | synthetic +3.1%；`.text` +7.5 KB |
| 反过来，循环放进 lexer：从第二个词起在位图上连续收普通词并原地写槽，只在非普通字节返回 | [lexer 侧报告](../../../scripts/perf/parser-pipeline/experiments/withdraw-batch-plain-words/data/lexer-word-loop/report.md) | long-args 指令 289 → 178~187 条/词，cycles −38~44% | 真实负载指令不降 |
| 不做 | | | |

两版的计数都在[打包计数](../../../scripts/perf/parser-pipeline/experiments/withdraw-batch-plain-words/data/counter-runs.tsv)。

## 决定与理由

两版都撤回。

- grammar 侧逐词版：主线程两轮 ABBA，synthetic 纯解析 cycles +3.1%（实测，计数）。它仍要每词往返 grammar
  （前导、跳空白、分类、`Result<Option<Token>>` 返回、push），synthetic 只省 3.2% 指令；两个 lexer 入口共用的流程被强制内联两份，
  `.text` +7.5 KB，覆盖 90% 采样的热窗口 104 → 127 个，op cache 缺失 +26%、I-cache 缺失 +40%（实测，计数与采样归因）。
- lexer 侧循环版：long-args 大降，但 synthetic 与 default 的指令 +0.2~0.7%、cycles +0.5~2.4%（实测，计数）。主线程统计默认绑定的 token 构成：
  普通参数词只占 token 约 45%，连续段平均 2.13 个（1/2/3 个分别有 273/451/300 段），被引号词、`{ }`、`;` 打断；
  每次进出批量路径的固定开销抵掉了 1~2 个词的节省（实测，统计）。

更正与边界：lexer 侧那次实验与打印器实验在同一工作树并发构建，冻结的二进制互相包含对方的半成品，cycles 与 op cache 数据混入了打印函数的尺寸变化。
指令数不受布局影响，所以拒绝结论成立，但布局效应不宜精确单刀归因。

## 后果

- 收益：无；保留回归测试 grammar `sources_equal`（62 个语料 × 5 种 File 容量）与 `markers`（Buffer 的 `0xff` 语义）。
- 反向结论：真实配置要降的是所有 token 的单位开销，不是普通词的特例路径。后续的输入源单态化与交接改动沿这个方向，
  见[输入源单态化](../topics/source-monomorphization.md)和[交接处的转发停顿](../topics/store-forwarding-handoffs.md)。

## 什么情况下值得重新考虑

- 负载以长参数列表为主（每条命令几十个普通词），`long-args9996` 的权重升到主导。
- lexer 入口的固定开销降到能被单个词摊薄，使进出批量路径的成本可以忽略。
- 能做到不复制 lexer 主体、不增加热窗口数的实现（例如编译器可靠地只内联一份）。
