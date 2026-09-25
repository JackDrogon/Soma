# 性能压测工具包

本目录是 Soma 性能工作的自包含压测与诊断工具：两个 tmux binary 的交替 A/B 采集、
短命 CLI 往返的 `perf stat`/`perf record`/bpftrace 观测，以及把结果变成可读对比的
summarizer。当前性能优化已暂停，待重写完成后再用同一套场景、参数与口径继续；
这里记录的场景参数与计时边界就是既有数字的测量契约，不得为了“新优化”悄悄改动。
暂停时的各端点现状、已做的优化与教训见 [性能优化复盘](../../docs/perf-optimization-review.md)。

工具只依赖本仓库的 `tests/perf/`、`tests/e2e/check-pty.py` 与 `tests/lib/sandbox.sh`，
不读取、导入或哈希任何 git-ignored 目录中的文件。所有被测进程都在 bwrap 私有环境中运行，
使用私有 socket，不连接或清理开发者正在使用的 tmux server。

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
  locale `C.UTF-8` 可用。`run-ab.py` 与 `profile-cli-roundtrip.sh` 都经 `tests/lib/sandbox.sh`
  构造 sandbox，sandbox 不可用时直接失败，不回退到宿主执行。
- `profile-cli-roundtrip.sh` 另需 `perf`（`stat|sys|record|faults|wake` 模式）或 `bpftrace`
  （`bt` 模式），并能 `sudo -n` 无交互执行它们。
- 固定 C tmux 参照链接 ncurses/libevent，运行它时必须显式传库路径（见下文），
  runner 不会从宿主隐式继承 `LD_LIBRARY_PATH`。
- **CPU 调频策略决定结果能否比较。** 在 `schedutil` 下，每次短命 CLI 会被 `sugov:N`
  内核线程抢占约 100 次，A/B 结论会在轮次之间翻转；`performance` 下这类抢占归零、
  延迟约减半。`run-ab.py` 把每种 governor 的 CPU 数记录在 `run.json` 的
  `host.scaling_governors`，summary 首行也会打印。不同 governor 下的结果不得相互比较；
  若为测量临时切换了 governor（需用户授权），结束后必须恢复为测量前的设置。

## 通用测量条件

每条记录都是一次独立的 bwrap 调用，条件固定为：

- 终端 80x24，`TERM=screen`，`LANG`/`LC_ALL`/`LC_CTYPE=C.UTF-8`，`SHELL=/bin/sh`，
  `BENCH_WORKERS=1`；私有 `HOME`、`TMPDIR`、`TMUX_TMPDIR`；server 以 `-f /dev/null` 启动并关闭 status。
- 每个配置 1 条 warmup + 5 条 measured 记录（`--records` 可减少 measured 数，只用于 QA）；
  warmup 不进入 summary。
- `prlimit --core=0 --as=8589934592 --nofile=4096`，单条记录 175 秒上限，超时即整轮失败。
- 每个 pair 前有 5 秒 quiet window：窗口两端都不得出现 `cargo`、`rustc`、`tests/verify.sh`、
  `upstream/run-regress.sh`、`just verify` 或其他测量 driver；每条记录结束后再检查一次，
  发现冲突则该记录作废、整轮失败。
- P95 是 nearest-rank（`workload.percentile`），在一侧全部 measured 操作合并后计算。
- 证据写盘在计时窗口之外：命令完成/回收或观察到 PTY marker/尺寸先于延后的 evidence 落盘
  （`timing_boundary_revision = explicit-workload-ready-before-latency-v2`）。

## 场景

`workload.py` 的场景与参数如下；`run-ab.py` 的三个配置集只调度其中一部分。

