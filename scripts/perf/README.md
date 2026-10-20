# Soma 性能观测工具

本目录只提供可复用的、显式限定目标进程的观测入口。工具不会启动或发现 Soma/tmux，
不会附着默认 server，不做 system-wide profile，也不会采集 argv、终端字节或 control payload。
构建、workload 和最终实测仍由调用者在隔离环境中完成。

本轮授权把性能验收安排在功能验收之后，因此这里的入口只用于归因和诊断，不产生也不代表
验收结论。当前产品只有一种事件后端；历史上按 legacy/Tokio 双边对照采集的记录属于那个
时点的证据，不能当作当前源码的性能验收。

例外：子目录 [`parser-pipeline/`](parser-pipeline/README.md) 是命令解析器性能工作的证据归档（处理过的数据、
测量脚本与补丁），服务于 [`docs/parser-perf/`](../../docs/parser-perf/README.md)，不是上述观测入口。

## 工具

| 入口 | 用途 | 输出模型 |
| --- | --- | --- |
| `collect-soma-usdt-bcc.py` | 校验 `soma` provider 的 location/ABI，按组采集 | BPF map 内聚合，结束时写 JSON；无事件流 |
| `trace-pty-syscalls-bcc.py` | 限定一个 PID、一个 TID 和一个 PTY fd 的 `read`/`readv`、调度与 off-CPU 归因 | BPF map 内聚合，JSONL summary；无事件流 |

`_ref/progress/tokio-migration/script/trace-pty-syscalls-bcc.py` 只是旧入口的兼容
wrapper，canonical 实现只有本目录这一份。历史 evidence 和历史脚本不作为这里的运行时依赖。
实验专用的 `record_shape`、diagnose 或 workload driver 不迁入本目录。

## 共同安全边界

- 只对调用者明确提供的、由调用者拥有的 PID 工作。USDT collector 同时校验 real UID、
  `/proc/<pid>/stat` start time、`/proc/<pid>/exe` 和 executable SHA-256；经 `sudo` 调用时以
  `SUDO_UID` 代表原调用者。PID 复用或目标退出会令结果非成功。
- 所有新 evidence 路径必须位于当前 checkout 的 `_ref/` 下。USDT collector 要求 output
  directory 尚不存在并拒绝覆盖；示例使用 `_ref/tmp/`，需要跨会话保留的结果应放到
  `_ref/progress/<topic>/evidence/`。
- 工具不会安装软件、调用 `sudo`、调整 affinity/governor/priority、修改 sysctl，或改变权限策略。
  权限不足时保留错误并退出；是否按本机策略显式授权由操作者决定。
- 两个 BCC 工具均只在内核 map 中聚合，不使用 perf event stream。它们不会记录 terminal
  payload。map update failure、orphan end、begin overwrite 和结束时仍存在的 incomplete pair
  都在 summary 中可见，不能把这些结果静默当作完整样本。USDT 参数读取失败、map 更新失败和
  spawn kind 不匹配或任意 begin overwrite 会令采集非零退出；窗口边缘的 orphan/incomplete
  不自动判为业务故障。
- profiling/USDT build 是插桩构建。它可用于归因，不可冒充无插桩的性能验收结果。

## BCC Python 前提与解释器选择

需要 Linux、已挂载的 tracefs、支持 BPF/USDT 的内核，以及带 Python binding 的 BCC。
不同发行版可能只给 system Python 安装 `bcc`；Homebrew 或 virtualenv Python 未必能 import。
先显式选择解释器并检查，不要让脚本尝试安装依赖：

```bash
cd /path/to/Soma
BCC_PYTHON=/usr/bin/python3
"$BCC_PYTHON" -c 'from bcc import BPF, USDT; print("BCC Python OK")'
"$BCC_PYTHON" scripts/perf/collect-soma-usdt-bcc.py --help
"$BCC_PYTHON" scripts/perf/trace-pty-syscalls-bcc.py --help
```

