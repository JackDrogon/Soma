# 性能压测工具包

本目录提供两个 tmux binary 的交替 A/B 采集、短命 CLI 的 perf/bpftrace 剖析和结果汇总；不属于功能验收入口。

## 文件

| 文件 | 作用 |
| --- | --- |
| `run-ab.py` | 交替 A/B runner：冻结两个 binary 的只读快照，按配置集逐 pair 调度 `workload.py`，写 `run.json`。 |
| `workload.py` | 单条记录的测量 driver（在 bwrap 内运行）：全部场景、参数与计时边界。 |
| `pane_workload.py` | pane 内的确定性负载：`emit`（定量输出）、`interactive`（持续输出并回显输入）、`consume`（慢速 pipe 消费者）。 |
| `ab_run.py` | A/B summarizer 与回归检查共用的完整性检查、记录读取和指标计算。 |
| `summarize-latency.py` | 延迟端点的 A/B 对比。 |
| `summarize-throughput.py` | 吞吐、server CPU、峰值 RSS 与 slow pipe 延迟的 A/B 对比。 |
| `regress-check.py` | 四部分 A/B、A/A 采集与带 noise 判定的回归报告。 |
| `profile-cli-roundtrip.sh` | 在一个私有 server 上跑 N 次短命 CLI 往返（可叠加负载），用 perf 或 bpftrace 只观测测量窗口。 |
| `summarize-stat.py` | 把 `profile-cli-roundtrip.sh --mode stat` 的输出换算成每次 CLI 的 server/client 计数。 |
| `bpf/*.bt` | `profile-cli-roundtrip.sh --mode bt` 使用的 bpftrace 程序。 |
| `test_run_ab.py`、`test_summarize.py`、`test_regress_check.py` | 确定性单元测试；不启动 server、不需要 bwrap。 |

## 前提

- Linux x86_64；`/usr/bin/bwrap`、`/usr/bin/prlimit`、`/usr/bin/timeout`、`/usr/bin/python3`，
  locale `C.UTF-8` 可用。
- `profile-cli-roundtrip.sh` 另需 `perf`（`stat|split|sys|record|insn|cycles|faults|wake` 模式）或 `bpftrace`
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

## 回归检查

在同一台空闲主机上比较两个相同 profile 的冻结 binary；不要与构建或其他测量并行运行。
完整检查依次采集 `ab-throughput`、`ab-latency`、`aa-throughput`、`aa-latency`，默认每配置 5 条 measured 记录，
另有 warmup。A/A 的两侧使用同一个 A binary 和同一个 library path，label 为 `a`、`a-again`。
一次完整检查约 5 分钟（throughput 两段各约 50 秒，latency 两段各约 95 秒），每段都能放进单条 240 秒以内的命令；
输出根目录的父目录必须存在，根目录本身可以已存在。

```bash
# 一个命令采集并报告；退出 1 表示至少一项回退。
just perf-regress "$OLD_BINARY" "$NEW_BINARY" "$PWD/_ref/tmp/perf-regress-1"

# 也可分段采集到同一个根目录；--part 可一次指定多个，也可重复使用。
R="$PWD/_ref/tmp/perf-regress-split-1"
python3 -B tests/perf/regress-check.py run --a "$OLD_BINARY" --b "$NEW_BINARY" --output "$R" \
  --part ab-throughput
python3 -B tests/perf/regress-check.py run --a "$OLD_BINARY" --b "$NEW_BINARY" --output "$R" \
  --part ab-latency
python3 -B tests/perf/regress-check.py run --a "$OLD_BINARY" --b "$NEW_BINARY" --output "$R" \
  --part aa-throughput aa-latency
python3 -B tests/perf/regress-check.py report "$R"
```

需要动态库时，给 `run` 显式传 `--a-ld-library-path "$A_LIBS"` 和 `--b-ld-library-path "$B_LIBS"`；
`--records N`（1..5）传递给每个部分，只用于 QA 的少量记录。分段时保持 binary、library path、records、主机和 governor 一致。
已 `captured` 的部分会跳过，不会改写；存在但未完成、失败或缺少 `run.json` 的部分会报错，需换新输出根目录，
不能覆盖失败证据。`report` 拒绝缺少部分或记录不完整的输入。

报告首先打印四部分的 binary label/hash、records 与 governor，再按 endpoint/statistic 输出一张表：

