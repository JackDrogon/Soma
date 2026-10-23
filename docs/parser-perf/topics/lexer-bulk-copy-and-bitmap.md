# lexer：自有 scratch、整段拷贝与 64 字节块位图分类

> 一句话结论：lexer 先改成自有 scratch 加按常量表整段拷贝普通字节，纯解析快约 35%；再改成每 64 字节块用 SIMD 分类一次、
> 查询只剩移位与 `tzcnt` 的位图，和同期的 arena 预留、`peek` 原地返回合起来让纯解析再快 23~27%。
> 中间试过的“每次调用从头做 u8x16 比较”被否决，位图首版也比原来慢，修正 masked load 与查询内联后才有收益。两步均已落地。

## 为什么做

- 触发观测：初始纯解析 profile 里 `read_continued_character` 占 17.8%，lexer 逐字节读、逐字节推进 `BString`，
  每个词还要一次堆分配（工作记录，原始采样未入库）。
- 用户的话：“这里的copy还是很严重的，能否利用input buffer作为整体的buffer，后面指记录start end，减少copy，甚至做到zero copy呢”；
  “扫描 lexer/parser的时候能够利用simd来加速吗”。u8x16 版被否决后，用户又说：“SIMD有字符串大块映射成数字的比较方式啊”，
  以及“你别急着撤回啊，你应该对比分析为啥没有提升啊，哪里消耗变多了，哪里变少了啊”。位图方案就是按这个方向做的。
- 负载：所有配置负载；`long-args9996`（全是短普通词）和 `example_tmux.conf` 对 lexer 最敏感。见[业务模型](../workload-model.md)。

## 原理（为什么有效）

- 基础理论：[SIMD 分类摊销](../fundamentals.md)、[内联的代价模型](../fundamentals.md)、[分配次数与触达内存](../fundamentals.md)。
- 整段拷贝：配置里的大多数字节既不是引号也不是转义。没有转义时（`escapes == 0`），按当前引号状态查 256 项常量表，
  找出最长的一段普通字节，一次 `extend_from_slice` 拷进复用的 scratch，或一次跳过。每字节的工作从“一次通用读字符调用”
  变成“一次查表”，每词的堆分配变成复用缓冲。
- 为什么 u8x16 每次比较不行：配置里的普通字节段通常只有几个字节。每次调用都要装载 16 字节、对每个停止字节各比较一次、
  再归约，固定开销比几次查表还大（实测，见数据）。
- 位图分类：把分类的成本摊到整块。每 64 字节只装载一次，对每类停止字节集合各算一个 `u64` 掩码；之后任何位置的
  “到下一个停止字节还有多远”只是 `(mask >> index).trailing_zeros()`。一个块被多个短词和空白段共享，每字节只分类一次。
- 运行前预测：解析指令明显减少，分类本身占比很小。首版实测指令反而增多 7%，预测落空，于是按用户的要求去比哪里多了、哪里少了（见弯路）。
- 适用条件：普通字节段越短、越密，位图相对查表的优势越大；跨块的长词要进入不内联的跨块路径。
  所有测量都在 AMD EPYC 7R13（Zen 3）上进行，bench 继承了本机全局的 `target-cpu=native`，实际是 AVX2 代码；
  仓库自身不设 `target-cpu`，在只有 SSE2 的基线 ISA 上 `u8x64` 会拆成更多指令，收益没有测过（见[适用范围](../scope.md)）。

## 做法（怎么做）

- 代码：[lexer.rs](../../../src/command/parser/lexer.rs)。
  - lexer 持有一个复用的 `scratch: Vec<u8>`，`Word`、`Assignment`、`Format` token 直接携带 `ArgString`。
  - 输入源暴露连续数据块：Buffer 输入截到下一个 `0xff` 边界；File 输入只在没有回推字节、未到 EOF 时暴露 `BufReader` 的现有缓冲。
    回推字节存在时 `plain_position()` 返回 `None`，避免命中缓存块却忽略回推字节。
  - `ByteBlock::classify` 用 `std::simd::u8x64` 一次算出 5 类停止掩码以及 NUL、`=` 掩码。尾块先拷进补零的数组，
    再整块 `from_array`，不用 masked load。
  - `BlockCache::run_length` 是内联的热查询：命中缓存块时一次移位加 `trailing_zeros`；离开缓存块才调用 `#[inline(never)]` 的
    `run_length_across` 分类新块。
  - 输入源后来按类型单态化，lexer 变成 `Lexer<'a, S: CharacterSource>`，见[输入源单态化](source-monomorphization.md)。
    之后的“词直接写入待定栈”（提交 `6cf4b83`）改了 `lexer.rs` 的词写入方式，见[交接处的转发停顿](store-forwarding-handoffs.md)。
