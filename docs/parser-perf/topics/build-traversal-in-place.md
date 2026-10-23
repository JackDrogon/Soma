# 构建、复制、析构遍历去掉中间列表与按值搬运

> 一句话结论：值表示改成内联 `SmallVec` 后，build 因按值搬运大结构退化约 25%；随后分几步让构建、复制和析构在原槽处理：
> 不建单命令列表、帧拆成 List 与 Command 两栈、复制的列表副本自始为 `Rc<CmdList>`、`ListBuilder` 持 `Rc`、Drop 原地 drain。
> 回退被收回并转为净收益，复制深链约快 2 倍。状态：落地。

## 为什么做

- 触发观测：把 `Args`、`CmdList` 改成内联 `SmallVec` 后，分配次数大降，但 build-real synthetic 9.855 → 12.296 ms（+24.8%），
  build-current 深链 818 → 1154 µs（+41%）
  （[内联小向量对照](../../../scripts/perf/parser-pipeline/argument-value-representation/data/inline-small-vectors/compare/point-estimates.tsv)、
  [深链对照](../../../scripts/perf/parser-pipeline/argument-value-representation/data/inline-small-vectors/compare-deep/point-estimates.tsv)，实测：配对计时）。
  纯解析不变，退化全在 build；采样里 `memmove` 8.2%、`Context::build` 12.2%（工作记录摘要）。
- 根因（工作记录摘要，大小为当时估计）：`CmdList` 内联一条约 260 B 的 `Command`，`ListBuilder` 内含两个这样的结构（约 570 B）。
  `run()` 每条命令 pop 再 push 一次 List 帧，每条命令还先建一个单命令 `CmdList`，再 swap 进行组、再 move 进结果。
  析构的 `Rc::try_unwrap` 与 `drain_commands` 的 `mem::take` 也按值搬运大结构。
- 之后用 BRS 统计 memmove 的调用点，构建侧的大值搬移约占 38%：`Option<Built>::take` 585 次（12.5%，即使是 `None` 也整块复制）、
  `ListBuilder` 出栈 295 次、入栈 233 次、`ListBuilder::finish` 190 次、析构里 `try_unwrap` 读出 `CmdList` 164 次
  （[memmove 调用点](../../../scripts/perf/parser-pipeline/flat-parse-tree-arena/data/arena-reservation/lines/brs-ibs/memmove-sites.txt)，实测：采样归因）。
- 用户约束：“内存的malloc和free也是过于严重了，这里不要做使用glibc的malloc/free的假设”。所以不回退 `SmallVec`
  （它减少的分配是按调用次数实测的），而是去掉它带来的搬运。
- 对应负载：配置加载（build、drop）、复制命令模板（copy），见[业务模型](../workload-model.md)。

## 原理（为什么有效）

- 用到的基础理论：[分配次数与触达内存](../fundamentals.md)、[store-to-load forwarding 与转发停顿](../fundamentals.md)、
  [`Rc` 共享所有权与无法池化](../fundamentals.md)、[递归与显式栈](../fundamentals.md)。
- 超过约 128 B 的移动会编译成 `memcpy` 调用，几百字节的帧每条命令搬两三次，触达内存与调用开销都正比于结构大小。
  在槽里原地改写，只写需要变的字段。
- 两栈：旧 `BuildFrame` 是带大 List 变体的枚举，任何一次 push/pop 都按最大变体（约 312 B，工作记录摘要）搬运。
  拆成只带标签的 `BuildFrame` 加 `Vec<ListBuilder>` 与 `Vec<CommandBuilder>` 两个栈后，标签栈只记嵌套顺序，
  builder 的状态留在各自栈的槽里，完成的槽留给兄弟节点复用。
- 复制的列表副本从一开始就是 `Rc<CmdList>`，构造期间用 `Rc::get_mut` 写入，交给父节点时只移动一个指针，
  不再先建值再 `Rc::new` 搬进去。
- Drop 原地 drain：对唯一且没有弱引用的子列表用 `Rc::get_mut` 原地取出子边，再 `clear`；只有存在弱引用观察者时才 `try_unwrap`。
- 运行前的预测：build 与 drop 的 cycles 下降，纯解析不变。对立假设：退化来自分配器或缓存缺失，而不是搬运；
  那么去掉搬运后 build 不会恢复。实测 build 回到退化前以下，支持前者（见数据）。
- 适用条件：结构越大、每命令搬运次数越多收益越大；对象较小的平台或未来更小的 `Command` 布局下收益会缩小（推断）。

## 做法（怎么做）

按时间顺序分四步，每步都过了差分与 transcript：

