# 决策：用自有的 niche 打包小字节串替代 hipstr

- 状态：采纳
- 日期：2026-10-06；随 2026-10-06 的三主题提交入库（见[总览](../README.md)的落地改动清单）
- 决定者：实现者按约束决定（用户此前授权引入 hipstr，未要求保留它）
- 涉及代码：`src/command/arg_string.rs::{ArgString, Repr, Inline, InlineLen, ArgString::from_window_into}`

## 背景

交接处改成直接持值之后，纯解析里剩下最大的两处转发停顿是 hipstr 内联构造后的回读与 grammar 把词包装入栈。
hipstr 的类型没有可供外层枚举使用的 niche，`ArgValue`、`ParseArgument` 都是 32 B，每次包装都多一次标签写和随后的宽读。
约束：crate 级 `unsafe_code = "deny"`；可以用 nightly；不改 parser 层面的可观察行为。

## 可选方案

| 方案 | 证据 | 优点 | 代价 / 风险 |
| --- | --- | --- | --- |
| 保留 hipstr | [参数值表示](../topics/argument-value-representation.md) | 不写新代码 | 每词一次变长 memmove 与包装停顿 |
| 自有串，窗口构造内联 | 同上，逐步计数 | 少一次调用 | 实测更慢：编译器拆写，宽读停顿更多 |
| 自有串，`repr(C)` 长度在后 + 窗口构造 `inline(never)` | 同上 | 24 B、niche、调用方只搬整值 | 约 200 行自写代码；性能依赖布局与内联写法 |
| 其它成熟小字符串库 | 未逐个评估 | | 需要 niche 恰好落在长度字节，且支持定宽窗口构造；当时未找到契约匹配的方案（推断） |

## 决定与理由

采用自有串的最终写法。起决定作用的证据：逐步计数里只有“`inline(never)` 窗口构造”同时降低 cycles 和 STLI
（纯解析 cycles −9.2%、STLI −26.1%），Criterion 交错纯解析 −7.7~10.2%、long-args −34.7%、load −5.4~5.9%。
两个内联版本都比 hipstr 慢，所以“换掉 hipstr”本身不是收益来源，构造方式才是。

## 后果

- 收益与数据：见[参数值表示](../topics/argument-value-representation.md)。
- 代价：自有代码与布局测试要维护；删除 hipstr 及 16 个只被它引用的传递依赖，typos 的两条例外随之删除。
- 对使用方的影响：无公开行为变化。

## 什么情况下值得重新考虑

- 工具链升级后，`ArgString`、`ArgValue`、`ParseArgument`、`Option<ArgValue>` 不再都是 24 B（布局测试会失败），或 SROA 不再拆写内联构造
  （届时可以复测内联版本）。
- 出现契约匹配的成熟库：niche 在长度字节、≤23 字节内联、`Rc` 共享长词、支持定宽窗口写入。
- 词长分布变化，长词占多数，内联表示不再是主路径。
- 有了需要 `Send` 的共享（`Rc` 改 `Arc` 会改变克隆成本，需复测）。
