# 参数值表示：小字节串、内联小向量与打印缓存

> 一句话结论：参数值经过三步重做。先用 hipstr 的小字节串替代 `BString`，并把打印缓存从每个值移到 `CmdList`；
> 再把 `Args` 和 `CmdList` 的容器改成 `SmallVec` 内联；最后用自有的 niche 打包小字节串替代 hipstr，
> 让 `ArgValue`、`ParseArgument`、`Option<ArgValue>` 都降到 24 B。三步均已落地，其中 `SmallVec` 那一步单独看会让 build 慢约 25%，
> 靠后续的遍历改动才收回。

## 为什么做

- 触发观测：初始版本里 build 每复制一个字符串参数、模板复制每复制一个词，都要一次 malloc + free；`ArgValue` 有 40 B，
  其中 24 B 是每个值自带的 `OnceCell<BString>` 打印缓存。初始 load 每命令约 12.5 次 malloc
  （[初始分配表](../../../scripts/perf/parser-pipeline/overall/data/baseline/alloc-per-command.txt)）。
- 用户的话：“Vec可以使用SmallVec或者预分配”；“可以添加hipstr，开始实施”。约束是不要假设特定分配器，所以以分配调用次数与触达内存为准。
- 换掉 hipstr 的触发观测：在 Token 与 grammar 之间的交接改成直接持值之后，纯解析里剩下最大的两处
  store-to-load forwarding 停顿，一处是 hipstr 内联构造后的回读，另一处是 grammar 把词包成 `ParseArgument` 入栈，
  各约每词一次（采样归因，记录在[自有小字节串的实验报告](../../../scripts/perf/parser-pipeline/argument-value-representation/data/niche-small-byte-string/report.md)的背景段）。
- 负载：所有真实负载都受影响；短词多的 `long-args9996` 最敏感。权重见[业务模型](../workload-model.md)。

## 原理（为什么有效）

- 基础理论：[分配次数与触达内存](../fundamentals.md)、[niche 优化与枚举标签](../fundamentals.md)、
  [store-to-load forwarding 与转发停顿](../fundamentals.md)、[内联的代价模型](../fundamentals.md)。
- 小字节串（hipstr 与自有版本相同的部分）：≤23 字节的词放在值内部，克隆是 24 B 拷贝；长词放进 `Rc<[u8]>`，克隆是引用计数加一。
  build 和模板复制的“每词一次分配”因此消失。
- 打印缓存移到 `CmdList`：缓存只对命令块有意义，放在每个值里让所有值都背着 24 B。移走后 `ArgValue` 变成纯数据，
  `Clone` 可以直接派生，缓存由 `CmdList` 的各个修改方法负责失效。
- `SmallVec` 内联：默认按键绑定里 bind-key 通常 1~2 个 flag、每个 flag 至多 1 个值，位置值多是按键加一个块。
  `Args` 的 flag 表与位置值、`CmdList` 的命令列表按这个分布内联，分配次数大降。代价是元素变宽：`CmdList` 内联一条 `Command`
  后约 260 B，`ListBuilder` 约 570 B，按值搬运时编译成 memcpy。这就是 build 回退的来源。
- 自有 niche 小字节串：长度字节只有 0~23 这 24 个合法值，其余 232 个值都是 niche，外层枚举
  （`Repr` 的 `Shared`、`ArgValue` 的其它变体、`Option`）的标签直接塞进这个字节。所以 `ArgValue::String(s)` 和 `s`
  位相同，重新包装只是一次 24 B 搬运，不再“写载荷、再单独写标签、再整块宽读”。hipstr 没有这个 niche，
  每次包装都多一次标签写和随后的宽读停顿。
- 运行前预测：纯解析的 STLI 明显下降，load 小幅下降，print 不变（只读不构造）。对立假设：hipstr 的内联构造本来就够快，
  换掉只是代码搬家。逐步计数否定了对立假设，但也显示“怎样构造”比“用不用 niche”更关键，见下面的弯路。
- 适用条件：词以 ≤23 字节为主时收益最大；长词仍是一次 `Rc` 分配。窗口构造要求源缓冲在当前位置至少还有 23 字节，
  否则走按长度拷贝的慢路径。

## 做法（怎么做）

- 代码：[arg_string.rs](../../../src/command/arg_string.rs)。`ArgString(Repr)`，`Repr::Inline(Inline { bytes: [u8; 23], len: InlineLen })`
  或 `Repr::Shared(Rc<[u8]>)`；`InlineLen` 是 24 个变体的 `repr(u8)` 枚举，提供 niche。
- 两处关键写法：
  - 私有 `Inline` 标 `#[repr(C)]`，把长度放在数据之后。不这样做，Rust 会把长度放在首字节，第一个机器字的搬运被拆碎。
  - `from_window_into` 标 `#[inline(never)]`，直接从源缓冲取一个固定 23 字节的窗口写进最终槽位。调用方看不到分片写入，
    只搬完整的 24 B，因此不会对刚写的碎片做宽读。改掉任何一处，parse 的 STLI 都会回到比 hipstr 更差的水平（见数据）。
