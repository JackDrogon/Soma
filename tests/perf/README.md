# 性能压测工具包

本目录提供两个 tmux binary 的交替 A/B 采集、短命 CLI 的 perf/bpftrace 剖析和结果汇总；不属于功能验收入口。

## 文件

| 文件 | 作用 |
| --- | --- |
| `run-ab.py` | 交替 A/B runner：冻结两个 binary 的只读快照，按配置集逐 pair 调度 `workload.py`，写 `run.json`。 |
| `workload.py` | 单条记录的测量 driver（在 bwrap 内运行）：全部场景、参数与计时边界。 |
| `pane_workload.py` | pane 内的确定性负载：`emit`（定量输出）、`interactive`（持续输出并回显输入）、`consume`（慢速 pipe 消费者）。 |
| `ab_run.py` | 两个 A/B summarizer 共用的 `run.json` 完整性检查与记录读取。 |
| `summarize-latency.py` | 延迟端点的 A/B 对比。 |
| `summarize-throughput.py` | 吞吐、server CPU、峰值 RSS 与 slow pipe 延迟的 A/B 对比。 |
| `profile-cli-roundtrip.sh` | 在一个私有 server 上跑 N 次短命 CLI 往返（可叠加负载），用 perf 或 bpftrace 只观测测量窗口。 |
| `summarize-stat.py` | 把 `profile-cli-roundtrip.sh --mode stat` 的输出换算成每次 CLI 的 server/client 计数。 |
| `bpf/*.bt` | `profile-cli-roundtrip.sh --mode bt` 使用的 bpftrace 程序。 |
| `test_run_ab.py`、`test_summarize.py` | 确定性单元测试；不启动 server、不需要 bwrap。 |

## 前提

- Linux x86_64；`/usr/bin/bwrap`、`/usr/bin/prlimit`、`/usr/bin/timeout`、`/usr/bin/python3`，
  locale `C.UTF-8` 可用。
- `profile-cli-roundtrip.sh` 另需 `perf`（`stat|sys|record|faults|wake` 模式）或 `bpftrace`
  （`bt` 模式），并能 `sudo -n` 无交互执行它们。
- 固定 C tmux 参照链接 ncurses/libevent，必须显式传库路径（见下文），runner 不会从宿主隐式继承 `LD_LIBRARY_PATH`。

## A/B 采集

在仓库根目录运行；`--output` 使用父目录已存在、输出目录尚不存在的路径。
以下为独立示例；汇总时将 `OUTPUT` 指向对应输出目录。

```bash
# Soma 当前 release 对比另一个冻结的 Soma 构建，latency 集。
tests/perf/run-ab.py --set latency --a "$OLD_BINARY" --a-label old \
  --b "$PWD/target/release/tmux" --b-label new --output "$PWD/_ref/tmp/perf-ab-latency-1"
# 同样的两边，throughput 集，使用新的输出目录。
tests/perf/run-ab.py --set throughput --a "$OLD_BINARY" --a-label old \
  --b "$PWD/target/release/tmux" --b-label new --output "$PWD/_ref/tmp/perf-ab-throughput-1"
# 固定 C tmux 参照放在 B 侧，summary 中 + 表示 C 更慢。
tests/perf/run-ab.py --set latency --a "$PWD/target/release/tmux" --a-label soma --b "$C_TMUX" --b-label c-tmux \
  --b-ld-library-path /home/linuxbrew/.linuxbrew/Cellar/ncurses/6.6/lib:/home/linuxbrew/.linuxbrew/Cellar/libevent/2.1.13/lib \
  --output "$PWD/_ref/tmp/perf-ab-vs-c-1"
# 快速 QA：1 warmup + 1 measured，约 30 秒。
tests/perf/run-ab.py --set slow-control --records 1 --a "$A" --b "$B" --output "$PWD/_ref/tmp/perf-ab-qa-1"
tests/perf/summarize-latency.py "$OUTPUT"
tests/perf/summarize-throughput.py "$OUTPUT"
```

## CLI 往返剖析

```bash
# 每侧 300 次 CLI 的 perf stat，A/B 交替各做 4 轮，然后汇总。
for i in 1 2 3 4; do
  for v in old new; do
    bin=$OLD_BINARY; [ "$v" = new ] && bin=$NEW_BINARY
    timeout 200 bash tests/perf/profile-cli-roundtrip.sh --binary "$bin" \
      --mode stat --count 300 --output "$PWD/_ref/tmp/cli-stat-$i-$v"
  done
done
tests/perf/summarize-stat.py old=_ref/tmp/cli-stat-{1,2,3,4}-old new=_ref/tmp/cli-stat-{1,2,3,4}-new
# 16 MiB 吞吐负载下的 server 计数。
timeout 200 bash tests/perf/profile-cli-roundtrip.sh --binary "$BIN" --mode stat --count 1 \
  --load throughput --output "$PWD/_ref/tmp/tput-stat-1"
# 固定 C tmux 追加 --ld-library-path（值同上）；bpftrace 程序经 BT_PROG 传入。
BT_PROG="$(cat tests/perf/bpf/cli-segments.bt)" timeout 200 bash tests/perf/profile-cli-roundtrip.sh \
  --binary "$BIN" --mode bt --count 50 --output "$PWD/_ref/tmp/cli-bt-1"
```

## 确定性测试

```bash
python3 tests/perf/test_run_ab.py
python3 tests/perf/test_summarize.py
```

## 延伸阅读

- [测量契约](../../docs/perf-workloads.md)：场景、计时边界、输出与退出码、汇总解释、确定性测试覆盖。
- [性能工程指南](../../docs/perf.md)；当前优化暂停，端点现状与教训见[性能优化复盘](../../docs/perf-optimization-review.md)。
