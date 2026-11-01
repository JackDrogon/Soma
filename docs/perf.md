# C/Rust 性能手册

本文是 Soma 性能分析与优化的**唯一方法论来源**。
源码阅读只用于提出假设，不能单独作为热点归因或提升证据。
仓库采集器的完整 CLI、ACK 与 JSON contract 见
[观测契约](perf-observability.md)，工具与调用入口见 [`scripts/perf/README.md`](../scripts/perf/README.md)，此处不复制。
按日期冻结的 Tokio 架构快照见 [tokio-architecture-performance.md](tokio-architecture-performance.md)，
它不描述当前代码，也不替代本文。

仓库内的纯 lexer + grammar + AST Criterion 基准见 [`benches/README.md`](../benches/README.md)：
`just bench-parser` 对比冻结 OLD 与当前 parser，计时排除 CmdList 构建和返回 AST 的 Drop，保留普通日志检查。
命令解析器的性能工作（递归下降重写、深树栈安全、流水线优化）的结论、方法、维护须知与路线图见
[`parser-perf/README.md`](parser-perf/README.md)，证据与脚本归档在 [`scripts/perf/parser-pipeline/`](../scripts/perf/parser-pipeline/README.md)。

**验收**用无插桩 `[profile.release]`（`opt-level = 3`、fat LTO、`codegen-units = 1`；按上下文拆成多 crate 后 thin LTO
丢掉跨 crate 内联，2026-10-20 改为 fat，证据见 DDD 主题 `evidence/p4/cost-gate/`）。
**诊断**可用 `[profile.profiling]`（继承 release，强制 frame pointer 与 unwind tables，保留 DWARF）
以及可选 `--features usdt-probes`。插桩或 profiling 构建不得冒充无插桩验收。
不在本文写入运行 hash、成绩表或“零告警”承诺。一次成功构建不等于零告警。

## 快速工作流

| 问题 | 先做什么 | 首选工具 | 不要做 |
| --- | --- | --- | --- |
| 用户可见变慢、不知 on/off-CPU | 固定 workload，分开测 CPU 与阻塞 | `perf record` + BCC `offcputime` | 凭感觉改热路径；全机 `-a` |
| 想确认“做了更多指令还是更贵” | gated `perf stat` | cycles / instructions / task-clock | 把 multiplex 折算当精确值 |
| 已知 on-CPU 符号，要看指令 | `perf report` Self vs Children，再 `annotate` | 同一份 `perf.data` | 把 flame 宽度当 self |
| 怀疑 PTY/调度等待 | 限定 PID/TID/fd 的 map 聚合 | `scripts/perf/trace-pty-syscalls-bcc.py` | `strace` 打热路径；`printf` 逐事件 |
| 怀疑 runtime/spawn 阶段 | USDT 组采集 | `scripts/perf/collect-soma-usdt-bcc.py` | 启用已退休 group；空 PASS |
| 堆分配 / 拷贝 | 假设后再测分配器 | heaptrack / DHAT | 用 Cachegrind 证明 false sharing |
| 微基准或 CLI 墙钟 | 隔离函数或启动开销 | Criterion / hyperfine | 替代产品验收策略 |
| 正确性、别名、UB | 与性能分轨 | Miri / sanitizers | 为速度关掉检查当“优化” |

固定顺序：

1. 用一句话写下假设（哪条路径、何种资源、可证伪的观察）。
2. 选验收构建或诊断构建；同语言对照必须同 profile。
3. 确认工具、权限、owned PID 与 identity。
4. 门控采样：enable ACK → 仅 workload → disable ACK。
5. 先看栈/计数质量（lost、unknown、root-incomplete、multiplex），再看热点。
6. 最小修复。同语言前后对照保持编译器、profile、workload 与样本策略相同；C/Rust 或冻结跨版本对照记录工具链、构建参数和 native 依赖，不把差分单独归因到 Tokio。
7. 跑相关行为回归。没有测量支持的改动仍是待验证假设。

基线噪声过大时先改善测量，不能据此宣称通过。不筛掉慢样本，不用重跑覆盖首次失败。

### 保持性能主线

性能调优优先采用 `perf stat`、`perf record/report/annotate`、eBPF/BCC、USDT 与
on-CPU/off-CPU FlameGraph 这一套证据链，而不是仅凭源码阅读或墙钟猜优化点。
先看 CPU 工作量与等待，再定位栈和阶段；已有证据足够时复用，不机械地每轮重跑所有工具。
各类采集使用同一具名负载与可比窗口，分开执行，避免同时附着多套高开销 observer。

- CPU：以 cycles、instructions、task-clock 和有效 IPC 区分工作量与执行效率；上下文切换、
  CPU migration 辅助解释调度。按假设追加分支、cache 或 stall 指标，不一次塞满所有 PMU 事件。
- on-CPU：用 Self/Children 与火焰图定位执行成本，需要时回到同份采样的指令级 annotate。
- off-CPU：用 eBPF 的阻塞/调度栈及火焰图区分等待原因；不把线程 off-CPU 等同于 async task 挂起。
- 因果关系：用必要的 USDT、内核聚合或定点插桩关联实际阶段，再选择最小行为保持修正。
- 验证：功能、背压、公平性与资源正确性不能被局部性能收益抵消；最终用无插桩同条件 A/B
  验证净收益。诊断工具的扩建不是目标，不能替代优化或扩大为无关子系统改造。

### 必要时直接定点插桩

有源码且现有观测不足时，优先评估少量、临时、定点的源码插桩。若外部符号附着、参数解码或
新建采集协议比直接记录几个状态更复杂，就不要为了避免碰源码而扩建观测框架。

插桩必须服务于一个可证伪问题，限定到相关进程、对象和阶段；优先标量计数、首末时间、
固定大小聚合或少量阶段事件，不记录终端 payload，不逐次刷热路径日志。可复用已有 USDT
或诊断设施，但不为一次调查建立通用 tracing 平台。记录插桩范围、开销和构建身份；先确认
原现象在插桩后仍存在，观测改变现象时明确标为未决，不推导产品根因。

临时插桩与产品修正分开保存，定位后移除临时部分并核对没有遗留；保留原始证据及回归测试。
有明确复用价值且决定保留的可选 probe 须单独说明，不悄悄混入普通 release 的成本。

## 可复现测量与假设优先

