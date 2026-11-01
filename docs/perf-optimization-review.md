# Tokio 运行路径性能优化复盘（2026-09-16 至 09-25）

本文记录 Tokio native 化之后那一轮性能优化：遇到了哪些问题、做了哪些改动、哪些保留哪些回退、
过程中犯过哪些错误，以及暂停时的现状。负责人已决定**暂停性能优化**，等重写完成后再继续；
本文是下一轮的起点。

- 测量方法、构建 profile、perf/BCC 用法见 [性能工程指南](perf.md)，本文不重复。
- 根因的架构分析见 [Tokio 架构分析](tokio-architecture-performance.md)。
- 场景参数与计时边界见 [perf-workloads.md](perf-workloads.md)，压测脚本与运行方式见 [`tests/perf/README.md`](../tests/perf/README.md)。
- 逐日行动、原始数字和证据路径在 `_ref/progress/tokio-native-architecture/exploration.md`
  （不入库），本文只保留结论与可复用的教训。

## 1. 目标与参照

目标由负责人设定：Soma 在每个延迟/吞吐端点以及 CPU、RSS 上都要**领先**固定参照，
而不是早期的“退化 < 5%”预算。零基线、计时分辨率和离散度不能用来制造领先。

| 参照 | 身份 | 用途 |
| --- | --- | --- |
| 固定 C tmux | `e880cf63`，Clang 22 `-O3`，SHA `b2412d7d…`，链接 ncurses 6.6 / libevent 2.1.13 | 行为与性能的主参照 |
| libevent-ref | SHA `4910d74e…`，**历史 Soma/Rust + libevent**，不是纯 C | 旧矩阵的参照 |

平台：Linux x86_64，EPYC 7R13（48 核 96 线程、6 个 L3），amd-pstate passive + `schedutil`，
内核 7.0.0-30。

## 2. 场景与指标

场景和参数沿用 WP9 冻结的测量驱动，本轮没有改动，保证各轮数字可比。具体命令见 `tests/perf/`。

| 场景 | 负载 | 指标 | 反映的路径 |
| --- | --- | --- | --- |
| throughput single / four | 1 或 4 个 pane 共输出 16 MiB（64 KiB 块、满速），每 5 ms `list-panes` 轮询直到 pane 结束 | MB/s、server CPU 秒、peak RSS | PTY 读、parser、屏幕写、读门与背压 |
| latency input | attached client，pane 每 5 ms 输出 64 B；20 次输入回显 | avg / P95 ms | TTY → server → PTY → server → TTY 往返 |
| latency resize | 同上；20 次 SIGWINCH 在 97x31 与 80x24 之间切换，用 `display-message` 轮询确认 | avg / P95 ms | resize 传播加短命 CLI 往返 |
| latency timer | 20 次 `run-shell -d 0.02`，轮询 option 确认 | avg / P95 ms（含 20 ms 延迟） | deadline、job 与短命 CLI |
| slow pipe | 1 MiB 输出，`pipe-pane` 消费者每 5 ms 读 4096 B；另一个 client 发 20 次 `display-message` | 另一个 client 的 avg / P95 | pipe 背压下的调度公平 |
| slow control | 8 MiB 输出（64 KiB / 20 ms），一个 `-C` client 从不读 stdout；另一个 client 发 20 次 ping | 同上，另查 `%pause` 位置 | control 背压（HIGH / LOW / age）与公平 |
| CLI 往返（`profile-cli-roundtrip.sh`） | 私有 server 上跑 N 次短命 `display-message`，可叠加 control / throughput 负载 | 每次 CLI 的 server/client 指令、cycles、syscall、缺页 | client 启动、identify、peer IPC |

判读规则（本轮的经验结论）：

1. 默认 `schedutil` 下，每个短命 CLI 被 `sugov:N` 抢占 105–130 次，同一二进制单轮单端点能
   翻转 ±10%。切到 `performance` 后抢占归零，other-client 延迟约减半。**单轮 latency 不能下结论**，
   至少跑两轮，再配合确定性计数（指令数、syscall 数、缺页数）一起判断。
2. 确定性计数用交错的 4 对 `perf stat`，每次 300 CLI；4/4 同向才算有效。
3. 一次只改一处；先过行为门再看收益；没有净收益就回退。

## 3. 暂停时的现状

代码处于 peer-fusion 版本（未提交，源码摘要 `9fa330d8…`，release SHA `69f70e1d…`）。
下表是 Soma 相对固定 C tmux 的差距，**正数表示 Soma 更慢或更大**：

