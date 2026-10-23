# 术语与实验标签

版本标签只在本页出现。它们是工作记录、归档文件名、数据列里的历史标签；其它文档用描述性名称指代版本。
证据路径相对 `scripts/perf/parser-pipeline/`。

## 版本与实验标签

| 标签 | 释义 | 证据 |
| --- | --- | --- |
| `p0-before`、`p0` | 流水线起点：已含递归下降与栈安全，新增真实负载组后冻结 | [起点说明](../../scripts/perf/parser-pipeline/overall/data/baseline/README.md) |
| `step1` | 二分查找命令表与转义直写的合测 | [二分与转义 point 表](../../scripts/perf/parser-pipeline/experiments/reject-binary-search-lookup/data/binary-search-and-direct-escape/compare/point-estimates.tsv) |
| `step1b` | 命令查找改哈希，基线是二分版 | [哈希确认 point 表](../../scripts/perf/parser-pipeline/command-lookup-hash/data/hash-confirmation/compare/point-estimates.tsv) |
| `p2a` | 共享字节串（hipstr）表示参数值 | [共享字节串对照](../../scripts/perf/parser-pipeline/argument-value-representation/data/shared-byte-strings/compare/point-estimates.tsv) |
| `p2b` | `Args` 与 `CmdList` 的 `SmallVec` 内联 | [内联小向量对照](../../scripts/perf/parser-pipeline/argument-value-representation/data/inline-small-vectors/compare/point-estimates.tsv) |
| `p2c` | 构建帧原地处理 | [原地构建帧对照](../../scripts/perf/parser-pipeline/build-traversal-in-place/data/in-place-build-frames/compare/point-estimates.tsv) |
| `p3a` | lexer 整段拷贝与构建双栈 | [整段拷贝对照](../../scripts/perf/parser-pipeline/lexer-bulk-copy-and-bitmap/data/bulk-copy-and-split-build-stacks/compare/point-estimates.tsv) |
| `p3b` | 复制原地处理与单语句命令集合 | [原地复制对照](../../scripts/perf/parser-pipeline/build-traversal-in-place/data/in-place-copy-and-command-batch/compare/point-estimates.tsv) |
| `p3c` | 扁平解析树与 arena | [扁平树对照](../../scripts/perf/parser-pipeline/flat-parse-tree-arena/data/flat-arena/compare/point-estimates.tsv) |
| `final` | 扁平解析树检查点的整体对照中，`p3c` 二进制一侧的标签；不是最新状态 | [检查点 point 表](../../scripts/perf/parser-pipeline/overall/data/flat-tree-checkpoint/compare-real/point-estimates.tsv) |
| `initcap` | arena 按输入长度预留（以及被否决的 LIFO 栈预留）实验 | [arena 预留对照](../../scripts/perf/parser-pipeline/flat-parse-tree-arena/data/arena-reservation/compare-arena-reservation-rounds/point-estimates.tsv) |
| `p4` | 位图分类首版（慢 3% 到 11%） | [位图合测目录](../../scripts/perf/parser-pipeline/lexer-bulk-copy-and-bitmap/data/bitmap-and-handoffs/cmp1) |
| `p4b` | 修正后的位图分类 | [位图合测 cmp2](../../scripts/perf/parser-pipeline/lexer-bulk-copy-and-bitmap/data/bitmap-and-handoffs/cmp2/point-estimates.tsv) |
| `p4c` | `p4b` 加 `peek` 不再搬出搬回 | [位图合测 cmp3](../../scripts/perf/parser-pipeline/lexer-bulk-copy-and-bitmap/data/bitmap-and-handoffs/cmp3/point-estimates.tsv) |
| `p5` | 解析参数直接持值、builder 槽原地写 | [直接持值对照](../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/direct-values-and-builder-slots/cmp1/point-estimates.tsv) |
| `p6` | 自有 niche 小字节串 | [小字节串报告](../../scripts/perf/parser-pipeline/argument-value-representation/data/niche-small-byte-string/report.md) |
| `p7` | grammar 侧普通词批量读取与单字符 token 快路径实验 | [grammar 词循环报告](../../scripts/perf/parser-pipeline/experiments/withdraw-batch-plain-words/data/grammar-word-loop/report.md) |
| `p8-words` | lexer 侧普通词批量读取实验 | [lexer 词循环报告](../../scripts/perf/parser-pipeline/experiments/withdraw-batch-plain-words/data/lexer-word-loop/report.md) |
| `p8-print`、`p8` | 打印帧原地推进与转义分类表；`p8` 是合并状态 | [打印报告](../../scripts/perf/parser-pipeline/print-escape-and-frames/data/print-frames-and-classification/report.md)、[打印检查点](../../scripts/perf/parser-pipeline/overall/data/print-checkpoint/cmp-print/point-estimates.tsv) |
| `p9-grammar` | `peek` 内联快路径 | [peek 计数](../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/inline-peek/g1-parse.txt) |
| `p9-build` | 借槽取词、命令原地构造、菜单参数游标 | [借槽报告](../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/borrowed-words-and-command-slots/report.md) |
| `p10-source` | 输入源按类型单态化 | [单态化报告](../../scripts/perf/parser-pipeline/source-monomorphization/data/typed-input-source/report.md) |
| `p9` | 合并状态：输入源单态化、`peek` 内联、构建侧交接与菜单游标 | [合并检查点 point 表](../../scripts/perf/parser-pipeline/overall/data/source-and-build-checkpoint/cmp-a/point-estimates.tsv) |
| `p11-copy` | 复制路径三项微优化实验 | [复制候选报告](../../scripts/perf/parser-pipeline/experiments/withdraw-copy-micro-optimizations/data/copy-candidates/report.md) |
| `p12-grammar` | 普通语句不压帧、词直接写 arena、慢路径 memchr 实验 | [grammar 候选报告](../../scripts/perf/parser-pipeline/experiments/withdraw-statement-frame-skip/data/grammar-candidates/report.md) |
| `p13-d2`、`p13` | flag 编译期掩码与分组打印早退；`p13` 是其后的合并状态 | [flag 掩码报告](../../scripts/perf/parser-pipeline/build-flag-mask-and-menu-cursor/data/flag-mask-and-quiet-print/report.md) |
| `p14-a3` | 解析树词改存字节区间的原型 | [区间词分析](../../scripts/perf/parser-pipeline/experiments/withdraw-arena-range-words/data/range-word-prototype/crit-r2-analysis.txt) |
| `p15-a3b` | 区间词的原地物化调整版 | [原地物化分析](../../scripts/perf/parser-pipeline/experiments/withdraw-arena-range-words/data/in-place-materialization/criterion-analysis.txt) |
| `p16-stream` | 边解析边构建原型 | [边解析边构建报告](../../scripts/perf/parser-pipeline/experiments/withdraw-streaming-build/data/streaming-prototype/report.md) |
| `p17-wordsink` | 词直接写入待定栈（pin 版与主树版） | [pin 版报告](../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/direct-word-sink/report.md)、[主树汇总](../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/direct-word-sink/crit-main-summary.txt) |
| `f1-pgo` | PGO 上限测量 | [PGO 数据](../../scripts/perf/parser-pipeline/experiments/defer-pgo/data/profile-guided-upper-bound) |
| `aa-p9` | 同一二进制的 A/A 标定（计数块与长参数 Criterion） | [A/A 计数块](../../scripts/perf/parser-pipeline/method/data/counterbalanced-calibration/parse) |
| `aa-short` | 短参数 12 轮 A/A | [短协议 A/A](../../scripts/perf/parser-pipeline/method/data/short-protocol-calibration/load/rounds.tsv) |
| `aa-pair` | 被否决的并行配对 A/A | [并行配对 A/A](../../scripts/perf/parser-pipeline/method/data/parallel-pair-calibration/load/rounds.tsv) |
| `pipeline-p9`、`pipeline-p13` | 对应合并状态的源码快照（补丁），用来建 pin tree；快照本身未入库，只留身份 | [合并检查点身份](../../scripts/perf/parser-pipeline/overall/data/source-and-build-checkpoint/sha256.txt) |
| `head-0d0bd4e` | 以提交 `0d0bd4e` 为基的空补丁快照；旧快照打补丁失败后，之后的 pin 都从它建；未入库 | 工作记录摘要 |
| `wordsink-main` | 词直接写入待定栈的主树五文件快照 | [主树快照补丁](../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/direct-word-sink/wordsink-main.patch) |
| `diff-*` | 各版本的差分结果目录（8 seed × 59,415 次） | [差分摘要](../../scripts/perf/parser-pipeline/overall/data/differential) |