| 场景 / 配置 | 负载与参数 | 产出指标（`sample.json` 的 `metrics`） | 所属配置集 |
| --- | --- | --- | --- |
| `idle` / `panes-clients-1`、`-8`、`-32` | N 个 `exec sleep 120` pane 各配一个已 attach 的 client，观察 1 秒 | `server_cpu_percent`、`client_cpu_percent`、server/client RSS 与 FD、`host_busy_percent` | 无 |
| `throughput` / `single-pane`、`four-panes` | 总计 16 MiB，按 pane 数均分；`emit` 每次写 64 KiB、不间隔；每 5 ms `list-panes -a -F '#{pane_dead}'` 轮询直到全部 pane 结束（20 秒上限）；`remain-on-exit on` | `bytes`、`duration_seconds`、`bytes_per_second`、`server_cpu_seconds`、`peak_server_rss_kb`（轮询采样的 VmRSS 峰值）、`kernel_peak_server_rss_kb`（结束时的 VmHWM）、`host_busy_percent` | `throughput` |
| `slow-consumers` / `control` | pane 以 64 KiB/20 ms 输出 8 MiB；一个 `-C` control client 先显式 `pause`/`continue` 该 pane，之后其 stdout 不再读取；同时另一 client 做 20 次 `display-message -p`，间隔 40 ms | `other_client_latency_ms`（20 个）、`other_client_p95_ms`、`control_stdout_pipe_pending_bytes_max`、`control_stream_bytes_drained` | `latency`、`slow-control` |
| `slow-consumers` / `pipe` | pane 全速输出 1 MiB 到 `pipe-pane -O`，消费者每 5 ms 读 4096 B；同时 20 次 `display-message -p`，间隔 30 ms；核对消费者恰好收到 1 MiB | `other_client_latency_ms`（20 个）、`other_client_p95_ms`、`consumer_duration_seconds` | `throughput`、`latency` |
| `lifecycle` / `pane-job-peer-timer` | 各 20 次：`split-window`+`kill-pane`、`run-shell /bin/true`、短命 `display-message` peer、`run-shell -d 0.01` 定时器 | server FD 是否回到基线（`fd_returned_to_baseline`、`server_fd_delta` 及 settle 观察） | 无 |
| `latency` / `output-resize-input-timer` | `interactive` pane 每 5 ms 输出 64 B 行（约 12.8 KB/s），等 ready marker 后开始计时；20 次输入（写入 attached PTY，等 `ACK:` 回显）；20 次 resize（97x31 与 80x24 交替，SIGWINCH 后用 `display-message` 轮询到新尺寸）；20 次 `run-shell -d 0.02` 定时器（等其 `set-option` 生效） | `input_latency_ms`、`resize_latency_ms`、`timer_latency_ms`（各 20 个）及各自 P95、`timer_overshoot_p95_ms` | `latency` |

`idle` 与 `lifecycle` 保留在 driver 中，但目前没有配置集调度它们。

三个配置集（每集约 3 分钟，5 条 measured 记录时）：

| `--set` | 配置 | 用途 |
| --- | --- | --- |
| `latency` | latency、slow pipe、slow control | 交互延迟与慢消费者对其他 client 的影响 |
| `throughput` | single-pane、four-panes、slow pipe | 吞吐、server CPU、RSS |
| `slow-control` | slow control | 单独重复 control 背压端点 |

## A/B 采集

`run-ab.py` 先把 `--a`、`--b` 复制为 `OUTPUT/bin/{A,B}/tmux` 的 0555 快照，并记录 SHA-256；
每个 pair 前后都会重新核对快照与工具文件的身份，任何变化都会终止运行。然后每侧做一次
metadata 采集（`-V`、环境），再按配置逐 pair 运行。pair 的先后顺序在整个调度上交替：
第奇数个 pair 为 A→B，第偶数个为 B→A（配置之间不重置）。任何失败都不重试。

```bash
# Soma 当前 release 对比另一个冻结的 Soma 构建，latency 集。
tests/perf/run-ab.py --set latency \
  --a "$OLD_BINARY" --a-label old \
  --b "$PWD/target/release/tmux" --b-label new \
  --output "$PWD/_ref/tmp/perf-ab-latency-1"

# 同样的两边，throughput 集，使用新的输出目录。
tests/perf/run-ab.py --set throughput \
  --a "$OLD_BINARY" --a-label old \
  --b "$PWD/target/release/tmux" --b-label new \
  --output "$PWD/_ref/tmp/perf-ab-throughput-1"

# 固定 C tmux 参照放在 B 侧，summary 中 + 表示 C 更慢。
tests/perf/run-ab.py --set latency \
  --a "$PWD/target/release/tmux" --a-label soma \
  --b "$C_TMUX" --b-label c-tmux \
  --b-ld-library-path /home/linuxbrew/.linuxbrew/Cellar/ncurses/6.6/lib:/home/linuxbrew/.linuxbrew/Cellar/libevent/2.1.13/lib \
  --output "$PWD/_ref/tmp/perf-ab-vs-c-1"

# 快速 QA：1 warmup + 1 measured，约 30 秒。
tests/perf/run-ab.py --set slow-control --records 1 --a "$A" --b "$B" --output "$PWD/_ref/tmp/perf-ab-qa-1"
```

