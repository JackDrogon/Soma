# 上限与算法改进

本篇回答两件事：各负载离上限还有多远，以及考虑过哪些结构性变换（含没做的）。已经落地的变换只写结论并链接主题；
撤回和否决的写到决策页。思路是：接近某个界、删指令不再变快时，先算新界，再做隔离原型，最后才集成。

## 成本模型

### 第一性原理下限

在位图分类版本（流水线第二批改动之后）时，工作记录按每阶段必须做的工作估了下限（工作记录摘要，未核实，归档里没有
独立推导）：

| 阶段 | 必须做的工作 | 估计下限 |
| --- | --- | --- |
| lexer | 每个输入字节至少看一次，分类可以 SIMD 摊销 | 约 1 cycle / 字节 |
| grammar | 每个 token 一次分派、一次压栈或规约 | 每 token 20 到 50 cycles |
| build | 每条命令一次查找、参数分类、写入结果树、一次 `Rc` 分配（块） | 每命令约 300 cycles |
| 合计（synthetic10k，945,590 B、26,632 条命令） | | 约 4.5 ms |

### 各负载的界与当前位置

墙钟换算周期用同一窗口的 cycles 与时间之比（约 3.4 GHz，推断）。指令吞吐界按 Zen 3 每周期 6 个宏操作、用指令数近似，
属于粗估。

| 负载 | 状态 | 实测 | 每命令 cycles / 指令 | 吞吐界（粗估） | 距第一性原理下限 | 来源 |
| --- | --- | --- | --- | --- | --- | --- |
| `load-real/synthetic10k` | 流水线起点 | 33.14 ms | 约 4,200 cycles（推断） | 未测指令 | 约 7.4× | [检查点 point 表](../../scripts/perf/parser-pipeline/overall/data/flat-tree-checkpoint/compare-real/point-estimates.tsv) |
| 同上 | 位图分类版本 | 12.6 ms，约 45 cycles / 字节，纯解析约 23 cycles / 字节，build 约 840 cycles / 命令 | 约 1,600 / 4,700 | 约 780 cycles | 约 2.8× | 工作记录摘要；load 点估计见[位图合测](../../scripts/perf/parser-pipeline/lexer-bulk-copy-and-bitmap/data/bitmap-and-handoffs/cmp2/point-estimates.tsv) |
| 同上 | 输入源单态化合并版本 | 8.70 ms；计数窗口每次迭代 33.48M cycles、109.25M 指令（含 setup 与析构） | 约 1,260 / 4,100，IPC 约 3.3 | 约 680 cycles | 约 1.9× | [合并检查点 point 表](../../scripts/perf/parser-pipeline/overall/data/source-and-build-checkpoint/cmp-a/point-estimates.tsv)、[load ABBA](../../scripts/perf/parser-pipeline/overall/data/source-and-build-checkpoint/abba-load-syn-r2.txt) |
| 同上 | 最新主树（词直接写入待定栈） | 约 8.3 ms | 约 1,200（推断） | 未测 | 约 1.8×（推断） | 连乘见[一页结论](README.md) |

含义（推断）：IPC 已经约 3.3，离 6 宽派发的吞吐界不到 2 倍；后端里转发停顿和前端的 op 队列空占了大部分剩余槽位。
继续删指令的局部改动，收益越来越小（flag 掩码指令 −2.58%，cycles 区间跨 0）。剩下的空间要靠减少搬运（交接层）
和减少每 token 的固定开销，或者改结构。

深链负载（2499 层）只做护栏：栈安全之后 build、print、drop 都与深度线性相关，copy 有约 +10% 的常数回退，没有
单独算界。

### 瓶颈转移链

每消除一个瓶颈，下一个就显现。按时间顺序：

