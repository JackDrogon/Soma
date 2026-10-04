# 性能工具局部约束

## 概览

`tests/perf/` 是独立的性能测量与诊断工具，不是功能验收入口，也不属于 `verify` 门禁。
用法、测量条件、输出结构与退出码只以 [README.md](README.md) 为准；全局方法论见
[性能工程指南](../../docs/perf.md)。bwrap 与通用隔离规则由上级 `tests/AGENTS.md` 负责。

## 定位

| 关注点                          | 入口                                              |
| ------------------------------- | ------------------------------------------------- |
| A/B 调度与 `run.json`           | `run-ab.py`                                       |
| `run.json` 完整性检查与记录读取 | `ab_run.py`                                       |
| 场景、参数与计时边界            | `workload.py`                                     |
| pane 内确定性负载               | `pane_workload.py`                                |
| A/B 对比输出                    | `summarize-latency.py`、`summarize-throughput.py` |
| CLI 往返剖析与计数换算          | `profile-cli-roundtrip.sh`、`summarize-stat.py`   |
| bpftrace 程序                   | `bpf/*.bt`                                        |
| 确定性单元测试                  | `test_run_ab.py`、`test_summarize.py`             |

## 局部约束

- README 中的场景参数与计时边界是既有数字的测量契约；改动前先读 README，不得悄悄改口径。
- 普通 release 的 A/B 结果与 `profiling` 构建的诊断数字分开报告，后者不能冒充前者。
- A/B `--output` 必须是尚不存在的新目录，父目录须已存在。
- 失败结果不续写、不覆盖；重跑一律换新目录。
- 不同 CPU governor 下的结果不可比较。临时切换 governor 需用户授权，结束后恢复原设置。
- `perf`/bpftrace 经 `sudo -n` 运行，只属于可选剖析路径，不是 A/B runner 的前提。
- 确定性测试从仓库根运行，不做实际测量： `python3 tests/perf/test_run_ab.py` 与
  `python3 tests/perf/test_summarize.py`。
