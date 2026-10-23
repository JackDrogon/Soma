# 命令树分配削减：证据归档

对应 [命令树分配削减](../../../../docs/parser-perf/topics/command-tree-allocation-cuts.md)。`data/lifecycle.csv` 是同会话原递归版对最终组合版本的中心估计与各侧 95% CI，不是分配单项增益；`experiments.md` 明确标记缺失原报告的摘要与用户更正。

正式 harness 复用 [生命周期基准](../../../../benches/README.md)，只读汇总复用相邻 recursive-descent-rewrite 的 summarize.py。原始 samples、二进制、tar 未入库；本轮没有可归档的分配计数原表，不能从耗时推导 malloc 次数。
