# 决策：构建、复制、析构在原槽处理，不建中间列表、不按值搬运大结构

- 状态：采纳
- 日期：2026-10-05
- 决定者：主线程决定方向（“不回退内联小向量，改去掉搬运”），实现者实施
- 涉及代码：[`src/command/parser/tree.rs`](../../../src/command/parser/tree.rs) 的 `BuildFrame`、`Builder`、`ListBuilder`；
  [`src/command/cmd.rs`](../../../src/command/cmd.rs) 的 `CmdList::{drain_commands, start_group}`、`impl Drop for CmdList`、`ListCopy`；
  [`src/command/arguments.rs`](../../../src/command/arguments.rs) 的 `ArgsCopyFrame`

## 背景

`Args` 与 `CmdList` 改成内联 `SmallVec` 后分配大降，但 build 退化约 25%、深链 build 约 41% 至 60%，
根因是每条命令按值搬运几百字节的帧与列表。用户要求分配按实际调用次数衡量，不假设 glibc 的 malloc/free 行为。

## 可选方案

| 方案 | 证据 | 优点 | 代价 / 风险 |
|---|---|---|---|
| 回退内联小向量 | [参数值表示](../topics/argument-value-representation.md) | build 回到原状 | 丢掉 copy、drop 的大幅收益与分配削减 |
| 原地处理：不建单命令列表、两栈、`Rc` 结果槽、Drop 原地 drain、复制副本自始为 `Rc` | [构建、复制、析构遍历去掉中间列表与按值搬运](../topics/build-traversal-in-place.md) | 收回回退并转为净收益 | 组号数值可能变化；多一个栈 |
| 子块写时复制共享 | 未做 | 复制更省 | 改变可观察语义：副本必须有新组号，共享子块会让两个副本的子项同组 |

## 决定与理由

采纳原地处理。分步实测：原地帧把 build-real 从 +25% 拉到比内联前快 4.5% 至 5.8%；两栈与原地 drain 后 drop −20% 至 −28%；
复制深链 433 → 221 µs。部分步骤是与 lexer 或 grammar 改动合测的，主题里写明了哪些归因是推断。
组号的具体数值不属于兼容契约（用户：“行为是parser兼容莫不是字节级兼容”），同组、异组结构保持。

## 后果

- 收益：见主题数据表。
- 代价：接受第一步之后深链 build 仍比内联前慢 6% 至 17% 的中间状态，直到两栈一步收回；`CmdList::move_from` 删除；
  测试里的组号偏移断言改为结构断言。
- 对使用方的影响：无 API 变化；transcript 与差分不变。

## 什么情况下值得重新考虑

- `Command` 或 `CmdList` 的内联布局显著变小（例如不再内联 `SmallVec`），搬运成本下降，两栈的复杂度可能不再划算。
- 需要在构建期间让子列表被共享（出现弱引用以外的观察者），`Rc::get_mut` 的前提不再成立。
- 用户改变组号语义的约束，或要求复制共享未修改的子块。
