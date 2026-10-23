# 关闭日志时用原子标志代替互斥锁检查

> 已落地。实测（代码比对）：`log_enabled()` 不再获取 logger 锁；没有独立 A/B 数据，不报告这项的加速百分比。

## 为什么做

命令词法、构建和模板复制反复检查日志是否打开。日志文件关闭时，本应立即跳过日志，却仍通过 logger 互斥锁回答“无文件”。归档的[提交身份与代码证据](../../../scripts/perf/parser-pipeline/disabled-log-check/data/code-evidence.md)记录改动和证据限制。它属于[业务模型](../workload-model.md)中的普通关闭日志运行，不是开启大日志的吞吐优化。

## 原理

推断：低成本镜像状态避免每次只读检查的锁获取/释放；其必要条件是 File 所有权与写入仍由锁保护，镜像不是数据发布协议。基础解释见[依赖可见与热检查成本](../fundamentals.md)。

假设是重复互斥锁检查构成可削减固定成本；对立假设是大树遍历、分配或帧搬运才支配总时间。两者可以同时成立。代码比对证明检查机制减少了锁路径，但没有独立计时/计数，无法定量确认对 parser 或 copy 的净贡献。

适用范围：普通关闭日志配置；开启日志仍有格式化与真实 I/O，不声称本项消除了日志写入锁。并发打开/关闭的检查本来不是跨调用事务，不能把 relaxed 镜像当稳定文件句柄。

## 做法

[日志实现](../../../src/app/log.rs)的 `LOG_FILE_OPEN: AtomicBool` 镜像 `LOGGER.file.is_some()`，`log_enabled` 做 `Relaxed` load。成功打开和关闭均在 LOGGER 锁内更新标志及文件状态；失败打开不发布 true。`log_write` 仍在锁内复核真实 file，原子标志不允许无锁访问 File。

`log_debug!` 原本已有门控，关闭日志时不求值格式化参数；不要把本项说成修复宏参数求值。宏外树遍历的入口 guard 是[显式栈与日志树访问](explicit-stack-traversal.md)中的另一项修复。

本实验特有的只读复核命令：

```sh
GIT_MASTER=1 git show 9cbc40c -- src/app/log.rs
```

重测必须冻结“同算法、只改日志检查”的双边，并记录开关配置；通用命令与回归清单见[维护入口](../maintenance.md)。本次整理只读了提交与当前代码，没有新增性能采集。

## 数据

| 证据 | 可支持的结论 | 不能支持的结论 |
| --- | --- | --- |
| [提交与当前代码核对](../../../scripts/perf/parser-pipeline/disabled-log-check/data/code-evidence.md) | 实测（代码比对）：检查从锁获取改原子读取 | 单项耗时、锁调用次数或 cycles 减少比例 |
| [栈安全组合测量](../../../scripts/perf/parser-pipeline/explicit-stack-traversal/data/measurement.md) | 实测（阶段计时）：组合版本的阶段结果 | 将复制帧缩小与原子开关收益拆开 |
| [较早正式 parser 配置](../../../scripts/perf/parser-pipeline/recursive-descent-rewrite/data/measurement.md) | 历史锁检查保留的测量身份 | 与固定 false 原型或原子开关版本混算 |

采样发现 logger 锁/解锁的原始 perf/annotate 已清理，只余记录摘要；归因降为推断。独立计时、PMU 或锁调用计数均未核实。

## 影响与取舍

保留真正的写入互斥锁、错误处理与文件生命周期，只简化高频只读门控。决定与重审条件见[原子日志标志决策](../decisions/adopt-atomic-log-flag.md)。

这也是测量配置分界：[早期纯 parser](recursive-descent-rewrite.md)包含日志锁，隔离原型固定 false，之后是原子读取。任何比较必须同时对齐算法和日志探针配置；不能把探针移除当作产品算法提升。

## 本篇的弯路与失败

| 判断 | 更正 | 防线 |
| --- | --- | --- |
| 关闭日志仍求值宏参数 | 宏原本短路；浪费在检查和宏外遍历 | 区分宏体、检查函数和外围工作 |
| 从合并 AFTER 抽出日志收益 | 同时变更复制帧，无法独立归因 | 单变量冻结对照；无数据就不填百分比 |
| 固定 false 的原型当正式成绩 | 不是真实产品门控 | 日志配置写入测量身份，跨配置不混算 |

本项没有已归档的独立失败实验，不补造计时或显著性结论。
