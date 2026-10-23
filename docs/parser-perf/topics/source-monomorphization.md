# 输入源按类型单态化

> 一句话结论：lexer 和语法按输入源类型（内存 Buffer / 文件 File）各编译一份，`Context::parse` 只在入口 match 一次，
> File 入口标 `#[cold]`。解析 synthetic / default 快 10.8% / 10.4%，load synthetic 快 5.8%（计数 ABBA）。已落地，随提交 `ba92a5b0fa2bafd11aadf451f85040e2cee55b9f` 入库。

## 为什么做

- 观测：`peek` 内联快路径之后，synthetic 解析每迭代约 54.3M 派发 op，其中输入源的 File/Buffer 分派
  （`plain_position`、`plain_bytes`、`consume`、`next_character` 里的标签判断）约 3M op，慢路径逐字节读取约 5.3M op。
  证据：[`peek` 快路径之后的 op 归因](../../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/inline-peek/ibs-g1.txt)。
- 瓶颈分类：这部分是“每个字符都要做的额外工作”，属于指令和前端一侧，不是转发停顿。
- 负载：配置文件和默认绑定都走 Buffer；File 只在逐行读文件时出现，权重见 [业务模型](../workload-model.md)。

## 原理（为什么有效）

- 基础理论：[内联的代价模型](../fundamentals.md)、[Zen 3 的近似 top-down 与 op cache](../fundamentals.md)。
- 改变的是什么：源类型从运行时标签变成编译期类型参数，热查询里的分支消失；Buffer 的查询变小后，LLVM 把 Buffer 的
  `read_continued_character` 内联进调用方（慢路径读字符从约 2.71M op 降到约 0.77M op）。少做的是**分派与前端断供**，
  不是搬运。
- 运行前的预测：解析指令下降、op 队列空下降；对立假设：两份实例把热代码窗口撑大，op cache 冲突抵掉收益。
  首版的结果两者都有：Buffer 路径确实变快，但 File 的语法实例被内联进 `Context::parse`（7,991 → 14,917 B），
  全是短词的 long-args 慢了 5.41%。File 入口冷分离之后只剩前一种效应。
- 转发停顿反而 +19%（synthetic 解析）。它不妨碍净收益，说明这一步的收益来源和 [交接处的转发停顿](store-forwarding-handoffs.md) 无关，
  两类改动不能互相解释。
- 适用条件：只有两种封闭的源类型，且 File 是冷路径。若以后加第三种源，或 File 变成热路径，代码体积和布局的取舍要重算。

### 更正：输入源用不用 trait

[递归下降重写](recursive-descent-rewrite.md) 当时的结论是“输入源是封闭的两种，用 enum 加方法，不引入 trait”。
那是在没有性能证据时按可读性做的选择。本篇引入了 parser 私有的 `CharacterSource` trait，理由是单态化带来的实测收益；
`Source` 仍作为构造用的 enum 保留，trait 只在 parser 模块内可见，公开 API 没变。

## 做法（怎么做）

- [`lexer.rs`](../../../src/command/parser/lexer.rs)：私有 trait `CharacterSource`（`const BUFFER`、`buffer_length`、plain view、
  `consume`、`getc`/`ungetc`）。`FileInput` 原地实现它，Buffer 的字节与偏移封装为 `BufferInput`。`Lexer<S>` 和块分类
  `ByteBlock::classify::<S>` 泛型化；`S::BUFFER` 同时表达两条既有契约：0xff 在 Buffer 里是边界，Buffer 末尾可直接结束普通词。
- [`grammar.rs`](../../../src/command/parser/grammar.rs)：`Parser<'a, S>` 持有 `Lexer<'a, S>`，帧处理接受 `Parser<impl CharacterSource>`；
  arena 预留经 `buffer_length()` 保持原规则。
- [`mod.rs`](../../../src/command/parser/mod.rs)：`Context::parse` 只 match 一次；共享的 `parse_characters` 负责成功和失败时都写回行号；
  File 走 `#[cold] #[inline(never)] parse_file`，注释写明原因是不让 File 实例进入 Buffer 的热代码窗口。
- 语义不变量（Buffer 0xff 非粘性 EOF、File EOF 粘住到回推、读错误不粘住、File 回推为 LIFO、NUL 截断、行号和栈上限位置）
  都由既有和新增测试钉住；lexer 等价测试为 78 个 corpus × 5 种容量，语法等价测试 62 × 5。新增 `read_errors_do_not_stick`。
- 复现：冻结二进制、ABBA、Criterion 的通用步骤见 [维护与操作指南](../maintenance.md)。本篇特有的检查是 `nm -C --size-sort`
  看 `Context::parse` 是否又把 File 实例吞进去（应约 7.6 KB，而不是约 15 KB）。

