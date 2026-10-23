# 决策：flag 判定用编译期掩码，菜单参数用游标，分组打印的早退放到调用方

- 状态：采纳
- 日期：2026-10-06
- 决定者：按预先登记的保留规则由实现者决定
- 涉及代码：`src/command/arguments.rs`（`FlagRules`、参数回调签名、`parse_into`）、`src/command/cmd.rs`
  （`REGISTERED_COMMANDS`、`parse_entry`）、`src/command/cmd_display_menu.rs`（`cmd_display_menu_args_parse`）、
  `src/command/parser/tree.rs`（`ListBuilder` 调用点、`print_group`）

## 背景

构建侧剩下的是算法层面的重复工作：flag 每个字符线性扫模板；菜单参数每个位置从 0 重走三元组（O(n²)）；
安静模式下仍调用分组打印。数据见 [构建侧算法](../topics/build-flag-mask-and-menu-cursor.md)。

## 可选方案

| 方案 | 证据 | 优点 | 代价 / 风险 |
|---|---|---|---|
| flag 规则作为新字段写进 202 处 spec 字面量 | 未做 | 无需注册表视图 | 改 202 处，易错 |
| 在注册表边界 const 派生掩码，字面量不动 | load −1.01% / −0.60%（与打印早退合测） | 模板仍是唯一事实源 | `parse_into` 变大，停顿 +5.45% |
| 菜单游标 | 增量 cycles −2.8~3.0%，指令 −3.6% | O(n²) → O(n) | 每个回调多一个参数 |
| 不做 | | | |

## 决定与理由

三项都采纳。flag 与打印早退的合测满足保留规则（两个 load 区间都低于 0，其余组上界 < +2%）；菜单游标的增量 ABBA 在两个真实 build
负载上两个候选都快于两个基线。模板作为唯一事实源，避免在字面量里维护第二份规则。

## 后果

- 收益：load 约 −1%；菜单命令的分类成本不再随参数数平方增长。
- 代价：`parse_into` 3,662 → 4,441 B；flag 与打印早退无法分别归因。
- 对使用方：无 API、语义变化；错误文本与优先级由 23,552 次对照测试钉住。

## 什么情况下值得重新考虑

- tmux 上游引入非 ASCII 字母数字的 flag（128 位掩码不够或语义变化）。
- 参数回调需要随机访问而不是按位置单调递增（游标前提失效）。
- 要单独衡量 flag 掩码的收益时，拆开重测。
