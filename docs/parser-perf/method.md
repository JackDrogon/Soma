# 方法：思维框架与测量

本篇解释为什么这样判断、为什么这样测。通用的复现命令、回归门禁和新增 benchmark 的步骤在
[维护须知与操作指南](maintenance.md)，这里不重复。用到的原理在[基础理论](fundamentals.md)。

## 思维框架

### 约束先行

每个候选先对照[业务模型的约束清单](workload-model.md)：nightly 可用；parser 层面兼容而非字节级；允许全局与
`thread_local` 内存池；不假设 glibc malloc；`unsafe_code = "deny"`；仓库不设 `target-cpu`、不做运行时分派。
两次约束变化影响了判断：栈安全主题曾记“池被禁止”，之后用户明确允许（更正见业务模型）；递归下降主题曾以
“改变语法错误与赋值时机”为由不做边解析边构建，后来经 Oracle 复核设计出保语义的做法并实测，最终因性能撤回
（[边解析边构建](decisions/withdraw-streaming-build.md)）。

### 分层

流水线拆成 lexer、grammar、build、print、copy、drop 六段，每段有自己的 benchmark 组，主判据是覆盖解析加构建的
`load-real`。改动先按它影响的层次分类：

| 层次 | 问题 | 典型手段 | 例子 |
| --- | --- | --- | --- |
| 算法 | 做了多少次工作 | 换数据结构、摊销、去掉一次遍历 | 命令查找哈希、位图分类、菜单参数游标 |
| 表示 | 每次工作搬多少字节 | 改布局、niche、arena | 扁平解析树、自有小字节串 |
| 交接 | 层与层之间怎么传值 | 原地写、借槽、去掉中间 `Option` | 直接持值、词直接写入待定栈 |
| 编译与布局 | 编译器怎么排代码 | 内联边界、`#[cold]`、单态化、PGO | `peek` 内联快路径、File 冷入口 |

用户的方法要求是：“记住你优化的时候使用perf等观测具体的开销，算法层面上多思考，甚至我允许你使用intel发明的top-down分析
观测卡点……不行的不要立刻放弃，而是思考到底不行的原因，哪些地方有差异，反向是不是又可以带来一些提升”。
因此每次失败都先找差在哪，再试反方向：二分查找失败 → 哈希；逐次 SIMD 扫描失败 → 整块位图；预留 LIFO 栈失败 →
预留 arena；普通词特例失败 → 降低所有 token 的单位开销（词直接写入待定栈）。

### 证据强度

| 要回答的问题 | 用的证据 | 标注 |
| --- | --- | --- |
| 两份代码是否相同 | 二进制 SHA、反汇编、源码比对 | 实测（代码比对） |
| 做了多少工作 | 指令数、分配调用次数 | 实测（计数） |
| 是否更快 | 同会话交错的配对计时 | 实测（配对计时） |
| 为什么 | 事件计数、精确采样（IBS）、受控实验 | 实测（采样归因 / 计数） |
| 机制猜测、上限估算 | 读代码、第一性原理 | 推断 / 假设 |

两类证据对不上时，当作待解释的现象。例子：flag 掩码让指令 −2.58%，cycles 却 +0.98% 且区间跨 0，而 Criterion 的 load
区间整体低于 0；计数窗口包含 setup 与析构，Criterion 计时不包含，所以以无插桩的 Criterion 为准，计数只解释机制。

### 采纳与否决标准

2026-10-06 起事先登记，之后的候选一律照此（工作记录摘要，Oracle 复核后制定）：

| 判定 | 条件 |
| --- | --- |
| 保留 | 两档 `load-real` 均值都为负，且至少一档的 95% 区间整体低于 0；其它实测的阶段组区间上界不超过 +2% |
| 预期挪成本的候选 | 允许 build 变慢，但 `load-real` 均值至少 −5%、区间上界低于 −2.5%（区间词原型适用） |
| 不确定 | 区间跨 0 且均值在目标内；不算失败也不算通过；不追加轮次挑结果 |
| 撤回 | 不满足保留条件；先归因再撤回，用户原话：“你别急着撤回啊，你应该对比分析为啥没有提升啊，哪里消耗变多了，哪里变少了啊” |
| 只剔除外部原因 | sibling 超阈值、计数被缩放、数据缺失；不因结果不利剔除 |

## 测量方法

### 环境

