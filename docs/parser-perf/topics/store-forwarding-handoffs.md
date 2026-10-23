# 消除交接处的转发停顿

> 一句话结论：值在 lexer、语法、构建器、命令列表之间交接时，经常先分几次写进栈上临时值，紧接着被一次宽读整块搬走，
> 这种“窄写宽读”让 store-to-load forwarding 失败。五处交接改成“直接持值、原地写、借槽取”之后，load 合计约快 15% + 8% + 3.7%
> （三次独立对照，不能连乘成一次实测）。全部落地；词直接写入待定栈在 2026-10-08 以提交 `6cf4b83` 入库。

## 为什么做

- 观测：扁平解析树和 lexer 整段拷贝落地后，cycles 热点和 Zen 3 的 `ls_bad_status2.stli_other`（无法转发的 load）采样落在
  同一批指令上：把 `ArgString` 重新包进另一个枚举（标签 8 B 加载荷 16 + 8 B 分写到栈临时值），随后 push 用一条 32 B 宽读搬走。
  当时 load-real synthetic10k 每次迭代约 5.2M 次转发停顿，约每条命令 196 次（工作记录摘要，原始采样未入库）。
- 瓶颈分类：近似 top-down 显示后端余量约 51%，资源满停顿却很小，属于**延迟受限**（依赖链和转发停顿等待），
  不是吞吐受限。证据：[交接改动前后的近似 top-down](../../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/direct-values-and-builder-slots/topdown-load/topdown.txt)。
  所以对策是让交接不再产生停顿，而不是删指令。
- 负载：所有改动都按 `load-real`（默认按键绑定 308 行、合成 1 万命令配置）验收，权重见 [业务模型](../workload-model.md)。
- 用户约束：“你别急着撤回啊，你应该对比分析为啥没有提升啊，哪里消耗变多了，哪里变少了啊”。本篇每一步失败的写法都先归因再撤，
  后面几步的方向正是从失败的归因里反推出来的。

## 原理（为什么有效）

- 基础理论：[store-to-load forwarding 与转发停顿](../fundamentals.md)、[Zen 3 的近似 top-down 与 op cache](../fundamentals.md)、
  [内联的代价模型](../fundamentals.md)、[niche 优化与枚举标签](../fundamentals.md)。
- 改变的是什么：一次 load 只有在被一条宽度、偏移都覆盖它的 store 写入时才能直接转发。值被拆成几次窄写（例如 7 B 尾部拆成两次
  相距 3 B 的 4 B 写，再单写一个标签字节），随后的宽读跨了多次写，就要等这些 store 提交到 L1D，约多付几个周期。
  每次交接都这样付一次，后端就排满依赖等待。消掉的是**延迟界**上的等待，指令数几乎不变。
- 运行前的预测：直接持值和原地写会让 load 的转发停顿与 cycles 同向下降，指令数基本不变。
  对立假设：瓶颈其实是搬运的字节数（带宽），那么减少拷贝字节应同时减少指令；若只有停顿下降、cycles 不动，说明停顿不在关键路径上。
  实测结果支持前者：直接持值那一步指令只降约 1.4%，cycles 降约 17%（见下方数据）。
- 一个反复出现的规律（实测 + 推断）：**只要值的写入宽度和偏移与下一次读取不一致，就会停顿**。在每个搬运点打补丁不稳定，
  内联决策一变停顿就挪到别处；稳定的做法是让值从一开始就写在最终位置，或者让构造细节停在一个不内联的边界后面。
- 适用条件：Zen 3（AMD EPYC 7R13）、固定 nightly 工具链、`target-cpu=native`。转发规则在 Intel 上细节不同，没有复测。
  内联边界的选择对代码布局敏感，换编译器版本可能翻转，见“影响与取舍”。

## 做法（怎么做）

按时间顺序共五处交接，每处都写现状代码位置。

