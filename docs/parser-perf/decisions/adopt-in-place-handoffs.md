# 决策：值在交接处直接持有、原地写、借槽取，命令事务固定为不内联的独立调用

- 状态：采纳
- 日期：2026-10-05（解析参数直接持值）至 2026-10-06（`peek` 快路径、借槽取词、命令原地构造）
- 决定者：按预先登记的保留规则由实现者决定，主线程复核
- 涉及代码：`src/command/parser/tree.rs`（`ParseArgument`、`CommandBuilder::next_block`）、`src/command/parser/grammar.rs`
  （`peek`、`fill_lookahead`）、`src/command/cmd.rs`（`CmdList::parse_append`、`Command::parse_entry`、`parse_arguments`）、
  `src/command/arguments.rs`（`parse_into`）

## 背景

load 已是延迟受限：值在 lexer、语法、构建器、命令列表之间交接时先窄写进临时值、再被宽读搬走，触发转发停顿。
约束：不改 tmux 用户可见语义（parser 兼容，不要求字节级兼容）、`unsafe_code = "deny"`、可以用 nightly。
完整数据与机制见 [交接处的转发停顿](../topics/store-forwarding-handoffs.md)。

## 可选方案

| 方案 | 证据 | 优点 | 代价 / 风险 |
|---|---|---|---|
| 在每个搬运点调整写法（内联按值转换、直接写 `Args` 槽、先 push 默认 builder） | 主题中的弯路表：停顿 +1.4%、+8.7%、持平 | 改动小 | 停顿随内联决策漂移，不稳定 |
| 让值从一开始就在最终位置：直接持值、移动不克隆、槽位原地写、借槽取词、命令壳先入槽再填参 | 主题中的四组数据 | 消掉整条重组链 | 失败路径要回滚未完成槽 |
| 命令事务自动内联 | 停顿 −36%，op 队列空 +24%，一个 ABBA 候选慢于基线 | 少一次调用 | 前端变差，不满足保留规则 |
| 不做 | | | load 约 40% cycles 仍耗在转发停顿（推断） |

## 决定与理由

采纳第二种，并把命令事务固定为 `#[inline(never)]`。起决定作用的是各步的有效 ABBA（两个候选都快于两个基线）和
Criterion：直接持值 load −15.5% / −13.9%；`peek` 快路径解析约 −6.4%、load −2.2%；借槽取词与命令槽内构造的合计
（含菜单游标）build −21.25% / −18.57%、load −8.28%。自动内联版没选，因为它违反“两个候选都快于两个基线”。

## 后果

- 收益：见上；端到端合计见 [总览](../README.md)。
- 代价：命令事务独立调用后 op 队列空仍比借槽取词之前高约 27%；`peek` 快路径内联到各调用点 `.text` +880 B；
  `parse_append` 的失败路径用 `truncate` 回滚，成功才清打印缓存，这条规则要随代码维护（见 [维护与操作指南](../maintenance.md)）。
- 对使用方：无 API 变化；`Command::parse` 保留为测试与 bench 的薄包装，`ArgumentParseSpec::parse` 保留给 copy-mode。

## 什么情况下值得重新考虑

- 换编译器版本或开启 PGO 后，`parse_append` 的独立调用不再比内联快（重测自动内联版的前端事件与净 cycles）。
- 在 Intel 或 Zen 4 以后的 CPU 上复测时，转发停顿不再是后端主因（近似 top-down 的后端余量明显下降）。
- `Command` 或 `Args` 的大小变化，使空命令壳入 `SmallVec` 的搬运变成新热点。
