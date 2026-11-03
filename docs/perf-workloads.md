# 性能压测场景与测量契约

本文规定 `tests/perf/` 的测量条件、场景参数、计时边界与结果解释；工具清单、前提和运行命令见[工具包 README](../tests/perf/README.md)。

## 通用测量条件

每条记录都是一次独立的 bwrap 调用，由 `tests/lib/sandbox.sh` 构造私有环境，使用私有 socket，
不连接或清理开发者正在使用的 tmux server；sandbox 不可用时直接失败，不回退到宿主执行。
条件固定为：

- 终端 80x24，`TERM=screen`，`LANG`/`LC_ALL`/`LC_CTYPE=C.UTF-8`，`SHELL=/bin/sh`，
  `BENCH_WORKERS=1`；私有 `HOME`、`TMPDIR`、`TMUX_TMPDIR`；server 以 `-f /dev/null` 启动并关闭 status。
- 每个配置 1 条 warmup + 5 条 measured 记录（`--records` 可减少 measured 数，只用于 QA）；
  warmup 不进入 summary。
- `prlimit --core=0 --as=8589934592 --nofile=4096`，单条记录 175 秒上限，超时即整轮失败。
- 每个 pair 开始前做一次预检：进程快照里不得出现 `cargo`、`rustc`、`tests/verify.sh`、
  `upstream/run-regress.sh`、`just verify` 或其他测量 driver；每条记录结束后再检查一次，
  发现冲突则该记录作废、整轮失败。预检不等待：记录要等它的 sandbox 及其中所有进程退出后才返回，
  上一 pair 没有残留进程。2026-11-03 之前每个 pair 前先等 5 秒再拍第二次快照，占一次回归检查一半以上的时间，
  而历次运行的快照里从未出现上一 pair 的残留进程，于是去掉。
- P95 是 nearest-rank（`workload.percentile`），在一侧全部 measured 操作合并后计算。
- 证据写盘在计时窗口之外：命令完成/回收或观察到 PTY marker/尺寸先于延后的 evidence 落盘
  （`timing_boundary_revision = explicit-workload-ready-before-latency-v2`）。

`run-ab.py` 把每种 governor 的 CPU 数记录在 `run.json` 的 `host.scaling_governors`，summary 首行也会打印。
不同 governor 或不同主机的结果不得相互比较；调频干扰的既有观察见[性能优化复盘](perf-optimization-review.md#2-场景与指标)。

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

三个配置集（5 条 measured 记录时，throughput 约 50 秒、latency 约 95 秒）：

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

执行时限与调度遵循[仓库规则](../AGENTS.md#构建与产物)。

`--output` 必须是尚不存在的新目录（父目录须存在）；失败目录不续写、不覆盖，重跑使用新目录。
输出结构：

```text
OUTPUT/run.json                 schema soma-perf-ab-v1；status collecting|captured|failed
OUTPUT/failure.json             仅失败时：异常类型、消息与 traceback
OUTPUT/bin/{A,B}/tmux           只读快照
OUTPUT/pairs/pair-NNN/          预检进程快照与 preflight.json、gate receipt、pair-complete
OUTPUT/{A,B}/invocations/       每次调用的 argv、stdout/stderr、receipt、事后进程快照
OUTPUT/{A,B}/evidence/          driver 写的 environment.json、measurement-policy.json、
                                <scene>/<configuration>-{warmup,record-NN}/sample.json 等
```

`run.json` 记录配置集、每配置 measured 数、完整 schedule、两侧的 label、源路径、
`ld_library_path` 与快照身份（含 `sha256`）、`host`（uname、CPU 数、loadavg、governor 分布）
以及工具文件身份。`sample.json` 的字段名与历史记录一致，旧证据仍可对照；其中
`dispatch.variant` 沿用 driver 词汇：A 为 `baseline`，B 为 `candidate`。

退出码：`0` 仅当 `run.json` 为 `captured`；`75` 为预检或记录后发现冲突进程
（主机忙，稍后换新目录重跑）；`1` 为记录失败或校验不通过；`2` 为参数、输出目录、
binary 或身份问题；`130`/`128+信号` 为中断。任何未 `captured` 的运行都返回非零。
在 shell 中包装时，必须在命令结束后**立即**保存 `$?`：写成
`echo "$(date) rc=$?"` 会记录 `date` 的退出码而不是 runner 的。

## 读 summary

两个 A/B summarizer 都先要求 `run.json` 为 `captured` 且记录数完整，否则拒绝输出；只汇总该运行实际采集的配置
（`slow-control` 集只有 control 端点，throughput summarizer 会拒绝它）。首行给出两侧 label、
快照 SHA-256 前 12 位、配置集、measured 数和 governor。

- latency：每个端点列出 A/B 的 avg 与 P95（合并该侧全部 measured 操作）、
  `Δavg%`/`Δp95%` = B 相对 A 的变化，**`+` 表示 B 更慢**；`A faster k/N` 为逐记录平均值
  A 更低的记录数。
- throughput：`A +x%` 为 A 的聚合吞吐（总字节 / 总时长）相对 B 的变化，`+` 表示 A 更快、
  即 B 更慢；`server cpu` 为每条记录 server CPU 秒的均值；`peak rss` 为各记录采样峰值的最大值；
  slow pipe 一行的 `B vs A` 同样是 `+` 表示 B 更慢。

方向需多轮一致、`A faster` 计数一致才可作为结论。一次 A/B 只改变一个因素，A 与 B 使用相同 profile 与构建条件。
只保留净收益为正的改动：目标端点多轮方向一致地改善，且其他端点、server CPU 与 RSS 无回退；
无收益或方向不稳的改动回退。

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
的 frame-pointer 构建，构建与栈质量要求见[性能工程指南](perf.md#构建-profile-与-fp--dwarf)；
profiling 构建的数字不能冒充普通 release 的对比结果。

## 确定性测试

`test_run_ab.py` 与 `test_summarize.py` 用假 driver 与合成目录覆盖参数校验、交替顺序、预检失败时的非零退出与
`run.json` 失败标记、记录后冲突作废、子进程失败不重试、快照身份变化、prlimit/sandbox argv、
超时与中断的子进程回收，以及三个 summarizer 的计算与拒绝条件；不启动 tmux server，也不需要 bwrap。
