# 预留 LIFO 栈：工作记录摘录

来源：流水线行动记录，2026-10-06，初始容量实验段。

- 预留待定词和命令栈的容量分别为 64 和 16；两栈在第一条命令就到达峰值，之后复用。
- 记录的 parse 指令为 91.61M → 91.58M，load 为 160.08M → 160.17M；malloc 次数不变。
- Criterion parse 持平，load 约 +1.5%，当时判断处于噪声或布局量级。
- 保留的计数输入在 `flat-parse-tree-arena/data/counter-runs.tsv`，file 列的
  `arena-reservation/stat-parse/` 和 `arena-reservation/stat-load/`；不要用作废的并发计时数据。
- 反向得到的 arena 预留有独立数据，但它不是“预留两个栈”的收益。
