# 决策：lexer 按 64 字节块做 SIMD 位图分类，查询只用移位与 `tzcnt`

- 状态：采纳
- 日期：2026-10-06；随 2026-10-06 的三主题提交入库（见[总览](../README.md)的落地改动清单）
- 决定者：方向来自用户（“SIMD有字符串大块映射成数字的比较方式啊”）；写法由实现者按实测决定
- 涉及代码：`src/command/parser/lexer.rs::{ByteBlock::classify, BlockCache::run_length, BlockCache::run_length_across}`

## 背景

整段拷贝之后，lexer 每遇到一个普通字节段都要查表找段尾。逐次 u8x16 比较已被否决（段太短）。约束：只用安全代码
（`std::simd` 可用），可以用 nightly，仓库不设 `target-cpu`、不做运行时分派。

## 可选方案

| 方案 | 证据 | 优点 | 代价 / 风险 |
| --- | --- | --- | --- |
| 256 项常量表逐字节查 | [lexer 主题](../topics/lexer-bulk-copy-and-bitmap.md) | 简单，无 SIMD | 每字节一次查表与分支 |
| 每次调用 u8x16 比较 | [否决逐次 u8x16 扫描](reject-short-run-simd-scan.md) | | 短段上更慢 |
| 64 字节块位图，首版（masked load、查询不内联） | lexer 主题数据 | | 纯解析 +3~11% |
| 64 字节块位图，修正版（补零整块装载、热查询内联、跨块路径不内联） | lexer 主题数据 | 每字节分类一次，查询几条指令 | 新增块缓存不变量；依赖 nightly `portable_simd` |

## 决定与理由

采用修正版。首版变慢时没有直接撤回，而是按用户的要求比较哪里变多、哪里变少：分类本身很便宜，多出来的是 masked load 的逐 lane 展开
和查询函数的调用与簿记。修正后纯解析指令 91.6M → 69.6M、cycles 30.2M → 23.5M（计数），纯解析 −19~22%（配对计时，含同期 arena 预留）。

## 后果

- 收益与数据：见[lexer：自有 scratch、整段拷贝与位图分类](../topics/lexer-bulk-copy-and-bitmap.md)。
- 代价：块缓存与回推字节的交互（有回推时 `plain_position()` 返回 `None`）要靠 Buffer/File 等价测试守住。
- 对使用方的影响：需要 nightly；收益只在 AVX2（Zen 3，`target-cpu=native`）上测过。

## 什么情况下值得重新考虑

- 在不带 `target-cpu=native` 的基线 ISA（SSE2）或其它厂商 CPU 上复测，`u8x64` 拆分后不再比查表快。
- `portable_simd` 的 API 或代码生成变化，块装载重新出现逐 lane 展开（看反汇编里是否只有 `vmovdqu` + `vpcmpeqb`）。
- 仓库决定引入运行时分派或固定 `target-cpu`，可以换更宽或更窄的块。
- 输入以超长单词为主，跨块路径成为热点。