采集 BPF 通常需要 root 或预先配置的 capabilities/LSM 权限。工具不自动提权。如果本机政策要求
`sudo`，由操作者显式使用非交互或交互命令，例如
`sudo -n /usr/bin/python3 scripts/perf/collect-soma-usdt-bcc.py ...`；失败必须保留，不能改系统
权限来“修好”一次采集。`sudo` 环境必须保留正常的 `SUDO_UID`，否则 root 只允许附着 root-owned
目标。先用 `readelf -n /path/to/tmux` 或 BCC 自带的 `tplist` 工具检查 USDT notes 也可以，
但 collector 仍会自行枚举并验证实际附着 PID 的 probes。

## Soma USDT contract 与 collector

Soma 的 trace contract v2 固定为 provider `soma`，probe name 使用下表中的连字符原名。可选 Cargo
feature 为 `usdt-probes`；feature 关闭时 binary 没有这些 probes，collector 必须以 contract
failure 退出，不能返回空的 PASS。feature 开启但无人附着时，probe 参数求值位于 semaphore
branch 后。准确地说，`usdt 0.6.0` Linux 后端仍执行 volatile `u16` semaphore 读取和条件分支，
不是零指令成本；collector 不从事件数量反推未附着成本为零。

构建可观测 binary 时只加这一个 feature；事件后端只有 Tokio 一种，没有后端选择 feature：

```bash
cargo build --locked --release --features usdt-probes
readelf -n target/release/tmux
```

普通构建不启用 `usdt-probes`；不要把探针正在被tracer启用的结果当作普通构建性能。
角色值为client=1、server=2；spawn kind为pane=1、job=2、pipe-pane=3。

| probe | arguments |
| --- | --- |
| `runtime-start` | `role: u8` |
| `runtime-ready` | `role: u8` |
| `runtime-stop` | none |
| `runtime-stopped` | none |
| `spawn-start` | `kind: u8` |
| `spawn-parent` | `kind: u8, pid: i32, error: i32` |

上述六个 probe 仍是 collector v2 的必需 runtime/spawn 子集，ABI 与分组不变。诊断构建还提供
以下可选的 PTY read correlation 边界；它们不属于现有 collector v2 的 group，需要专用诊断
collector 才能采集：

| optional probe | arguments |
| --- | --- |
| `transport-poll-start` | `slot: u32, generation: u32, epoch: u64` |
| `transport-poll-done` | `slot: u32, generation: u32, epoch: u64, ready: u8`（0 Pending / 1 Ready） |
| `pane-output-consumed` | `slot: u32, generation: u32, epoch: u64` |

`transport-poll-*` 包围 `JobTransport::drive()` future 的每次实际 poll，沿用 executor 提供的
waker，不增加额外 poll 或 yield；poll 序号由 BPF collector 维护。热 I/O 融合之后，只有 job 类
传输（`run-shell`、`if-shell`、popup 等）仍是 `JobTransport` 任务；pane PTY、pipe-pane、control
stdio 与 IPC peer socket 由角色 core 在同步派发里直接服务，**不再经过**这组 probe，因此它们不能
再用来关联 pane PTY 的读取。`pane-output-consumed` 位于匹配 pane owner 的 `Output` event 已被
endpoint 观察之后、pane read turn 之前，表示 core ingestion，不表示 parser 已完成。三项只传 resource identity/epoch 与 readiness 标量，不传 fd、字节、argv、
字符串或其他 payload。普通 feature-off 构建不包含这些调用路径；增加可选 location 不要求为未变的
六项 collector v2 子集改 contract version 或加入兼容 shim。

### v2 已退休的 probe 与 group

旧 `EventHost` runtime（`src/runtime/backend.rs`、`src/runtime/reactor.rs`）是下列 probe 的
唯一调用点。该 runtime 已被物理删除，对应 probe 也一并从 `src/runtime/trace.rs` 移除，
**不保留永不触发的 location**：否则 collector 会把不可达的 probe 读成"本窗口恰好没有事件"。

| 已退休 probe | 原调用点 | 退休原因 |
| --- | --- | --- |
| `wait-start` / `wait-done` | `reactor.rs` `event_loop` 等待 | 角色等待改由 `RoleDriver::wait_for_progress` 的原生 poll 承担，没有等价单点边界 |
| `dispatch-start` / `dispatch-done` | `reactor.rs` callback dispatch | callback dispatch 已不存在；原生分发按 data/peer/tty/job/file/endpoint 分域 |
| `fd-register` | `reactor.rs` FD 注册 | FD 分类与注册归 `runtime::io` 的 owned root / lease |
| `buffer-read` / `buffer-write` | `backend.rs` buffered I/O | buffered-I/O facade 已删除，真实 I/O 在各 transport task 内 |

