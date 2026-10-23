# 手写递归下降替代表驱动解析

> 已落地。实测（同口径计时，非随机配对）：深块纯解析中心估计下降 59.18%；结构更易阅读，兼容证据来自特征测试和冻结旧实现差分，而非全输入证明。

## 为什么做

用户要求“手写递归下降……保证和c的效果100%解析上兼容……尽量rust native化，并且度量性能”，并先补测试。随后明确要求用 Criterion 排除深块构建耗时，再把基准迁入仓库；[用户引语与正式测量身份](../../../scripts/perf/parser-pipeline/recursive-descent-rewrite/data/measurement.md)保留这些边界。

目标不是换一个语法库，而是让规则、副作用时机、诊断和栈上限可读且可验证。负载包括配置、默认按键绑定、条件语句、长参数和深块；权重尚无生产统计，不能用微基准几何平均代表启动或交互收益，见[业务模型](../workload-model.md)。

## 原理

推断：显式规则和单 token lookahead 去掉表查询/规约调度成本；堆帧让语法嵌套不映射到原生调用栈。这里改变的是执行工作与栈空间界，不是放宽输入上限。基础解释见[递归与显式栈、测量边界](../fundamentals.md)。

历史预测是 grammar 更快、含 build 的深块测量仍可能不变；对立假设是 lexer、构建或析构占优，主流程重写未必改善端到端。早期结果确实显示含 build 的深块接近不变；改用拥有型 AST 返回值后才能单独比较解析。缺少原始预登记实验卡，以上为当时记录的整理，不伪装事前预测。

适用条件：同一固定语法、字节输入与副作用顺序，具体收益只在归档的 Linux x86_64、固定 nightly 与 CPU 条件下成立。长词、文件输入、不同编译器或负载分布可能改变收益，见[适用范围](../scope.md)。

## 做法

代码阅读顺序：[入口与 Context](../../../src/command/parser/mod.rs) → [词法边界](../../../src/command/parser/lexer.rs) → [帧与语法动作](../../../src/command/parser/grammar.rs) → [别名与构建](../../../src/command/parser/tree.rs)。历史重写删表驱动骨架，按 Statements／Commands／Condition 的 `step` 推进嵌套，保留 `stack_height` 对旧 bison 栈的记账。

必须保留的规则：

| 契约 | 实现关注点 |
| --- | --- |
| 首个错误优先 | lexer 已给诊断时，后续 syntax error 不覆盖 |
| 赋值与条件动作时机 | 在读下一个 token 之前完成，不把 lexer 当独立预切词步骤 |
| 命令行号 | 按原规则读取后继 token 后取值，失败同样写回行号和 flags |
| 语法上限 | 移进、空规约增高，检查早于赋值动作；不能只数嵌套层数 |
| buffer/file 差异 | signed-char EOF、getc/ungetc 与读错误契约保持 |

实测（代码比对与边界计数）：[旧实现边界探测](../../../scripts/perf/parser-pipeline/recursive-descent-rewrite/data/depth-boundaries.txt)保留单行 `%if` 9996、多行 `%if` 4998、单行块 2499、跨行块 1999、参数 9996、多行 `%elif` 3331、单行 `%elif` 4997 的边界及失败位置。栈上限语义不因实现换成堆帧而消失。

更正：“两种输入源封闭，所以不引入 trait”只描述重写时点；当前已有 `CharacterSource`，后续性能理由见[输入源单态化](source-monomorphization.md)。原递归 AST 也已被[扁平解析树](flat-parse-tree-arena.md)替代，不能把历史代码形状当当前结构。

正式重测使用[基准计时契约](../../../benches/README.md)和[通用维护步骤](../maintenance.md)。本主题的过滤命令如下，整理本身未运行基准：

```sh
SOMA_CRITERION_OUT="$PWD/_ref/tmp/parser-perf/recursive-descent-new" \
  timeout --signal=TERM --kill-after=2s 230s \
  just bench-parser -- lex-grammar-ast --noplot
python3 scripts/perf/parser-pipeline/recursive-descent-rewrite/summarize.py
```

前者应使用全新运行目录；当前 descent 已含后续优化，不能重建此表的历史候选。历史 [Instant harness](../../../scripts/perf/parser-pipeline/recursive-descent-rewrite/reference/parser_bench.rs)、[差分 harness](../../../scripts/perf/parser-pipeline/recursive-descent-rewrite/reference/parser_diff.rs)和[包含 AST 清理的旧适配补丁](../../../scripts/perf/parser-pipeline/recursive-descent-rewrite/reference/pin-parser-grammar-only.patch)仅作参考，不编译。