| 交接 | 原来 | 现在 | 代码 |
|---|---|---|---|
| 解析参数持值 | 解析树参数只存 `ArgString`，构建时再包成 `ArgValue`；`Command::parse` 克隆参数；构建器每命令 push 新 builder | `ParseArgument::Value` 直接持 `ArgValue`；`Command::parse` 从 `&mut [ArgValue]` 移出；构建器保留槽位与活动深度，原地初始化 | [`tree.rs`](../../../src/command/parser/tree.rs)、[`cmd.rs`](../../../src/command/cmd.rs)、[`arguments.rs`](../../../src/command/arguments.rs) |
| `peek` 内联快路径 | 每次 `peek` 都 `take` 再 `insert` lookahead，lexer 内联在 `peek` 里，每次看 token 都付完整序言和尾声 | `#[inline] peek` 只检查 lookahead；为空时才调 `#[inline(never)] fill_lookahead` | [`grammar.rs`](../../../src/command/parser/grammar.rs) 的 `peek`、`fill_lookahead` |
| 构建侧借槽取词 | `next_block` 用 `mem::take(arguments[i])` 按值 match，再 push 进 `values` | `match &mut tree.arguments[index]`，只 `mem::take` 词值或块区间 | [`tree.rs`](../../../src/command/parser/tree.rs) 的 `CommandBuilder::next_block` |
| 命令在列表槽内构造 | `Command::parse` 返回 `Result<Args>`，再组成 `Command`，再 append 进 `CmdList`（144 B 的 `Args`、184 B 的 `Command` 各搬几次） | `CmdList::parse_append` 先查命令、压入空 `Args` 的命令壳，再 `parse_into(&mut command.args, ...)` 原地填参；失败 `truncate` 掉未完成槽，成功才清打印缓存 | [`cmd.rs`](../../../src/command/cmd.rs) 的 `parse_append`（`#[inline(never)]`） |
| 词直接写入待定栈 | `Token` 32 B，`Word`/`Assignment`/`Format` 带载荷；`from_window` 构造在局部，调用方宽读 24 B 再写进 lookahead，语法再 `mem::take` 压进 `pending_words` | `Token` 1 B 无载荷；`next_token(&mut pending_words)` 成功产词后由 `append_word` 用 `Vec::push_mut` 取得尾槽，`from_window_into` 直接写最终槽；赋值和 `%if` 条件词从尾部弹出 | [`lexer.rs`](../../../src/command/parser/lexer.rs) 的 `append_word`、[`arg_string.rs`](../../../src/command/arg_string.rs) 的 `from_window_into`、[`grammar.rs`](../../../src/command/parser/grammar.rs) |

几处关键写法的原因：

- 命令事务的 `#[inline(never)]` 是实测得到的边界：自动内联版转发停顿 −36%，但 op 队列空 +24%，load 的 ABBA 里有一个候选慢于基线；
  固定为独立调用后符号从 10,260 B 降到 8,890 B，所有有效 ABBA 净降。
- `append_word` 只把“取得尾槽”这一小步内联，窗口构造仍在不内联的 `from_window_into` 里。首版把整个 sink 做成独立调用，
  还回读刚写好的槽位，long-args 解析 +8.82%。
- 词写进待定栈的所有权是阶段性的：lookahead 是词时，载荷属于待定栈尾槽；动作弹出它之后紧接着 `shift`，中间不读新 token。
  重复 `peek` 不会重复追加（只在 lookahead 为空时 lex）；`CommandScope::discard` 不截断待定词。

复现与验证：通用的冻结二进制、ABBA、12 轮 Criterion 短协议和差分步骤见 [维护与操作指南](../maintenance.md)。
本篇特有的观察点是转发停顿事件 `ls_bad_status2.stli_other:u` 与 `perf record -e ls_bad_status2.stli_other:u -c 2003`
按源码行采样（带行表的构建）。每次保留前都跑了 OLD parser 差分（8 seeds 共 475,320 次，0 不一致），
词直接写入待定栈的主树差分见 [差分摘要](../../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/direct-word-sink/diff-main/seed-1/summary.txt)。

## 数据

机器：AMD EPYC 7R13（Zen 3），Linux x86_64，`nightly-2026-09-24`，计时绑 CPU 7。Criterion 为同会话交错；
计数为 5 事件 ABBA，计数窗口含计时外的 setup 与 drop。

### 解析参数直接持值、移动与构建槽原地写

| 用例 | 前 | 后 | 变化 | 说明 |
|---|---:|---:|---:|---|
| load-real synthetic10k | 12.878 ms | 10.883 ms | −15.5% | 单会话点估计 |
| load-real default-bindings308 | 470.75 µs | 405.44 µs | −13.9% | |
| build-real synthetic10k | 6.5824 ms | 4.9166 ms | −25.3% | |
| build-real default-bindings308 | 248.93 µs | 194.65 µs | −21.8% | |
| 纯解析 | | | 不变 | 首轮 synthetic +4.6% 被判为噪声轮，第二轮四项都在 ±2% 内 |

