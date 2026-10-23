# 决策：lexer 把词直接写进语法的待定栈，`Token` 不再带载荷

- 状态：采纳（2026-10-08 以提交 `6cf4b83` 入库）
- 日期：隔离实验始于 2026-10-06 23:21（+0800，实现者会话开始时间），主树合入与复测在其后，提交于 2026-10-08 00:39（+0800）
- 决定者：按预先登记的保留规则由实现者决定，主线程合入并复测
- 涉及代码：`src/command/parser/lexer.rs`（`Token`、`next_token`、`append_word`）、`src/command/parser/grammar.rs`
  （`read_token`、`fill_lookahead`、词动作）、`src/command/arg_string.rs`（`from_window_into`）、`src/command/parser/tree.rs`（布局测试）

提交信息：`perf(parser): construct word payloads in pending argument slots`，5 个文件。

## 背景

按源码行采样转发停顿后，解析里最大的一块在 token 交接：lexer 分几次写完 32 B 的 token，语法马上整块读走，再 `mem::take`
词压进待定栈（`fill_lookahead` 占停顿采样 39.7%，工作记录摘要）。同一次测量否定了“缩小语法帧”。数据见
[交接处的转发停顿](../topics/store-forwarding-handoffs.md)。

## 可选方案

| 方案 | 证据 | 优点 | 代价 / 风险 |
|---|---|---|---|
| 缩小语法帧 | 帧相关停顿约 5%，上限 < 1%（推断） | | 收益太小，见 [否决缩小语法帧](reject-grammar-frame-shrink.md) |
| 词直接写进待定栈尾槽，`Token` 无载荷 | 隔离工作树 load −3.11% / −3.04%；主树 −3.66% / −3.85% | 构造后不再搬 24 B 词；`Token` 32 → 1 B | 引入“lookahead 是词时载荷在尾槽”的阶段性所有权不变量 |
| sink 做成独立调用（首版） | load −1.27% / −2.36%，long-args 解析 +8.82% | 改动最小 | 调用开销加回读刚写好的槽 |
| 无块命令的词直接写 arena | 撤回，见 [撤回无块命令词直接写 arena](withdraw-direct-arena-words.md) | | 带块命令要把词挪回待定栈 |

## 决定与理由

采纳调整版：`append_word` 只把取得尾槽（`Vec::push_mut`）这一步强制内联，窗口构造留在不内联的 `from_window_into`。
主树合入时不照搬隔离工作树补丁里保留的按值 `from_window`，直接删掉，`from_window_into` 成为唯一的窗口构造规则。
主树 12 轮短协议的两个 load 区间都整体为负，满足保留规则；差分 475,320 次 0 不一致；`just verify --full` 通过属于工作记录摘要，原始报告已删除。
隔离工作树与主树是不同二进制，两组数字分开报告。

## 后果

- 收益：主树 load −3.66% [−4.06%, −3.26%] / −3.85% [−4.35%, −3.35%]；隔离工作树解析 default −7.95%、synthetic −6.55%，synthetic 解析停顿 −38%。
- 代价：净增约 160 行；读语法时要记住词在待定栈尾部、由动作弹出，`CommandScope::discard` 不截断待定词。
- 对使用方：无 API、语义变化。

## 什么情况下值得重新考虑

- 语法要支持在词与动作之间再读一个 token（会打破“弹出后立刻 `shift`”的阶段性所有权）。
- `Vec::push_mut` 在 nightly 上改名或移除。
- 新布局下复测 [撤回的块槽原地写](withdraw-direct-arena-words.md) 或 PGO 时，发现内联边界需要整体调整。
