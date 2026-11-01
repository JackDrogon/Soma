# Soma 性能观测契约

本文说明性能观测工具的安全边界、USDT 与 PTY 采集协议及解释限制，调用入口见 [`scripts/perf/README.md`](../scripts/perf/README.md)。

## 共同安全边界

进程隔离、权限、产物位置与门控规则统一遵循[性能手册](perf.md#工具权限pid门控)。工具不会启动或发现
Soma/tmux，不连接默认 server，也不自动安装依赖、提权或修改系统策略；构建、workload 与最终实测由调用者完成。
以下是采集器在这些规则上的具体保证：

- USDT collector 校验 real UID、`/proc/<pid>/stat` start time、`/proc/<pid>/exe` 和 executable SHA-256；
  经 `sudo` 调用时以 `SUDO_UID` 代表原调用者。没有正常的 `SUDO_UID` 时，root 只允许附着 root-owned 目标。
  PID 复用或目标退出会令结果非成功。
- 所有新 evidence 路径必须位于当前 checkout 的 `_ref/` 下。USDT collector 要求 output directory
  尚不存在并拒绝覆盖。
- 两个 BCC 工具均只在内核 map 中聚合，不使用 perf event stream，不记录 argv、终端字节或 control payload。
  map update failure、orphan end、begin overwrite 和结束时仍存在的 incomplete pair 都在 summary 中可见，
  不能把这些结果静默当作完整样本。USDT 参数读取失败、map 更新失败、spawn kind 不匹配或任意 begin
  overwrite 会令采集非零退出；窗口边缘的 orphan/incomplete 不自动判为业务故障。

`_ref/progress/tokio-migration/script/trace-pty-syscalls-bcc.py` 是旧入口的兼容 wrapper，canonical 实现只有
`scripts/perf/` 这一份。历史 evidence 和历史脚本不作为这里的运行时依赖；实验专用的 `record_shape`、
diagnose 或 workload driver 留在主题归档中，不属于本目录的可复用入口。

## BCC Python 前提与解释器选择

需要 Linux、已挂载的 tracefs、支持 BPF/USDT 的内核，以及带 Python binding 的 BCC。
不同发行版可能只给 system Python 安装 `bcc`；Homebrew 或 virtualenv Python 未必能 import。
先显式选择 `BCC_PYTHON` 并执行[目录入口中的 import 检查](../scripts/perf/README.md#运行)，不要让脚本安装依赖。
本机权限与解释器示例见[性能手册](perf.md#工具权限pid门控)，工具本身不自动提权。

如果本机政策要求 `sudo`，由操作者显式调用，例如
`sudo -n /usr/bin/python3 scripts/perf/collect-soma-usdt-bcc.py ...`；失败必须保留，不能改系统权限来完成一次采集。
先用 `readelf -n /path/to/tmux` 或 BCC 自带的 `tplist` 检查 USDT notes 也可以，但 collector 仍会自行枚举
并验证实际附着 PID 的 probes。

## Soma USDT contract 与 collector

Soma 的 trace contract v2 固定为 provider `soma`，probe name 使用下表中的连字符原名。可选 Cargo feature
为 `usdt-probes`；feature 关闭时 binary 没有这些 probes，collector 必须以 contract failure 退出，不能返回
空的 PASS。事件后端只有 Tokio 一种，没有后端选择 feature；构建命令与普通/诊断构建的区别见
[性能手册](perf.md#构建-profile-与-fp--dwarf)。

角色值为 client=1、server=2；spawn kind 为 pane=1、job=2、pipe-pane=3。

| probe | arguments |
| --- | --- |
| `runtime-start` | `role: u8` |
| `runtime-ready` | `role: u8` |
| `runtime-stop` | none |
| `runtime-stopped` | none |
| `spawn-start` | `kind: u8` |
| `spawn-parent` | `kind: u8, pid: i32, error: i32` |

上述六个 probe 是 collector v2 的必需 runtime/spawn 子集。诊断构建还提供以下可选 correlation 边界；
它们不属于 collector v2 的 group，需要专用诊断 collector 才能采集：

| optional probe | arguments |
| --- | --- |
| `transport-poll-start` | `slot: u32, generation: u32, epoch: u64` |
| `transport-poll-done` | `slot: u32, generation: u32, epoch: u64, ready: u8`（0 Pending / 1 Ready） |
| `pane-output-consumed` | `slot: u32, generation: u32, epoch: u64` |

`transport-poll-*` 包围 `JobTransport::drive()` future 的每次实际 poll，沿用 executor 提供的 waker，不增加
额外 poll 或 yield；poll 序号由 BPF collector 维护。只有 job 类传输（`run-shell`、`if-shell`、popup 等）
是 `JobTransport` 任务；pane PTY、pipe-pane、control stdio 与 IPC peer socket 由角色 core 在同步派发里
直接服务，不经过这组 probe，因此不能用它们关联 pane PTY 的读取。`pane-output-consumed` 位于匹配 pane
owner 的 `Output` event 已被 endpoint 观察之后、pane read turn 之前，表示 core ingestion，不表示 parser
已完成。三项只传 resource identity/epoch 与 readiness 标量，不传 fd、字节、argv、字符串或其他 payload。
普通 feature-off 构建不包含这些调用路径；增加可选 location 不要求为未变的六项 collector v2 子集改
contract version 或加入兼容 shim。

### 选择组与启动回执

collector 要求 `--pid`、有界的 `--duration`（`0 < seconds <= 3600`）和新的 `--output`。
`--group` 可重复，未指定时启用全部；组内的 begin/end 一起启用，避免人为制造半边配对，未选组不激活
semaphore。当前只识别 `runtime` 与 `spawn`，未知组在导入 BCC 前按参数错误 exit `2`，不会映射到空
location、兼容性标签或伪造的 interval。collector 忽略上述可选 correlation location，也不声称采集了它们。
只调查进程创建时可选 `--group spawn`，不启用 runtime 组的 uprobe。

实际 workload 应在采样窗口内由另一受控 lane 驱动。成功 attach 后 stdout 输出一行
`{"event":"ready",...}`；自动化 workload 应等此回执再启动，不能用固定 sleep 猜测编译/attach 已完成。
这是一次控制回执，不是逐 probe 事件流。回执中的 `pid` 是被观测进程，`collector_pid` 是采集器；
测试受控中断时应对本次采集器发送信号，而不是对外层 `sudo`/`timeout` 发信号后把其退出码当作脚本退出码。

| exit | 含义 |
| --- | --- |
| `0` | 采集成功，不表示每个 probe 都命中过 |
| `1` | import、attach、BPF compile 或 map 读取失败 |
| `2` | `argparse` 参数错误 |
| `3` | probe 缺失，或 ABI/来源/operand 校验失败 |
| `4` | 目标退出或 identity 改变 |
| `5` | 参数读取、map 或配对完整性错误 |
| `130` / `143` | SIGINT / SIGTERM，写出可得 summary 后退出 |

### 输出与聚合

每次 output 包含：

- `metadata.json`：collector 模式、请求窗口、起止 wall time、PID/start-time/executable/hash；
- `probe-contract.json`：全部 location 的 binary、参数数量、宽度、符号和 operand；仅允许目标 executable
  的匹配 ABI。启用时使用 `soma:<name>`，其他 provider 的同名 probe 不会被误选；
- `bcc-usdt-readers.c`：本机 BCC 实际生成的 reader；metadata 保存 BCC 版本、reader SHA-256 和实际启用的
  probe 列表，便于核实编译或参数解码问题；
- `summary.json`：实际 monotonic 窗口、前后 target identity、全部 raw counters、参数聚合、log2-us duration
  histograms、map limits 和 incomplete pairs；
- `failure.json`：仅失败时出现，记录失败 stage、异常类型和原始消息。

`metadata.json`、`probe-contract.json` 与 `summary.json` 都记录 `trace_contract_version: 2`。
聚合规则：`runtime-start→runtime-ready` 按 role，`runtime-stop→runtime-stopped` 按进程，
`spawn-start→spawn-parent` 按线程与 kind。begin 覆盖未完成 begin、无 begin 的 end、spawn kind 不匹配和
map update failure 均有独立 counter。结束时未配对项只保留 correlation key、role、kind 和 monotonic
timestamp 等标量 contract 元数据，不含 argv、terminal 数据或其他 payload。pipe-pane 的 `#()` 格式展开
可以在同一线程内启动嵌套 job，因此不能只用线程 ID 关联 spawn。同一线程、同一 kind 的再次 begin 仍记为
overwrite，并让采集失败，不掩盖不支持的嵌套。

固定上界为：参数聚合 1024 项，spawn 4096 个 in-flight，runtime 16 个 in-flight；duration histogram 每类
64 个 log2-us bucket。到达 map 上限不会扩容，失败通过 `map_update_failure` 暴露。参数计数只保留低基数的
role、spawn kind 和 spawn error 标量，不采集命令、终端或 I/O payload。

内核侧 monotonic 时间窗在所有 uprobes attach 后开启，在 deadline 或受控停止时关闭，避免逐个 attach/detach
的事件污染计数。先 detach 再读取 maps，卸载耗时单独记录在 `collection_detached_monotonic_ns`，不计入
`actual_duration_seconds`。停止窗口不会立刻消除尚未卸载 probe 的 trap 成本，因此清理结束前不要开始另一轮
无插桩测量。SIGINT/SIGTERM 和目标退出由最多 200ms 的采样等待间隔观察；受控中断不是精确 workload gate。

当前 Linux x86_64 collector 拒绝间接内存 operand 和 xmm：BCC 0.35.0 的生成 reader 可能吞掉内部
`bpf_probe_read_user` 错误，或直接将 xmm 参数生成为零。不能仅检查 `bpf_usdt_readarg` 返回值就把这两种
情况当作成功；也不硬编码应用寄存器偏移绕过 BCC。

## Rust 埋点约定与观测成本

- 使用固定 `usdt 0.6.0` 的 provider 宏和 lazy closure；计算、转换在闭包内，但闭包不得承担业务副作用。
  系统调用失败的 errno 应在进入 probe 前立即快照，之后只传标量。
- feature 开启但无人附着时，probe 参数求值位于 semaphore branch 后。`usdt 0.6.0` Linux 后端仍执行
  volatile `u16` semaphore 读取和条件分支，不是零指令成本；collector 不从事件数量反推未附着成本为零。
- Linux 使用 ELF STAPSDT notes；该版本的 Linux `register_probes()` 是空操作，不添加多余注册。
- 保持 provider/name/参数顺序、位宽和符号稳定，验证 release/LTO 后 notes 仍存在。热路径不使用字符串、
  JSON/Serialize、堆分配或终端 payload，也不增加逐字节 parser probe。
- fork 子进程至 exec/_exit 和 signal handler 内不调用 probe。spawn 只观察父侧尝试及其结果；`pid=-1`
  也可能代表 socketpair 等前置准备失败，不等于一定调用过 fork。
- `runtime-start → runtime-ready` 描述最终 fork 后的角色信号接管，不代表 socket 已监听、client 已 identify
  或整个服务可用。client 的 `runtime-stop → runtime-stopped` 从 `close_pending_owners` 前开始，在
  `proc_shutdown`、`RoleDriver::shutdown`、`proc_free` 和 owner 后 census 完成后结束；它与启动 span 独立，
  不改变原清理顺序。`MSG_EXEC` 只发出 stop，成功 exec 不伪造 stopped；fatal/abort/进程退出也可能留下
  incomplete。server 的 stop/stopped 是 server role 自身的完成标记，不与 client interval 混作同一语义或
  跨 PID 配对。
- spawn 的准备步骤因 pane/job/pipe 而异，仅比较同一种 kind 的相同边界，不混算为纯 fork 耗时。

feature-off、feature-on 未附着、feature-on 已附着的成本必须分开记录，profile、workload 和环境的可比性见
[性能手册](perf.md#可比性硬约束)。按需选组能减少被激活的探针，但不是未经测量的百分比性能承诺。

依据与延伸阅读：
[usdt 0.6.0 STAPSDT 实现](https://github.com/oxidecomputer/usdt/blob/86420e653a67a7f14106f5124c8abaacb5be1511/usdt-impl/src/stapsdt.rs)、
[Oxide：DTrace probes in Rust](https://ahl.dtrace.org/2023/12/29/dtrace-probes-in-rust/)、
[Polar Signals：USDT deep dive](https://www.polarsignals.com/blog/posts/2025/12/10/usdt-deep-dive/)、
[eBPF Docs：USDT semaphores](https://docs.ebpf.io/linux/concepts/usdt/#semaphores)。

## PTY syscall/scheduler map-only tracer

CLI 为 `--pid PID --tid TID --fd FD --ack PATH`。调用者必须已经确认 PID/TID 属于本次隔离 server，并确认
fd 是该 server 的目标 PTY master。它不会发现目标或连接 tmux。`sched_wakeup` 可选；read/readv enter/exit
与 `sched_switch` 必需。

下面保留 control/ACK protocol 的说明示例，不是可直接执行的 workload。`12345` 和 `17` 均为占位值；
实际运行先核对目标，按[性能手册](perf.md#工具权限pid门控)为每次 FIFO 读取和 collector 生命周期设置上界，
检查每行 JSON ACK。所有 FIFO、stdout 和 stderr 都位于本次 `_ref/tmp` 目录，workload 须由受控 lane 驱动。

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

stdout JSONL 顺序为 `tracepoint_formats`、`ready`、`summary`。ACK FIFO 对 `ping`、`enable`、`disable`、
`stop` 各返回一行 JSON；未知命令返回 `command: invalid`。`disable` 会 snapshot in-flight syscall，summary
报告 map update/stack capture failure、read/readv latency/size/error、readv request shape、调度 state、
wakeup latency 和 kernel stacks。`scheduling.classified` 与 `scheduling.raw_prev_state` 的 syscall scope
分为 `read` 和 `readv`（另有全窗口 `window`）；`read_kernel_stacks` 与 `readv_kernel_stacks` 分别按 syscall、
switch class 和 kernel stack 聚合 count、completed interval、off-CPU duration 与 wakeup 分段。
同一 stack ID/class 不跨 syscall 混算。两类 syscall 共用有界 stack/map、PID/TID/fd 过滤和 enable gate；
capture/map failure 分别见 observer counters，窗口边缘未完成的 read/readv 见 `incomplete_entries`。
没有 per-event stream，`lost_events` 因而是 not-applicable，不等于 map update failure 不可能发生。

readv 最多检查 8 个 iovec；更大、zero-vlen、读取失败和容量 overflow 会进入显式 unsupported shape。
目标 TID 的调度归因适合已验证的单线程 server 路径，多线程 workload 不能把单 TID 结果外推为进程总量。
kernel-only stack 不能标称完整 userspace stack。EOF 会输出 summary，但不会像 `disable` 一样先 snapshot
incomplete entries，因此正式采集应走 ACK protocol。

## on-CPU、off-CPU 与 FlameGraph workflow

USDT/PTY 聚合回答已定义阶段和 syscall 等待问题，不替代 sampled profile。on-CPU 采集、栈折叠与生成
FlameGraph 按[性能手册的 perf 工作流](perf.md#perfstatrecordreportannotateflamegraph)执行；off-CPU 工具的
解释器、PID-filtered folded-output 命令与版本差异见 [BCC / eBPF 工作流](perf.md#bcc--ebpf-与仓库入口)。
不在这里重复这些命令或另设安全与测量规则。

低开销起步示例可将手册中 `perf record` 模板的频率设为 `-F 99`。它与历史 997Hz 实测不是同一档开销，
不能当作同条件对照。profile 质量、图宽含义、双边对照条件和报告必填字段统一见
[验证与归档](perf.md#验证与归档)。

## 轻量验证的边界

[目录入口](../scripts/perf/README.md#轻量验证)中的 CLI/data tests 不需要 BCC 或真实 workload，覆盖 help、
缺参/坏参、output 越界与覆盖拒绝、probe contract 验证、summary 数据处理和旧 PTY tracer wrapper。
它们不证明内核 BPF verifier、实际 USDT semaphore、Soma probe 参数 ABI 或真实 workload 数据；这些仍须由
持有 USDT-enabled Soma binary 的调用者完成。