证据：[对照点估计](../../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/direct-values-and-builder-slots/cmp1/summary.tsv)、
[第二轮](../../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/direct-values-and-builder-slots/cmp2/summary.tsv)；
逐步计数在 [打包计数表](../../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/counter-runs.tsv)（file 前缀 `direct-values-and-builder-slots/`）。
逐步计数（load synthetic，每迭代 cycles / 指令 / 转发停顿，工作记录摘要）：50.02M / 125.32M / 5.22M → 41.45M / 123.56M / 3.92M。
近似 top-down：retiring 40.4% → 45.6%，后端余量 51.0% → 44.8%，转发停顿每千周期 108 → 93。
结论强度：实测（配对计时 + 计数）；“每消掉一次停顿约省 4.6 cycles”是由两组计数相除得到的推断。

### `peek` 内联快路径

| 负载 | cycles | 指令 | 转发停顿 |
|---|---:|---:|---:|
| synthetic10k 解析 | −6.4% | −8.8% | −20% |
| default-bindings308 解析 | −6.2% | −9.0% | −19% |
| long-args9996 解析 | −6.8% | −8.3% | +12%（绝对量小） |
| load-real synthetic10k | −2.2% | −4.6% | −5.6% |

证据：[解析 ABBA](../../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/inline-peek/g1-parse.txt)、
[load ABBA](../../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/inline-peek/g1-load.txt)、
[op 归因](../../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/inline-peek/ibs-g1.txt)。
synthetic 解析每迭代派发 op 61.46M → 54.26M；`peek` 自身 8.4M 变成 `fill_lookahead` 3.17M 加内联检查约 1M。
`.text` +880 B。结论强度：实测（计数 + 采样归因）。

### 构建侧借槽取词、命令在槽内构造、菜单游标

三步串行，每步对前一步再做增量 ABBA；菜单游标属于 [构建侧算法](build-flag-mask-and-menu-cursor.md)，这里只列它和前两步的合计。

| 对照（synthetic load 的 ABBA 均值） | cycles | 指令 | 转发停顿 | op 队列空 |
|---|---:|---:|---:|---:|
| 借槽取词，对前一版本 | −1.97% | +0.33% | −8.10% | −10.26% |
| 命令事务自动内联（不保留） | −1.72% | −0.23% | −35.78% | +24.29% |
| 命令事务不内联，对借槽取词 | −2.53% | −0.16% | −30.11% | +35.62% |
| 三步合计 | −7.29% | −3.47% | −35.86% | +27.02% |

Criterion 合计：build-real synthetic 4.7868 → 3.7696 ms（−21.25%）、default 188.21 → 153.26 µs（−18.57%），
load-real synthetic 10.353 → 9.4953 ms（−8.28%）。增量 cycles 的范围：借槽取词 −1.8~2.8%，不内联命令事务 −2.3~6.1%。
证据：[实验报告](../../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/borrowed-words-and-command-slots/report.md)、
[ABBA 五事件表](../../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/borrowed-words-and-command-slots/abba-tables.md)、
[合计 Criterion](../../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/borrowed-words-and-command-slots/cmp-menu-cursor/summary.tsv)、
[旧命令解析的停顿 annotate](../../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/borrowed-words-and-command-slots/p6-command-stli.annotate)。
结论强度：实测（计数 + 配对计时 + 代码比对，汇编确认旧的 4 + 4 B 分段写加标签写、再 8 B 宽读的重组链消失）。

### 词直接写入待定栈

先量后做。带行表的解析二进制按源码行采样转发停顿（工作记录摘要，原始采样 `stli-parse.data` 未入库）：
解析 synthetic 每迭代约 1.07M 次停顿、cycles 约 16.8M；`fill_lookahead` 占 39.7%（从 `Result<Token, _>` 取出 token 11.2%，
存进 lookahead 3.7%），语法主循环 20.2%，其中与帧有关的约 5%。于是放弃了“缩小语法帧”（见 [否决缩小语法帧](../decisions/reject-grammar-frame-shrink.md)），
转而处理 token 交接：lexer 分几次写完 32 B token，语法马上整块读走，再 `mem::take` 词压进待定栈。预计解析 −8~12%、load −4~6%。

