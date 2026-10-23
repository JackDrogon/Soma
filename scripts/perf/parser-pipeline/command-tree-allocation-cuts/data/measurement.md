# 分配削减后的生命周期测量

来源：2026-10-05 分配削减最终报告和该目录 `*-before.log`、`*-final.log`；CSV 提取中心估计及各侧 95% CI，统一 µs。before 是同会话重放的原递归版本，不是仅完成栈安全的版本，after 是组合结果。

- 最终二进制 SHA-256：`69054be1511dde72e2210a4dfcc64585e3f700c79beffe09a1d7fa732faab84d`。
- `source-after.tar` SHA-256：`ce323941b62fe6a4be4673e1146d1fa1cac6262e75052f6bd6172cc70b5927f8`；二进制和 tar 未入库。
- 基线身份、阶段计时边界及机器同栈安全归档。Linux x86_64、EPYC 7R13、nightly-2026-09-24、Criterion 0.8.2、opt3/thin LTO/单 codegen unit，CPU 7、schedutil、32 MiB bench 线程，30 samples/1 s/2 s/95% CI。
- 生命周期树准备特意每条命令建一个 `Rc<[u8]>` 文件名，与 BEFORE 每条命令一份 BString 的分配数相同，不把 setup 优化当作 timed 收益。
- 工作记录称 copy 持平（±7%）；正确表达是中心估计 −6.83% 至 +5.18%，没有统计等价试验，不能把小回退说成零回退。
- 与更早栈安全 AFTER 的跨会话中心估计比，build 变化为 −14.11% / −10.32% / −14.12%，不支持“再快 14–20%”的同会话因果结论。最终对原递归版的表格仍有效。
- 原始分配计数未保存于此主题：结构上少掉的 Box、文件名复制、空目标缓冲分配是代码证据，不声称已测出每命令 malloc 数。
- 全门禁摘要：Cargo 2392/2392、上游 151/151，PASS、partial=false，无 FLAKY。原始 verify 报告于 2026-10-07 删除，只能称工作记录摘要。