## 术语

| 术语 | 释义 |
| --- | --- |
| 流水线 | lexer → grammar → build（raw AST → `CmdList`）→ print / copy / drop |
| raw AST、解析树 | grammar 的输出，build 的输入；扁平解析树之后存放在 arena 里 |
| `CmdList` | 构建结果，块由 `Rc<CmdList>` 共享 |
| 待定栈 | grammar 存放当前命令尚未归档的词的栈（`pending_words`） |
| pin tree | 从快照建出的隔离源码树，用来在不动主工作区的情况下构建候选 |
| 冻结二进制 | 复制出来、记录 SHA-256 的 bench 可执行文件；测量只调用它 |
| ABBA / BAAB 块 | 一块内按基线、候选、候选、基线（或反过来）顺序各跑一次，块内求对数比；原理见[基础理论](fundamentals.md)的配对计时与噪声 |
| A/A | 同一二进制对自己，量测量噪声 |
| sibling | 计时核 CPU 7 的 SMT 兄弟 CPU 55；其忙碌 tick 超过 50‰ 的块按外部原因剔除 |
| STLI | Zen 3 事件 `ls_bad_status2.stli_other`，转发失败；原理见[基础理论](fundamentals.md)的转发停顿 |
| op 队列空 | `de_dis_uop_queue_empty_di0`，前端供给不足的近似；原理见[基础理论](fundamentals.md)的 Zen 3 近似 top-down |
| BRS、IBS | Zen 3 的分支采样与指令采样；用法见 [`docs/perf.md`](../perf.md) 的 AMD EPYC 一节 |
| niche | 类型中不可能取到的值，可存放枚举标签；见[基础理论](fundamentals.md) |
| arena | 一次分配、按序放置、整体释放的存储；见[基础理论](fundamentals.md) |
| 显式栈 | 用堆上的工作栈代替递归调用；见[基础理论](fundamentals.md) |
| 位图分类 | 64 字节块一次 SIMD 比较得到位图，查询只剩移位；见[基础理论](fundamentals.md) |
| 晋级线 | 事先登记的保留门槛，见[方法](method.md) |
| 差分 | 随机语料上当前实现与冻结旧实现逐项比对；工具见[差分说明](../../scripts/perf/parser-pipeline/common/parser-diff.md) |