- 验证：新增 `file_input::sources_equal`（Buffer 与容量 1/2/3/7/默认的 File 逐 token 比对类型、字节、诊断、行号，先在旧实现上跑绿），
  语料覆盖引号、展开、非法转义、续行、注释、CRLF、内嵌 NUL、22/23/24 字节与数 KB 的词。
  差分 8 seed 共 475,320 次比对 0 不一致（[整段拷贝之后](../../../scripts/perf/parser-pipeline/overall/data/differential/bulk-copy/seed-1/summary.txt)、
  [位图之后](../../../scripts/perf/parser-pipeline/overall/data/differential/bitmap/seed-1/summary.txt)，其余 seed 同目录）。
  全量门禁是工作记录摘要，原始报告已删除。
- 代码比对：位图修正后用 objdump 确认块装载只剩 `vmovdqu` 加 `vpcmpeqb`（工作记录，反汇编未入库）。
- 复现：计时与计数流程见[维护须知](../maintenance.md)。

## 数据

计时为同会话交错的 Criterion point（AMD EPYC 7R13，CPU 7）。

自有 scratch 与整段拷贝。这一次和 build 的“帧拆成两栈”合测
（[point 表](../../../scripts/perf/parser-pipeline/lexer-bulk-copy-and-bitmap/data/bulk-copy-and-split-build-stacks/compare/point-estimates.tsv)）：

| 用例 | 前一版 | 整段拷贝 | 变化 |
|---|---:|---:|---:|
| 纯解析 synthetic10k | 15.09 ms | 9.71 ms | −35.7% |
| 纯解析 default-bindings308 | 545.5 µs | 355.2 µs | −34.9% |
| load synthetic10k / default | 24.29 ms / 902.7 µs | 18.58 ms / 699.4 µs | −23.5% / −22.5% |
| load 每命令 malloc | 约 6.9（未单独计数，取 `SmallVec` 那一版的值） | 3.69（[分配表](../../../scripts/perf/parser-pipeline/lexer-bulk-copy-and-bitmap/data/bulk-copy-and-split-build-stacks/alloc-per-command.txt)） | |

纯解析 benchmark 不经过 build，所以纯解析的 −35% 归 lexer（推断）；load、build、drop 的变化混有两栈改动，不能分摊。

位图三个版本，对同一个基线（扁平树加 arena 前的版本）：

| 用例 | 首版 | 修正版 | 修正版 + `peek` 原地返回 |
|---|---:|---:|---:|
| 纯解析 synthetic10k | +3.0% | −19.0% | −26.7%（8.23 → 6.04 ms） |
| 纯解析 default-bindings308 | +7.0% | −21.2% | −22.7%（284.0 → 219.6 µs） |
| 纯解析 long-args9996 | +10.8% | −22.4% | −26.0% |
| 纯解析 example_tmux.conf | −9.1% | −27.6% | −27.5% |
| 纯解析 inline-if9996 / multiline-if4998 | | −1.2% / +1.3% | −3.3% / −1.1% |
| load synthetic10k | −2.9% | −20.2% | −22.5%（16.29 → 12.62 ms） |
| load default-bindings308 | −2.3% | −18.7% | −23.5%（612.4 → 468.7 µs） |

证据：[首版](../../../scripts/perf/parser-pipeline/lexer-bulk-copy-and-bitmap/data/bitmap-and-handoffs/cmp1/point-estimates.tsv)、
[修正版](../../../scripts/perf/parser-pipeline/lexer-bulk-copy-and-bitmap/data/bitmap-and-handoffs/cmp2/point-estimates.tsv)、
[加 `peek`](../../../scripts/perf/parser-pipeline/lexer-bulk-copy-and-bitmap/data/bitmap-and-handoffs/cmp3/point-estimates.tsv)。
三个候选都还包含同期落地的 arena 预留（见[扁平解析树与 arena](flat-parse-tree-arena.md)）；load 与 build 列还包含 build 侧直接交付子结果、
hasher 定长读等改动（见[遍历原地处理](build-traversal-in-place.md)）。所以首版 load 是负的，而纯解析是正的。

