# 命令解析性能工作（2026-10-05 至 2026-10-08）

本目录整理 Soma 命令解析器三个主题的性能工作：手写递归下降重写、深嵌套命令树的栈安全与分配削减、
命令解析流水线（lexer → grammar → build → print / copy / drop）的整体性能。
用户的要求是“按照perf的skill组织和将这段时间的优化写入吧”。证据归档在
[parser 流水线证据归档](../../scripts/perf/parser-pipeline/README.md)，本目录只放文档。

所有数字都在 Linux x86_64、AMD EPYC 7R13（Zen 3）、单一 nightly 工具链、glibc 分配器上测得，
适用边界见[适用范围与未覆盖](scope.md)。强度标注：实测（代码比对 / 计数 / 配对计时 / 采样归因）、推断、假设。

## 一页结论

| 主题 | 结论 | 强度 | 详见 |
| --- | --- | --- | --- |
| 手写递归下降替代表驱动解析 | 纯解析（Criterion，同次运行两侧各 30 samples）synthetic10k 31.63 → 16.44 ms（约 1.92×），default-bindings308 1.111 → 0.705 ms（约 1.58×），blocks2499 约 2.45×，long-args9996 约 2.71×；差分 475,320 次比对 0 不一致 | 实测（顺序计时，非随机配对，无比值区间） | [手写递归下降](topics/recursive-descent-rewrite.md) |
| 深嵌套命令树栈安全 | 2 MiB 栈下 14 项深树用例由 3 通过 / 11 溢栈变为 14/14 通过；2499 层 build 785.7 ms → 1.03 ms，plain print 22.15 ms → 183 µs；copy 360 → 396 µs，是接受的常数回退 | 实测 | [显式栈遍历](topics/explicit-stack-traversal.md) |
| 日志关闭检查不加锁 | 关闭时的检查从互斥锁改为原子标志读取；没有独立计时 | 实测（代码比对）；收益未单独测 | [日志关闭检查](topics/disabled-log-check.md) |
| 命令树分配削减 | 2499 层 drop 318 → 212 µs（约 −33%）；copy 中心估计 +5.18%，不是统计等价 | 实测（对原递归版重放，组合效应） | [命令树分配削减](topics/command-tree-allocation-cuts.md) |
| 流水线到扁平解析树检查点 | load（解析 + 构建）default 1.224 → 0.599 ms（约 2.04×），synthetic 33.14 → 16.35 ms（约 2.03×）；每命令 malloc 约 12.5 → 1.22 | 实测（同会话交错） | 见下方“流水线各阶段” |
| 流水线到最新主树（词直接写入待定栈） | synthetic load 约 4.0×，default 约 3.8×（相对流水线起点） | **推断**：各阶段同会话比值的连乘，没有同会话端到端对照 | 见下方“流水线各阶段” |

扁平解析树检查点的对照表是 [`compare-real` point 表](../../scripts/perf/parser-pipeline/overall/data/flat-tree-checkpoint/compare-real/point-estimates.tsv)，
分配计数见 [扁平树检查点的分配计数](../../scripts/perf/parser-pipeline/overall/data/flat-tree-checkpoint/alloc-per-command.txt)。
更正：工作记录曾把这张表称为“最终结果”，它只覆盖到扁平解析树阶段，之后还有十余项改动落地。

### 流水线各阶段（load-real，同会话比值）

每行是一次同会话对照，基线是前一状态；会话之间绝对值有漂移，所以只能连乘比值，结果标推断。

