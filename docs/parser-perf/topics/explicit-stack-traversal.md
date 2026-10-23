# 命令树构建、打印、复制与析构的显式栈

> 已落地。实测（阶段计时）：深链构建与打印消除主要超线性成本；实测（受限栈回归）：完整生命周期不再随树深度增长原生调用栈。接受当时模板复制的常数回退。

## 为什么做

用户要求“保证不管多少层都不会栈溢出”，同时优化相关性能；[验证与失败摘要](../../../scripts/perf/parser-pipeline/explicit-stack-traversal/data/validation.md)保留引语、方案边界与历史验收。

实测（失败阶段与计数）：[受限栈红基线](../../../scripts/perf/parser-pipeline/explicit-stack-traversal/data/stack-baseline.txt)的 14 项在 2 MiB worker 中为 3 PASS / 11 FAIL；失败都有 SIGABRT / stack overflow，而非 OOM 或 timeout。问题不仅在 build，还包括已构建树的 print/copy、raw AST 清理、共享子树最后引用释放。负载位置见[业务模型](../workload-model.md)。

## 原理

推断：根因是拥有型递归结构把数据深度映射到调用深度。显式栈把它转成堆上路径状态；在拥有边界先拆开子引用再释放空壳，可以统一覆盖正常退出、错误和共享图最后一条边。解释见[递归、显式栈与 Rc 共享所有权](../fundamentals.md)。

性能与安全是两条证据链：安全由受限栈场景验证，速度由各阶段 timer 验证。32 MiB benchmark 线程只是让旧版可测，不能作为修复证明。打印目标为按访问节点与实际生成字节推进，堆路径随深度增长；日志开启时旧契约要求的输出本就可能超线性，不承诺低于输出量的成本。

历史假设是关闭日志仍在宏外遍历整树、打印每层复制/扫描子树、复制帧宽搬运增加常数成本；对立假设包括分配器释放顺序或日志宏参数无条件求值。宏参数无条件求值已被代码推翻；分配器实验只剩摘要，不能普遍排除所有分配器影响。

## 做法

历史方案保留 Vec/Rc 表示，不引入 arena 或 visitor 框架：

| 边界 | 处理与不可丢失的语义 |
| --- | --- |
| raw AST | 历史 `ParseCommand::Drop` 取出参数工作列表，子命令先排空再空析构；错误清理也走此边界 |
| build | 列表、命令、别名续点统一驱动；左到右 DFS；保留行号遗留、分组、别名副作用与 NO_ALIAS 错误恢复 |
| 日志树访问 | 日志关闭先返回；启用时显式 DFS 与单路径 prefix，保留顺序和输出量 |
| print | 单 Vec 输出与显式帧；每个 Args 保留自己的判空/NUL 作用域，不在退出时重扫整个子树 |
| template-copy | 参数游标遇块暂停，由唯一列表复制机展开；保留逐边复制、flags 重建、模板顺序和元数据 |
| 最后引用释放 | Args 的 positional 与 flag 子列表边都排空；共享节点仅减引用，独占节点拆开后浅释放；Weak 不阻止最后强引用展开 |

当前[构建器](../../../src/command/parser/tree.rs)、[列表所有权边界](../../../src/command/cmd.rs)与[参数游标/打印机](../../../src/command/arguments.rs)已继续演进：raw AST 为[扁平 arena](flat-parse-tree-arena.md)，其旧迭代 Drop 不再存在；最终列表仍有迭代 Drop，以 `Rc::get_mut` 走独占快路径，Weak 阻挡时回到 `Rc::try_unwrap`。不要把历史“只用 try_unwrap”当当前逐行实现。

开启日志、共享图、局部 NUL、四种根 print flags 与模板链式替换需要持续回归；子列表始终用空 flags 和自身 Utf8State。通用验证与冻结双边步骤见[维护入口](../maintenance.md)，本主题只使用生命周期组：