随之退休的 contract 元数据：wait mode/outcome 编码、FD kind 编码，以及
`generation << 32 | slot` 的 `token` 编码（唯一产生它的 `EventToken` 已删除）。

collector v2 只支持 `runtime` 与 `spawn`。显式请求已退休的 `wait`、`dispatch`、`fd` 或
`buffer` 会在导入 BCC 前按参数错误 exit `2`，并列出仍支持的组；未知组也会失败，不会映射到
空 location、兼容性标签或伪造的 interval。`metadata.json`、`probe-contract.json` 与
`summary.json` 都记录 `trace_contract_version: 2`，避免把 v1 聚合字段与 v2 混读。

collector 要求 `--pid`、有界的 `--duration`（`0 < seconds <= 3600`）和新的 `--output`。
`--group` 可重复，未指定时启用全部；组内的 begin/end 一起启用，避免人为制造半边配对，
未选组不激活 semaphore。当前 collector 只识别 `runtime` 与 `spawn` 两组；它会忽略上述可选
correlation location，也不会在输出中声称采集了它们。
例如只调查进程创建，不必承受 runtime 组的 uprobe 开销：

```bash
sudo -n /usr/bin/python3 scripts/perf/collect-soma-usdt-bcc.py \
  --pid "$SOMA_PID" --duration 10 --group spawn \
  --output "$PWD/_ref/tmp/soma-spawn-$SOMA_PID"
```

下面假定 `SOMA_PID` 是调用者刚启动且确认属于自己的插桩 Soma：

```bash
cd /path/to/Soma
BCC_PYTHON=/usr/bin/python3
SOMA_PID=12345
OUTPUT="$PWD/_ref/tmp/soma-usdt-${SOMA_PID}-30s"

"$BCC_PYTHON" scripts/perf/collect-soma-usdt-bcc.py \
  --pid "$SOMA_PID" \
  --duration 30 \
  --output "$OUTPUT"
```

不要把示例 PID 直接复制为真实目标，也不要用 `pgrep tmux` 自动选择进程。实际 workload 应在采样
窗口内由另一受控 lane 驱动。正常完成 exit `0` 只表示采集成功，不表示每个 probe 都命中过。
probe 缺失、ABI/来源/operand 校验失败 exit `3`；目标退出或 identity 改变 exit `4`；
参数读取/map/配对完整性错误 exit `5`；SIGINT/SIGTERM 写出可得 summary 后分别 exit `130/143`；import、attach、
BPF compile 或 map 读取失败 exit `1`。参数错误由 `argparse` exit `2`。
成功attach后stdout输出一行`{"event":"ready",...}`；自动化workload应等此回执再启动，
不能用固定sleep猜测编译/attach已完成。这是一次控制回执，不是逐probe事件流。
回执中的 `pid` 是被观测进程，`collector_pid` 是采集器；要测试受控中断，应对本次采集器发送信号，
而不是对外层 `sudo`/`timeout` 发信号后把其退出码当作脚本退出码。

每次 output 包含：

- `metadata.json`：collector 模式、请求窗口、起止 wall time、PID/start-time/executable/hash；
- `probe-contract.json`：全部 location 的 binary、参数数量、宽度、符号和 operand；仅允许目标
  executable 的匹配 ABI。启用时使用 `soma:<name>`，其他 provider 的同名 probe 不会被误选；
- `bcc-usdt-readers.c`：本机 BCC 实际生成的 reader；metadata 保存 BCC 版本、reader SHA-256
  和实际启用的 probe 列表，便于核实编译或参数解码问题；
- `summary.json`：实际 monotonic 窗口、前后 target identity、全部 raw counters、参数聚合、
  log2-us duration histograms、map limits 和 incomplete pairs；
- `failure.json`：仅失败时出现，记录失败 stage、异常类型和原始消息。

