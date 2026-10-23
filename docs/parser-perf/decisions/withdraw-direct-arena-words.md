# 决策：撤回“无块命令的词直接写 arena”；块参数槽内原地写暂撤、待复测

- 状态：撤回（无块命令词直写 arena）；撤回但待新布局复测（块参数槽内原地写）
- 日期：2026-10-06（块参数槽内原地写在上午，无块命令词直写 arena 在下午）
- 决定者：按保留规则由实现者决定，主线程复核归因
- 涉及代码：`src/command/parser/grammar.rs`（`Commands` 的词与块参数入栈，实验补丁，已撤回）

这两个实验针对同一段数据流（词和块参数从待定栈进入解析树 arena），但机制不同，**不是同一次实验**，分开记录。
没有独立主题，数据写在本页。

## 背景

解析时每个词先压进待定栈，命令结束再整段搬进 arena，每词两次搬运；块参数（`ParseArgument::Commands`）入栈时 16 B 区间和
单字节标签分写，随后 8 B 宽读，触发转发停顿（当时该站点占 `Context::parse` 停顿采样约 9.2%，工作记录摘要）。

## 可选方案与数据

| 方案 | 数据 | 结论 |
|---|---|---|
| 块参数在 `Commands` 槽内原地写，不拼临时值再宽读 | 解析 synthetic：指令持平、转发停顿 −23%，cycles +5.7%；主线程两轮 ABBA 复测 +5.4%（基线 19.45/19.46M，候选 20.50/20.52M）；op cache 缺失 0.80M → 1.18M（+46%，两轮一致），op 队列空 1.02M → 1.87M；`.text` 只多 48 B | 机制有效，退化来自代码位置平移造成的 op cache 冲突。撤回，**待复测** |
| 无块命令的词直接写 arena，遇到 `{` 才把已写的词挪回待定栈 | ABBA cycles：long-args 解析 −13.06%，synthetic +0.63%，default +0.47%，块解析 +4.59%，load +0.11%；块解析指令 +7.6% | 无块命令确实少一次搬运，但带块命令多一次挪词；synthetic 里一半以上命令在块里或带块。撤回 |
| 上一项的调整版：首次挪词抽成 `#[cold] #[inline(never)] park_words` | synthetic +3.97%，default +4.35%，long-args +5.14%，块解析 +12.17%；multiline 七轮全部无效 | 更慢，撤回 |

证据：块参数槽内原地写的数字来自工作记录摘要，原始报告未入库；其计数保留在
[打包计数](../../../scripts/perf/parser-pipeline/experiments/withdraw-direct-arena-words/data/counter-runs.tsv)（file 前缀 `block-slot-write/`）。
无块命令词直写 arena：[语法三候选报告](../../../scripts/perf/parser-pipeline/experiments/withdraw-statement-frame-skip/data/grammar-candidates/report.md)、
[调整版补丁](../../../scripts/perf/parser-pipeline/experiments/withdraw-direct-arena-words/data/direct-arena-write/w1-adjust.patch)、
[首版 load 计时](../../../scripts/perf/parser-pipeline/experiments/withdraw-direct-arena-words/data/direct-arena-write/direct-arena-words-criterion-loads/summary.tsv)、
[首版解析计时](../../../scripts/perf/parser-pipeline/experiments/withdraw-direct-arena-words/data/direct-arena-write/direct-arena-words-criterion-parse/summary.tsv)、
同一打包计数（file 前缀 `direct-arena-write/`）。三次 load Criterion 的点估计方向不一致（例如 default 一次 −2.0%、一次 +3.5%），
单会话点估计不足以判定，以 ABBA 为准。

## 决定与理由

- 无块命令词直写 arena：撤回。真实负载里带块命令的比例高，挪词成本抵掉了无块命令省下的搬运（实测，计数）。
- 块参数槽内原地写：撤回，但不判定机制无效。前端事件 ABBA 显示代码只平移 48 B 就让 op cache 缺失 +46%；热代码窗口的统计
  粗粒度上看不出差别，冲突取决于具体哪些热窗口落进同一组（实测，计数；“布局冲突是退化原因”是推断，没有能定位到组的直接证据）。
  这也是本阶段的一条方法教训：±3~5% 的改动会被布局效应淹没，判定时必须同时看前端事件。见 [方法](../method.md)。

## 后果

- 收益：无；留下钉住词角色、块边界的语义测试。
- 代价：两个实验周期。

## 什么情况下值得重新考虑

- 块参数槽内原地写：在 [词直接写入待定栈](adopt-direct-word-sink.md) 落地后的新布局上复测（原定条件，截至 2026-10-08 未做）；
  若 op cache 缺失不再上升，机制收益应能体现。
- 无块命令词直写 arena：负载以长参数、无块命令为主（例如大量 `bind-key` 单行配置），或挪词能做成零成本。