`--output` 必须是尚不存在的新目录（父目录须存在）。输出结构：

```text
OUTPUT/run.json                 schema soma-perf-ab-v1；status collecting|captured|failed
OUTPUT/failure.json             仅失败时：异常类型、消息与 traceback
OUTPUT/bin/{A,B}/tmux           只读快照
OUTPUT/pairs/pair-NNN/          quiet window 进程快照、gate receipt、pair-complete
OUTPUT/{A,B}/invocations/       每次调用的 argv、stdout/stderr、receipt、事后进程快照
OUTPUT/{A,B}/evidence/          driver 写的 environment.json、measurement-policy.json、
                                <scene>/<configuration>-{warmup,record-NN}/sample.json 等
```

`run.json` 记录配置集、每配置 measured 数、完整 schedule、两侧的 label、源路径、
`ld_library_path` 与快照身份（含 `sha256`）、`host`（uname、CPU 数、loadavg、governor 分布）
以及工具文件身份。`sample.json` 的字段名与历史记录一致，旧证据仍可对照；其中
`dispatch.variant` 沿用 driver 词汇：A 为 `baseline`，B 为 `candidate`。

退出码：`0` 仅当 `run.json` 为 `captured`；`75` 为 quiet window 或记录后发现冲突进程
（主机忙，稍后换新目录重跑）；`1` 为记录失败或校验不通过；`2` 为参数、输出目录、
binary 或身份问题；`130`/`128+信号` 为中断。任何未 `captured` 的运行都返回非零。
在 shell 中包装时，必须在命令结束后**立即**保存 `$?`：写成
`echo "$(date) rc=$?"` 会记录 `date` 的退出码而不是 runner 的。

一个配置集 5 条记录约 3 分钟，超过 240 秒的前台限制，应以有明确总 deadline 的
detached 后台任务运行，不要占住交互会话。

## 读 summary

```bash
tests/perf/summarize-latency.py "$OUTPUT"
tests/perf/summarize-throughput.py "$OUTPUT"
```

两者都先要求 `run.json` 为 `captured` 且记录数完整，否则拒绝输出；只汇总该运行实际采集的配置
（`slow-control` 集只有 control 端点，throughput summarizer 会拒绝它）。首行给出两侧 label、
快照 SHA-256 前 12 位、配置集、measured 数和 governor。

- latency：每个端点列出 A/B 的 avg 与 P95（合并该侧全部 measured 操作）、
  `Δavg%`/`Δp95%` = B 相对 A 的变化，**`+` 表示 B 更慢**；`A faster k/N` 为逐记录平均值
  A 更低的记录数。
- throughput：`A +x%` 为 A 的聚合吞吐（总字节 / 总时长）相对 B 的变化，`+` 表示 A 更快、
  即 B 更慢；`server cpu` 为每条记录 server CPU 秒的均值；`peak rss` 为各记录采样峰值的最大值；
  slow pipe 一行的 `B vs A` 同样是 `+` 表示 B 更慢。

单轮 5 对的差异在 `schedutil` 下常见 ±10% 的轮间翻转；方向需多轮一致、`A faster` 计数一致
才可作为结论。

## CLI 往返剖析

`profile-cli-roundtrip.sh` 在一个私有 bwrap server 上执行 `--count` 次短命 CLI
（`display`：`display-message -p -t =bench: '#{window_width}x#{window_height}'`；
`show`：`show-options -gqv @missing-option`），用 perf `--control` fifo 的 ack 开关测量窗口，
setup 与 teardown 不计入。client 计数挂在 sandbox 内的 driver 上（子进程继承计数器），
server 单独 attach。

| `--mode` | 采集 |
| --- | --- |
| `stat` | task-clock、cycles、instructions、context-switches、cpu-migrations、page-faults |
| `sys` | 各类 syscall 的进入次数（`raw_syscalls`、recvmsg/sendmsg/epoll_wait/…） |
| `record` | on-CPU 采样，4999 Hz，DWARF 调用栈 |
| `faults` | 每个用户态缺页及其数据地址 |
| `wake` | 每次 8 字节 `write`（eventfd 唤醒）及其 DWARF 调用栈 |
| `bt` | 运行 `BT_PROG` 指定的 bpftrace 程序（`$1` 为 server host pid，`$2` 为 sandbox pid namespace inode） |

