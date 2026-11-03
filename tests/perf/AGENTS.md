# tests/perf

独立的性能测量与诊断工具，不是功能验收入口，也不属于 `verify`。用法见 [README.md](README.md)，
测量契约见[性能压测场景与测量契约](../../docs/perf-workloads.md)，方法论见[性能工程指南](../../docs/perf.md)。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `run-ab.py`、`ab_run.py` | A/B 调度与 `run.json`；完整性检查、记录读取与共享指标计算 |
| `workload.py`、`pane_workload.py` | 场景、参数与计时边界；pane 内的确定性负载 |
| `summarize-latency.py`、`summarize-throughput.py` | A/B 对比输出 |
| `regress-check.py` | 四部分 A/B、A/A 采集与带 noise 判定的回归报告 |
| `profile-cli-roundtrip.sh`、`summarize-stat.py`、`bpf/` | CLI 往返剖析、计数换算与 bpftrace 程序 |
| `test_run_ab.py`、`test_summarize.py`、`test_regress_check.py` | 确定性单测，不做实际测量 |

## 约束

- 场景参数、计时边界与采集/汇总口径以 `docs/perf-workloads.md` 为准；改动前先读，不悄悄改变既有数字的测量契约。
- 工具只依赖本仓库的 `tests/perf/`、`tests/e2e/check-pty.py` 与 `tests/lib/sandbox.sh`，不读取、导入或哈希 git-ignored 目录中的文件。
- 普通 release 的 A/B 结果与 profiling 构建的诊断数字分开报告。
- `--output` 必须是尚不存在的新目录；失败结果不续写、不覆盖，重跑换新目录。
- 不同 CPU governor 下的结果不可比较；临时切换 governor 要用户授权，结束后恢复。
- `perf`/bpftrace 经 `sudo -n` 运行，只属于可选的剖析路径。