| 项 | 值 | 来源 |
| --- | --- | --- |
| CPU | AMD EPYC 7R13（Zen 3），计时绑 CPU 7，记录 SMT sibling CPU 55 的忙碌 tick | [环境记录](../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/direct-word-sink/environment.txt) |
| 系统 | Linux x86_64，governor `schedutil` | 同上；[分配削减测量身份](../../scripts/perf/parser-pipeline/command-tree-allocation-cuts/data/measurement.md) |
| 工具链 | 仓库 `rust-toolchain.toml` 的 nightly（`nightly-2026-09-24`）；bench profile `opt-level=3`、thin LTO、`codegen-units=1` | 同上；[`benches/README.md`](../../benches/README.md) |
| 实际 codegen | 本机全局 Cargo 配置带 `-C target-cpu=native -Cforce-frame-pointers=yes`，所以是 Zen 3 AVX2 并保留帧指针 | 实测（2026-10-06 发现，工作记录摘要） |
| 计时框架 | Criterion 0.8.2；benchmark 线程 32 MiB 栈，只是测量适配 | [`benches/README.md`](../../benches/README.md) |
| 被测对象 | 冻结的 bench 二进制副本，记录 SHA-256；计时锁保证同一时刻只有一个计时作业 | [计时块脚本](../../scripts/perf/parser-pipeline/common/blocks.sh)、[对照脚本](../../scripts/perf/parser-pipeline/common/compare.sh) |

### benchmark 定义

组与计时边界以 [`benches/README.md`](../../benches/README.md) 为准，负载与权重见[业务模型](workload-model.md)。
要点是每组只测一个阶段：`load-real` 含 lexer、grammar、build，不含返回树析构；`build-real` 只测 raw AST 到 `CmdList`；
`lex-grammar-ast` 只测纯解析，返回 AST 的析构不计时。递归下降主题的早期手写计时边界不同，见下方踩坑。

### 协议的演变

| 阶段 | 做法 | 为什么换 | 证据 |
| --- | --- | --- | --- |
| 手写 `Instant` | 递归下降主题的首次度量，只留中位数 | 计时边界混杂，无法复现；用户指出“你应该用bench啊” | [手写计时](../../scripts/perf/parser-pipeline/recursive-descent-rewrite/data/hand-timed.txt) |
| Criterion 顺序运行 | 迁入 `benches/`，两侧各 30 samples、各自 95% 区间 | 两侧不在同一时段，区间不是比值区间 | [递归下降 Criterion 表](../../scripts/perf/parser-pipeline/recursive-descent-rewrite/data/criterion.csv) |
| 同会话交错 compare | 冻结两个二进制，在同一会话交替跑同一 filter | 慢漂移抵消；但一次对照只有一块 | 例如[扁平树检查点](../../scripts/perf/parser-pipeline/overall/data/flat-tree-checkpoint/compare-real/point-estimates.tsv) |
| ABBA 计数块 + “两个 B 都赢” | `perf stat` 按 A、B、B、A 顺序，看指令与 cycles | 极值规则在 1% 到 3% 的效应上几乎不会判定 | 各主题打包计数表 |
| ABBA/BAAB 交替成块，块间区间 | 每块 `r = (ln B1 + ln B2 − ln A1 − ln A2) / 2`，块间方差给 95% t 区间；Criterion 轮交替先后 | Oracle 复核建议；A/A 标定后按噪声定样本量 | [A/A 计数块](../../scripts/perf/parser-pipeline/method/data/counterbalanced-calibration/parse)、[A/A Criterion 轮](../../scripts/perf/parser-pipeline/method/data/counterbalanced-calibration/crit/rounds.tsv) |
| 压缩为 12 轮短参数 `load-real` | `--sample-size 10 --warm-up-time 0.5 --measurement-time 1`，一轮约 7.6 s，12 轮约 1.5 分钟 | 旧主判据 8 轮约 6.5 分钟；用户要求快速迭代 | [短协议 A/A](../../scripts/perf/parser-pipeline/method/data/short-protocol-calibration/load/rounds.tsv) |

决定与重新考虑的条件见[测量协议](decisions/measurement-protocol.md)。

### A/A 噪声

| 配置 | 结果 | 证据 |
| --- | --- | --- |
| 计数块，纯解析 synthetic10k，10 块 | cycles 块间标准差 0.42%，95% 区间 [−0.43%, +0.18%]，0 块剔除 | [A/A 计数块](../../scripts/perf/parser-pipeline/method/data/counterbalanced-calibration/parse)，打包在 [方法计数表](../../scripts/perf/parser-pipeline/method/data/counter-runs.tsv) |
| 长参数 Criterion，8 轮 | `load-real` default 0.30%、synthetic 0.74% | [A/A Criterion 轮](../../scripts/perf/parser-pipeline/method/data/counterbalanced-calibration/crit/rounds.tsv) |
| 短参数 Criterion，12 轮 | default 均值 −0.06%、标准差 0.59%、区间 [−0.44%, +0.31%]；synthetic +0.15%、0.50%、[−0.17%, +0.46%] | [短协议 A/A](../../scripts/perf/parser-pipeline/method/data/short-protocol-calibration/load/rounds.tsv) |
| 阳性对照：flag 掩码，短协议 | load −1.08% [−1.57%, −0.59%] / −0.59% [−1.17%, −0.01%]，与长协议 8 轮的 −1.01% / −0.60% 方向一致 | [短协议阳性对照](../../scripts/perf/parser-pipeline/build-flag-mask-and-menu-cursor/data/flag-mask-and-quiet-print/short-analysis.txt) |