- `Args`：[arguments.rs](../../../src/command/arguments.rs) 的 `flags: SmallVec<[ArgEntry; 2]>`（按 flag 字节有序）、
  `values: SmallVec<[ArgValue; 2]>`，`ArgEntry.values: SmallVec<[ArgValue; 1]>`；`CmdList.commands: SmallVec<[Command; 1]>`；
  smallvec 开 `union` 特性。打印缓存是 `CmdList::printed_text`。
- 之后的“词直接写入待定栈”（提交 `6cf4b83`）也改了 `arg_string.rs` 和 `arguments.rs`，属于[交接处的转发停顿](store-forwarding-handoffs.md)。
- 验证：hipstr 那一步新增缓存失效测试；`SmallVec` 那一步新增 `flag_order`、`positional_order`、`list_sizes`，先在旧实现上跑绿；
  自有小字节串那一步把内联断言移进模块、检查私有表示，删除 hipstr 及 16 个只被它引用的传递依赖。
  差分 8 seed 共 475,320 次比对 0 不一致（[自有小字节串之后的差分](../../../scripts/perf/parser-pipeline/overall/data/differential/niche-values/seed-1/summary.txt)，
  其余 seed 同目录）。全量门禁是工作记录摘要，原始报告已删除。
- 复现：计时与计数流程见[维护须知](../maintenance.md)。

## 数据

所有计时为同会话交错的 Criterion point（AMD EPYC 7R13，CPU 7），每格“前 → 后（变化）”。

hipstr 小字节串 + 打印缓存移入 `CmdList`，对其前一版（[point 表](../../../scripts/perf/parser-pipeline/argument-value-representation/data/shared-byte-strings/compare/point-estimates.tsv)）：

| 用例 | synthetic10k | default-bindings308 |
|---|---:|---:|
| load | 28.57 → 26.01 ms（−8.9%） | 1102.5 → 946.6 µs（−14.1%） |
| build | 12.09 → 9.64 ms（−20.3%） | 442.8 → 367.5 µs（−17.0%） |
| copy | 15.82 → 8.45 ms（−46.6%） | 232.0 → 245.1 µs（+5.7%，见下） |
| drop | 6.52 → 3.53 ms（−45.8%） | 170.8 → 130.1 µs（−23.8%） |
| print | 3.97 → 4.02 ms（+1.1%） | 140.0 → 132.7 µs（−5.2%） |
| load 每命令 malloc | 11.01（[分配表](../../../scripts/perf/parser-pipeline/argument-value-representation/data/shared-byte-strings/alloc-per-command.txt)；前一版 12.5） | 10.94 |

default 的 copy +5.7% 是首轮噪声：三次交错复测里新版本都快 6~8%
（[复测表](../../../scripts/perf/parser-pipeline/argument-value-representation/data/shared-byte-strings/compare-copy2/point-estimates.tsv)）。

`Args`/`CmdList` 改 `SmallVec`，对 hipstr 那一版（[point 表](../../../scripts/perf/parser-pipeline/argument-value-representation/data/inline-small-vectors/compare/point-estimates.tsv)、
[深链表](../../../scripts/perf/parser-pipeline/argument-value-representation/data/inline-small-vectors/compare-deep/point-estimates.tsv)）：

| 用例 | synthetic10k | default-bindings308 |
|---|---:|---:|
| copy | 8.20 → 4.79 ms（−41.6%） | 211.5 → 174.4 µs（−17.5%） |
| drop | 3.66 → 2.30 ms（−37.2%） | 127.2 → 80.3 µs（−36.8%） |
| build | 9.86 → 12.30 ms（**+24.8%**） | 362.3 → 458.4 µs（**+26.5%**） |
| load | 25.04 → 27.78 ms（**+10.9%**） | 917.0 → 1017.6 µs（**+11.0%**） |
| 深链 build（2499 / 512 / 64 层） | +41.0% / +60.1% / +58.9% | |
| load 每命令 malloc | 6.97（[分配表](../../../scripts/perf/parser-pipeline/argument-value-representation/data/inline-small-vectors/alloc-per-command.txt)） | 6.90 |

纯解析在噪声内（[纯解析表](../../../scripts/perf/parser-pipeline/argument-value-representation/data/inline-small-vectors/compare-parse/point-estimates.tsv)），退化全在 build。
build 的回退由随后的原地遍历改动收回，数据在[构建、复制、析构遍历原地处理](build-traversal-in-place.md)。

自有 niche 小字节串，对交接改为直接持值之后的版本（[point 表](../../../scripts/perf/parser-pipeline/argument-value-representation/data/niche-small-byte-string/cmp1/point-estimates.tsv)）：