每次纯解析调用的计数（synthetic10k，本次从打包计数复算，同一批次内的前后对比）：

| 指标 | 基线 | 首版 | 修正版 | 加 `peek` |
|---|---:|---:|---:|---:|
| instructions:u | 91.61M | 97.87M | 69.56M | 65.95M |
| cycles:u | 30.15M | 30.30M | 23.49M | 21.74M |
| branch-misses:u | 0.10M | 0.09M | 0.09M | 0.09M |
| L1D 缺失 | 0.35M | 0.24M | 0.24M | 0.24M |

证据：[打包计数](../../../scripts/perf/parser-pipeline/lexer-bulk-copy-and-bitmap/data/counter-runs.tsv)，file 列前缀
`bitmap-and-handoffs/stat-parse-b/`、`stat-parse-c/`、`stat-parse-d/`。前缀 `stat-parse/` 那一批的基线 cycles 是 40.39M，
受同机干扰，不用。分类与跨块路径合计约占修正版解析 cycles 的 4.3%（采样归因，工作记录，未核实）。

更正：工作记录的“已证伪与反向”一节写“位图版 −23~27%”，这是基线到“修正版 + `peek`”的合计，其中含 arena 预留和 `peek` 原地返回，
不是孤立的 SIMD 效应。单看修正版是 −19~21%（纯解析），其中仍含 arena 预留（单独约 −4%，计数）。

结论强度：实测（配对计时，单会话一轮；计数）。分摊到单个改动的部分是推断。

## 影响与取舍

- 收益：lexer 从逐字节通用路径变成整块分类加移位查询；纯解析从扁平树之后的约 8.2 ms 降到约 6.0 ms（synthetic10k）。
- 代价：`std::simd` 需要 nightly 的 `portable_simd`（用户明确允许使用 nightly）；lexer 多了块缓存与跨块路径，
  回推字节与缓存块的关系是新的不变量。在非 AVX2 机器上的表现未测。
- 决定：[采用 lexer 位图分类](../decisions/adopt-lexer-bitmap.md)；[否决逐次 u8x16 字节段扫描](../decisions/reject-short-run-simd-scan.md)。
  之后在 lexer 上做的三个特例路径都撤回了：[单字符 token 快路径](../decisions/withdraw-single-char-token-fast-path.md)、
  [连续普通词批量读取](../decisions/withdraw-batch-plain-words.md)、[慢路径词改用 memchr](../decisions/withdraw-memchr-slow-word.md)。

## 本篇的弯路与失败

| 尝试或判断 | 结果 | 原因 | 教训（问题类与防线） |
|---|---|---|---|
| 每次调用做 u8x16 字节段扫描 | default +0.4%、synthetic +0.5%、long-args +9.4% | 普通字节段只有几个字节，每次装载与逐字节集合比较的固定开销大于查表 | 先看段长分布再选 SIMD 形态；反过来做：把分类摊到整块 |
| 位图首版直接用 `u8x64::load_or_default` | 解析指令 +7%，纯解析 +3~11% | 本机 AVX2 没有字节粒度的 masked load，被展开成 40 个 `vpinsrb` 加分支 | SIMD 代码要看反汇编确认装载形态；尾块用补零数组 |
| 位图首版的查询函数不内联、簿记过重 | 它独占 instructions 采样的 20.9%（约 20M 指令/次解析） | 64 字节对齐栈帧、5 次 push/pop、结果回写内存、NUL/`=` 簿记每次都做 | 热查询只留移位与 `tzcnt` 并内联；冷的跨块路径 `inline(never)` |
| 以为本机 bench 是 SSE2 基线 | 更正：全局 Cargo 配置带 `target-cpu=native`，全部是 Zen 3 AVX2 代码 | 仓库不设 `target-cpu`，但开发机全局设置了 | 记录实际生效的 rustflags；结论限定在测过的 ISA |
| 把位图与相邻改动的合计写成位图收益 | 已更正 | 同一候选里合入了 arena 预留与 `peek` 改动 | 数据表注明候选里合入了什么 |