1. 不建单命令列表、帧原地处理：`CommandBuilder::finish` 直接产出 `Command`；`run()` 原地处理 `frames.last_mut()`；
   `ListBuilder` 只留一个结果列表，换行时 `CmdList::start_group` 开新组，结束时再开一次新组（等价 C 版 `cmd_list_move` 的新组语义）。
   `CmdList::move_from` 因此没有生产调用，按“本次导致的无用函数必须删除”删掉，测试与 bench 调用点改用 `start_group` 加 `append`/`append_all`。
2. 帧拆为两栈，析构原地 drain：`BuildFrame` 变成 `List`、`Command`、`Alias` 三个无载荷标签；`drain_commands` 原地 `iter_mut` 后 `clear`。
3. 复制原地构建：列表副本自始为 `Rc<CmdList>`，命令先以空 `Args` 追加，参数原地写入，`ArgsCopyFrame` 只留源与游标。
4. 构建直接交付子结果：删除 `Built` 与 `Option<Built>` 中转；`ListBuilder.result` 在进入时创建 `Rc<CmdList>`，完成时直接交给父命令
   或 `append_all`；Drop 先 `Rc::get_mut`。

当前代码：

- [`src/command/parser/tree.rs`](../../../src/command/parser/tree.rs)：`enum BuildFrame { List, Command, Alias }`；
  `Builder` 持 `lists: Vec<ListBuilder>`、`commands: Vec<CommandBuilder>` 和各自的活动深度；
  `ListBuilder.result: Option<Rc<CmdList>>`（非活动时为空，交付父节点前唯一），`result_mut` 用 `Rc::get_mut`，
  `finish` 交出 `Rc` 前调用 `start_group`。
- [`src/command/cmd.rs`](../../../src/command/cmd.rs)：`CmdList::drain_commands` 分两步，先摘下子列表边再 `clear`；
  `impl Drop for CmdList` 用待处理栈，`Rc::get_mut` 成功就原地 drain，强引用唯一但有弱引用时才 `try_unwrap`，共享边只减引用。
  `ListCopy::new` 先建 `Rc<CmdList>` 再按源长度 `reserve`，`args_mut` 写最后一条命令的 `Args`。
- [`src/command/arguments.rs`](../../../src/command/arguments.rs)：`ArgsCopyFrame` 只持源、目标与游标。
- 验证：分组测试 `grouping::{lines,alias_lines,blocks,block_error,fresh_append}`、`verbose_queue` 先在旧实现上绿；
  command transcript 的 move 段用 `start_group; append_all; start_group` 复现，最终仍等于原哈希 `7_502_695_116_266_572_114`；
  每步差分 8 seed、475,320 次比对 0 不一致（[差分摘要](../../../scripts/perf/parser-pipeline/overall/data/differential/)）。
- 复现与验证的通用步骤见[维护须知](../maintenance.md)。

## 数据

时间为同会话交错的 Criterion point，AMD EPYC 7R13 单核。“之前”指每张表自己的基线版本。

| 步骤 | 用例 | 之前 | 之后 | 变化 | 证据 |
|---|---|---:|---:|---:|---|
| 原地帧，对比内联小向量之前的版本 | build-real synthetic10k | 9.553 ms | 9.124 ms | −4.5% | [原地构建帧对照](../../../scripts/perf/parser-pipeline/build-traversal-in-place/data/in-place-build-frames/compare/point-estimates.tsv) |
| 同上 | build-real default-bindings308 | 364.5 µs | 343.3 µs | −5.8% | 同上 |
| 同上 | load-real synthetic / default | | | −1.6% / −1.8% | 同上 |
| 同上 | build-current deep / medium / shallow | | | +6.3% / +14.3% / +16.9% | 同上 |
| 两栈与 Drop 原地 drain（与 lexer 整段拷贝合测） | build-real synthetic / default | | | −7.0% / −5.6% | [两栈合测对照](../../../scripts/perf/parser-pipeline/lexer-bulk-copy-and-bitmap/data/bulk-copy-and-split-build-stacks/compare/point-estimates.tsv) |
| 同上 | drop-real synthetic / default | | | −20.3% / −20.2% | 同上 |
| 同上 | build-current / drop-current deep2499 | | | −6.2% / −28.3% | 同上 |
| 复制原地构建（与 grammar 命令批量内联合测） | copy-current deep2499 | 432.8 µs | 220.6 µs | −49.0%（1.96×） | [复制原地对照](../../../scripts/perf/parser-pipeline/build-traversal-in-place/data/in-place-copy-and-command-batch/compare/point-estimates.tsv) |
| 同上 | copy-real synthetic / default | | | −24.4% / −25.7% | 同上 |
| 直接交付子结果、`Rc` 结果槽、哈希定长读（与 lexer 位图合测） | build-current deep / medium / shallow | | | −26.4% / −29.0% / −27.2% | [位图合测对照](../../../scripts/perf/parser-pipeline/lexer-bulk-copy-and-bitmap/data/bitmap-and-handoffs/cmp2/point-estimates.tsv) |
| 同上 | drop-current deep / medium / shallow | | | −22.8% / −23.6% / −24.9% | 同上 |
| 同上 | drop-real synthetic / default | | | −4.9% / −4.7% | 同上 |