| 阶段 | synthetic10k | default-bindings308 | 证据 | 主题 |
| --- | --- | --- | --- | --- |
| 起点 → 扁平解析树检查点 | ×0.493 | ×0.489 | [检查点 point 表](../../scripts/perf/parser-pipeline/overall/data/flat-tree-checkpoint/compare-real/point-estimates.tsv) | [扁平解析树](topics/flat-parse-tree-arena.md) 等六篇 |
| 位图分类与相邻交接 | ×0.798 | ×0.814 | [位图合测 point 表](../../scripts/perf/parser-pipeline/lexer-bulk-copy-and-bitmap/data/bitmap-and-handoffs/cmp2/point-estimates.tsv) | [lexer 位图](topics/lexer-bulk-copy-and-bitmap.md) |
| 解析参数直接持值与 builder 槽原地写 | ×0.845 | ×0.861 | [直接持值 point 表](../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/direct-values-and-builder-slots/cmp1/point-estimates.tsv) | [交接处转发停顿](topics/store-forwarding-handoffs.md) |
| 自有小字节串 | ×0.946 | ×0.941 | [小字节串 point 表](../../scripts/perf/parser-pipeline/argument-value-representation/data/niche-small-byte-string/cmp1/point-estimates.tsv) | [参数值表示](topics/argument-value-representation.md) |
| 打印帧原地推进 | 持平（load 不经打印） | 持平 | [打印检查点](../../scripts/perf/parser-pipeline/overall/data/print-checkpoint/cmp-print/point-estimates.tsv) | [打印转义与帧](topics/print-escape-and-frames.md) |
| 输入源单态化、`peek` 内联、借槽取词、命令原地构造、菜单游标 | ×0.828 | ×0.851 | [合并检查点 point 表](../../scripts/perf/parser-pipeline/overall/data/source-and-build-checkpoint/cmp-a/point-estimates.tsv) | [输入源单态化](topics/source-monomorphization.md)、[交接处转发停顿](topics/store-forwarding-handoffs.md)、[构建侧算法](topics/build-flag-mask-and-menu-cursor.md) |
| flag 掩码与分组打印早退 | ×0.994 | ×0.990 | [flag 掩码计时表](../../scripts/perf/parser-pipeline/build-flag-mask-and-menu-cursor/data/flag-mask-and-quiet-print/crit-table.txt) | [构建侧算法](topics/build-flag-mask-and-menu-cursor.md) |
| 词直接写入待定栈（主树） | ×0.9615 | ×0.9634 | [主树 12 轮汇总](../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/direct-word-sink/crit-main-summary.txt) | [交接处转发停顿](topics/store-forwarding-handoffs.md) |
| 连乘 | ×0.249（约 4.0×，约 8.3 ms） | ×0.262（约 3.8×） | 推断 | |

合并检查点那一行的 synthetic 实测 10.50 → 8.70 ms，乘上之后两步得到约 8.3 ms，与连乘结果一致（推断）。
流水线起点已经包含递归下降和栈安全两个主题的成果，所以三个主题的收益不能再相乘；递归下降的计时边界也不同
（只测纯解析）。离第一性原理下限还有多远见[上限与算法改进](limits-and-algorithms.md)。

## 按读者分的入口