计数块下 load 的 A/A 更差：8 块中 3 块 sibling 75‰ 到 92‰（别的会话负载），其余 5 块 cycles 标准差 1.44%（工作记录摘要）。
load 每次迭代更长、带分配，对突发干扰更敏感，所以 load 的主判据用 Criterion，不用计数块。

### 并行配对模式的失败

试过把 A、B 同时跑在不同 CCX（CPU 7 与 39），每轮交换核位，一轮只要约 4 s。A/A 12 块的块间标准差 5% 到 10%；只留
sibling ≤50‰ 的块也有约 0.74% / 1.57%，比串行差两倍以上（工作记录摘要；[并行配对 A/A 数据](../../scripts/perf/parser-pipeline/method/data/parallel-pair-calibration/load/rounds.tsv)，
用归档脚本复算时以表的实际筛选口径为准，不混用全部块与筛选块的数字）。两个核各自受不同的干扰，交换核位抵消不了；
synthetic 每轮只有约 55 次迭代，低分位数也救不了。模式已从脚本删除，数据保留。

### Zen 3 近似 top-down 与采样

口径见[基础理论](fundamentals.md)的“Zen 3 的近似 top-down 与 op cache”。脚本是
[近似 top-down](../../scripts/perf/parser-pipeline/common/topdown.py)，分 4 组、每组 ≤5 个硬件事件，避免 `nmi_watchdog`
占计数器导致复用。热点归因用 `cycles:u` 采样加 IBS 行级（[行级 profile](../../scripts/perf/parser-pipeline/common/line-profile.py)）；
Zen 3 没有 LBR，找调用方用 BRS（[BRS 调用方统计](../../scripts/perf/parser-pipeline/common/brs-callers.py)），只能固定周期。
BRS、IBS、指令集级别的完整用法与限制在 [`docs/perf.md`](../perf.md) 的 AMD EPYC 一节。分配调用次数用 `LD_PRELOAD`
计数器（[分配计数脚本](../../scripts/perf/parser-pipeline/common/alloc.sh)），只数调用，不是计时也不是峰值字节。

### 测量踩坑

| 坑 | 现象 | 影响 | 防线 |
| --- | --- | --- | --- |
| 计时边界混杂 | 递归下降的手写计时里，`parse_config` 含构建与返回列表释放，“仅语法”含 AST 析构；`{ }` ×2499 的 0.984 倍其实是构建的递归 | 早期“持平”结论不能代表解析器 | 改用 Criterion 并写清每组计时边界（[手写计时](../../scripts/perf/parser-pipeline/recursive-descent-rewrite/data/hand-timed.txt)） |
| 标签误写 | 手写计时表标“319 x CmdList::parse”，实际结果 308/308 | 更正为 308 | 标签从预检输出取，不手写 |
| 全局 `target-cpu=native` | 一直以为 bench 是基线 SSE2，实际是 Zen 3 AVX2 并带帧指针 | 所有数字只代表 native codegen；`docs/perf.md` 已更正 | 记录实际生效的 `RUSTFLAGS` 与全局 Cargo 配置 |
| sha256 抢锁 | 每块对约 1 GiB 二进制算两次 sha256，抢锁时这几秒让块超时，区间词原型首组 8 轮中 7 轮作废 | 浪费一组测量 | sha256 每个输出目录只算一次；调用方整块持锁 |
| 等锁空档被插队 | “等锁释放”到“抢锁”之间被别的作业插入，一路实验有 7 次作业没开始 | 作业静默缺失 | 调用方整块持锁（`BENCH_LOCK_HELD`） |
| 并发实现者共用工作树 | 两个实现者在同一工作树并发构建，冻结的二进制互相包含对方的半成品 | 布局类数据被污染，只有指令数结论成立 | 并行实验各自在 pin tree 构建，或串行 |
| 并发计时 | 两个计时作业同时跑 | 结果作废，只作反面材料（[作废的并发计时](../../scripts/perf/parser-pipeline/method/data/concurrent-timing-invalid)） | 计时锁 |
| 计数器复用 | `nmi_watchdog` 占一个计数器，6 事件 `perf stat` running 约 83% | 旧 6 事件数据是缩放估计，效应量大的结论不变 | 每组 ≤5 个硬件事件；running < 100% 时报警 |
| 别的会话占用 sibling | 一次 load ABBA 中 CPU 55 忙 79‰，两次基线相差 10.5% | 该组无效，重跑 | 记录 sibling 忙碌，按事先阈值 50‰ 剔除 |
| 计数窗口含 setup 与析构 | `perf stat` 的窗口是整个 profile 循环，probe 只改分母 | 把成本从解析挪到构建的候选会被误判 | 主判据用无插桩的 Criterion |
| 门禁原始报告被清理 | 历史 `verify-*` 目录在 2026-10-07 清理 | 相关通过与失败只能写“工作记录摘要，原始报告已删除” | 门禁结论随主题证据归档 |