| 阶段 | 当时的主瓶颈 | 证据 | 处理 |
| --- | --- | --- | --- |
| 流水线起点 | 分配：load 每命令 malloc 约 12.5 + realloc 约 2.1 | [起点分配计数](../../scripts/perf/parser-pipeline/overall/data/baseline/alloc-per-command.txt) | [参数值表示](topics/argument-value-representation.md)、[扁平解析树](topics/flat-parse-tree-arena.md) |
| 同时 | 比较次数：`memcmp` 9.9% + `cmd_find` 3.8% | [起点 load profile](../../scripts/perf/parser-pipeline/overall/data/baseline/perf/load-flat.txt) | [命令查找哈希](topics/command-lookup-hash.md) |
| 同时 | 打印：约 52% 在逐词转义 | [起点 print profile](../../scripts/perf/parser-pipeline/overall/data/baseline/perf/print-flat.txt) | [打印转义与帧](topics/print-escape-and-frames.md) |
| 扁平解析树之后 | 逐字节分类：lexer 的逐字节分支 | [位图合测](../../scripts/perf/parser-pipeline/lexer-bulk-copy-and-bitmap/data/bitmap-and-handoffs/cmp2/point-estimates.tsv) | [lexer 位图](topics/lexer-bulk-copy-and-bitmap.md) |
| 位图之后 | 搬运与转发停顿：`Token` 与解析参数的 32 B 搬运约占解析 15% | [交接主题证据](../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/direct-values-and-builder-slots/topdown-load/topdown.txt) | [交接处转发停顿](topics/store-forwarding-handoffs.md) |
| 交接改动之后 | 前端与布局：`peek` 序言尾声、输入源分派、op 队列空，结果对内联敏感 | [输入源单态化报告](../../scripts/perf/parser-pipeline/source-monomorphization/data/typed-input-source/report.md) | [输入源单态化](topics/source-monomorphization.md)；冷热分离未做，见[路线图](roadmap.md) |

## 考虑过的结构性变换

| 变换 | 改变哪个界 | 预计 | 原型结果 | 适用条件 | 状态 |
| --- | --- | --- | --- | --- | --- |
| 扁平解析树 + arena | 分配次数与触达内存 | 去掉逐节点分配 | load −12% 到 −14%，每命令 malloc 2.89 → 1.22 | 解析树生命周期限于一次解析 | 落地：[扁平解析树](topics/flat-parse-tree-arena.md) |
| 64 字节块位图分类 | lexer 每字节成本 | 每字节分类一次 | 与相邻交接合测解析 −27% / −23% | 字节段短、特殊字节稀疏都成立；需要查询内联 | 落地：[lexer 位图](topics/lexer-bulk-copy-and-bitmap.md) |
| 边解析边构建 | 去掉中间树写入读回与第二次遍历 | 中转本身只占 load 约 6% 到 8%，上限不足 −10% | 差分 0 不一致，load +21.63% / +25.25%；共用语法帧 64 → 104 B，主循环失去内联 | 只在帧宽与内联不变时才可能净赚 | 撤回：[边解析边构建](decisions/withdraw-streaming-build.md) |
| 解析树词改存字节区间 | lexer 构造与 32 B 搬运 | Oracle 预计纯解析 −12% 到 −22%、build +5% 到 +15%、load −3% 到 −8% | 原型 load −1.20% / −1.36%（解析 −13.36% / −11.10%，build +9.44% / +14.12%），未达 −5% 晋级线；原地物化调整版 +3.64% / +1.67%，区间跨 0 | 只有 build 不多付搬运、长词只拷一次才可能净赚 | 撤回：[区间词](decisions/withdraw-arena-range-words.md) |
| 连续普通词批量读取 | 每词固定的 peek / shift 开销 | long-args 大幅下降 | grammar 侧 long-args −23%、synthetic +3.1%；lexer 侧 long-args −38% 到 −44%，真实负载指令不降 | 只有长参数列表受益；默认绑定的连续段平均约 2.13 个 | 撤回：[普通词批量读取](decisions/withdraw-batch-plain-words.md) |
| 词直接写入待定栈 | 每个 token 的交接搬运 | 降低所有 token 的单位开销 | 主树 load −3.66% / −3.85%，`Token` 32 → 1 B | 普遍成立 | 落地：[交接处转发停顿](topics/store-forwarding-handoffs.md) |
| PGO | 分支与布局 | 量上限 | 解析指令 −20.7%、STLI +76%，cycles 约 −2%；load 约 −0.6%；训练集等于测量集，属乐观上限 | 收益被转发停顿抵消；随内联漂移 | 暂缓：[PGO](decisions/defer-pgo.md) |
| 内存池 | 分配器调用 | 剩余分配主要是每块的 `Rc<CmdList>` | 未做 | 安全 Rust 不能池化 `Rc` | 暂缓：[内存池与输出 arena](decisions/defer-memory-pool-and-output-arena.md) |
| 输出树整体 arena | 输出树的分配与析构 | 未估 | 未做 | 需要 `unsafe impl Allocator`，与 `unsafe_code = "deny"` 冲突 | 暂缓：同上 |

上表的数字都来自对应主题或决策页引用的归档文件，这里不重复路径。没做的候选（命令查找单项缓存、缩小每 token 的
lexer 入口栈帧、无块命令直接在 arena 上构建、冷热分离、分配来源复核、位置参数固定开销、变长 memcpy）的排序在
[路线图](roadmap.md)。