| 端点 | 最近两轮（short-io-clear / peer-fusion 对 C） |
| --- | --- |
| input avg | +4.2% / +19.9%（噪声大，两轮前曾领先 C 13%） |
| resize avg | +13.3% / +7.1% |
| timer avg | +2.6% / +5.9% |
| slow pipe other-client avg | +13.1% / +13.8% |
| slow control other-client avg | +12.7% / +3.2% |
| throughput single / four | 吞吐低 3.6–3.8% / 3.8–3.9%，server CPU +3–5% |
| peak RSS single / four | +1.4 MB / +2.1 MB |
| CLI 每次（空载） | server 约 0.47M 条指令，C 约 0.4M；client 约 5.7M，C 约 4.8M；墙钟约 +3% |

对 libevent-ref 的结论：input 领先，无负载 CLI 墙钟快约 10%。

一项关键观测：在绑核条件下跑同一个 throughput 负载，server 总指令数 C 为 4.298G、Soma 为
4.32G（+0.6%），cycles 与耗时互有胜负。**每字节的 server 工作量已与 C 持平**。runner 不绑核，
其中稳定约 3.8% 的吞吐差来自 producer 与 server 之间的调度和唤醒节奏：吞吐存在快慢两档，
快档 EAGAIN 约 100 次，慢档 400–700 次、`epoll_wait` 600–950 次。两个版本都会进入这两档。

## 4. 发现的问题（按发现顺序）

1. **短命 CLI 的 peer IPC 每帧一次 `sendmsg`**：identify 约 22 帧，逐帧唤醒 server；upstream
   `msgbuf_write` 会合并成一次写。
2. **PTY 读路径的内核等待**：任务在 owner 消费前连续读，正短读后续读会落进
   `n_tty_read → tty_buffer_flush_work → wait_for_completion`，16 MiB 负载中出现 1864 次、共 11.3 ms 的
   sleep。另有逐块 `vec![0; 16 KiB]` 分配加两次拷贝。
3. **自动 `%pause` 迟发或不发（行为缺陷，所有 Soma 版本都有）**：control 编码只看队列是否低于
   HIGH，而 libevent 只在输出 ≤ LOW 且 fd 可写时回调。负载下失败率 2–4/10，C 为 0/10。
4. **pipe 写遇 EAGAIN 时逐次减半重试**：一轮约 14 次，每次写几百字节；upstream 不做这种探测。
5. **eventfd 自唤醒**：Tokio 1.53.1 的 `TimerEntry::reset` 在不能延长时会 reregister 并无条件
   unpark。来源是 10 ms `WindowOffset` 的登记和 `dispatch_deadline_turn` 的重设，9 秒内约 500 次。
6. **每帧取一次 pid**：`proc_send` 每帧 `getpid`，每个 client 约 18 次；upstream 每个 imsgbuf 只取一次。
7. **资源槽位泄漏**：关闭的资源不回收槽位，注册要线性扫描，表随历史连接数无界增长。
8. **信号轮询**：driver 每次唤醒轮询 8 个 `tokio::signal` 流，每次 CLI 约 25k cycles。
9. **接收缓冲**：每次 `recvmsg` 都 `calloc(65535)`，是 client 缺页和 server `memset` 的主要来源。
10. **任务 + channel 的交接结构本身**：pane/pipe/control/peer 各有独立任务，经 channel 交给 core，
    每条消息都要多一次调度。这是计划 §2.7“热 I/O 融合”的依据。
11. **client 启动固有成本**（未改，属依赖或架构决定）：std 运行时为栈保护读 `/proc/self/maps`，
    signal-hook 的 `Prev::detect` 多出 9 次 `rt_sigaction`，Tokio runtime 的
    `epoll_create1` / `eventfd` / `socketpair` 与 timeout=0 的 `epoll_wait`，unwind 需要 `libgcc_s`，
    代码段 3.79 MB（C 为 1.28 MB）。

## 5. 保留的优化

每项都单独冻结 release、通过行为门（cli-smoke、真实 PTY、control 背压 ×3、wp7、
control-disconnect、相关上游用例），再与前一版做 A/B。

