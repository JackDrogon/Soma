# 决策：不用排序索引加二分查找命令表

- 状态：否决（实现并测量后被哈希方案取代）
- 日期：2026-10-05
- 决定者：主线程按测量结果决定
- 涉及代码：[`src/command/cmd.rs`](../../../src/command/cmd.rs) 的 `cmd_find`（二分版本未保留在代码里）

## 背景

初始 load 采样里 `memcmp` 9.91%、`cmd_find` 3.82%。第一反应是把线性扫描换成排序索引加二分，
并证明它闭式等价于表序扫描（别名优先、精确名结束、前缀歧义）。

## 可选方案

| 方案 | 证据 | 优点 | 代价 / 风险 |
|---|---|---|---|
| 排序索引加二分 | [二分与首次转义直写的对照](../../../scripts/perf/parser-pipeline/experiments/reject-binary-search-lookup/data/binary-search-and-direct-escape/compare/point-estimates.tsv)；[记录摘录](../../../scripts/perf/parser-pipeline/experiments/reject-binary-search-lookup/data/record-summary.md) | 比较次数降到对数级 | 三次二分仍约 21 次 `memcmp`；load 只快约 2.6% |
| 精确拼写哈希 | [命令查找预计算哈希](../topics/command-lookup-hash.md) | 一次探测 | 静态表 |

## 决定与理由

否决二分。同会话 synthetic load 33.581 → 32.694 ms（−2.64%），default 约 −1.42%（实测：配对计时，单会话；
这张表同时包含首次转义直写，load 的变化主要来自查找，归因为推断）。采样显示 `cmd_find` 占比反升到 5.9%，`memcmp` 只降到 6.6%
（工作记录摘要，原始采样未入库）。瓶颈是每次比较都是一次库调用，二分没有改变这个常数。

## 后果

- 二分代码被哈希替换，不在当前代码里。
- 教训：降复杂度之前先估“每次查找的调用次数”。

## 什么情况下值得重新考虑

- 哈希表因为命令表可动态扩展而不再可行，需要一个不建表的次优方案。
- 比较本身变得廉价（例如键改成定长整数或内联比较不再是库调用），二分的常数会下降。