聚合规则：`runtime-start→runtime-ready` 按 role，`runtime-stop→runtime-stopped` 按进程，
`spawn-start→spawn-parent` 按线程与 kind。begin 覆盖未完成 begin、无 begin 的 end、spawn kind
不匹配和 map update failure 均有独立 counter。结束时未配对项只保留 correlation key、role、
kind 和 monotonic timestamp 等标量 contract 元数据，不含 argv、terminal 数据或任何 payload。
pipe-pane 的 `#()` 格式展开可以在同一线程内启动嵌套 job，因此不能只用线程 ID 关联 spawn。
同一线程、同一 kind 的再次 begin 仍记为 overwrite，并让采集失败，不掩盖不支持的嵌套。

固定上界为：参数聚合 1024 项，spawn 4096 个 in-flight，runtime 16 个
in-flight；duration histogram 每类 64 个 log2-us bucket。到达 map 上限不会扩容，失败通过
`map_update_failure` 暴露。参数计数只保留低基数的 role、spawn kind 和 spawn error 标量；
不采集命令、终端或 I/O payload。

内核侧 monotonic 时间窗在所有 uprobes attach 后开启，在 deadline 或受控停止时关闭，
避免逐个 attach/detach 的事件污染计数。先 detach 再读取 maps，卸载耗时单独记录在
`collection_detached_monotonic_ns`，不计入 `actual_duration_seconds`。
停止窗口不会立刻消除尚未卸载 probe 的 trap 成本，因此清理结束前不要开始另一轮无插桩测量。
SIGINT/SIGTERM 和目标退出由最多 200ms 的采样等待间隔观察；受控中断不是精确 workload gate。

当前 Linux x86_64 collector 拒绝间接内存 operand 和 xmm：BCC 0.35.0 的生成 reader
可能吞掉内部 `bpf_probe_read_user` 错误，或直接将 xmm 参数生成为零。不能仅检查
`bpf_usdt_readarg` 返回值就把这两种情况当作成功；也不硬编码应用寄存器偏移绕过 BCC。

## Rust 埋点约定与观测成本

- 使用固定 `usdt 0.6.0` 的 provider 宏和 lazy closure；计算、转换在闭包内，但闭包不得承担
  业务副作用。系统调用失败的 errno 应在进入 probe 前立即快照，之后只传标量。
- Linux 使用 ELF STAPSDT notes；该版本的 Linux `register_probes()` 是空操作，不添加多余注册。
- 保持 provider/name/参数顺序、位宽和符号稳定，验证 release/LTO 后 notes 仍存在。
  热路径不使用字符串、JSON/Serialize、堆分配或终端 payload，也不增加逐字节 parser probe。
- fork 子进程至 exec/_exit 和 signal handler 内不调用 probe。spawn 只观察父侧尝试及其结果；
  `pid=-1` 也可能代表 socketpair 等前置准备失败，不等于一定调用过 fork。
- `runtime-start → runtime-ready` 描述最终 fork 后的角色信号接管，不代表 socket
  已监听、client 已 identify 或整个服务可用。client 的 `runtime-stop → runtime-stopped` 从
  `close_pending_owners` 前开始，在 `proc_shutdown`、`RoleDriver::shutdown`、`proc_free` 和 owner
  后 census 完成后结束；它与启动 span 独立，不改变原清理顺序。`MSG_EXEC` 只发出 stop，成功
  exec 不伪造 stopped；fatal/abort/进程退出也可能留下 incomplete。server 的 stop/stopped 仍是
  server role 自身的完成标记，不与 client interval 混作同一语义或跨 PID 配对。
- spawn 的准备步骤因 pane/job/pipe 而异，仅比较同一种 kind 的相同边界，不混算为纯 fork 耗时。
- 成本实验分开记录：feature-off、feature-on 未附着、feature-on 已附着，并保持 profile、
  workload、环境一致。按需选组能减少被激活的探针，但不是未经测量的百分比性能承诺。
  已附着 probe 的时延包含观测干扰，不能冒充无插桩产品性能。

