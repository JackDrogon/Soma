# 显式栈遍历：证据归档

对应 [深树显式栈遍历](../../../../docs/parser-perf/topics/explicit-stack-traversal.md)。`data/lifecycle.csv` 是同会话冻结旧版重放对栈安全版的中心估计及各侧 95% CI；`stack-baseline.txt` 是全部受限栈失败场景摘录，`validation.md` 区分实现者验证与已删除的门禁原件。

正式采集工具复用 [生命周期基准](../../../../benches/README.md)，没有此主题独有的 shell/python 采集脚本。只读核对使用相邻 recursive-descent-rewrite 的 summarize.py。二进制、tar、原始 Criterion samples、已清理的 perf/annotate 未入库；测量身份仍保存于 data/measurement.md。