| 二进制 | load default-bindings308 | load synthetic10k | 说明 |
|---|---:|---:|---|
| 隔离工作树首版 | −1.27% | −2.36% | long-args 解析 +8.82%，调整 |
| 隔离工作树调整版 | −3.11% [−3.99%, −2.22%] | −3.04% [−3.89%, −2.19%] | 12 轮短协议 |
| 主树合入后 | −3.66% [−4.06%, −3.26%] | −3.85% [−4.35%, −3.35%] | 12 轮短协议，基线为同一 HEAD |

隔离工作树调整版的解析：default −7.95%、synthetic −6.55%、long-args −0.26%（上界 +0.20%）；synthetic 解析转发停顿 −38.03%。
`Token` 32 → 1 B，`ParseArgument`、`ArgValue` 仍为 24 B；Buffer `fill_lookahead` 4,993 → 4,409 B，语法帧仍 64 B。
两组 load 数字来自不同二进制（主树删掉了按值的 `from_window`，并新增 `replace` 测试），不互相覆盖。
证据：[隔离工作树报告](../../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/direct-word-sink/report.md)、
[隔离工作树逐轮](../../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/direct-word-sink/crit-summary.txt)、
[主树逐轮汇总](../../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/direct-word-sink/crit-main-summary.txt)、
[主树逐轮表](../../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/direct-word-sink/crit-main/rounds.tsv)、
[首版逐轮](../../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/direct-word-sink/initial-word-sink/crit-summary.txt)、
[主树补丁快照](../../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/direct-word-sink/wordsink-main.patch)。
`just verify --full` 通过属于工作记录摘要，原始报告已删除。结论强度：实测（配对计时 + 计数 + 代码比对）。

## 影响与取舍

- 收益：见上方四组数据。三组 Criterion 来自不同对照会话，**不能连乘成端到端实测**，端到端见 [总览](../README.md)。
- 代价：命令事务不内联让 op 队列空仍高于借槽取词之前（+27%），靠后端收益抵掉；`peek` 快路径内联到各调用点，`.text` +880 B；
  词直接写入待定栈净增约 160 行，`Token` 不再自带载荷，读语法时要记住“词在待定栈尾部”这条不变量。
- 对使用方：无 API、语义变化；OLD parser 差分 0 不一致。
- 决定：[采纳交接原地化](../decisions/adopt-in-place-handoffs.md)、[采纳词直接写入待定栈](../decisions/adopt-direct-word-sink.md)。

## 本篇的弯路与失败

| 尝试或判断 | 结果 | 原因 | 教训（问题类与防线） |
|---|---|---|---|
| 把值的按值转换内联 | 转发停顿 +1.4%，撤回 | 内联后编译器把 `Result<ArgValue>` 拆成字段再拼回，又出现分写加宽读 | 停顿随内联决策漂移。防线：改完看停顿事件和反汇编，不只看源码 |
| 直接写 `Args` 目标槽（早期） | 停顿 +8.7%，撤回 | 同上 | 同上 |
| push 默认 builder 再填字段 | 停顿持平，撤回 | push 本身仍经临时值 | 原地写要连容器的入口一起看 |
| 语法词入栈原地构造的三种写法 | 都没同时改善 cycles 和停顿，撤回 | 载荷来自 lexer 刚分写的 Token，宽读依旧跨多次写 | 停顿的源头在上游时，下游怎么改都绕不开。后来词直接写入待定栈从源头解决 |
| 命令事务自动内联 | 停顿 −36% 但 op 队列空 +24%，有一个 ABBA 候选慢于基线，不保留 | 内联体变大，前端变差 | 后端事件改善不等于净收益。防线：净 cycles 和前端事件一起判 |
| 第一版 Criterion 的默认绑定基线 280 µs | 明显偏离，未用作结论，重采 | 噪声轮 | 偏离其它对照的基线要重测，不拿夸大的提升 |
| 借槽取词首轮 shallow64 +2.13% | 额外 ABBA 两个候选都不慢，合并后 −12% | 墙钟波动 | 小用例的单轮 Criterion 不当作确定结论 |
| 词 sink 首版做成独立调用 | long-args 解析 +8.82% | 调用开销加回读刚写好的槽位 | 只内联取槽，构造留在不内联边界后 |
| “缩小语法帧”的直觉 | 测量先否定，没写代码 | 帧相关停顿只约 5% | 先按源码行量，再决定改哪里。函数级估算会把停顿算错地方 |
