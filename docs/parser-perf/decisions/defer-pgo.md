# 决策：PGO 只测上限，不进产品构建

- 状态：待定（暂不引入）
- 日期：2026-10-06
- 决定者：主线程按测量结果决定
- 涉及代码：无（只改构建参数做实验；产品构建不带 `-Cprofile-use`）

## 背景

想知道“指令、分支、前端”这一维还剩多少空间，用 PGO 测一个乐观上限：插桩版跑 parse/load/build/print/copy/drop 的真实负载
与深链用例，训练集等于测量集，所以是上限而不是可期望的收益。RUSTFLAGS 原样复制全局配置的 6 个 flag（设 RUSTFLAGS 会整体覆盖
`target.<triple>.rustflags`）；`llvm-profdata` 23.1.2 合并，rustc 的 LLVM 为 23.1.1，`-Cprofile-use` 无不匹配警告。
同树无 PGO 基线的热函数地址与当时的主线版本完全相同，可直接互比。原理见 [内联的代价模型](../fundamentals.md)。

## 可选方案与数据

| 方案 | 解析 synthetic10k（ABBA） | load-real synthetic10k |
|---|---|---|
| 无 PGO | cycles 19.73 / 19.63M | cycles 40.46 / 40.25M |
| PGO | cycles 18.99 / 19.42M（约 −2%）；指令 65.3M → 51.8M（−20.7%）；误预测 −22%；op 队列空 −30%；`.text` 5.81 → 4.50 MB（−23%）；转发停顿 1.25M → 2.17 / 2.27M（**+76%**） | cycles 39.95 / 40.28M（约 −0.6%）；指令 −17%；转发停顿 +35% |

load 第一轮 sibling 12%，作废；用的是第二轮（sibling 2%）。旧的 6 事件采集受 NMI watchdog 占用一个计数器影响，存在 multiplex
（running 约 83%），计数是缩放值，不是精确值。
证据：[解析计数](../../../scripts/perf/parser-pipeline/experiments/defer-pgo/data/profile-guided-upper-bound/stat-parse.txt)、
[load 第二轮](../../../scripts/perf/parser-pipeline/experiments/defer-pgo/data/profile-guided-upper-bound/stat-load2.txt)、
[构建参数](../../../scripts/perf/parser-pipeline/experiments/defer-pgo/data/profile-guided-upper-bound/rustflags.txt)、
[打包计数](../../../scripts/perf/parser-pipeline/experiments/defer-pgo/data/counter-runs.tsv)。

## 决定与理由

不引入。PGO 证明指令一维还有约 20% 空间，但被转发停顿抵消，净收益只有 −0.6~2%，不值得给构建流程加训练步骤。
PGO 版的停顿热点几乎全部内联进 `Context::parse`，仍是 `ArgString` 或含它的值经栈临时搬运（7 B 尾部拆成相距 3 B 的两次 4 B 写后跨写读取）。
停顿随内联决策漂移，说明根因在数据流（值经临时搬运），不在某个搬运点；这条判断推动了后续的
[交接原地化](adopt-in-place-handoffs.md) 与 [词直接写入待定栈](adopt-direct-word-sink.md)（实测 + 推断）。

## 后果

- 收益：得到“指令一维约 20% 空间”的上限证据。
- 代价：无产品改动。PGO 实验是在交接原地化之前做的，现状下的上限未知。

## 什么情况下值得重新考虑

- 原定条件：词直接写入待定栈落地后再测一次 PGO 上限（截至 2026-10-08 未做）。若转发停顿不再随 PGO 的内联决策大幅上升，净收益可能变大。
- 项目愿意在发布构建里维护训练步骤与 profile 文件，且训练集能代表真实负载（不能用测量集当训练集）。
