# 决策：内存池、输出树整体 arena、全局分配器替换、运行时 SIMD 分派都未做

- 状态：待定（未实施，没有对照实验）
- 日期：2026-10-05 至 2026-10-06
- 决定者：主线程按设计判断决定；输出 arena 与运行时分派需用户另行决定
- 涉及代码：无

## 背景

用户最初要求从第一性原理和热点两个方向研究整体加速，包括 zero copy、SIMD、内存池，并明确：
“内存的malloc和free也是过于严重了，这里不要做使用glibc的malloc/free的假设”，
“这里的内存池我是允许全局和thread local的，因为这是必须要的才能达成目标”。

**更正**：栈安全主题的早期记录写“全局 / thread_local 池被禁止”。用户之后明确允许，“禁止内存池”不是最终约束；
最终没用池是设计判断，不是授权限制。原理见 [`Rc` 共享所有权与无法池化](../fundamentals.md)、[分配次数与触达内存](../fundamentals.md)。

## 可选方案

| 方案 | 证据 | 状态 | 为什么没做 |
|---|---|---|---|
| 全局或 thread_local 内存池 | 扁平解析树之后 load 每命令约 1.22 次 malloc、0.07 次 realloc（LD_PRELOAD 调用计数，不是计时） | 未做 | 剩余分配主要是结果本身的 `Rc<CmdList>`、长词的共享存储和根列表扩容；安全 Rust 无法把 `Rc` 本体放进自定义池。解析侧的分配已由 arena 覆盖（推断，没有池的对照实验） |
| 输出命令树整体放进一块 arena | 无 | 未做 | 需要自定义分配器（`unsafe impl Allocator`），与 crate 级 `unsafe_code = "deny"` 冲突；要用户另行决定 |
| 替换全局分配器（例如 mimalloc） | 无 | 未做 | 影响整个程序而非 parser；用户要求不假设特定分配器，单看 parser 收益不足以做此决定 |
| 运行时 SIMD 分派（例如 AVX2 宽路径） | 无 | 未做 | 仓库不设 `target-cpu`；bench 继承本机全局 `target-cpu=native`，实际是 Zen 3 AVX2 代码生成，没有测过 generic ISA 下的表现 |

证据：[工作记录摘要](../../../scripts/perf/parser-pipeline/experiments/defer-memory-pool-and-output-arena/data/record-summary.md)、
[扁平解析树之后的分配计数](../../../scripts/perf/parser-pipeline/overall/data/flat-tree-checkpoint/alloc-per-command.txt)。

## 决定与理由

四项都没做。现存的分配次数表只说明剩余分配已经很少，**不能**推出这些方案“已被实验证伪”；它们只是没有实验。

## 后果

- 收益：无。
- 代价：结果树的 `Rc` 分配与析构仍在 load、copy、drop 的成本里（copy 的 op 归因里 malloc/free 族约 19%，含计时外析构，工作记录摘要）。
- 对使用方：无。

## 什么情况下值得重新考虑

- 用户批准在审计过的边界使用 `unsafe`（输出树 arena），或标准库稳定提供安全的 arena 型分配器接口。
- 结果类型不再需要 `Rc` 共享（例如块列表改成按值持有），此时池化或 arena 才有对象可放。
- 项目决定支持 generic ISA 的发布构建，需要在没有 `target-cpu=native` 时补回 SIMD 收益。
- 分配器在目标平台上明显慢于本机（用户要求不假设 glibc），需要在该平台上测分配占比。
