# 模板快路径、共享文件名、内嵌 Args 与列表缓冲接管

> 已落地。实测（组合阶段计时）：释放改善，复制回到原递归版附近的量级但仍有负载相关小回退；代码上减少重复分配，不宣称未采集的 malloc 次数。

## 为什么做

栈安全后用户问模板复制还能否优化，包括“vector预分配和内存池化，复用entry”，随后要求复用数据结构。先缩减不必要的工作，再决定是否池化；[实验摘要及用户授权更正](../../../scripts/perf/parser-pipeline/command-tree-allocation-cuts/data/experiments.md)保留来源。深链只检验每层成本，不能代表所有模板或宽浅配置，见[业务模型](../workload-model.md)。

## 原理

推断：消除不含模板标记的替换、共享不变元数据、嵌入独占值、接管已有缓冲，减少创建/释放次数与触达内存，不依赖某个 malloc 实现。基础解释见[分配次数与内存触达、Rc 共享](../fundamentals.md)。

历史预测是 copy/drop 改善；对立假设是 Args 内嵌让 Command 变大，默认 Vec 增长或宽搬运抵消收益。中间 print 回退提醒：减少一个 Box 不等于触达内存必然减少。容量策略也必须测量，精确预留不天然优于普通 reserve。

适用条件是结果拥有权不变、文件名同一次输入可共享、字符串模板按顺序替换。深链基准只有少量叶字符串，对“无百分号快路径”的代表性不足，不能用本表证明该项独立收益。

## 做法

| 改动 | 历史落点 | 当前代码与语义 |
| --- | --- | --- |
| 无 `%` 跳过 template_replace | 复制与 args_make_commands 两处循环 | [参数处理](../../../src/command/arguments.rs)每次替换词前重新检查；前一个替换可能带入新标记，不能只检查一次 |
| 文件名共享 | Option<BString> → Option<Rc<[u8]>> | [Context::new](../../../src/command/parser/mod.rs)在输入边界按首个 NUL 截断一次；[Command](../../../src/command/cmd.rs)与复制共用 Rc，原始字节保留 |
| Args 内嵌 | Box<Args> → Args，相关持有者联动 | 当前 Command 仍内嵌 Args；后来又加入[小值与内联容器](argument-value-representation.md)，不要沿用历史尺寸当当前 layout |
| 列表缓冲 | Vec 首次 append 一槽，空目标 swap 接管 | 当前列表已为 SmallVec，首槽显式 reserve 不再存在；`take_commands` 的空目标接管仍在。临时单命令列表被[原地构建遍历](build-traversal-in-place.md)删除 |
| 复制容量 | 保留 reserve，撤回 reserve_exact | 参数与列表复制按源长度 reserve，避免用理论容量替代实测 |

源码与语义边界是实测（代码比对）证据；分配调用净数没有在本主题独立计数，不由耗时倒推。模板测试保留 `%2` 链式引入与 `%%`，文件名测试经真实 parse_config 输入边界；不为旧测试新增产品后门。

重测复用[正式生命周期基准](../../../benches/README.md)与[维护清单](../maintenance.md)。本主题独有的只读数据核对：

```sh
python3 scripts/perf/parser-pipeline/recursive-descent-rewrite/summarize.py
```

新采集写全新 `_ref/tmp/parser-perf/` 目录；当前源码已含后续优化，不能当历史独立候选。本次未跑 build/bench 或产品测试。

## 数据

实测（同会话冻结原递归版重放对最终组合版本的阶段计时，非随机配对）：[最终估计与各侧 95% CI](../../../scripts/perf/parser-pipeline/command-tree-allocation-cuts/data/lifecycle.csv)，[测量身份与 setup 说明](../../../scripts/perf/parser-pipeline/command-tree-allocation-cuts/data/measurement.md)。单位 µs，每侧 30 samples；after 也包含显式栈与日志检查改动，不是本主题单项净提升。

| 阶段 | 64 层：原递归版 → 最终 | 512 层：原递归版 → 最终 | 2499 层：原递归版 → 最终 |
| --- | ---: | ---: | ---: |
| build | 235.14 → 24.800 | 19545 → 194.26 | 765850 → 883.59 |
| print/plain | 34.131 → 5.2374 | 1025.0 → 39.910 | 22406 → 178.77 |
| copy | 9.9203 → 10.201 | 83.522 → 77.821 | 354.76 → 373.15 |
| unique final drop | 7.0999 → 5.2076 | 66.548 → 43.557 | 318.04 → 212.29 |

从同表求比：copy 中心估计 +2.83% / −6.83% / +5.18%；drop −26.65% / −34.55% / −33.25%。更正：旧“持平（±7%）”只描述量级，不是统计等价，深链仍有小回退，不能写零回退。

更正：旧“build 再快 14–20%”不能由最终表独立推出，因为 before 是原递归版。与较早栈安全 AFTER 跨会话点估计之比为约 −14.11% / −10.32% / −14.12%，只作描述，不是同会话单变量净增益；身份差异见[测量限制](../../../scripts/perf/parser-pipeline/command-tree-allocation-cuts/data/measurement.md)。

历史 reserve_exact 的 README 记慢 4–8%，exploration 记 5–9%；原独立表缺失，均未核实。共享文件名中间误预测回退与容量/布局归因也仅余摘要，详见[中间实验](../../../scripts/perf/parser-pipeline/command-tree-allocation-cuts/data/experiments.md)。

## 影响与取舍

采用的都是当前所需的拥有权简化，未引入池。文件名共享延长元数据存活至最后持有者，Args 内嵌扩大命令值，容量接管需保留分组语义；不能只看分配次数。决定与重审条件见[分配削减决策](../decisions/adopt-command-tree-allocation-cuts.md)。

更正：当时“全局/thread_local 池被禁止”后来被用户明确授权替换；用户也要求不依赖 glibc malloc/free 假设。不能继续用禁令或 tcache 拒绝池。后续仍未实现池的具体表示/安全边界见[内存池与输出 arena 决策](../decisions/defer-memory-pool-and-output-arena.md)，不将许可等同于已经实现或有效。

## 本篇的弯路与失败

| 尝试或判断 | 结果 | 防线 |
| --- | --- | --- |
| 无标记快路径在深链上必须明显变快 | 叶字符串太少，没有独立信号 | 代表性语料与模板边界测试分开 |
| 少一份文件名复制必然每组都更快 | 中间 build 回退，未改 setup 也变慢 | 布局是对立解释；原始 PMU 缺失就降级推断 |
| Args 内嵌只减 Box | 历史命令变大，Vec 首 push 多槽增加触达内存 | 同时检查容器容量与对象尺寸 |
| reserve_exact 总比 reserve 好 | 复制实验回退后撤回 | 测总生命周期，不按分配理论排名 |
| 为旧借用文件名入口加测试限定 impl | 源码规则拒绝，类型传播也曾 E0308 | 保持单一真实边界，调用点/fixture 仅契约适配 |
| tcache 已池化，所以不必优化 | 用户明确纠正 | 用调用计数与触达内存，不假设特定分配器 |

原始实验与 gate 部分已删除，[归档摘要](../../../scripts/perf/parser-pipeline/command-tree-allocation-cuts/data/experiments.md)不冒充原报告；本次没有重新确认中间归因。