- throughput 的 `single-pane`、`four-panes`：聚合 MB/s（总 bytes / 总 duration）与每条记录平均 server CPU seconds。
- throughput 的 slow pipe，以及 latency 集的全部端点：合并全部 measured 操作后的 avg、nearest-rank p95，单位 ms；
  slow pipe 在两个配置集里分别列出，不混合两次采集。
- `A`、`B` 是该统计量的值；`Δ% = (B/A - 1) × 100`，MB/s 取相反数，因此 **正数始终表示 B 更差**。
  例如 100 MB/s → 90 MB/s 是 `+10%`，10 ms → 9 ms 是 `-10%`。A 为零、B 非零时变化显示为 `inf`。
- `A-better k/n` 是严格优于 B 的 paired record 数；CPU 比秒数、吞吐比速率，延迟按本行的 avg 或 p95 比较。
  相等不算任一侧获胜。
- `noise%` 是 A binary 三组记录（A/A 的两侧，以及 A/B 里的 A 侧）两两之间同一 endpoint、同一 statistic 的
  `Δ%` 绝对值的最大者。只用 A/A 一对会低估记录间波动大的端点（延迟尾部、慢消费者下的往返）；A/B 的 A 侧是同一
  binary 的第三次采集，不增加测量时间，跨部分比较还包含了部分之间的漂移，因此估计偏保守。
- `Δ% > noise%`、A 至少赢 `n-1` 对且 B 一对都不赢时为「回退」；对称地，`-Δ% > noise%`、B 至少赢 `n-1` 对且
  A 一对都不赢时为「改进」；其他情况（包括恰好等于 noise）均为「噪声内」。允许对面赢一对时，两边毫无差别也有
  约 1/5 的机会在单个端点上满足，16 行里几乎每次都会误报；不许对面赢，相当于 p ≤ 1/32 的符号检验，平局仍允许一对。
  任一行回退时退出 1，否则退出 0；采集错误直接返回非零。

**限制**：三份噪声样本仍不是稳定的噪声分布，判定也不是完整的显著性检验；5 对记录分辨不出比记录间波动更小的变化，
「噪声内」不等于性能完全相同。不同主机、governor 或构建条件下的记录不能作此对比。
RSS 不在本报告的判定指标内，仍可用 `summarize-throughput.py` 单独查看。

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
# 同一负载，指令与周期按用户态 / 内核态分开计数：先判断差异是角色自己的代码还是它请求的内核工作。
timeout 200 bash tests/perf/profile-cli-roundtrip.sh --binary "$BIN" --mode split --count 1 \
  --load throughput --output "$PWD/_ref/tmp/tput-split-1"
# 按工作量（用户态指令，周期 400009，帧指针调用图）采样，用 profiling 构建；两个构建可以逐函数比较样本数。
# 周期更短会被 kernel.perf_event_max_sample_rate 限速而静默丢样（`perf report --stats` 里有 THROTTLE）。
# binary 在 sandbox 里映射为 /tmp/work/bin/tmux，report 时用 --symfs 指向一个放了同一 binary 的目录。
timeout 200 bash tests/perf/profile-cli-roundtrip.sh --binary "$PROFILING_BIN" --mode insn --count 1 \
  --load throughput --output "$PWD/_ref/tmp/tput-insn-1"
# 同样的调用图按用户态周期采样（周期 100003）：指令数相同而周期不同（原子操作、cache 与分支未命中）时看代价落在哪。
timeout 200 bash tests/perf/profile-cli-roundtrip.sh --binary "$PROFILING_BIN" --mode cycles --count 1 \
  --load throughput --output "$PWD/_ref/tmp/tput-cycles-1"
# 固定 C tmux 追加 --ld-library-path（值同上）；bpftrace 程序经 BT_PROG 传入。
BT_PROG="$(cat tests/perf/bpf/cli-segments.bt)" timeout 200 bash tests/perf/profile-cli-roundtrip.sh \
  --binary "$BIN" --mode bt --count 50 --output "$PWD/_ref/tmp/cli-bt-1"
```

## 确定性测试

```bash
python3 tests/perf/test_run_ab.py
python3 tests/perf/test_summarize.py
python3 tests/perf/test_regress_check.py
```

## 延伸阅读

- [测量契约](../../docs/perf-workloads.md)：场景、计时边界、输出与退出码、汇总解释、确定性测试覆盖。
- [性能工程指南](../../docs/perf.md)；当前优化暂停，端点现状与教训见[性能优化复盘](../../docs/perf-optimization-review.md)。