| 用例 | synthetic10k | default-bindings308 | 其它 |
|---|---:|---:|---|
| 纯解析 | 5.970 → 5.508 ms（−7.7%） | 206.3 → 185.3 µs（−10.2%） | long-args9996 300.8 → 196.5 µs（−34.7%）；example 9.11 → 8.23 µs（−9.6%） |
| load | 11.05 → 10.45 ms（−5.4%） | 409.1 → 385.0 µs（−5.9%） | |
| build | −3.5% | −1.3% | |
| drop | 1.500 → 1.179 ms（−21.4%） | −6.3% | 内联串无需析构，只有 `Shared` 减引用计数 |
| copy | −6.7% | −7.0% | |
| print | +0.8% | −0.3% | 只读，不构造 |

逐步计数（每次调用，同次采集的前一版 → 候选，cycles M / STLI M；[实验报告](../../../scripts/perf/parser-pipeline/argument-value-representation/data/niche-small-byte-string/report.md)，
原始计数在[打包计数](../../../scripts/perf/parser-pipeline/argument-value-representation/data/counter-runs.tsv)）：

| 候选 | load | 纯解析 synthetic10k | 判定 |
|---|---|---|---|
| 默认字段布局，窗口构造内联 | 41.54 → 42.26 / 3.96 → 4.90 | 21.40 → 22.15 / 1.66 → 2.42 | 更慢 |
| `repr(C)` 固定长度在后 | 44.09 → 41.51 / 3.91 → 4.80 | 21.57 → 20.81 / 1.65 → 2.33 | STLI 仍更多 |
| 窗口构造 `#[inline(never)]` | 41.67 → 39.89 / 3.91 → 3.75 | 21.90 → 19.54 / 1.64 → 1.22 | 通过 |
| 删去仅测试用的查询 API 后复验 | 41.56 → 39.84（−4.2%）/ STLI −6.3% | 21.49 → 19.51（−9.2%）/ STLI −26.1% | 采纳 |

近似 top-down（纯解析 synthetic10k，[top-down 表](../../../scripts/perf/parser-pipeline/argument-value-representation/data/niche-small-byte-string/topdown-parse/topdown.txt)）：
cycles 21.75M → 19.38M，IPC 3.04 → 3.37，retiring 47.8% → 53.1%；前端与 op cache 缺失不变。消掉的是后端延迟，与机制一致。

结论强度：时间是实测（配对计时，单会话一轮）；STLI 的下降是实测（计数）；“标签写 + 宽读”是停顿来源是实测（采样归因，
报告里的 annotate 摘录，原始采样未入库）。

## 影响与取舍

- 收益：每命令 malloc 从约 12.5 降到 6.9（这三步之后，再经扁平树与 lexer 改动降到 1.22），copy、drop 大幅变快；
  自有小字节串让纯解析再快 8~10%，短词负载快 35%。
- 代价：`SmallVec` 让元素变宽，所有按值搬运 `Command`、`CmdList` 的路径都变贵，build 必须跟着改成原地遍历。
  自有小字节串是约 200 行自写代码，替代了一个第三方依赖；它的性能依赖两处布局与内联写法，改动时要复测，见[维护须知](../maintenance.md)。
- 决定：[用自有小字节串替代 hipstr](../decisions/adopt-own-small-byte-string.md)。hipstr 与 `SmallVec` 两步是用户授权的直接实施，没有单独决策页；
  `SmallVec` 的回退处理见[遍历原地处理](../decisions/adopt-in-place-traversal.md)。

## 本篇的弯路与失败

| 尝试或判断 | 结果 | 原因 | 教训（问题类与防线） |
|---|---|---|---|
| `SmallVec` 内联后只看分配次数 | build +25%、深链 build +40~60% | 内联让 `Command`、`CmdList` 变宽，每命令的 pop/push、建单命令列表再 swap 都按值搬运大结构 | 减少分配不等于更快；采纳前同时看计时和 memmove 调用方。没有回退 `SmallVec`，而是改掉搬运 |
| 自有小字节串首版：窗口构造内联、默认布局 | 更慢，parse STLI +46% | 长度在首字节，SROA 把 23 字节拆成多次 4+4 重叠存储，随后的宽读跨多次写 | 构造细节暴露给调用方时，编译器会拆写；看 annotate，不猜 |
| 固定字段顺序后仍内联 | cycles 降了，STLI 仍 +41% | 碎片只是换了位置，7 字节尾部临时值的读回仍停顿 | 反过来想：不找“怎样内联才对齐”，而是不让调用方看到构造（`inline(never)` + 定宽写） |
| 以为 hipstr 的内联已经够好 | 剩余最大停顿正落在它的构造与包装处 | 没有 niche，每次包装多一次标签写 | 值类型的大小和 niche 是热路径设计的一部分，要在目标工具链上验证布局 |
| hipstr 引入后 typos 门禁首次失败 | 登记例外后通过；换掉 hipstr 时一并删除 | 依赖的类型名触发拼写检查 | 新依赖的标识符也要过仓库门禁（工作记录摘要，原始报告已删除） |
