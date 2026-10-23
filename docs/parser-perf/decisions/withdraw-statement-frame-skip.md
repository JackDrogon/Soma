# 决策：撤回“普通语句不压语法帧”

- 状态：撤回
- 日期：2026-10-06
- 决定者：按保留规则（两个核心解析负载上两个候选都快于两个基线）
- 涉及代码：`src/command/parser/grammar.rs`（实验补丁，已撤回；留下语义测试 `grammar::{mixed,branches,delimiters}`）

## 背景

op 归因显示，普通一行 `cmd a b` 也要走 `Statements::step` 返回 `Step::Enter(Frame::Commands)`（约 72 B 经内存返回）→ 压入
`SmallVec<[Frame; 8]>` → 分派 → `Commands::step` 读完返回 `Leave` → 出栈 → 再分派回来；帧写入与 SmallVec 操作合计约 2M op
（工作记录摘要）。想法是普通语句直接在 `Statements` 里读完，不进出帧。没有独立主题，数据写在本页。

## 可选方案与数据

有效 ABBA 的 cycles 均值变化，基线是同一工作树未改动的二进制：

| 版本 | synthetic 解析 | default 解析 | long-args 解析 | 块解析 | synthetic load |
|---|---:|---:|---:|---:|---:|
| 首版 | +17.09% | +20.72% | −8.58% | +55.74% | +9.42% |
| 调整版（续挂输出参数） | +12.00% | +14.55% | −1.28% | +37.63% | +7.51% |

首版转发停顿 +72%（工作记录摘要）。证据：[实验报告](../../../scripts/perf/parser-pipeline/experiments/withdraw-statement-frame-skip/data/grammar-candidates/report.md)、
[ABBA 表](../../../scripts/perf/parser-pipeline/experiments/withdraw-statement-frame-skip/data/grammar-candidates/abba-tables.txt)、
[首版计时](../../../scripts/perf/parser-pipeline/experiments/withdraw-statement-frame-skip/data/grammar-candidates/statement-frame-skip-criterion-parse/summary.tsv)、
[段大小](../../../scripts/perf/parser-pipeline/experiments/withdraw-statement-frame-skip/data/grammar-candidates/size-g3.text-size.tsv)、
[调整版补丁](../../../scripts/perf/parser-pipeline/experiments/withdraw-statement-frame-skip/data/grammar-candidates/g3-adjust.patch)、
[打包计数](../../../scripts/perf/parser-pipeline/experiments/withdraw-statement-frame-skip/data/counter-runs.tsv)。

## 决定与理由

两版都撤回，最终二进制与基线逐字节相同。归因（实测 + 推断）：原来 `Statements::step` 和 `Commands::step` 都内联在
`Context::parse` 的驱动循环里，帧的 push/pop 只是几次内存搬运；这个改动让 `Commands::step` 成为 2,971 B 的独立函数，
每条语句多付一次保存 5 个 callee-saved 寄存器的序言和尾声，语义值也要经栈暂存。

它和 `peek` 内联快路径（见 [交接处的转发停顿](../topics/store-forwarding-handoffs.md)）的结论方向相反、道理一致：
`peek` 快路径是把被反复调用的大入口挪出热路径；这里是给每条语句新增一个大入口。帧的往返不是该消掉的东西。
原理见 [内联的代价模型](../fundamentals.md)。

## 后果

- 收益：无；留下 3 个语法语义测试。
- 代价：一个实验周期。

## 什么情况下值得重新考虑

- 语法驱动循环不再整体内联进 `Context::parse`（例如以后为体积拆分），此时帧往返的相对成本会变。
- 编译器能在不新增独立函数的前提下把普通语句路径内联（需看 `nm` 与 op 队列空）。