| 名称 | 改动 | 主要收益（相对前一版） |
| --- | --- | --- |
| peer-write-gather(-2) | peer 排队帧合并成一次 `sendmsg`，fd 只随首帧；队列初始容量 8 | server 指令 -11.5%；client sendmsg 22→6；`performance` 调频下 input -6.4%（9/10） |
| peer-recv-buffer | 每个 peer 复用一块接收缓冲 | client 缺页 252.6→247.5，server 指令约 -3% |
| control-low-watermark | 仅在 control 队列 ≤ `CONTROL_BUFFER_LOW` 时补编码（对齐 upstream 写回调） | `%pause` 失败率 2–4/10 → 0/8，位置 28913（C 28960） |
| pipe-single-write | 去掉 EAGAIN 减半探测，每次只做一次写 | EAGAIN 写从数百次降到 14 |
| peer-pid-once | 每个 peer 只取一次 pid | client syscall 245→224/CLI，server 指令 -1.2% |
| resource-slot | 关闭的资源回收槽位 | server 指令 -2.5%，cycles -4.3%，并消除无界增长 |
| signal-wake | 8 个信号流合并为一个 wake socket 加 `pending` 标志，去掉 Tokio `signal` feature | server 指令 -7% |
| recv-buffer-grow | 接收缓冲 16 KiB 起步，读满后扩到 65535 | client 缺页 245.6→233.5 |
| endpoint-fusion | pane/pipe/control 不再 spawn 任务，由 core 按就绪队列直接服务；读直接进 `ingress`；control 改用 `request_writable`（对应 `EV_WRITE`） | input -24%，resize -15%；`%pause` 时序与 C 一致（29009） |
| short-io-clear | endpoint 短读、短写后 `clear_ready`，仍就绪时才自排队 | 修复融合引入的 slow pipe 回退，slow pipe 快 30%（5/5） |
| peer-fusion | peer socket 由 core 直接服务，删除 `PeerTransport` 任务和三条 channel；带 `SCM_RIGHTS` 的短读不清就绪 | server 指令 -7.7%、cycles -8.7%（4/4）；input 快 25–30% |

与 upstream 语义对齐的行为修复（`%pause`、control 写回调、wp7 测试条件）按“向固定 C 对齐”处理，
不属于用户可见行为变更。

## 6. 尝试后未采纳或已回退

| 候选 | 结果 | 原因 |
| --- | --- | --- |
| 短读后 yield 一次（B） | 否决 | 内核等待消失，但 poll 次数从 57 增到 4099，并改变 control 首窗口水位，`%pause` 没有生成 |
| 读请求改 4095 B（C-4095） | 否决 | sleep 降到 406 次，但 read、EAGAIN、poll 增多；绑核下 cycles +2–3%，slow pipe +9.4% |
| PTY 读入 `spare_capacity` | 否决（依据不可靠） | 因一次 control 背压失败被否，后来发现该失败是既有 `%pause` 缺陷。重写后可重新评估 |
| deadline-lazy-reset | 回退 | 每次等待最多重设一次 `Sleep`，行为门全过，但 CLI 与吞吐负载的指令数不变，两轮 latency 方向相反 |
| timerfd 替代 Tokio timer | 未做 | 只是把成本换成 settime/read，需要先证明净收益 |
| 去掉 `/proc/self/maps`（`no_main`）、`panic=abort` | 负责人决定不做 | 影响启动与 unwind 契约 |
| 无 runtime 的短命 client | 未批准 | 需要独立设计与完整协议生命周期支持 |

## 7. 犯过的错误与教训

**参照与测量**

- **参照身份误判**：只凭动态依赖，就把 `4910d74e…` 当成纯 C tmux。on-CPU 栈里出现了
  `std::rt` 和 `event_base_loop`，才证明它是历史 Rust + libevent。教训：参照身份要用运行时证据
  （栈、符号）确认，并写进身份表。
- **把调频噪声当成回归**：peer-write-gather 两轮 slow control +10%，一度被怀疑是劣化；
  之后 16 轮有效运行都没有复现。挂 bpftrace 后发现抢占者 100% 是 `sugov`，切 `performance`
  后证实了这个因果。教训：先排除调频，再谈代码路径；单轮单端点不下结论。
- **测量被外部 Cargo 打断**：完整矩阵在第 44 对、C lane 在第 12 对、多轮 A/B 都被 quiet gate 拦下，
  而 `status.log` 仍写着 rc=0。教训：只认 `run.json` 的 `status == captured`；`tests/perf/run-ab.py`
  已改为非 captured 时返回非零。测量期间自己也不能跑 cargo。
- **在噪声上累积推断**：吞吐 A/B 的 slow pipe 与 latency 集的 slow pipe 方向相反，都是单轮结果。
  教训：用绑核的同负载 `perf stat` 找确定性差异，runner 只用来确认最终方向。

**行为门与测试**