```sh
SOMA_CRITERION_OUT="$PWD/_ref/tmp/parser-perf/lifecycle-new" \
  timeout --signal=TERM --kill-after=2s 230s \
  just bench-parser -- '^(build|print|copy|drop)-current/' --noplot
```

按[正式基准说明](../../../benches/README.md)拆分阶段可保持有界；当前树含后续优化，重跑不是复现历史 AFTER。整理未执行基准或产品测试。

## 数据

实测（同会话冻结 BEFORE 重放对照的阶段计时，非随机配对）：[生命周期中心估计与各侧区间](../../../scripts/perf/parser-pipeline/explicit-stack-traversal/data/lifecycle.csv)及[机器/身份/边界](../../../scripts/perf/parser-pipeline/explicit-stack-traversal/data/measurement.md)。单位 µs，每侧 30 samples；下表只列中心估计，完整各侧 95% CI 在 CSV。不是收益比值 CI。

| 阶段 | 64 层：旧 → 栈安全版 | 512 层：旧 → 栈安全版 | 2499 层：旧 → 栈安全版 |
| --- | ---: | ---: | ---: |
| build | 234.30 → 28.875 | 20233 → 216.61 | 785700 → 1028.9 |
| print/plain | 37.538 → 5.0124 | 1023.7 → 40.171 | 22151 → 183.45 |
| copy | 9.3608 → 11.785 | 79.068 → 85.548 | 360.03 → 395.87 |
| unique final drop | 7.1989 → 6.4338 | 66.220 → 53.237 | 316.99 → 276.24 |

深链 build 约 764×、print 约 121×，由上述点估计求比；不能拆成“日志守卫贡献了多少”。AFTER 同时含小复制帧和[原子日志检查](disabled-log-check.md)。copy 中心估计回退约 26% / 8% / 10%，不是把所有输入称为“只慢 10%”。

实测（回归结果，历史报告摘要）：[实现者验证摘要](../../../scripts/perf/parser-pipeline/explicit-stack-traversal/data/validation.md)记录 14/14 深栈通过、固定转录不变；原 full verify 报告已删除，只有工作记录摘要，本次未独立复验。

## 影响与取舍

推断：闭合的所有权边界比只在顶层手工清理更可靠，错误路径不另造析构规则。代价是显式续点、游标和堆帧；不降低 grammar 上限，不靠增大产品栈或泄漏规避深度。共享 DAG 按边复制，不 memoize；否则改变既有行为。

copy 的旧常数回退接受理由和重审条件见[显式栈决策](../decisions/adopt-explicit-stack-traversal.md)；后续[分配削减](command-tree-allocation-cuts.md)改善了复制量级，但不能用后续组合成绩改写当时取舍。任意深度栈安全不等于无限堆、无限模板展开或无限日志输出。

## 本篇的弯路与失败

| 尝试或判断 | 结果 | 防线 |
| --- | --- | --- |
| 增大测试栈绕过旧 build 溢出 | 只能测量，不能修产品 | 独立子进程、明确小栈、阶段 TRACE |
| ESCAPED 每层指数转义 | 更正：只改当前分隔符，子层为空 flags | 先查真实输出规则，再讨论复杂度 |
| 拆两小复制栈即可消除回退 | 历史摘要未见改善 | 看帧构造、sret 和宽读，而非只看栈数量 |
| 改释放顺序解释所有 copy 回退 | 摘要中的 allocator 配置实验未消除差距 | 对立假设受控区分，不普遍化特定分配器 |
| SmallVec 栈与强制内联 | 撤回，旧记录更慢 | 代码布局/内联不是免费的，真实负载复测 |
| 普通 profiler 受权限或 ISA 限制 | Valgrind SIGILL，perf 权限阻塞，报告管线曾 exit 141 | 限定自有 PID、明确授权、区分采集成功与管线失败 |

[撤回内联复制栈的历史摘要](../../../scripts/perf/parser-pipeline/experiments/withdraw-inline-copy-stack/data/history.md)保留缺失证据说明。原 perf/annotate 已清理，转发停顿归因在本交付中标为推断，不伪造采样定案。