[USE 方法](https://www.brendangregg.com/usemethod.html)先看资源的 Utilization、Saturation、Errors，
再决定是 on-CPU、排队、阻塞还是错误路径。
对终端复用器，至少把 CPU、PTY/IPC 字节路径、调度队列和显式错误分开，禁止合成一个“Soma 变慢”。

必须分开三条成本，禁止混成一个墙钟：

1. **CLI 启动**：短命 client 的进程、socket、ident、立即退出。
2. **持久 IPC**：control mode 或附着 client 与 server 之间的消息与背压。
3. **server 稳态**：pane PTY、解析、屏幕、定时器与公平性。

轮询型 observer（含高频率 `perf`、`strace`、逐事件打印）会与被测抢 CPU 和调度，必须记入干扰，
不能把带高开销探针的墙钟当产品性能。
栈样本不能重建完整 async 因果链：线程 off-CPU 不等于 Tokio task 挂起；
task `.await` 也不等于线程阻塞。frame sample 给出的是采样瞬间的栈分布，不是因果边。

假设记录至少包含：预期机制、将观测的指标、证伪条件、构建身份、workload 名称与 gate。源码结构相似或“看起来热”不能代替计数。

### 可比性（硬约束）

- 同语言前后对照：基线与候选使用同一编译器、profile、依赖、固定 workload、预热、样本数、超时与判定标准。
- C 对 Rust，或冻结的跨版本对照：编译器不可能相同。显式记录两边的工具链、构建参数和 native 依赖后再读差分。禁止把差异单独归因到 Tokio 或事件后端，也禁止写成必须同一编译器。
- 记录构建命令、源码身份、不可变二进制 hash；避免并行构建替换被测文件。
- 为解析栈而加 debug / frame pointer 时，同语言两边相同，并记录与验收构建的差异。跨语言对照分别记录各自的栈解析开关，不当成同一个 profile。
- 不筛掉慢样本，不用重跑覆盖首次失败。首次失败与支持结论的原始证据一律保留。
- 明确采样起止与 workload gate：稳态测量排除启动、attach、预热、空闲、清理；若指标本身就是 CLI 启动耗时，则保留所声明的启动阶段，不改变原验收计时定义。
- 用样本数、CPU 时间、阻塞时间、调用栈占比及双边差分定量定位；先过质量门再解释热点。

### CPU 绑定与放置

性能诊断和前后对照**优先绑定核心**，以降低迁移与放置差异；本项目允许对本次自建的隔离
测试进程设置 affinity，不授权改变开发者进程、共享服务或全机调度策略。

- 先检查允许使用的 CPU/cpuset、物理核、SMT sibling 与 NUMA 拓扑；选择可用核心，不硬编码
  某台主机的 CPU 编号。记录选择依据、绑定命令及失败，不能静默退回未绑定并称条件相同。
- 明确 server、client、producer、observer 各自的绑定范围以及 fork/exec/thread 的继承影响。
  不把整个测试树无意挤到同一个核心；条件允许时，observer 避开被测主线程所在物理核及其
  SMT sibling，A/B 两侧保持同样的放置。
- 不只记录请求的 mask：在窗口前后核对目标 PID/TID 的实际 affinity/允许 CPU 集合，保留
  migration 指标。绑核不等于独占，也不保证频率、SMT 干扰或 NUMA 放置不变。
- 新的绑核 A/B 两侧都要按相同策略采集，不能拿绑核候选与历史未绑核参照混算。历史默认
  调度结果保持原样；若某项验收明确要求默认调度，应另行满足该契约，不偷偷替换测量条件。

## 构建 profile 与 FP / DWARF

权威：[rustc codegen](https://doc.rust-lang.org/rustc/codegen-options/index.html)、
[Cargo profiles](https://doc.rust-lang.org/cargo/reference/profiles.html)、
[`profile-rustflags`](https://doc.rust-lang.org/cargo/reference/unstable.html#profile-rustflags-option)、
[`build.rustflags`](https://doc.rust-lang.org/cargo/reference/config.html#buildrustflags)。
固定工具链 `nightly-2026-09-24`（见 `rust-toolchain.toml`）支持 crate 根
`cargo-features = ["profile-rustflags"]`。性能构建不要设置 `CARGO_TARGET_DIR`（仅并发子代理的检查可用私有目录，见 `AGENTS.md`）。

| 用途 | profile | 符号 / 栈 | 冒充验收？ |
| --- | --- | --- | --- |
| 功能与性能验收 | `release` | 默认；不以栈完整度为目标 | 这是验收构建 |
| on-CPU / off-CPU 诊断 | `profiling`：`inherits = "release"`，`debug = 2`，`strip = "none"`，`force-frame-pointers=yes`，`force-unwind-tables=yes` | 同时具备 FP 与 DWARF 的条件，仍须检查 ELF | 否 |
| USDT 阶段边界 | 上者或 release，加 `--features usdt-probes` | 有 STAPSDT notes | 否；附着时更不是 |
| 要速度的 debug 运行（保留 debug-assertions、overflow-checks、unwind 与 PIE；dev 保持不优化以求编译快） | `fastdebug`：`inherits = "dev"`，`opt-level = 3`，thin LTO，`-Zrelax-elf-relocations=yes` 与 `-z pack-relative-relocs`（减少每次 exec 时 ld.so 要重定位的页）；`just build-fastdebug`，产物 `target/fastdebug/tmux` | 同 dev（`debug = 1`） | 否 |

```bash
unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS
# 验收
rustup run nightly-2026-09-24 cargo build --locked --release
# 诊断；产物 target/profiling/tmux
rustup run nightly-2026-09-24 cargo build --locked --profile profiling
# 可选 USDT
rustup run nightly-2026-09-24 cargo build --locked --profile profiling --features usdt-probes
# 优化但保留 debug 检查；产物 target/fastdebug/tmux
rustup run nightly-2026-09-24 cargo build --locked --profile fastdebug --bin tmux
```

继承的 `RUSTFLAGS` / `CARGO_ENCODED_RUSTFLAGS` 会干扰 profile 内 `rustflags`，必须显式清空。Cargo.toml 里的选项**不是**完整栈的证明：用 `cargo build -vv` 核对实际 rustc 是否带上 `-C force-frame-pointers=yes` 与 `-C force-unwind-tables=yes`，再用 ELF 核实段。

```bash
BIN=target/profiling/tmux
readelf -S "$BIN" | awk '/debug_info|debug_line|symtab|eh_frame/'
# 可选：看 main 序言是否 push rbp / mov rsp,rbp。
# 这只说明该函数保留了 FP，不能用“含 FP 指令比例”外推全进程栈覆盖。
```

三者独立：

| 机制 | 作用 | 缺了会怎样 |
| --- | --- | --- |
| DWARF debug（`.debug_*`） | 行号、内联、变量 | 仍可能靠 `.eh_frame` 做用户态 DWARF unwind |
| CFI / `.eh_frame` | DWARF unwind 表 | `perf --call-graph dwarf` 质量下降 |
| Frame pointer | FP walk | BCC 本机用户栈（见下）与 `perf --call-graph fp` 变差 |

同一份 `profiling` 二进制**可以**分别用 `--call-graph fp` 与 `--call-graph dwarf,65528` 采集。
前后对照必须同一 unwind、同一事件和同一频率，不要把 FP 图和 DWARF 图当同一数据集。
若比较的就是两种 unwind，则只改 `--call-graph`，事件和频率仍须相同。
`profiling` 的 rustflags 作用于**本 crate 编译的**依赖。
预编译 std、系统 native / 共享库**不会**自动获得 FP 或完整符号；
它们在 flame 上出现 unknown 或根截断时，不要解释成本 crate 没开 FP。
当前 `Cargo.toml` 已写入上表的 `[profile.profiling]` flags；固定 nightly 经
`cargo-features = ["profile-rustflags"]` 接受该 profile。这不是栈完整的证明。

C 诊断模板（默认**不**重建 `_ref/code/tmux/` 参考）：

```text
-O3 -g -fno-omit-frame-pointer
# 再加上编译器支持的 unwind-table 开关（如 -funwind-tables）
```

这只为对照 C 参考提供栈解析条件，不是验收或默认 CI，也不授权改参考检出。

## 工具、权限、PID、门控

先检查 `perf`、eBPF/BCC/bpftrace 及 FlameGraph 的可用性、版本、权限和内核支持。工具通过 `PATH` 或显式配置定位，不写死发行版、包管理器或个人安装目录。例如 `command -v perf bpftrace`；具体子命令以本机 `--help` 为准。

本机**观察值**（不是要写入的 sysctl）：`perf` 7.0.14，libdw-DWARF 可用，
`bpf_skeletons` 关闭故**没有**内建 `perf --off-cpu`；不要求 libunwind。
`perf_event_paranoid=4`、`unprivileged_bpf_disabled=2` 表示未授权用户能力受限。
BCC 0.35.0 可被 `/usr/bin/python3` import；`PATH` 上的 `python3` 可能是无 bcc 的 Homebrew。
采集用显式 `BCC_PYTHON=/usr/bin/python3`（本机选择，不是产品依赖）：

```bash
BCC_PYTHON=/usr/bin/python3
"$BCC_PYTHON" -c 'from bcc import BPF, USDT; print("BCC Python OK")'
```

隔离与授权：

- 只采集本次自建、调用者拥有的隔离测试进程。禁止宿主全进程、默认 socket、操作开发者 server、`pgrep tmux` 选目标。
- 采集前后核对 **host PID、starttime、exe 路径、可执行文件 hash、NSpid**。PID 复用或 identity 变化则结果无效。namespace inode 在前一 namespace 销毁后可复用，不代表 server 共用。记录 `/proc/<pid>/stat` 的 starttime、`readlink /proc/<pid>/exe`、对该 exe 的 SHA-256、`/proc/<pid>/status` 的 `NSpid`；不要用 `pgrep`。
- 经操作者明确授权才使用 `sudo`，且只作用于采集器。root collector **不**意味着 workload 以 root 运行；必须保留正常 `SUDO_UID`。
- 不自动提权、安装、改 sysctl、governor、priority，不杀无关进程；affinity 仅按上文 CPU 绑定规则作用于本次自建测试进程。权限或环境不足时如实记录，不靠放宽安全边界制造结果。
- 单条前台命令超时 ≤ 240s（含 attach 与 `DURATION`；不要用拉长前台 timeout 绕过）。产物与工具缓存一律落在项目 `_ref/`：一次性 `_ref/tmp/`，跨会话 `_ref/progress/<topic>/evidence/`。不以独立 `/tmp` 为默认。`--no-buildid-cache` 避免把 cache 写到家目录；若工具仍写 cache，把路径指到本次 `_ref`。

门控协议：采样以 disabled 启动（`perf --delay=-1`，或 BCC 等 ready/enable）
→ 等到 **enable ACK**（或 collector `ready`）
→ **只**跑已声明的 workload
→ 完成后 **disable ACK**。
`perf record` 还要再发 `stop`，由 collector 前台退出。
启动、attach、预热、空闲、清理不计入窗口。
对 FIFO 每次只写一行命令、用一次有界 `IFS= read -r` 等对应 ACK，并检查内容：`perf` 必须是字面量 `ack`，BCC 是 JSON，二者不要混判。ACK 超时或内容不符则失败。
禁止无界 FIFO `read`/`wait`，禁止用固定 `sleep` 猜测编译/attach 完成。
collector 与 controller 分属两个终端、共用本次 owned run root；不要把 controller 写在 `--delay=-1` 前台命令之后的同一脚本里。

DWARF 原始栈可能含进程内存片段，**不是**无 payload，处理 `perf.data` 时按敏感数据对待。BCC map 聚合不写终端字节；仍须跟踪 map/stack 失败与窗口边缘 incomplete，不能静默当成完整样本。

## perf：stat、record、report、annotate、FlameGraph

手册：[perf-record](https://man7.org/linux/man-pages/man1/perf-record.1.html)、[perf-stat](https://man7.org/linux/man-pages/man1/perf-stat.1.html)、[perf-annotate](https://man7.org/linux/man-pages/man1/perf-annotate.1.html)。FlameGraph：[项目](https://github.com/brendangregg/FlameGraph)、[off-CPU 图](https://www.brendangregg.com/FlameGraphs/offcpuflamegraphs.html)。

`dwarf,65528` 是**每个样本的用户栈字节上限**，不是 `ulimit`、Tokio 栈大小、也不是帧数。本仓库历史采集对 owned host PID 使用：

```text
perf record --no-buildid-cache --no-inherit --delay=-1 --control=fifo:<ctl>,<ack> \
  -e cycles:u -F 997 -g --call-graph dwarf,65528 -p <owned-host-pid>
```

此前 `dwarf,16384` 曾严重截断 Tokio 根栈；65528 改善覆盖而非完美。出处：[profile-20260915T133842Z/report.md](../_ref/progress/tokio-migration/evidence/profile-20260915T133842Z/report.md)，不要把该报告的数字表抄进本文当现状。[观测契约](perf-observability.md#on-cpuoff-cpu-与-flamegraph-workflow) 的 `-F 99` 是低开销起步示例，与那次 997Hz 实测不是同一档开销，也不能把 99Hz fp 和 997Hz dwarf 当成对照。

变量经 `command -v` 解析。调用者必须自己导出已核对的 owned host PID。本文不给 `SOMA_PID` 赋示例数字；未设置就失败，禁止带着占位 PID 执行。[PTY 协议示例](perf-observability.md#pty-syscallscheduler-map-only-tracer) 里的 `12345` 只是协议说明，不能执行。

这是两条 lane，不要粘成一个脚本。`perf record --delay=-1` 在收到 `stop` 之前不会自己退出；controller 若写在 collector 后面，就永远跑不到，最后只会被 timeout 杀掉。

每次只选一种 collector。比较 fp 与 dwarf 时，两次都用 `-e cycles:u -F 997`、同一 workload 和同一 gate，只改 `--call-graph`。`-F 99` 的 fp 与 `-F 997` 的 dwarf 不是对照。两条 record 都带 `--no-buildid-cache`。下一次采集换新的 `PROFILE_ROOT`，不要复用仍打开的 FIFO。

`perf` 的 ack 是一行字面量 `ack`。仓库 BCC 工具的 ack 是一行 JSON；有界读之后要检查 JSON 内容。协议全文见 [观测契约](perf-observability.md)，此处不复制，也不沿用其中的无界 `read`/`wait`。

共享准备只做一次，在 Soma 检出根目录、启动 collector 之前：

```bash
: "${SOMA_PID:?set SOMA_PID to the checked owned host PID}"
[ -f "$PWD/Cargo.toml" ] || exit 1
DURATION=30
PROFILE_ROOT="$PWD/_ref/tmp/soma-profile-${SOMA_PID}"
mkdir "$PROFILE_ROOT" || exit 1
PERF_BIN="$(command -v perf)"
STACKCOLLAPSE="$(command -v stackcollapse-perf.pl)"
FLAMEGRAPH="$(command -v flamegraph.pl)"
CTL="$PROFILE_ROOT/perf.ctl"
ACK="$PROFILE_ROOT/perf.ack"
mkfifo "$CTL" "$ACK"
```

Lane A 是 collector 前台，与上面同一个 shell。只启动下面一条。不要在这个终端写 controller。record 收到 `stop` 后本命令返回，这就是退出等待；`timeout 240` 只是上界。

```bash
# fp。与 dwarf 对照时保持 -e cycles:u -F 997。
: "${SOMA_PID:?set SOMA_PID to the checked owned host PID}"
: "${PERF_BIN:?set PERF_BIN}"
: "${PROFILE_ROOT:?set PROFILE_ROOT}"
: "${CTL:?set CTL}"
: "${ACK:?set ACK}"
timeout 240 "$PERF_BIN" record --no-buildid-cache --no-inherit --delay=-1 \
  --control="fifo:${CTL},${ACK}" \
  -e cycles:u -F 997 -g --call-graph fp \
  -p "$SOMA_PID" -o "$PROFILE_ROOT/on-cpu-fp.perf.data" \
  >"$PROFILE_ROOT/on-cpu-fp.stdout" 2>"$PROFILE_ROOT/on-cpu-fp.stderr"
```

```bash
# dwarf。65528 = 每样本用户栈字节。频率与 fp 对照相同。
: "${SOMA_PID:?set SOMA_PID to the checked owned host PID}"
: "${PERF_BIN:?set PERF_BIN}"
: "${PROFILE_ROOT:?set PROFILE_ROOT}"
: "${CTL:?set CTL}"
: "${ACK:?set ACK}"
timeout 240 "$PERF_BIN" record --no-buildid-cache --no-inherit --delay=-1 \
  --control="fifo:${CTL},${ACK}" \
  -e cycles:u -F 997 -g --call-graph dwarf,65528 \
  -p "$SOMA_PID" -o "$PROFILE_ROOT/on-cpu-dwarf.perf.data" \
  >"$PROFILE_ROOT/on-cpu-dwarf.stdout" 2>"$PROFILE_ROOT/on-cpu-dwarf.stderr"
```

```bash
# stat 是另一次采集，不要和仍在运行的 record 共用 FIFO。
# 计数写入 -o；stdout 与 stderr 分开留下。计数不在 stdout。
: "${SOMA_PID:?set SOMA_PID to the checked owned host PID}"
: "${DURATION:?set DURATION to the collector lifetime in seconds}"
: "${PERF_BIN:?set PERF_BIN}"
: "${PROFILE_ROOT:?set PROFILE_ROOT}"
: "${CTL:?set CTL}"
: "${ACK:?set ACK}"
timeout 240 "$PERF_BIN" stat --no-inherit --delay=-1 --timeout "$((DURATION * 1000))" \
  --control="fifo:${CTL},${ACK}" \
  -e cycles -e instructions -e task-clock -e context-switches -e cpu-migrations \
  -p "$SOMA_PID" \
  -o "$PROFILE_ROOT/stat.txt" \
  >"$PROFILE_ROOT/stat.stdout" 2>"$PROFILE_ROOT/stat.stderr"
```

Lane B 是另一个终端，使用同一个 `PROFILE_ROOT`。每次一行，有界读取，并确认内容是 `ack`。workload 只在 enable 的 `ack` 之后。不要在这里 `wait`。record 用下面第一段，以 `stop` 让 lane A 前台退出；stat 用第二段，不要发 `stop`。

```bash
: "${SOMA_PID:?set SOMA_PID to the checked owned host PID}"
PROFILE_ROOT="$PWD/_ref/tmp/soma-profile-${SOMA_PID}"
CTL="$PROFILE_ROOT/perf.ctl"
ACK="$PROFILE_ROOT/perf.ack"
exec 9<>"$CTL"
exec 8<>"$ACK"
printf 'enable\n' >&9
IFS= read -r -t 30 -u 8 ENABLE_ACK || exit 1
[ "$ENABLE_ACK" = "ack" ] || { printf 'perf enable ack mismatch: %s\n' "$ENABLE_ACK" >&2; exit 1; }
# 仅在此之后运行已声明的隔离 workload。禁止连接默认 server。
printf 'disable\n' >&9
IFS= read -r -t 30 -u 8 DISABLE_ACK || exit 1
[ "$DISABLE_ACK" = "ack" ] || { printf 'perf disable ack mismatch: %s\n' "$DISABLE_ACK" >&2; exit 1; }
printf 'stop\n' >&9
IFS= read -r -t 30 -u 8 STOP_ACK || exit 1
[ "$STOP_ACK" = "ack" ] || { printf 'perf stop ack mismatch: %s\n' "$STOP_ACK" >&2; exit 1; }
exec 8<&- 9>&-
```

```bash
: "${SOMA_PID:?set SOMA_PID to the checked owned host PID}"
PROFILE_ROOT="$PWD/_ref/tmp/soma-profile-${SOMA_PID}"
CTL="$PROFILE_ROOT/perf.ctl"
ACK="$PROFILE_ROOT/perf.ack"
exec 9<>"$CTL"
exec 8<>"$ACK"
printf 'enable\n' >&9
IFS= read -r -t 30 -u 8 ENABLE_ACK || exit 1
[ "$ENABLE_ACK" = "ack" ] || { printf 'perf enable ack mismatch: %s\n' "$ENABLE_ACK" >&2; exit 1; }
# 仅在此之后运行已声明的隔离 workload。禁止连接默认 server。
printf 'disable\n' >&9
IFS= read -r -t 30 -u 8 DISABLE_ACK || exit 1
[ "$DISABLE_ACK" = "ack" ] || { printf 'perf disable ack mismatch: %s\n' "$DISABLE_ACK" >&2; exit 1; }
exec 8<&- 9>&-
```

record 的退出看 lane A 前台返回。stat 的 `--control` 只文档化 enable/disable；其 `--timeout` 是从 collector 启动起算的毫秒上限，正常到期输出计数并退出。controller 必须在该上限内完成 enable、workload 和 disable ACK；过期导致 ACK 失败时本次无效。不要靠外层 `timeout 240` 强杀结束正常采集。BCC 的有界读若得到 JSON 而不是 `ack`，按[观测契约](perf-observability.md)的 JSON 字段判定，不要把无界 `read` 当成补救。

不要 `-a`。不要运行默认全机的 `perf sched`。`perf -p` 的 sched 跟踪按**当前** pid 过滤，会漏掉 `prev_pid` / `next_pid` / wakee 在目标之外的唤醒，不能当完整调度归因。调度过滤必须使用事件字段里的那些 TID，而不是“当前采样 pid 碰巧等于目标”。

计数器常 multiplex：记录 `time_running` / `time_enabled`（或 JSON 里的对应字段）。`<not counted>` 与 unsupported event 不得当 0。context-switches 与 cpu-migrations 的绝对量和 CV 可能都很差，不能单独当机制证明。IPC ≈ instructions/cycles，只在两次计数都有效且 running 时间可比时使用。

按当前 CPU/PMU 的实际支持情况选择 branch-instructions/branch-misses、cache references/misses
或模型专属 stall 事件，记录事件定义和 user/kernel 计数范围。generic cache-misses 不能直接
等同于某一级 cache，更不能据此证明内存带宽或伪共享瓶颈。事件过多导致 multiplex 时拆成
可比的独立采集；报告原始计数及每字节/每操作归一化值，不以单一 miss rate 或 IPC 下结论。

collector 前台退出后，在 lane A 的同一 shell 里处理产物。下面以 dwarf 文件为例；若这次选的是 fp，输入换成 `on-cpu-fp.perf.data`。

```bash
: "${SOMA_PID:?set SOMA_PID to the checked owned host PID}"
: "${PERF_BIN:?set PERF_BIN}"
: "${PROFILE_ROOT:?set PROFILE_ROOT}"
timeout 240 "$PERF_BIN" report -i "$PROFILE_ROOT/on-cpu-dwarf.perf.data" --stdio \
  >"$PROFILE_ROOT/report.txt"
timeout 240 "$PERF_BIN" annotate -i "$PROFILE_ROOT/on-cpu-dwarf.perf.data" --stdio \
  >"$PROFILE_ROOT/annotate.txt"
timeout 240 "$PERF_BIN" script -i "$PROFILE_ROOT/on-cpu-dwarf.perf.data" \
  >"$PROFILE_ROOT/on-cpu.perf-script.txt"
"$STACKCOLLAPSE" "$PROFILE_ROOT/on-cpu.perf-script.txt" >"$PROFILE_ROOT/on-cpu.folded"
"$FLAMEGRAPH" --title "Soma on-CPU PID $SOMA_PID" \
  "$PROFILE_ROOT/on-cpu.folded" >"$PROFILE_ROOT/on-cpu.svg"
```

`report` 的 **Self** 是符号自身样本，**Children** 含被调者。flame 条带宽度是 **inclusive**（on-CPU 通常是样本数，off-CPU 通常是阻塞微秒），**横轴不是时间**（同类栈按字母折叠）。不能把宽框当成该函数 self。unknown、root-incomplete、lost、throttle 高时，只解释已显示的局部栈，不声称完整 caller 归因。kernel-only 栈不能标称完整 userspace 调用栈。

## AMD EPYC：BRS、IBS、LbrExtV2 与指令集级别

分支记录、精确 IP 和可用指令集随 CPU 代际变化。先查本机能力再选命令，不按型号或代号推断。
下文“本机”指 AMD EPYC 7R13（Zen 3，family 0x19）、内核 7.0.0-30、`perf` 7.0.14，均为观察值。
Zen 4 及以后的用法取自上游内核源码，本机无法运行；用前须在目标机上重新确认。

```bash
grep -m1 'model name' /proc/cpuinfo
grep -o -w -E 'brs|ibs|amd_lbr_v2|amd_lbr_pmc_freeze|perfmon_v2|avx512f' /proc/cpuinfo | sort | uniq -c
cat /sys/bus/event_source/devices/cpu/caps/branches      # 分支记录深度；文件不存在即无分支栈
cat /sys/bus/event_source/devices/cpu/events/branch-brs  # 只在 BRS 机器上存在：event=0xc4
ls /sys/bus/event_source/devices/ibs_op/format           # 本机：cnt_ctl、swfilt
```

| 能力 | CPU 与 cpuinfo 标志 | 记录内容 | 本机 |
| --- | --- | --- | --- |
| BRS | Zen 3（EPYC 7003）；`brs` | 计数溢出后连续 16 条 retired taken branch 的 from→to | 可用 |
| LbrExtV2 | Zen 4（EPYC 9004/8004）及以后；`amd_lbr_v2` 与 `perfmon_v2` | 最近 N 条分支，带 mispredict 与 speculation 标记 | 无 |
| IBS op / fetch | `ibs` | 按周期标记一条微操作：零 skid IP，以及该操作的分支、cache、延迟字段 | 可用 |

AMD 没有 Intel 式 LBR call-stack：本机 `--call-graph lbr` 打开事件失败，LbrExtV2 驱动也把
call-stack 过滤列为不支持。调用链仍用上文的 `--call-graph fp` 或 `dwarf,65528`。

这些采样在本机 `perf_event_paranoid=4` 下需要 root，仍按上文授权规则只打本次 owned workload，
产物用 `chown` 还给调用者后再分析。

Zen 3 每核只有 6 个通用计数器，没有 Intel 式固定计数器；`/proc/sys/kernel/nmi_watchdog` 为 1 时 watchdog
占用其中一个，`perf stat` 同时计超过 5 个硬件事件就会 multiplex（本机 6 个事件时各事件 running ≈ 83%，
读数是按时间缩放的估计）。要精确计数就把每轮硬件事件控制在 5 个以内、分组多跑，不为测量去改 watchdog。

### BRS（Zen 3）

```bash
# 只能固定周期，且周期必须大于 16
perf record --no-buildid-cache -e cpu/branch-brs/u -c 200003 -b -o brs.data -- <owned-workload>
perf report -i brs.data --stdio --sort symbol_from,symbol_to
perf report -i brs.data --stdio --sort srcline_from,srcline_to --addr2line "$ADDR2LINE"
perf script -i brs.data -F brstacksym   # 原始 from/to 条目，供自行聚合
```

约束如下。其中打开失败的组合都已在本机复现，机制取自内核 `brs.c`、`core.c`：

- 只能配 `branch-brs`（retired taken branch）。`cycles` 等其他事件加 `-b` 或 `-j` 会打开失败。
- 硬件不做分支类型过滤：只接受 `-b` 或 `-j any` 加特权级（如 `-j any,u`）；`-j any_call,u` 报 EINVAL。
- 不支持频率模式：`-F` 报 EINVAL；`-c 16` 同样打开失败。
- 内核把周期减去 16：计数溢出后硬件再记录 16 条 taken branch 才发 NMI。每个样本是一段连续的
  16 条 taken branch，分支地址准确；样本 IP 本身仍有 skid。
- 不加 `-b` 时只是普通的 taken-branch 采样，样本里没有分支栈。
- 同一时刻只能有一个 BRS 事件（内核固定用 PMC0），多个会被 multiplex。
- 条目不带 mispredict 和 cycles：`brstack` 的标志位是 `-`、cycles 为 0，`perf report` 的 IPC 列恒为 0。

读法：

- `symbol_from,symbol_to` 与 `srcline_*` 的 Overhead 是**被采到的 taken-branch 条目占比**，
  近似执行频度，不是 cycles。热循环回边、调用和返回都计在内。
- 只有 taken 分支：没有跳转的 `je`/`jne` 看不到。预测失败要看 `branch-misses` 计数或 IBS。
- 找某函数的调用方：在 `brstacksym` 里取 to 为 `<符号>+0x0` 的条目，按 from 符号计数。结果按
  调用（含尾跳转）次数加权，不按被调函数的成本加权；可作为 DWARF 调用链为空时的旁证。
- `--addr2line` 显式传入并记录所用实现（例如 gimli 的 Rust `addr2line`），`PATH` 上可能是另一种。
  对 PIE 手工解析时，`perf script -F ip,dso,dsoff` 给出的是文件偏移，先按 `readelf -l` 的 LOAD
  段换成虚拟地址再交给 `addr2line`。

### IBS（Zen 系列）

```bash
perf record --no-buildid-cache -e ibs_op/swfilt=1/u -F 997 -o ibs.data -- <owned-workload>
perf report -i ibs.data --stdio --sort sym
perf annotate -i ibs.data --stdio -s '<symbol>'
# 原始 IbsOpData 字段：record 加 -R，再用 perf report -i ibs.data -D 解码
```

- 本机 `ibs_op//u` 和 `cycles:upp` 都打开失败：带 `:p`/`:pp` 的 cycles 会被转发给 IBS，而本机 IBS
  没有 RIP bit63 硬件过滤。只采用户态时加 `swfilt=1`，由软件丢弃内核样本，中断开销不会减少。
- IBS 样本 IP 零 skid，指令级 annotate 比 `cycles:u` 准；它仍是采样，按样本数与 Self 解读。
- `-c` 的低 4 位被静默清零，`ibs_op` 最小 0x90、`ibs_fetch` 最小 0x10；`-F` 可用。
  `cnt_ctl=1` 改为按分派的微操作计数，默认按周期。
- `-D` 的原始字段含 `BrnMisp`、`DcMiss`、`DataSrc` 和延迟等。这是逐样本 dump，只做聚合，不贴进文档。

### LbrExtV2（Zen 4 / EPYC 9004 及以后，本机未验证）

- 前提是 `amd_lbr_v2` 与 `perfmon_v2`；深度读 `caps/branches`，由 CPUID 0x80000022 给出。
- 不绑定事件，也不限频率：可写 `-e cycles:u -F 997 -b`，或用 `-j any,u`、`-j any_call,u`、
  `-j any_ret,u`、`-j cond,u`、`-j ind_jmp,u` 等类型过滤。
- 不支持 `call_stack`（即 `--call-graph lbr`）、`no_cycles`、`no_flags` 和事务类过滤。条目没有
  cycles，但有 mispredict 与 speculation 标记。
- 没有 `amd_lbr_pmc_freeze` 时，PMI 进入内核后的分支会冲掉条目；用 user-only 过滤（如 `-j any,u`）
  保住用户态记录。
- BRS 机器上不能照搬这些命令：BRS 只接受 `branch-brs` 加固定周期。

### 指令集级别（x86-64-v3 / v4）

- 仓库本身不设 `target-cpu`：`Cargo.toml` 与仓库 `.cargo/config.toml` 都没有，默认 x86_64 target
  只启用 SSE2（`rustc --print cfg | grep target_feature`）。但调用者的全局 Cargo 配置会叠加进来：
  本机 `~/.cargo/config.toml` 的 `[target.x86_64-unknown-linux-gnu] rustflags` 带
  `-C target-cpu=native` 与 `-Cforce-frame-pointers=yes`，所以本机所有构建（含 bench 与 release）实际是
  Zen 3 的 AVX2 codegen，且都保留 frame pointer。`env -u RUSTFLAGS` 清不掉这一层。判断实际指令集看
  `objdump -d` 是否出现 `vpcmpeqb %ymm` 等 VEX 指令，或用 `cargo build -vv` 看真实 rustc 参数；
  在别的机器或 CI 上复现时，先记录对方的全局 Cargo 配置。
- `std::simd` 的 `load_or_default`/`load_or` 是 masked load；没有原生 masked load 的目标（SSE2、AVX2 的
  字节宽度）会逐 lane 展开成 `bt` + 分支 + `pinsrb`。热路径只对整块用 `from_array`/`from_slice`，
  尾块先拷进补零数组再加载，并用 `objdump` 确认没有逐 lane 分支。
- 主机能力：`/lib64/ld-linux-x86-64.so.2 --help` 会列出 `x86-64-vN (supported, searched)`；
  `rustc --print cfg -C target-cpu=native` 给出实际 target feature。本机（Zen 3）到 v3（AVX2、BMI2），
  Zen 4 起有 AVX-512，达到 v4。
- `-C target-cpu=x86-64-v3`、`x86-64-v4` 或 `znver4` 只作为编译层的独立候选（见“C / Rust 优化决策”），
  单独冻结产物，不是默认 release。v4 产物在 v3 主机上可能因非法指令（SIGILL）退出，只能在目标机测；
  v3 主机上的结论也不能外推到 v4。

## BCC / eBPF 与仓库入口

[BCC](https://github.com/iovisor/bcc)、[bpftrace](https://bpftrace.org/docs/release_025/)。
本 Linux x86_64 上，BCC 标准 helper 的用户态回溯是 **FP walk**，不是 `perf` 那种用户态 DWARF unwind。
不要对已安装的 `offcputime` 等工具承诺实验性 `--dwarf` / `-D`。
`BPF_STACK_TRACE(..., 16384)` 与 `--stack-storage-size` 是**唯一栈的 map 槽位数**，
不是字节、也不是深度；与 `dwarf,65528` 的“每样本字节”不是同一量纲。

off-CPU 经过时间包含可运行队列等待，不只是阻塞 I/O。async 任务挂起不必表现为线程 off-CPU。优先 map 内聚合，记录 map/stack 失败与 incomplete 边界；禁止热路径 per-event `printf` 流。

```bash
: "${SOMA_PID:?set SOMA_PID to the checked owned host PID}"
: "${DURATION:?set DURATION}"
: "${PROFILE_ROOT:?set PROFILE_ROOT to this run _ref root}"
: "${FLAMEGRAPH:?set FLAMEGRAPH}"
BCC_PYTHON=/usr/bin/python3
OFFCPU="$(command -v offcputime-bpfcc || command -v offcputime)"
# offcputime-bpfcc 是 Python 包装，用 "$BCC_PYTHON" "$OFFCPU"。
# 另一实现不要套这层解释器，按其 --help 调用。
case "$OFFCPU" in
  *offcputime-bpfcc) ;;
  *)
    printf 'OFFCPU=%s is not the Python wrapper; read its --help\n' "$OFFCPU" >&2
    exit 1
    ;;
esac
timeout 240 "$BCC_PYTHON" "$OFFCPU" -p "$SOMA_PID" -s -f "$DURATION" \
  >"$PROFILE_ROOT/off-cpu.folded" 2>"$PROFILE_ROOT/off-cpu.stderr"
"$FLAMEGRAPH" --title "Soma off-CPU PID $SOMA_PID" --countname usec \
  "$PROFILE_ROOT/off-cpu.folded" >"$PROFILE_ROOT/off-cpu.svg"
```

`OFFCPU` 经 `PATH` 解析。`offcputime-bpfcc` 是 Python 包装，用 `"$BCC_PYTHON" "$OFFCPU"`；另一实现不要套这层解释器，按其 `--help` 调用。`-s` 是地址偏移，**不是** folded；`-f` 才是 folded。`-K` 只有内核栈，不能标成完整 userspace。若本机 flags 不接受 `-p PID -s -f DURATION`，记录版本与等价的 **PID 过滤 + folded** 命令，禁止退回 system-wide。若输出不是 folded，先用已记录的 stackcollapse 转换，不要把原始文本直接喂给 FlameGraph。bpftrace / BPF CPU profiler 仅作可选模板：先读本机 `-h`，同样只打 owned PID。

仓库入口（完整协议只查[观测契约](perf-observability.md)，此处只列调用面）：

| 脚本 | 调用 | 要点 |
| --- | --- | --- |
| `scripts/perf/trace-pty-syscalls-bcc.py` | `--pid --tid --fd --ack` | control：`ping`/`enable`/`disable`/`stop` 各等一行 JSON ACK；stdout：`ready` 然后 `summary`；内核栈 only；readv 最多 8 iov |
| `scripts/perf/collect-soma-usdt-bcc.py` | `--pid --duration --output`（新目录）`--group` | 仅 `runtime` / `spawn`；stdout `ready` 回执后再跑负载；不要旧 wait/dispatch/fd/buffer 组 |

`enable` ACK 之前不得放 workload；`disable` ACK 之后才结束窗口。USDT 的 feature-off、feature-on 未附着、feature-on 已附着是三种不同成本，分开存档。kernel-only 栈不得称为完整用户调用栈。

```bash
: "${SOMA_PID:?set SOMA_PID to the checked owned host PID}"
BCC_PYTHON=/usr/bin/python3
OUTPUT="$PWD/_ref/tmp/soma-usdt-${SOMA_PID}-30s"
timeout 240 "$BCC_PYTHON" scripts/perf/collect-soma-usdt-bcc.py \
  --pid "$SOMA_PID" --duration 30 --group runtime --group spawn \
  --output "$OUTPUT"
# stdout 出现 {"event":"ready",...} 后再启动 workload；完整字段见 docs/perf-observability.md
# --group 可只开 spawn，避免 runtime uprobe；禁止 wait/dispatch/fd/buffer

# PTY tracer：PID/TID/fd 必须事先确认属于本次隔离 server
# ACK 协议示例见 docs/perf-observability.md，此处不复制 FIFO 全文
```

## C / Rust 优化决策

先证据，后改代码。保持 OOM、背压、公平性与用户面正确性。优先 safe Rust。
禁止把 blanket `unsafe`、全局关边界检查、未测 SIMD、或到处 `inline`/`restrict` 当默认手段。
[C `restrict`](https://en.cppreference.com/c/language/restrict) 是**别名正确性契约**
（另见 [object](https://en.cppreference.com/c/language/object)）：写错是 UB，不是加速开关。

| 证据指向 | 调查 | 可考虑 | 禁止 |
| --- | --- | --- | --- |
| 业务符号 Self 高 | 算法是否做多余工作 | 减少遍历/格式化/重复解析 | 未定位就上 SIMD |
| 分配、拷贝高 | heaptrack / DHAT；clone/to_vec | 复用缓冲、少临时 `String` | 去掉 fallible 增长或 OOM 路径 |
| IPC 低、cache 不友好 | 布局；伪共享需专门测量 | 对齐、减少跨 cache line 共享 | 用 Callgrind 当 false-sharing 证明 |
| Arc/Mutex 在 flame 中突出 | 争用与唤醒 | 缩小临界区、避免全局锁 | 为拆锁引入无协议共享 |
| bounds check / dyn / 未内联 | annotate + remarks | 单态、iterator、局部 `inline` | crate 级关检查、盲目 `#[inline(always)]` |
| 未向量化 / I-cache | remarks、代码体积 | 简化热循环；权衡体积 | 为体积牺牲已测热路径 |
| I/O 小批次、不公平、水位异常 | PTY/USDT 聚合 | 批次、背压、公平调度 | 改变用户可见顺序或吞 WouldBlock |
| off-CPU 高 | 阻塞 vs 可运行排队 vs async 挂起 | 对因修复 | 把 `.await` 当线程 sleep 优化 |

优化不只限于改热路径源码；可从**编译、Rust 表达、算法和运行流程**四个层面选择一个由
profile 支持的局部假设。编译层可比较 `opt-level`、LTO、codegen units、目标 CPU 或 PGO，
但须分别冻结真实编译命令、工具链和产物，先用 `perf stat`/栈/`annotate` 证明目标成本，
再在原工作负载及留出场景比较；替代 profile 不自动成为默认 release 的验收结果。
Rust 层可据分配/拷贝/动态分派/边界检查的实测成本调整容器、所有权和数据路径，不靠
无依据的 `unsafe`、全局关闭检查或牺牲 OOM 契约。算法层只对已定位的重复工作或复杂度
实施最小替换，并验证等价输出、错误与极端输入。流程层可改善 I/O 批次、任务交接、
背压与调度，但必须测得 on/off-CPU、CPU 计数和用户面延迟的整体净效应；不得以一个
等待点消失抵消其它客户端饥饿或资源增长。每轮只改一个可辨识因素，做失败前复现、
相关行为/资源回归及无插桩双边对照；不达标就保留原始证据并撤回实验，不叠加猜测。

固定 C tmux 是用户行为权威；现有性能冻结参照是历史 Soma/Rust+libevent，不是纯 C。
若另称性能超过 C tmux，须使用固定 commit 的**优化 C 构建**及可比的库、平台和负载
另立证据；不能用 `-O0` 的功能对照产物或把历史 libevent 结果换标签。

工具边界：

| 工具 | 用途 | 不是 |
| --- | --- | --- |
| `perf` record / report / annotate | on-CPU 样本、Self/Children、指令 | 完整 async 因果链 |
| `perf stat` | 计数器（含 multiplex 注释） | 无 running 时间的精确 IPC |
| BCC / bpftrace | off-CPU、USDT、map 聚合 | 已安装 helper 的 DWARF unwind |
| `strace -c` | 短窗口 syscall 计数 | 低开销；热路径可接受 |
| [heaptrack](https://github.com/KDE/heaptrack) / [DHAT](https://valgrind.org/docs/manual/dh-manual.html) | 堆分配 | CPU 热点本身 |
| Cachegrind / Callgrind | **模拟**缓存与调用模型 | false-sharing 证明 |
| [Criterion](https://bheisler.github.io/criterion.rs/book/analysis.html) | 微基准 | 产品验收策略 |
| [hyperfine](https://github.com/sharkdp/hyperfine) | CLI 墙钟 | 持久 server 成本 |
| [Miri](https://github.com/rust-lang/miri) / sanitizers | 正确性 | 性能；含 FFI/OS 的应用路径常常不受支持 |

Rust 习惯与测量概述见 [The Rust Performance Book](https://nnethercote.github.io/perf-book/)。指标选择应对准正在调查的机制：算法、分配、拷贝、cache 局部性、Arc 争用、bounds check、dyn dispatch、内联、向量化、代码体积、I/O 批次、背压、公平性。不要把无关指标的改善拿来抵消验收失败。正确性工具与性能分轨；Miri/sanitizer 失败不能解释成“没问题”，成功也不能当性能证据。

## 编译器 remarks 与 PGO

Clang 向量化 remarks 是可选模板，本文不执行。把 `SOURCE_FILE` 设成真实 C 源后再编译单个翻译单元；未设置则失败退出，不会编译占位路径。`-c` 与 `-o` 都落在 `_ref/tmp`，不链接、不安装。

```bash
: "${SOURCE_FILE:?set SOURCE_FILE to a real .c path; optional, do not run this placeholder}"
timeout 60 clang -O3 -c \
  -Rpass=loop-vectorize \
  -Rpass-missed=loop-vectorize \
  -Rpass-analysis=loop-vectorize \
  -fsave-optimization-record \
  -foptimization-record-file="$PWD/_ref/tmp/opt-remarks.yaml" \
  -o "$PWD/_ref/tmp/opt-remarks.o" \
  "$SOURCE_FILE"
```

语义见 [LLVM Remarks](https://releases.llvm.org/18.1.0/docs/Remarks.html)。missed/analysis 是编译器当时的解释，不是运行时热点，也不能替代 `perf annotate`。

PGO（[rustc PGO](https://doc.rust-lang.org/rustc/profile-guided-optimization.html)）：train、merge、use 必须使用匹配的 LLVM 与 flags；用**留出**的 workload 验证。训练负载上的增益不保证泛化，更不保证产品验收通过。PGO 构建是另一种特化，须与普通 release 分开存档，不能把 PGO binary 的墙钟写成默认验收数字。

## 验证与归档

对照通过前核对：

- 同语言前后对照：同一编译器、profile、依赖环境、固定 workload、样本策略与判定标准。
- C/Rust 或冻结跨版本：已记录工具链、构建参数与 native 依赖；没有把差分单独归因到 Tokio。
- 不可变二进制；记录构建命令、源码身份与 SHA-256；没有并行构建替换被测文件。
- 采样窗口符合声明的 workload；稳态窗口排除 startup / attach / warmup / cleanup，启动指标则保留其原本测量的启动阶段。
- PID / starttime / exe / hash / NSpid 在窗口前后一致。
- CPU 放置与实际 affinity 已核对，A/B 的 server/client/producer/observer 策略相同；绑核与默认调度结果未混算。
- 报告了 CPU 样本总量或阻塞时间总量，以及 unknown、root-incomplete、lost、throttle、multiplexing。
- flame 宽度已注明 inclusive 含义；未把横轴当时间；未把 Children 当 Self。
- 没有丢掉慢样本，没有用重跑覆盖首次失败。
- instrumented 与 uninstrumented 分开保存。
- 相关行为回归已跑；实际提升、离散度与未解决项已写出。

每份诊断至少留下：精确命令、源码身份、二进制 SHA-256、PID/starttime/namespace、采样窗口、gate 回执、质量计数、产物 SHA-256。on-CPU 与 off-CPU 图分别注明宽度含义。清理仅限本次创建的进程、socket 与临时资源；保留首次失败和用于支持结论的原始证据。跨会话证据放在 `_ref/progress/<topic>/`。

## Subagent 上下文与范围审查

每次性能相关委派都必须显式提供 `docs/perf.md`，要求执行者先读；采集前重新核对本文与用户
最新要求，不能仅沿用旧会话的条件。委派上下文同时包含：

- 当前性能目标、允许修改的模块、禁止触碰的范围，以及本次唯一假设/交付物。
- 已有原始证据、已证实与已证伪结论、尚未确定的问题，避免重复探索或把猜测写成根因。
- 冻结 A/B 的源码与二进制身份、profile/插桩差异、具名负载、采样策略、CPU 绑定及角色放置。
- 要使用或复用的 perf/eBPF/USDT/FlameGraph 入口、owned PID/gate/质量门、执行时限和产物路径。
- 功能与无插桩性能验证方式；需要临时定点插桩时的范围、移除方式和证据保留要求。

主线程必须审查 Oracle 和其他 subagent 的建议是否仍服务于当前瓶颈，以及是否有更小的
观测或修正。咨询建议不是扩大范围的授权：不能把所有建议自动转成前置关卡，不能为了保住
一个失败候选而顺带重构无关子系统。超出边界时返回证据和最小下一步，由主线程裁定。

## 常见误读

| 说法 | 实际 |
| --- | --- |
| `dwarf,65528` 是 Tokio/ulimit 栈或帧数 | 每样本**用户栈字节**上限 |
| `--stack-storage-size 16384` 是深度或字节 | BPF **唯一栈 map 槽位** |
| 观测契约的 `-F 99` 等于历史 997Hz | 99 是低开销起步；997 是那次实测 |
| `main` 有 `push rbp` 所以全栈完整 | 只说明该函数；覆盖靠 unknown/root-incomplete |
| `.eh_frame` 没有就绝对不能 DWARF unwind | 这条说的是 CFI 缺失，不是 `.debug_*` 缺失。缺 `.eh_frame` 时 `perf --call-graph dwarf` 质量下降；若另有 `.debug_frame`，不能说成绝对不能 unwind。无 `.debug_*` 但 `.eh_frame` 仍在时，用户态 DWARF unwind 仍可能成功。FP walk 不依赖 `.eh_frame` |
| flame 越宽、越靠左越热、越像时间线 | 宽度 inclusive；横轴不是时间；Self ≠ Children |
| off-CPU 微秒 = 阻塞 I/O | 含可运行排队；async 挂起不必 off-CPU |
| `perf -p` sched 已限定目标 | 可能漏外部 wakeup；默认 `perf sched` 是全机，禁止 |
| BCC offcputime 会 DWARF unwind | 本机 helper 是 FP walk |
| root 采集器 ⇒ root workload | 否；须保留 `SUDO_UID` |
| profiling / USDT binary 可当验收 | 否 |
| 配置键在就等于栈完整 | 要看 `-vv` 与 ELF；预编译 std 无自动 FP |
| Callgrind 证明了 false sharing | 它是模拟模型 |
| 重跑把首次失败刷掉 | 禁止 |
| 本机 paranoid=4 是要设置的值 | 只是观察约束 |

## 权威参考

- Rust/Cargo：[codegen](https://doc.rust-lang.org/rustc/codegen-options/index.html)、[profiles](https://doc.rust-lang.org/cargo/reference/profiles.html)、[`profile-rustflags`](https://doc.rust-lang.org/cargo/reference/unstable.html#profile-rustflags-option)、[`build.rustflags`](https://doc.rust-lang.org/cargo/reference/config.html#buildrustflags)、[PGO](https://doc.rust-lang.org/rustc/profile-guided-optimization.html)
- Linux：[perf-record](https://man7.org/linux/man-pages/man1/perf-record.1.html)、[perf-stat](https://man7.org/linux/man-pages/man1/perf-stat.1.html)、[perf-annotate](https://man7.org/linux/man-pages/man1/perf-annotate.1.html)
- AMD PMU 驱动（内核 `67f0943b394d`）：[brs.c](https://github.com/torvalds/linux/blob/67f0943b394d920b6c142aad8c6af94340342ae7/arch/x86/events/amd/brs.c)、[lbr.c](https://github.com/torvalds/linux/blob/67f0943b394d920b6c142aad8c6af94340342ae7/arch/x86/events/amd/lbr.c)、[ibs.c](https://github.com/torvalds/linux/blob/67f0943b394d920b6c142aad8c6af94340342ae7/arch/x86/events/amd/ibs.c)、[core.c](https://github.com/torvalds/linux/blob/67f0943b394d920b6c142aad8c6af94340342ae7/arch/x86/events/amd/core.c)；LBR freeze 见 [598c2fa](https://github.com/torvalds/linux/commit/598c2fafc06fe5c56a1a415fb7b544b31453d637)
- 方法：[USE](https://www.brendangregg.com/usemethod.html)、[FlameGraph](https://github.com/brendangregg/FlameGraph)、[off-CPU](https://www.brendangregg.com/FlameGraphs/offcpuflamegraphs.html)
- 观测：[BCC](https://github.com/iovisor/bcc)、[bpftrace](https://bpftrace.org/docs/release_025/)
- 优化与测量：[perf-book](https://nnethercote.github.io/perf-book/)、[Criterion](https://bheisler.github.io/criterion.rs/book/analysis.html)、[hyperfine](https://github.com/sharkdp/hyperfine)、[LLVM Remarks](https://releases.llvm.org/18.1.0/docs/Remarks.html)
- 契约与正确性：[restrict](https://en.cppreference.com/c/language/restrict)、[object](https://en.cppreference.com/c/language/object)、[Miri](https://github.com/rust-lang/miri)、[heaptrack](https://github.com/KDE/heaptrack)、[DHAT](https://valgrind.org/docs/manual/dh-manual.html)