| `--load` | 负载 |
| --- | --- |
| `none` | 空闲 pane（`exec sleep 600`） |
| `control` | 与 slow control 场景相同：64 KiB/20 ms 输出 8 MiB，`-C` client 先 pause/continue、之后不读 |
| `throughput` | 与 single-pane 吞吐场景相同：全速输出 16 MiB，每 5 ms `list-panes` 轮询；忽略 `--count`，耗时写入 `throughput-ns.txt`，每次轮询记录 server 与 emitter 最后所在 CPU（`cpus.txt`） |

`--delay SECONDS` 让 CLI 之间间隔执行，并把每次往返耗时（ns）写入 `cli-ns.txt`。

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

# 固定 C tmux：同样追加 --ld-library-path（值同上）。
# bpftrace：程序经 BT_PROG 传入。
BT_PROG="$(cat tests/perf/bpf/cli-segments.bt)" timeout 200 bash tests/perf/profile-cli-roundtrip.sh \
  --binary "$BIN" --mode bt --count 50 --output "$PWD/_ref/tmp/cli-bt-1"
```

`summarize-stat.py [LABEL=]RUN_DIR...` 只接受 `--mode stat` 的目录，不允许在一次汇总里混合
CLI 循环与 `--load throughput`；未写 `LABEL=` 时以 binary SHA-256 前 12 位分组。

- CLI 循环：每行 `server_instr=…k server_cyc=…k server_us=… server_cs=… client_instr=…M client_ms=…`，
  均为除以 `--count` 后**每次 CLI** 的 server 指令数、cycles、task-clock 微秒、上下文切换，
  以及 client 侧（CLI 进程本身）指令数与 task-clock 毫秒；最后按 label 输出 `MEAN` 行。
- `--load throughput`：每行 `server_instr=…M cycles=…M task_ms=… cs=… duration_ms=…`，
  为整个 16 MiB 排空过程的 server 总量与 `throughput-ns.txt` 的耗时。

bpftrace 程序：

| 文件 | 输出 |
| --- | --- |
| `bpf/cli-segments.bt` | 每次 CLI 的往返分段（exec→connect、accept、首个 sendmsg、server 接收/处理/回复、client 收尾，单位 µs）及 server recvmsg 次数 |
| `bpf/offcpu.bt` | 每个短命 client 的生命周期、off-CPU 总时长、切出次数与最长 off-CPU，以及按切出内核栈汇总的 off-CPU 时间 |
| `bpf/server-mem-calls.bt` | server 的 memset/memmove/memcpy/malloc/calloc/realloc 调用次数、字节数，及 ≥256 B 调用的大小与调用栈 |
| `bpf/server-memcopy-calls.bt` | 同上但直接 probe 本机 libc 选中的 AVX2 实现（IFUNC 按名 probe 只命中 resolver）；偏移绑定本机 libc build ID `066527e4…`，换 libc 须重新取偏移 |

需要完整用户栈（`ustack`、`record`、`wake`）时使用 `cargo build --locked --profile profiling`
的 frame-pointer 构建（见 `docs/perf.md`）；profiling 构建的数字不能冒充普通 release 的对比结果。

## 规则

- 测量期间绝不运行 Cargo 或完整回归；quiet window 会让该轮失败，事后发现冲突也会作废记录。
- 读结果前先确认 `run.json` 的 `status` 为 `captured`（summarizer 也会拒绝其他状态）；
  失败目录不续写、不覆盖，重跑使用新目录。
- 一次 A/B 只改变一个因素，A 与 B 使用相同 profile 与构建条件。
- 只保留净收益为正的改动：目标端点多轮方向一致地改善，且其他端点、server CPU 与 RSS 无回退；
  无收益或方向不稳的改动回退。
- 记录 governor；不同 governor 或不同主机的结果不相互比较。
- 单个配置集约 3 分钟；超过 240 秒的运行使用有界的 detached 后台执行。

## 确定性测试

```bash
python3 tests/perf/test_run_ab.py
python3 tests/perf/test_summarize.py
```

它们用假 driver 与合成目录覆盖参数校验、交替顺序、quiet window 失败时的非零退出与
`run.json` 失败标记、记录后冲突作废、子进程失败不重试、快照身份变化、prlimit/sandbox argv、
超时与中断的子进程回收，以及三个 summarizer 的计算与拒绝条件；不启动 tmux server，也不需要 bwrap。