- **门禁漏项**：pipe-single-write 当时没跑 `wp7_control_lifecycle`，回归到后面才发现。
  更深一层：该测试的前提“FIONREAD 恰等于 4096”是旧减半探测的产物，固定 C 同样失败。
  教训：每个候选都跑一遍 `cargo test --tests` 全量；断言要先在 C 上验证。
- **用单次失败否决候选**：PTY `spare_capacity` 因一次 `%pause` 超时被否，事后发现所有版本
  都有 2–4/10 的失败率。教训：否决前先测 baseline 的失败率。
- **变异测试假阳性**：一次变异没有触发重编译，就“通过”了；恢复变异时编辑工具还匹配到了错误位置。
  教训：确认输出里有 `Compiling`，用 `--exact` 跑具体测试，恢复后用 grep 核对。
- **现有测试抓不到变异**：deadline 的 `one_sleep_tracks…` 恰好创建时就是最终 deadline，
  去掉 reset 也能通过。教训：新语义必须配一个会被变异打红的测试。

**设计与实现**

- **融合时就绪规则写错两次**：
  - endpoint 融合后，短写没有清就绪，每次消费者读都要多空转一轮，slow pipe 慢了 8.7%。
  - peer 融合时，按“短读即读空”清就绪，但 Linux 在带 `SCM_RIGHTS` 的消息之后会结束本次
    `recvmsg`，后面还有数据，导致 `IDENTIFY_STDOUT` 卡 5 秒。这一次是测试抓到的。

  教训：边沿触发的就绪规则要按资源类型（PTY、pipe、带 fd 的 Unix 流）逐一核对内核语义，
  并为每种资源写回归测试。
- **没先量化成本就动手**：deadline-lazy-reset 以 eventfd 自唤醒分析为依据直接实现，
  结果确定性指标没有任何变化，只能回退。`%pause` 47 字节差也曾被猜成减半写所致，后来证伪。
  教训：先用计数或剖析证明这块成本足够大，再改代码。
- **局部等待消失不等于全局收益**：短读 yield 消除了内核 sleep，却让 poll 次数暴增，
  背压行为也变了。

**工具与委派**

- **观测工具自身有错**：
  - `offcpu.bt` 首版按栈汇总的结果与逐进程数值矛盾。
  - `matrix-ping.bt` 的排队口径错误；进程标题被截断，server 无法识别。
  - bpftrace 把 `Attached` 打到 stderr，被误判为未附着。
  - BCC 用相对路径解析失败，被误归因成“不支持 local symbol”。
  - memset/memmove 是 IFUNC，按名挂 uprobe 只命中 resolver。

  教训：观测工具要先对已知答案做负控，再拿去测产品。
- **委派产物需要主线程复核**：collector 草稿有计数错位、过滤错误、超时仍算成功等多处缺陷，
  它的 11 项单测却全绿。另有两次委派只有 prompt 没有执行，因无活动而超时。
- **违反工作规则**：曾用 sed 修改脚本；也曾在 zsh 下因参数未分词导致 C 运行 usage 报错。

## 8. 重写后继续优化的建议

1. **先补测量**：
   - 固定调频策略（建议测量窗口内切 `performance` 并记录、恢复）。
   - 增加多 pane（如 32、128）的吞吐与延迟场景：`window_pane_endpoint_event` 对每个事件线性扫描
     全部 pane，endpoint 路由还会重复遍历 owner，现有 1–4 pane 负载测不出这些成本。
   - 为每个候选同时采集 runner 结果和绑核 `perf stat`。
2. **吞吐与 slow pipe**：每字节工作量已与 C 持平，下一步要看 PTY 交接的双稳态（EAGAIN 与
   `epoll_wait` 的快慢档）和 producer/server 唤醒节奏。建议对照 C 做 off-CPU 与唤醒链分析。
3. **短命 CLI 与 resize/timer**：other-client 延迟基本等于 client 进程生命周期。client 仍比 C 多约
   0.9M 条指令，来自 Tokio runtime、signal-hook、std 运行时初始化和选项表初始化；需要精简
   client 角色的设计决定。
4. **RSS**：peak RSS 比 C 多约 1.4–2 MB，约 1 MiB 是固定增量，需要先分解（匿名页、代码页、
   保留容量），再决定改哪里。
5. **eventfd 自唤醒**：本轮证明它在现有负载里不是主要成本；除非新场景显示占比升高，否则不要再为此改 deadline 表。
6. **流程**：一次一个改动；行为门（含上游 151 项）在前，确定性计数与两轮 latency 在后；
   没有净收益就回退。每个候选冻结 release，并把源码摘要写入记录。
