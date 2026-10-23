# 决策：lexer 与语法按输入源类型单态化，File 入口冷分离

- 状态：采纳
- 日期：2026-10-06
- 决定者：按预先登记的保留规则由实现者决定，主线程合入
- 涉及代码：`src/command/parser/lexer.rs`（`CharacterSource`、`BufferInput`、`FileInput`、`Lexer<S>`）、
  `src/command/parser/grammar.rs`（`Parser<S>`）、`src/command/parser/mod.rs`（`Context::parse`、`parse_characters`、`parse_file`）

## 背景

热查询里每次都要判断 File/Buffer 标签，约占 synthetic 解析 3M op。递归下降重写时曾决定“输入源用 enum 加方法，不引入 trait”，
那时没有性能证据。数据见 [输入源按类型单态化](../topics/source-monomorphization.md)。

## 可选方案

| 方案 | 证据 | 优点 | 代价 / 风险 |
|---|---|---|---|
| 保持运行时标签 | | 一份代码 | 每个字符的分派 |
| 单态化，不分冷热 | 解析 −9.7~10%，但 long-args Criterion +5.41% | 消掉分派 | File 实例被内联进 `Context::parse`，函数近乎翻倍 |
| 单态化，File 入口 `#[cold] #[inline(never)]` | 解析 −10.8% / −10.4%，load −5.8%，long-args +0.64% | 热函数回到 7,655 B | `.text` +23.9 KB；多一个类型参数 |

## 决定与理由

采纳冷分离版。两个核心解析负载的最慢候选仍比最快基线快约 10%；long-args 回到 2% 预算内。转发停顿 +19% 没有阻止采纳，
因为净 cycles 与前端事件都改善，收益来源是分派和前端。这条决定更正了递归下降重写时“不引入 trait”的选择，
trait 仍是 parser 私有。

## 后果

- 收益：解析约 −10%，load 约 −6%。
- 代价：`.text` +23,872 B；转发停顿上升；File 路径没有单独测收益。
- 对使用方：无 API 变化。

## 什么情况下值得重新考虑

- 加入第三种输入源，或逐行读文件成为热路径。
- `nm -C --size-sort` 显示 `Context::parse` 又变成约 15 KB（编译器重新把 File 实例吞进来）。
- 要压缩二进制体积时，23.9 KB 的代价变得重要。