归因说明：

- 第一步之后深链 build 仍比内联小向量之前慢 6% 至 17%，但内联小向量刚落地时是 +41% 至 +60%（深链对照表），回退大部分被收回；
  两栈这一步又把深链 build 降到 810.7 µs，低于内联小向量之前的 814.4 µs（实测：两张表分属不同会话，比较为推断）。
- 合测表里 lexer 与 grammar 的改动不触及 drop 与 copy 路径，所以 drop、copy 的变化归于本篇改动（推断）。
  build 的变化中有多少来自本篇、多少来自其它同批改动，没有单刀数据，不分摊。
- 复制每命令分配：malloc 1.01（default）/ 0.91（synthetic），realloc 0.13 / 0.09
  （[分配计数](../../../scripts/perf/parser-pipeline/build-traversal-in-place/data/in-place-copy-and-command-batch/alloc-per-command.txt)，实测：LD_PRELOAD 调用计数，
  不是计时也不是字节数）。
- 合测表里纯解析 synthetic +2.4%，那是同批 grammar 命令批量内联的代价（当时按分配次数指标保留），不属于本篇。

结论强度：实测（配对计时，单会话 point）；跨表比较与合测归因为推断。

## 影响与取舍

- 收益：收回内联小向量带来的 build 回退并转为净收益；drop 约 −20% 至 −28%；复制深链约 2 倍。
- 代价：两个 builder 栈加一个标签栈，读代码时要知道“完成的槽留在原位等复用”；组号的具体数值可能与旧实现不同，
  但“同组、异组”的结构保持（用户授权：兼容到 parser 层，不是字节级）。`debug_log::order` 的组号偏移断言因此改成结构断言。
- 剩余必要的移动：空列表初始化、根列表最终解包、弱引用回退、命令入容器的所有权转移（实现者报告，工作记录摘要）。
- 后续在构建侧继续做原地构造，见[消除交接处的转发停顿](store-forwarding-handoffs.md)；显式栈本身的由来见[构建、打印、复制、析构改用显式栈](explicit-stack-traversal.md)。
- 决定见[采用遍历原地处理](../decisions/adopt-in-place-traversal.md)；复制路径后续的三项微调被撤回，见[撤回复制路径三项微调](../decisions/withdraw-copy-micro-optimizations.md)。

## 本篇的弯路与失败

| 尝试或判断 | 结果 | 原因 | 教训（问题类与防线） |
|---|---|---|---|
| 内联 `SmallVec` 只看分配次数 | build +25%，深链 +41% 至 +60% | 内联让结构变大，搬运成本上升 | 改表示时同时测搬运（memmove、STLI），不只看分配次数 |
| 用 DWARF 调用图找 memmove 调用方 | bench 工作线程的样本全部展开失败（`No such process`） | 本机 perf 只有 libdw，工作线程栈展开失败 | 改用 BRS 取调用方，或 frame pointer 调用图 |
| `Option<Built>::take` 看似便宜 | 即使是 `None` 也整块复制，占 memmove 12.5% | `Option` 的大小等于最大载荷 | 大载荷的 `Option` 不放在热路径上来回 `take` |
| 实现者按指定写法用 `chunks_exact(8)` | Clippy 报警，实现者停下等决定 | 指定 API 与 lint 门禁冲突 | 改用 `as_chunks::<8>()`；委派时写意图而非 API |
| 当时以“改变语法错误与赋值时机”为由不做边解析边构建 | **更正**：后来设计出保语义的做法，但实测性能退化，撤回 | 当初的否决理由不成立，真正的原因是性能 | 见[撤回边解析边构建](../decisions/withdraw-streaming-build.md) |
| 想用内存池消掉剩余每块一次的 `Rc<CmdList>` 分配 | 没做 | 用户允许全局与 thread local 池，但 `Rc` 的分配在安全 Rust 里无法池化 | 见[内存池与输出 arena 未做](../decisions/defer-memory-pool-and-output-arena.md) |