## 数据

机器 AMD EPYC 7R13，计时绑 CPU 7；基线是同一工作树上 `peek` 快路径之后的版本。

### 保留版（File 入口冷分离）五事件 ABBA

| 负载 | cycles | 指令 | 转发停顿 | 误预测 | op 队列空 |
|---|---:|---:|---:|---:|---:|
| synthetic10k 解析 | −10.81% | −6.37% | +18.94% | −5.66% | −34.60% |
| default-bindings308 解析 | −10.41% | −6.29% | +26.96% | −5.98% | −36.31% |
| long-args9996 解析 | −1.81% | −5.32% | +18.72% | −0.95% | −15.24% |
| example_tmux.conf 解析 | −9.20% | −6.31% | +36.27% | −18.83% | −26.81% |
| load-real synthetic10k | −5.76% | −3.24% | +4.17% | −3.96% | −19.70% |

### Criterion（30 samples，单会话交错）

| 用例 | 首版 | 冷分离保留版 | 保留版时间 |
|---|---:|---:|---|
| default 解析 | −9.88% | −11.58% | 173.88 → 153.75 µs |
| synthetic 解析 | −11.61% | −10.44% | 5.1580 → 4.6197 ms |
| long-args 解析 | **+5.41%** | +0.64% | 182.81 → 183.98 µs |
| load default | −7.11% | −6.07% | 371.44 → 348.88 µs |
| load synthetic | −7.01% | −6.26% | 10.077 → 9.4458 ms |

代码体积：`.text` +23,872 B（+0.411%）；`Context::parse` 7,991 B →（首版 14,917 B）→ 7,655 B。

证据：[实验报告](../../../scripts/perf/parser-pipeline/source-monomorphization/data/typed-input-source/report.md)、
[保留版 Criterion](../../../scripts/perf/parser-pipeline/source-monomorphization/data/typed-input-source/criterion-cold/summary.tsv)、
[首版 Criterion](../../../scripts/perf/parser-pipeline/source-monomorphization/data/typed-input-source/criterion/summary.tsv)、
[段大小](../../../scripts/perf/parser-pipeline/source-monomorphization/data/typed-input-source/sections-cold.text-size.tsv)、
[打包计数](../../../scripts/perf/parser-pipeline/source-monomorphization/data/counter-runs.tsv)、
[保留版补丁](../../../scripts/perf/parser-pipeline/source-monomorphization/data/typed-input-source/b3.patch)。
慢路径读字符 2.71M → 0.77M op 来自 [合入后的解析行级归因](../../../scripts/perf/parser-pipeline/overall/data/source-and-build-checkpoint/lines/ibs-parse/p9.r0.source-lines.tsv)
与前一版本的 profile 对比，两者是相邻状态的不同 profile，不是单独这一刀的重新计数（推断）。
结论强度：实测（计数 + 配对计时 + 代码比对）。

合入主树时与构建侧改动一起冻结，五事件 ABBA 显示解析指令数和隔离工作树版本**完全相同**（55.787M），
但 op 队列空更高、cycles 多 1~3%：同样的代码换了布局就多付前端代价。证据：
[合入后的 ABBA](../../../scripts/perf/parser-pipeline/overall/data/source-and-build-checkpoint/abba-parse-syn.txt)。

## 影响与取舍

- 收益：解析约 −10%，load 约 −6%。
- 代价：`.text` +23.9 KB；lexer 和语法读起来多一个类型参数；转发停顿上升（被前端收益抵掉）。File 路径（逐行读文件）没有单独测收益。
- 对使用方：无 API 变化。
- 决定：[采纳输入源单态化](../decisions/adopt-source-monomorphization.md)。

## 本篇的弯路与失败

| 尝试或判断 | 结果 | 原因 | 教训（问题类与防线） |
|---|---|---|---|
| 首版不分冷热 | 计数 ABBA 达标，Criterion long-args +5.41% | File 的语法实例被内联进 `Context::parse`，函数近乎翻倍 | 单态化会同时复制内联决策。防线：改完看热函数大小，冷实例显式 `#[cold] #[inline(never)]` |
| 默认绑定 ABBA 第二次运行 | 无效（CPU 55 忙 65‰、基线漂移 2.85%），保留不用，换新目录重跑 | 共享机器干扰 | 无效轮保留原样、标记 `INVALID.md`，不覆盖 |
| 用转发停顿解释收益 | 停顿反而上升 | 收益来自分派和前端 | 每个改动先确认它改的是哪个界，不拿上一类改动的机制套 |
| 早期“不引入 trait” | 更正 | 当时没有性能证据 | 设计取舍记下前提，前提变了就回来改 |