| 读者 | 想知道 | 入口顺序 |
| --- | --- | --- |
| 使用者 | 快了多少、对我的负载是否有效、有什么限制 | 本页 → [业务模型](workload-model.md) → [适用范围](scope.md) → [维护须知](maintenance.md) 的构建参数部分 |
| 维护者 | 哪些写法不能动、为什么、改完怎么验证 | [维护须知](maintenance.md) → [决策记录](#文档地图) → [基础理论](fundamentals.md) → [正确性问题](correctness.md) |
| 研究者 | 为什么这样做、离上限多远、哪些没做、下一步 | [业务模型](workload-model.md) → [基础理论](fundamentals.md) → [方法](method.md) → [上限与算法改进](limits-and-algorithms.md) → 各主题 → [假设登记](hypotheses.md) → [弯路复盘](retrospective.md) → [路线图](roadmap.md) |

## 落地改动清单

| 提交 | 日期 | 内容 |
| --- | --- | --- |
| `ba92a5b0fa2bafd11aadf451f85040e2cee55b9f` | 2026-10-06 21:40 +0800 | 递归下降解析器、显式栈遍历、分配削减，以及流水线到“flag 掩码与分组打印早退”为止的全部保留改动；`benches/` 的 parser 基准 |
| `9cbc40c` | 2026-10-06 21:42 +0800 | 日志关闭检查改原子标志 |
| `0d0bd4e` | 2026-10-06 21:44 +0800 | `docs/perf.md` 的 AMD EPYC 一节（BRS、IBS、指令集级别） |
| `6cf4b83` | 2026-10-08 00:39 +0800 | 词直接写入待定栈（`crates/soma-command/src/arg_string.rs`、`crates/soma-command/src/arguments.rs`、`crates/soma-command/src/parser/{grammar,lexer,tree}.rs`） |

各次 `just verify --full` 通过的结论只剩工作记录摘要，原始报告已删除。

## 版本时间线

日期为工作记录日期；版本标签与证据目录见[术语表](glossary.md)。

| 日期 | 版本 | 内容 |
| --- | --- | --- |
| 2026-10-05 | 递归下降解析器 | 替换 bison 表驱动 LALR，显式帧栈，差分 0 不一致 |
| 2026-10-05 | 栈安全版本 | 构建、打印、复制、析构改显式栈；日志关闭检查改原子标志 |
| 2026-10-05 | 分配削减版本 | 模板替换跳过、文件名共享、`Args` 内嵌、列表缓冲接管 |
| 2026-10-05 | 流水线起点 | 新增真实负载基准组，冻结基线 |
| 2026-10-05 | 命令查找哈希、转义直写 | 二分查找被否决，改预计算哈希 |
| 2026-10-05 | 共享字节串、`SmallVec` 内联、原地构建帧、整段拷贝、扁平解析树 | 流水线前半，结束于扁平解析树检查点 |
| 2026-10-06 | 位图分类版本 | 64 字节块位图、`peek` 不再搬出搬回、arena 按输入长度预留 |
| 2026-10-06 | 直接持值版本、自有小字节串版本 | 交接处原地写；niche 打包小字节串 |
| 2026-10-06 | 打印帧原地推进版本 | 打印帧与转义分类表 |
| 2026-10-06 | 输入源单态化合并版本 | 输入源单态化、`peek` 内联、借槽取词、命令原地构造、菜单游标 |
| 2026-10-06 | flag 掩码版本 | flag 编译期掩码、分组打印早退；测量协议压缩为 12 轮短参数；随后与前面各主题整批提交 |
| 2026-10-06 | 区间词、边解析边构建原型 | 均撤回 |
| 2026-10-06 至 08 | 词直接写入待定栈 | 主树 load −3.66% / −3.85%；提交 `6cf4b83` |

时间线的日期为本地时间（+0800）：各实验的开始时刻取自对应实现者会话的开始时间，提交取自 `git log`。

## 文档地图

| 部分 | 文档 |
| --- | --- |
| 问题与背景 | [业务模型](workload-model.md)；[基础理论](fundamentals.md) |
| 方法 | [方法：思维框架与测量](method.md) |
| 现状与上限 | [上限与算法改进](limits-and-algorithms.md) |
| 主题（递归下降与深树） | [手写递归下降](topics/recursive-descent-rewrite.md)；[显式栈遍历](topics/explicit-stack-traversal.md)；[日志关闭检查](topics/disabled-log-check.md)；[命令树分配削减](topics/command-tree-allocation-cuts.md) |
| 主题（流水线） | [扁平解析树与 arena](topics/flat-parse-tree-arena.md)；[参数值表示](topics/argument-value-representation.md)；[lexer 整段拷贝与位图分类](topics/lexer-bulk-copy-and-bitmap.md)；[命令查找哈希](topics/command-lookup-hash.md)；[打印转义直写与帧原地推进](topics/print-escape-and-frames.md)；[遍历原地处理](topics/build-traversal-in-place.md)；[交接处转发停顿](topics/store-forwarding-handoffs.md)；[输入源单态化](topics/source-monomorphization.md)；[构建侧 flag 掩码与菜单游标](topics/build-flag-mask-and-menu-cursor.md) |
| 采纳的决定 | [递归下降](decisions/adopt-recursive-descent.md)；[显式栈遍历](decisions/adopt-explicit-stack-traversal.md)；[原子日志标志](decisions/adopt-atomic-log-flag.md)；[分配削减](decisions/adopt-command-tree-allocation-cuts.md)；[扁平解析树](decisions/adopt-flat-parse-tree.md)；[自有小字节串](decisions/adopt-own-small-byte-string.md)；[lexer 位图](decisions/adopt-lexer-bitmap.md)；[命令查找哈希](decisions/adopt-command-hash-lookup.md)；[打印转义直写](decisions/adopt-print-direct-escape.md)；[遍历原地处理](decisions/adopt-in-place-traversal.md)；[交接处原地写](decisions/adopt-in-place-handoffs.md)；[词直接写入待定栈](decisions/adopt-direct-word-sink.md)；[输入源单态化](decisions/adopt-source-monomorphization.md)；[构建侧算法修正](decisions/adopt-build-algorithm-fixes.md)；[测量协议](decisions/measurement-protocol.md) |
| 否决、撤回、暂缓 | [二分查找命令表](decisions/reject-binary-search-lookup.md)；[逐次 u8x16 扫描](decisions/reject-short-run-simd-scan.md)；[预留 LIFO 栈](decisions/reject-reserving-lifo-stacks.md)；[缩小语法帧](decisions/reject-grammar-frame-shrink.md)；[单字符 token 快路径](decisions/withdraw-single-char-token-fast-path.md)；[普通词批量读取](decisions/withdraw-batch-plain-words.md)；[慢路径 memchr](decisions/withdraw-memchr-slow-word.md)；[复制路径微优化](decisions/withdraw-copy-micro-optimizations.md)；[区间词](decisions/withdraw-arena-range-words.md)；[边解析边构建](decisions/withdraw-streaming-build.md)；[普通语句不压帧](decisions/withdraw-statement-frame-skip.md)；[词直接写 arena](decisions/withdraw-direct-arena-words.md)；[PGO](decisions/defer-pgo.md)；[内存池与输出 arena](decisions/defer-memory-pool-and-output-arena.md) |
| 边界与维护 | [适用范围](scope.md)；[维护须知与操作指南](maintenance.md)；[正确性问题](correctness.md) |
| 回顾与参考 | [假设登记](hypotheses.md)；[弯路复盘](retrospective.md)；[路线图](roadmap.md)；[术语与实验标签](glossary.md) |