依据与延伸阅读：
[usdt 0.6.0 STAPSDT 实现](https://github.com/oxidecomputer/usdt/blob/86420e653a67a7f14106f5124c8abaacb5be1511/usdt-impl/src/stapsdt.rs)、
[Oxide：DTrace probes in Rust](https://ahl.dtrace.org/2023/12/29/dtrace-probes-in-rust/)、
[Polar Signals：USDT deep dive](https://www.polarsignals.com/blog/posts/2025/12/10/usdt-deep-dive/)、
[eBPF Docs：USDT semaphores](https://docs.ebpf.io/linux/concepts/usdt/#semaphores)。

## PTY syscall/scheduler map-only tracer

该工具保留已记录 CLI：`--pid PID --tid TID --fd FD --ack PATH`。调用者必须已经确认 PID/TID
属于本次隔离 server，并确认 fd 是该 server 的目标 PTY master。它不会替你发现目标，也不会
连接 tmux。`sched_wakeup` 可选；read/readv enter/exit 与 `sched_switch` 必需。

下面是完整 control/ACK protocol 示例。所有 FIFO、stdout 和 stderr 都位于本次 `_ref/tmp`
目录；示例中的 workload 命令只是占位，必须替换为受控 lane，不能连接默认 server：

```bash
cd /path/to/Soma
BCC_PYTHON=/usr/bin/python3
SERVER_PID=12345
SERVER_TID=12345
PTY_FD=17
RUN_ROOT="$PWD/_ref/tmp/pty-bcc-${SERVER_PID}"
mkdir "$RUN_ROOT"
mkfifo "$RUN_ROOT/control.fifo" "$RUN_ROOT/ack.fifo"
exec 9<>"$RUN_ROOT/control.fifo"

"$BCC_PYTHON" scripts/perf/trace-pty-syscalls-bcc.py \
  --pid "$SERVER_PID" --tid "$SERVER_TID" --fd "$PTY_FD" \
  --ack "$RUN_ROOT/ack.fifo" \
  <&9 >"$RUN_ROOT/trace.jsonl" 2>"$RUN_ROOT/tracer.stderr" &
TRACER_PID=$!
exec 8<"$RUN_ROOT/ack.fifo"

printf 'ping\n' >&9; IFS= read -r -u 8 PING_ACK; printf '%s\n' "$PING_ACK"
printf 'enable\n' >&9; IFS= read -r -u 8 ENABLE_ACK; printf '%s\n' "$ENABLE_ACK"
# Run the bounded, isolated workload for SERVER_PID here.
printf 'disable\n' >&9; IFS= read -r -u 8 DISABLE_ACK; printf '%s\n' "$DISABLE_ACK"
printf 'stop\n' >&9; IFS= read -r -u 8 STOP_ACK; printf '%s\n' "$STOP_ACK"
wait "$TRACER_PID"
exec 8<&- 9>&-
```

stdout JSONL 顺序为 `tracepoint_formats`、`ready`、`summary`。ACK FIFO 对 `ping`、`enable`、
`disable`、`stop` 各返回一行 JSON；未知命令返回 `command: invalid`。`disable` 会 snapshot
in-flight syscall，summary 报告 map update/stack capture failure、read/readv latency/size/error、
readv request shape、调度 state、wakeup latency 和 kernel stacks。`scheduling.classified` 与
`scheduling.raw_prev_state` 的 syscall scope 分为 `read` 和 `readv`（另有全窗口 `window`）；
`read_kernel_stacks` 与既有 `readv_kernel_stacks` 分别按 syscall、switch class 和 kernel stack
聚合 count、completed interval、off-CPU duration 与 wakeup 分段。同一 stack ID/class 不会跨
syscall 混算，既有 `readv_kernel_stacks` 的记录字段和含义不变。两类 syscall 共用有界 stack/map、
PID/TID/fd 过滤和 enable gate；capture/map failure 仍分别见 observer counters，窗口边缘未完成的
read/readv 仍见 `incomplete_entries`。没有 per-event stream，`lost_events` 因而是 not-applicable，
不等于 map update failure 不可能发生。

限制：readv 最多检查 8 个 iovec；更大、zero-vlen、读取失败和容量 overflow 会进入显式
unsupported shape。目标 TID 的调度归因适合已验证的单线程 server 路径；多线程 workload 不能把
单 TID 结果外推为进程总量。kernel-only stack 不能标称完整 userspace stack。EOF 会输出 summary，
但不会像 `disable` 一样先 snapshot incomplete entries，因此正式采集应走 ACK protocol。

## on-CPU、off-CPU 与 FlameGraph workflow

USDT/PTY 聚合回答已定义阶段和 syscall 等待问题；它们不替代 sampled profile。以下命令都限定
调用者拥有的 PID，并把 raw output 放入项目 `_ref`。先检查工具和各版本自身的帮助；变量只通过
`PATH` 或显式配置提供，不写死个人安装目录：

```bash
cd /path/to/Soma
SOMA_PID=12345
DURATION=30
PROFILE_ROOT="$PWD/_ref/tmp/soma-profile-${SOMA_PID}"
mkdir "$PROFILE_ROOT"

PERF_BIN="$(command -v perf)"
OFFCPU_BIN="$(command -v offcputime-bpfcc || command -v offcputime)"
STACKCOLLAPSE_PERF="$(command -v stackcollapse-perf.pl)"
FLAMEGRAPH="$(command -v flamegraph.pl)"

"$PERF_BIN" --version >"$PROFILE_ROOT/perf.version"
"$PERF_BIN" record -F 99 -g --call-graph dwarf,65528 --no-inherit \
  -p "$SOMA_PID" -o "$PROFILE_ROOT/on-cpu.perf.data" -- sleep "$DURATION"
"$PERF_BIN" script -i "$PROFILE_ROOT/on-cpu.perf.data" \
  >"$PROFILE_ROOT/on-cpu.perf-script.txt"
"$STACKCOLLAPSE_PERF" "$PROFILE_ROOT/on-cpu.perf-script.txt" \
  >"$PROFILE_ROOT/on-cpu.folded"
"$FLAMEGRAPH" --title "Soma on-CPU PID $SOMA_PID" \
  "$PROFILE_ROOT/on-cpu.folded" >"$PROFILE_ROOT/on-cpu.svg"

"$OFFCPU_BIN" -p "$SOMA_PID" -df "$DURATION" \
  >"$PROFILE_ROOT/off-cpu.folded" 2>"$PROFILE_ROOT/off-cpu.stderr"
"$FLAMEGRAPH" --title "Soma off-CPU PID $SOMA_PID" --countname usec \
  "$PROFILE_ROOT/off-cpu.folded" >"$PROFILE_ROOT/off-cpu.svg"
```

不同 BCC 包装名/版本的 `offcputime` flags 可能不同；若本机 `--help` 不接受 `-p PID -df
DURATION`，必须记录实际版本和采用的等价 PID-filtered folded-output 命令，不能退回 system-wide。
若工具输出不是 folded stacks，先用对应且已记录的 stackcollapse 工具转换，不把原始文本直接喂给
FlameGraph。

每份报告至少记录：准确命令、source identity、binary SHA-256、PID/start time/namespace、采样窗口、
workload gate、sample/blocked-time 总量、lost sample、unknown symbol、truncated/root-incomplete 比例和
artifact SHA-256。on-CPU 图宽度通常代表 samples，off-CPU 图宽度通常代表 blocked microseconds；
必须按实际工具字段注明，不能只凭图形宽度比较。DWARF unwind 大量 root-incomplete、unknown
symbol 高或样本数过少时，只允许解读已显示的局部 stack，不声称完整 caller 归因。两边对照必须
使用相同 toolchain、频率、unwind、duration、gate 和 workload；instrumented 与 uninstrumented
结果分开保存。

## 本仓库的轻量验证

不需要 BCC 或真实 workload 的 CLI/data tests：

```bash
python3 tests/e2e/test_perf_tools.py
```

该测试覆盖 help、缺参/坏参、output 越界与覆盖拒绝、probe contract 验证、summary 数据处理和旧
PTY tracer wrapper。它不证明内核 BPF verifier、实际 USDT semaphore、Soma probe 参数 ABI 或真实
workload 数据；这些必须由持有 USDT-enabled Soma binary 的父任务按上述命令完成。
