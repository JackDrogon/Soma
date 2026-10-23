# 决策：否决每次调用用 u8x16 扫描普通字节段

- 状态：否决
- 日期：2026-10-05
- 决定者：实现者按实测决定；用户随后要求分析原因，得到位图方案
- 涉及代码：当时的 `src/command/parser/lexer.rs::plain_run_length`（已恢复为查表，之后被位图取代）

## 背景

整段拷贝落地后，lexer 用 256 项常量表找普通字节段的段尾。用户问“扫描 lexer/parser的时候能够利用simd来加速吗”。
最直接的形态是每次调用从当前位置装载 16 字节，与每个停止字节比较，取第一个命中位置。

## 可选方案

| 方案 | 证据 | 优点 | 代价 / 风险 |
| --- | --- | --- | --- |
| 查表（保留） | [对照 point 表](../../../scripts/perf/parser-pipeline/experiments/reject-short-run-simd-scan/data/compare-simd/point-estimates.tsv) | 短段上便宜 | 每字节一次查表 |
| 每次调用 u8x16 扫描 | 同上 | 长段上一次跨 16 字节 | 每次装载与逐停止字节比较的固定开销 |
| 把分类摊到整块（位图） | [采用 lexer 位图分类](adopt-lexer-bitmap.md) | 每字节只分类一次 | 需要块缓存 |

## 决定与理由

否决 u8x16 扫描。同一棵树只把 `plain_run_length` 换回查表做对照：u8x16 版在 default-bindings308 上 +0.4%、synthetic10k +0.5%、
long-args9996 +9.4%，example 持平（实测，配对计时，单会话；历史概括为 default +0.4~1.3%、synthetic +0.5~1.4%，来自工作记录的多次交错，
归档表只保留一次完整对照）。原因：配置里的普通字节段只有几个字节，固定开销大于节省。一并撤回 crate 根的 `#![feature(portable_simd)]`
与只守护 SIMD 的测试（位图方案落地时再加回特性开关）。

## 后果

- 收益：无；避免了 long-args 约 9% 的回退。
- 反向结论：SIMD 要把成本摊到整块，查询只剩移位。详见[lexer 主题](../topics/lexer-bulk-copy-and-bitmap.md)。

## 什么情况下值得重新考虑

- 负载以长普通字节段为主（例如数百字节的引号字符串），每次扫描的固定开销能被摊薄。
- 位图方案被移除，而目标平台有更便宜的短向量比较。