## 数据

实测（同口径 Criterion 计时，非随机配对）：下表来自[正式估计与各侧区间](../../../scripts/perf/parser-pipeline/recursive-descent-rewrite/data/criterion.csv)，单位 µs；括号为各侧 95% CI。每侧 30 samples，保留正常关闭日志检查，当时仍取 logger 锁。收益列是点估计比值，不是比值置信区间或显著性检验。

| 负载 | 表驱动 | 递归下降 | 点估计耗时变化 |
| --- | ---: | ---: | ---: |
| 默认 308 绑定合成配置 | 1111.07 [1105.46, 1118.76] | 705.41 [646.93, 776.42] | −36.51% |
| 示例配置 | 49.148 [48.941, 49.481] | 24.009 [23.985, 24.036] | −51.15% |
| 合成约万行配置 | 31626.74 [31423.41, 31827.13] | 16443.34 [16279.37, 16677.49] | −48.01% |
| 深块 2499 层 | 1915.30 [1905.73, 1930.59] | 781.76 [778.52, 786.37] | −59.18% |
| 单行条件 9996 层 | 6874.18 [6816.33, 6976.93] | 4621.79 [4581.57, 4706.11] | −32.77% |
| 多行条件 4998 层 | 3925.63 [3886.05, 3975.46] | 2471.33 [2417.43, 2553.61] | −37.05% |
| 9996 个参数 | 1768.25 [1745.49, 1802.43] | 653.08 [628.73, 689.45] | −63.07% |

实测（计数与输出比对）：[差分汇总](../../../scripts/perf/parser-pipeline/recursive-descent-rewrite/data/differential.csv)为八个 seed，各 59,415 次，共 475,320 次、零不一致；深输入共 320 次，其中 154 次报告 memory exhausted。覆盖打印、诊断、输入写回与环境；深输入只比较顶层 plain 打印。基线是固定 C 契约的旧 Soma 表驱动移植，不是本轮重新运行 C 二进制。

更正：[历史手写计时](../../../scripts/perf/parser-pipeline/recursive-descent-rewrite/data/hand-timed.txt)的 319 应为 308；`parse_config` 含 build 与返回列表清理，旧 grammar-only 含 AST Drop。深块的 0.984 只能描述该混合口径，不能证明解析器持平。隔离原型固定 `log_enabled=false`，与正式锁检查、后续[原子日志检查](disabled-log-check.md)均不混算。

## 影响与取舍

采用理由与重审条件见[递归下降决策](../decisions/adopt-recursive-descent.md)。推断：阅读路径和契约定位更直接；代价是显式维护 grammar 动作和旧栈高记账。性能数字不包含命令执行、server、PTY 或实际配置加载 I/O，也不承诺所有输入完全等价。

[验证摘要](../../../scripts/perf/parser-pipeline/recursive-descent-rewrite/data/measurement.md)保留特征测试与全门禁成绩；原始 verify 报告已删除，不把历史摘要说成本次通过。大线程栈仅用于旧基准的计时外清理，不是产品栈安全证明。

## 本篇的弯路与失败

| 尝试或判断 | 结果 | 防线 |
| --- | --- | --- |
| 直接拿 parse_config 评价 parser | 混入 build/drop，误把深块持平当解析持平 | 先定义结果生命周期，再验证 routine 返回值 |
| grammar-only 返回命令数 | AST 在返回前释放 | 返回拥有型 wrapper，timer 停止后再释放 |
| 隔离原型去掉日志探针后迁入成绩 | 配置不同，不能复用比值 | 正式入口保留真实日志，并重采独立报告 |
| 深输入逐层记录打印 | 超时来自记录器，不是 parser | 顶层打印与独立拓扑预检分开，明确覆盖缺口 |
| fixture 缺失、拿到过期零测试二进制 | 前者 panic，后者未运行目标 | 输入入库；以编译报告 executable 为准，防零测试 |
| 随机生成器大多未知命令 | 成功路径覆盖不足 | 分开有效/无效语料，保留结果分布 |

以上失败来自[测量与历史验证摘要](../../../scripts/perf/parser-pipeline/recursive-descent-rewrite/data/measurement.md)及归档 harness；完整会话导出不入库。
