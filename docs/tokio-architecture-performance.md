# Tokio 迁移的性能根因与原生执行模型

本文整理 2026-09-15 至 2026-09-17 的调查与架构讨论，供后续设计、实现和评审参考。
它解释当前 libevent-compatible Tokio 适配层的性能问题，以及放弃内部兼容协议后可能获得的收益。

**这不是重写执行计划、性能通过报告或默认后端切换授权。** 当前进度、完整运行身份与验收结果以
[迁移主题记录][progress]为准；开发约束见[开发指南][guide]，用户可见差异以 [DIFF.md][diff] 为准。
文中的代表性数字是特定调查的历史证据，不是跨版本、跨平台的性能承诺。

## 1. 结论与适用边界

最高层可辩护的架构问题，不是“Rust/Tokio 天生慢”，而是两种执行模型之间的适配成本：

- tmux 的业务依赖同步 callback、event turn 和 application maintenance 的阶段关系。
- Tokio `AsyncFd` 提供可缓存、可能是假阳性的 readiness，不承诺一次就绪就对应一次有效业务进展。
- 兼容层重新维护 event 身份、订阅、排队、timer、signal、rearm 与 callback 交付。
- 映射不当时，既可能为同样的字节增加无进展工作，也可能改变背压反馈，使业务实际处理更多字节。

这套解释已经得到多个局部因果实验支持，但**尚未完成当前全部输入延迟和单窗格吞吐退化的定量分解**。
不能把额外 EAGAIN、某个 profile 热点或一次调度波动单独称为所有问题的唯一根因。

讨论依据为固定 tmux `e880cf63e0a9fe095d7c5d313761520fb1a8653c`（`next-3.9`）、
Tokio `1.53.1`、libevent `2.1.13` 与 Linux x86_64 GNU 环境。Tokio 特定版本的内部调度行为
不自动成为未来版本的 API 保证；本机 TTY 观测也不是所有平台的设备行为承诺。

### 1.1 两种“兼容”必须分开

| 必须保持的用户面 | 可以重新设计的内部实现 |
| --- | --- |
| CLI、配置、别名、按键、输出、错误与退出状态 | `event_add/del/set` 的内部调用协议 |
| control mode 分帧、通知、字节完整性与顺序 | active queue、callback 次数和派发步骤 |
| 终端解析、UTF-8/转义分片、resize、终端状态恢复 | buffer 布局、分配策略和 I/O 批次组织 |
| session/window/pane、共享 window、多 client、detach 后存活 | readiness 消费、timer/signal 调度和任务划分 |
| EOF/半关闭、子进程、FD 所有权、背压、公平性 | 用何种内部机制实现上述契约 |

放弃 libevent 内部兼容，**不等于放弃 tmux 用户行为兼容**。不必把全部纯解析和业务代码改成 async，
但不能只删除链接依赖、把函数改成 `async fn`，内部仍维持原来的事件模拟。[兼容性决定][compat]

### 1.2 证据等级

- **实测闭环**：有失败、具体运行时机制及改变该机制后的对照；结论限于被验证的范围。
- **实测现象**：次数、时间、字节量等已观察到，但不等于完整因果分摊。
- **源码结构**：代码保证会执行的步骤或存在的成本；主导程度仍须测量。
- **待验证收益**：原生模型允许减少某种成本，不表示已经得到特定百分比的提升。

“已修复”在下文均指该具体历史问题，不代表迁移、性能或全部边界已经验收完成。

## 2. 当前架构：一个 OS reactor，分层的执行协议

Tokio 与 legacy 是编译期选择的后端，不是两个运行时引擎同时处理同一批 FD。
Tokio 变体使用 current-thread runtime；业务 callback 在退出等待 future 后同步执行。

```text
OS readiness
    → Tokio AsyncFd readiness cache / runtime 调度
    → EventHost 收集、active queue、timer/signal、同步 callback 派发
    → tmux 命令与数据处理
    → server_loop / server_client_loop 维护
    → 下一轮等待
```

这里有 Tokio 与 EventHost 两层逻辑调度，外加应用维护阶段。`Runtime::block_on` 被反复调用，
**不是每轮重新构造 Runtime**；`yield_now` 是 Tokio task handoff，**不是 OS `sched_yield`**。
是否真正发生内核上下文切换，应由 `sched_switch` 或相应计数器证明。[调度源码][reactor] [Tokio runtime][tokio-runtime]

当前 `wait_batch` 大致执行：预 poll 注册 FD、`yield_now`、重新收集；若无可交付事件且允许阻塞，
进入可被唤醒的收集 future。`scan_and_queue` 遍历 registration/binding，扫描 signal，
从 event 中收集 pending timer 并排序，然后形成兼容层的交付队列。

这些不是全部可删除的“冗余”：generation、revision、dispatch hold 和 lease 保障取消、重臂、
callback 自毁及 FD 复用的正确性。扫描容器的 `clear()` 会复用容量，不能误称每轮都新分配；
原 libevent/poll 路径也有扫描成本，不能只看到 Tokio 侧的循环就断言它是性能根因。

### 2.1 四条不同的路径

| 路径 | 主要职责 | 关键生命周期或反馈关系 |
| --- | --- | --- |
| raw client TTY | 读入按键、写出终端渲染结果 | persistent read event 与输出 burst；不等同 pane BufferedIo |
| pane BufferedIo | pane PTY 输入输出、数据与 terminal 交付 | read/write owner 共享 retained registration；读回调与后续维护协同 |
| peer IPC | identify、命令、响应及进程协议 | imsg 队列与读写兴趣；含短命 client 生命周期成本 |
| application maintenance | 命令队列、redraw、消费者 offset、drain 和读开关 | 在 I/O batch 返回后推进业务，不是 reactor 自动完成的背压 |

一次普通输入往返可能经过：

```text
client TTY read → 按键解析 / 命令队列 → pane PTY write → pane 内程序
    → pane PTY read → 屏幕解析 / 维护与绘制 → client TTY write
```

不同按键、模式和命令可以走不同分支，不应把这张图当作每个输入严格相同的调用栈。
关键是：用户看到响应通常跨越多个 I/O 与应用阶段，而非一次 `read` 后立即完成。
参见 [TTY][tty]、[peer/主循环][proc]、[server 维护][server]、[client 维护][server-client]。

## 3. 应比较什么成本

可用以下模型组织调查，而不是把它当成已经测得的可相加分解：

```text
CPU work ≈ useful bytes × processing cost
         + I/O attempts × attempt cost
         + event turns × collection/maintenance cost
         + registration/allocation/copy costs

user latency ≈ useful critical-path work
             + phase/queue waiting
             + interference from other work
             + kernel blocking / scheduler delay
```

同一个局部优化可能降低一项、提高另一项。例如提前处理更多数据会提高局部吞吐，却占用其他
client 的响应机会；减少 readiness 重试可能增加内核探测；延后 callback 则可能改变背压反馈。
输入短路径对每次固定开销敏感，大块输出能摊薄部分开销，多 client 又会放大扫描和排队成本。

因此应同时看有效字节、I/O 尝试、callback/turn、注册与分配次数，以及用户态 CPU、内核 CPU、
阻塞和调度等待。短命 CLI 还应单独拆分 runtime/signal/IPC 初始化与 teardown，不能用持续输入
或 pane-only 吞吐的结果直接解释它。

## 4. 根因与成本目录

| 编号 | 类别 | 证据与状态 |
| --- | --- | --- |
| R1 | cached readiness 被映射成无进展 callback | raw TTY 额外读取已实测；外围成本未完整归因 |
| R2 | callback 与 maintenance 时相改变背压反馈 | 历史工作放大已证实，交付边界已修正 |
| R3 | 公平性交接与两层调度的固定开销 | 饥饿问题有闭环；剩余管理成本只有部分量化 |
| R4 | event 订阅与 FD 注册生命周期耦合 | 短命 client 重复注册有闭环并已修复 |
| R5 | TTY 内核行为与 I/O 发生时点 | 连续 drain、过早 poll 引入等待均有历史闭环 |
| R6 | staging、分配与数据搬运策略 | 部分清零成本已处理；其余为可见但未全量归因的成本 |
| R7 | 细粒度兼容 API/句柄解析的调用放大 | 逐字节 append 的历史瓶颈已定位和修复 |
| R8 | 分配布局改变共享业务代码的微架构成本 | 特定 input_ctx cache-line cliff 已修复；非 Tokio 固有缺陷 |
| M1 | 测量边界与 observer 改变结论 | 属于归因风险，不是产品性能根因或失败豁免 |

### R1. readiness 与实际业务进展不等价

`AsyncFd` 会缓存 readiness；成功 read，包括短读，不证明 FD 已经读空。正常 I/O 得到
`WouldBlock` 后才清除对应方向并重新等待；不能凭“读到的比请求少”盲目清位。[AsyncFd 契约][tokio-asyncfd]

raw TTY callback 每次只做一次读取。成功后 cache 仍在，后续收集可能再次派发 callback，
直到下一次读取的 EAGAIN 清除缓存。2026-09-16 的专项中，两边均为 5000 输入、95000 字节：
legacy 为 5000 次成功 readv；Tokio 为 5000 次成功加 5000 次 EAGAIN。[当前调查][current-evidence]

代价不止 syscall，还可能包括重新收集、token/订阅检查、排队和 callback；若额外触发独立 turn，
还会连带业务维护。但这些外围次数和时间没有被单独完整测量，不能断言维护轮数也翻倍。

**EAGAIN 是正常协议，不是必须消灭的错误。** 应减少“无进展尝试被升级为业务处理”的成本。
而且固定 libevent 的读取路径还使用 FIONREAD 等操作，readv 次数翻倍不等于总 syscall 翻倍。

### R2. 背压是反馈协议，不只是 buffer 大小

pane 读回调先向 pipe/control 提供数据，再解析屏幕状态，最后关闭 pane 的读兴趣。
后续 maintenance 根据普通消费者、pipe 和 control 的进度计算可回收的最小 offset，并决定
是否重新开启读取。[pane 路径][window] [consumer 检查][server-client]

control 写回调即使面对空 output，也可能从 pending blocks 生成新输出并推进消费进度。
所以“空写通知”是消费者的推进机会，不是一次无意义的零字节写。[control 路径][control]

历史上，空写通知过早在同一 dispatch batch 中执行，改变了这个反馈环。在一个窗口中，
Tokio 消费 2,686,976B（约2.56MiB），legacy 消费 49,140B（约48KiB），额外 CPU 落在 pane/parser/screen 上。
这属于**多处理了数据**，不是相同字节的 parser 自身必然变慢。[control profile][control-profile]

最终修正需要区分 callback eligibility、真实 writability 与 I/O batch-tail 位置；仅增加一个
零 timer 并不充分。曾有候选在满 FD 上无条件回调；只修 writability 也未立即恢复工作量形状。
还必须保留 EINTR 的暂态处理和 arm 替换失败的原子性。[eligibility 修正][eligibility]

49,140B 不是固定 C 行为不变量，其他窗口也有大量读取的反例。可推广的结论是：通知时相会改变
反馈和工作量，不能拿某个字节数当背压契约。pipe 与 control 的策略也不能机械互换。

### R3. 公平性与兼容调度构成每轮固定成本

当前每个等待 turn 有 pre-poll、Tokio handoff、重新 collect，收集时还遍历 signal、event 和 timer。
这些步骤的成本随 registration、binding、event、pending timer 数量及实际重 poll 次数变化。
没有依据把它简化成“每个输入固定几次扫描”或“每次 yield 一次 OS 切换”。[reactor][reactor]

跳过 handoff 的 cached-ready 快路径曾让 hot FD 持续推进，而新到达的 cold FD 和信号饥饿。
恢复交接后对应回归才通过。因此公平性不能靠删除 yield 或一直处理最热 source 来换吞吐。
[公平性证据][fairness]

在共享的串行处理线程上，无效 callback、过长批次和维护工作都会竞争输入、绘制和其他 client
的处理机会。单线程本身不是根因，原 tmux 也以单线程事件循环工作；关键是固定成本和排队被
放大到什么程度。当前采样中的 `scan_and_queue` 占比不能单独解释全部输入退化。

### R4. 订阅变化不应无谓地变成资源重建

必须区分三个生命周期：FD 的存在、read/write interest 的订阅、某次 readiness 的消费。
之前 `proc_send` 在输出队列已非空时仍对每条消息执行 `del → set → add`，使一个短命 client
创建 29 次 FD source，而实际只有 5 个 event-loop turn；修正后构造次数降至 9。
这是直接 stage 成本的因果证据，不表示整个 CLI wall time 每次都同向改善。[client 生命周期][client-life]

当前恢复条件是“compose 前队列为空 **或** 实际 write interest 缺失”，不能简化成只看队列。
上次 arm 失败后，即使队列非空也必须允许后续 send 恢复订阅。[proc_send][proc]

BufferedIo 有 retained registration lease；raw persistent TTY 和 peer 则有不同的绑定规则。
不是每次 event_add、每个 TTY 输出 burst 或每个按键都必然重建 AsyncFd，必须看是否还有共享绑定。

### R5. 非阻塞接口不保证没有内核内部等待

两种历史做法都触发过本机 TTY 的 flush-completion 等待：

1. positive short read 后继续在同一 turn drain 剩余读取预算，重复进入 `n_tty_read`。
2. 为避免下一 turn EAGAIN，在 data callback 前调用 `poll(0)`，进入 `n_tty_poll`。

其真实调用链都可以到达：

```text
tty_buffer_flush_work → flush_work → wait_for_completion → schedule
```

零 timeout 不等待“变成就绪”，却不能排除 syscall 内的锁或工作队列同步等待。
第一次问题以 short-read 后结束当前 turn 修复；第二次将确认放到数据回调之后，在同16MiB
诊断中把捕获的该等待从 31.855ms 降到未观察到。[短读 drain 证据][short-read] [确认重排][current-evidence]

这说明 I/O **发生时点**和操作本身同样重要，也解释了为什么局部减少 syscall 会把成本搬到
内核等待。修复确认位置时还必须重新验证 callback 后的 live identity、enabled/armed、
free/disable、EOF/error 后续交付和 rearm OOM；不能无条件在 callback 后继续访问旧对象。

### R6. 数据路径和 buffer 策略存在额外成本

当前部分兼容路径是“内核读入 staging → 拷贝进 Buffer”，写出时又先拷贝到 staging；
raw read 和部分 write 路径仍构造16KiB临时区。BufferedIo read staging 的无用初始化已局部移除，
但不能将其扩大为所有路径已经无清零、无分配或无拷贝。[backend][backend] [staging 调查][staging]

固定 libevent 可直接对 buffer chain 构造 readv/writev，并以 FIONREAD 提示选择读取空间。
相比之下，适配层的额外数据搬运和预留策略需要单独比较。[固定 libevent buffer 实现][libevent-buffer]

`Buffer::drain` 完全消费后释放 Vec 容量，但固定 libevent 的非 pinned 完整 drain 同样会释放 chain，
所以“看到 Vec::new 就证明回归”不成立。缓冲复用、容量上界与释放时点是可重新权衡的策略，
不是无需测量即可认定的优化；允许多用内存也不等于允许无界积累。[Buffer][buffer]

### R7. 高频兼容调用会把很小的成本放大

历史 OSC/APC 路径中，一个16KiB批次会调用16384次 one-byte append；每字节重复
ACTIVE/TokenSlots/Rc 等句柄解析，曾使 callback 占用毫秒级时间，而 I/O 本身很短。
后续采用 generation-bearing token 与 Weak 缓存，并优化手写 append 路径，保留生命周期、
失效和 fallible growth 契约，才消除对应时效缺口。[句柄解析证据][handle-cost] [debug append 证据][append-cost]

这里的教训不是去掉安全校验，而是把合适的身份解析、所有权借用和批处理边界放到正确粒度。
一个本身很短的通用 API，如果在每个字节上承担完整兼容成本，也可能成为主要开销。
历史 debug 瓶颈不能直接换算为当前 release 输入延迟。

### R8. 微架构与分配布局是独立的放大因素

同一旧 Tokio binary、同16MiB workload，仅路径形状变化就改变了 `input_ctx` 地址对齐，
使热 `cell` 跨 cache line。该对照中 retired instructions 几乎不变，cycles 却增加约28%；
对该对象作64B对齐后，特定 cliff 消失。[对齐证据][alignment]

这说明替换运行时、改变分配顺序，也可能影响未修改业务代码的物理执行成本。
它不是 Tokio 的固有缺陷，已经修复的该问题也不能继续被拿来解释当前全部差距。
不能据此把所有结构都做 cache-line padding 或断言算法无需检查。

### M1. 测量问题会误导优化，但不是产品失败的豁免

调查中已经遇到过：证据落盘进入计时、CPU snapshot 跨过落盘、workload 尚未就绪导致首操作
混入启动、comparator 与 timing revision 不一致，以及 profiler 改变 CPU/调度方向。
对应边界已分别修正或明确限制，旧失败仍保留。[测量边界][measurement] [当前分离采样][current-evidence]

必须避免以下推导：

- 从不同 binary、负载窗口或 observer 的结果中挑选通过项，拼成整体通过。
- 将分开的 on-CPU、off-CPU、stat 时间直接相加或相减，构造精确成本分解。
- 把 syscall duration 与其中 off-CPU 重复计算，或把 CPU tick/时间点快照当连续轨迹。
- 只看 server 或 pane leader，就宣称覆盖了实际程序子进程与整个输入链路。
- 把某个 control 管道的 FIONREAD 值当作内部队列或全链路 backlog。
- 用“噪声大”豁免失败、删除慢样本、反复重跑刷绿，或把获准的绑核诊断替代默认条件验收。

## 5. 原生 Tokio 模型能够带来什么

这里的“原生”指按实际 I/O 进展、所有权和显式依赖组织执行，而不是保留原事件协议再包一层 await。

| 当前摩擦 | 可以采用的模型变化 | 预期收益 | 不能承诺的结果 |
| --- | --- | --- | --- |
| readiness 每次升级为同步业务 callback | 长寿命 I/O future 内完成尝试、WouldBlock与继续等待 | 无进展等待不必推动业务层轮转 | EAGAIN归零、所有重 poll消失 |
| 自建 libevent 风格收集与派发 | Tokio驱动等待，核心接收实际进展与显式事件 | 有机会删除兼容扫描、排序和状态转换 | runtime内部零管理成本 |
| 空写回调隐式推动 control | 分开表达待写数据、容量、可写性与消费进度 | 背压依赖与执行时点可审计 | channel自动保留tmux多消费者语义 |
| 订阅变化触发重复注册 | 注册与长期FD owner对齐 | 减少不必要注册、注销和分配 | 初始化与必要订阅成本为零 |
| staging和细粒度facade搬运 | 合适粒度的接口、可复用有界buffer | 减少额外清零、分配、句柄查找和用户态copy | 内核零拷贝、一定降低全部CPU |
| 对隐含event batch顺序的依赖 | 显式建模命令、绘制、背压与公平阶段 | 降低“修一处改变另一处”的隐藏耦合 | 所有阶段都可随意并发或重排 |

这些收益**不以多线程为前提**，也不要求一口气重写所有业务算法。
更好的抽象首先应减少有效工作之外的开销，并让性能原因更容易定位；任何速度百分比仍须测量。

### 5.1 更适合 Soma 的组织方向

**单 owner 核心状态 + 长寿命 I/O 任务 + 显式有界的数据与控制协议。**

- 核心拥有 session/window/pane 关系、命令、屏幕与消费者进度，避免默认使用大量跨线程共享锁。
- I/O 任务按长期资源组织，负责就绪、部分读写、EOF与错误，而不是每个字节或按键 spawn 一个任务。
- 交互消息表达有效字节块、容量、消费 offset、resize、关闭等含义，不再重新发明 `EV_READ/EV_WRITE`。
- 可以从 current-thread/LocalSet 上的 `!Send` 状态开始；是否引入其他线程、CPU工作池或更细任务划分，
  要由依赖、所有权和实测瓶颈决定。[LocalSet][tokio-localset]
- `AsyncFd<T>` 持有注册与底层对象；实际是否关闭FD由 `T` 的所有权决定。当前借用式 `RawFdRef`
  不拥有FD，未来若改为 `OwnedFd` 等所有权模型，必须同时迁移旧close责任，不能双重关闭。

这是一种职责划分，不是已经选定的任务数量、channel拓扑或实现方案。
不能在每一层都加channel，否则旧兼容开销未消除，反而新增拷贝、唤醒和队列等待。

### 5.2 显式背压应描述额度和消费，而非只描述“队列满”

一个慢control客户端不应使核心在一次 `send(data).await` 上停住，拖住其他client、pane和timer事件
在核心中的处理。这里受阻的是核心业务推进，不是说await阻塞了整个executor线程。
等待外部可写性应留在对应I/O任务；核心维护消费者进度和额度，按契约暂停相应源或安排后续推进。

有界 `mpsc` 只限制消息数量，不限制消息总字节。内存预算至少还须考虑变长chunk、正在读写的chunk、
任务持有但未入队的数据，以及多消费者共享数据尚未释放的部分。[bounded mpsc][tokio-mpsc]

同一个PTY不能交给多个读任务期待各自收到一份完整字节流。应有明确的读取与分发责任，
再维护普通显示、control、pipe等消费者的顺序、offset与释放条件。慢消费者的停读、积压或退出策略
必须遵循用户契约，不能悄悄丢control数据。capacity credit、已入队、已编码、已写出、已消费也不是同一状态。

## 6. Tokio 不会自动解决的正确性与性能边界

### 6.1 WouldBlock、短读和设备特性

异步读取仍可能遇到假就绪、WouldBlock、短读、EOF和真实错误。收益在于把正常等待留在I/O内部，
而非消灭这些状态。socket上的 drain习惯不能不加判断地套到PTY；库不保证底层syscall绝不发生内部等待。
不能将 EOF、EIO、断连或持续失败一律改成 Pending 来使程序“看起来还活着”。[AsyncFd][tokio-asyncfd]

### 6.2 async/await不提供任意CPU代码的抢占

持续ready的操作可能立即完成；长时间同步解析、绘制或无界清空队列仍会占住线程。
Tokio公平性依赖任务数和每次poll耗时有界，`yield_now`不承诺精确的任务/driver先后顺序。
需要显式的处理粒度和公平性边界，不能只在循环中放一个await就认定其他任务可及时运行。
[协作调度][tokio-coop] [yield边界][tokio-yield]

CPU工作确需移出核心时，应划分独立、保序的工作，并限制并行度。不能直接把触碰现有C2Rust全局
状态的回调搬到worker。`spawn_blocking`不是每次小I/O的默认方案；已开始的工作不能通过abort取消，
shutdown也不会把它真正终止，需要明确的结束、并发与回收策略。[spawn_blocking][tokio-blocking]

### 6.3 取消会成为新的协议边界

`select!`、任务abort、超时和连接关闭都可能丢弃正在等待的future。
必须逐操作核对取消安全，不能假设所有 `AsyncReadExt/AsyncWriteExt` 方法等价：

- 数据已经读走后再等待入队，取消时由谁保留或按契约处置该chunk？
- 写入已经部分成功，取消/恢复后如何继续offset，避免重复发送或丢字节？
- channel等待中的消息、permit和字节额度如何回收？
- 关闭时哪些数据必须flush，哪些任务应结束，哪些仍属于持久session？

取消等待中的 `send` 会丢弃该future持有的尚未发送值，不是说已经入队的消息会被任意丢掉。
先 `reserve` 可以先获取消息槽位，再转移payload；它不自动解决字节预算、所有业务取消语义，
取消等待也会失去排队位置。[Sender取消契约][tokio-sender] [select取消说明][tokio-select]

### 6.4 资源关系与终端恢复仍属于 Soma

- pane/PTY任务属于pane与server，不应随着某个attached client断开就结束。
- window可以被多个session链接；不能把共享window/pane简化成单个client的独占子对象。
- 注销与关闭必须尊重FD复用，不能让旧future或迟到消息操作已换身份的FD。
- 终端恢复、子进程回收、signal计数及fork/exec边界不能因async重写而省略。
- 保留C2Rust所有权时，不得把需Drop的字段直接塞进仍由calloc/free管理的对象；迁移必须覆盖
  完整的出生和销毁路径。Drop也不能保证覆盖 `_exit`、abort或不可处理信号。

现有fork后最小child路径、环境/FD准备与已授权OOM差异仍有效；“使用Tokio”不是在fork child中
执行runtime、分配、日志或复杂清理的理由。相关契约见 [AGENTS.md][agents] 和 [DIFF.md][diff]。

### 6.5 业务算法、缓存和进程启动不会凭空变快

Tokio不负责优化字符串查找、终端解析、grid/render、cacheline布局或所有分配策略。
它也不会消除短命CLI必要的进程启动、signal、IPC及teardown成本。
多线程可能引入锁、跨核cache和排队；SIMD可能加速一个并非主要瓶颈的阶段。
这些只能在完整成本模型中评估，不能作为迁移后必然获得的额外收益。

## 7. 哪种“原生化”只是换了一层包装

以下做法不能视为架构问题已经解决：

- 在async外壳里继续逐项模拟 `event_add/del`、空写通知和原callback批次，再跨channel转发一遍。
- 把每次readiness、每个字节或按键都变成一个task/message，增加新的固定成本。
- 用一个全局大锁保护旧状态，让多个worker排队执行同一段同步代码。
- 用unbounded channel隐藏背压，或让慢消费者的await堵住核心。
- 把原pre-poll/yield循环机械搬进async任务，未定义无进展尝试如何退出和重新等待。
- 为追求低计数而盲目清ready、删公平性交接、丢数据、弱化失败路径或放宽deadline。

目标应是让工作由**实际进展、资源所有权与明确依赖**驱动，而不是把兼容事件换个名字继续传递。

## 8. 如何验证预期收益，而不再次逐点摇摆

### 8.1 修改前先写清因果命题

每项结构变化应明确：减少哪个工作量或等待、改变哪些生命周期/阶段、可能损害哪些场景、
什么观测能否定假设。优先记录每个有效输入/输出批次的I/O尝试、callback/turn、注册、分配、
copy及阶段排队，避免只对某个热点函数作孤立优化。

### 8.2 同时覆盖四个结果面

| 结果面 | 必须关注 |
| --- | --- |
| 输入与命令延迟 | avg/P95、短命CLI与持久输入分开、输入到实际可见响应的全链路 |
| 持续吞吐 | 单/多pane、相同有效字节、批次与CPU开销，不用多做业务工作伪造吞吐提升 |
| 背压与公平性 | 慢control/pipe、其他client响应、hot/cold FD、signal/timer进度与跨消费者顺序 |
| 资源与生命周期 | 空闲CPU/RSS、字节上界、FD/任务/队列回收、断连、取消、EOF/半关闭及终端恢复 |

新内部接口不必逐项复制libevent，但旧用户行为与有意义的安全回归不能删除或弱化。
如内部断言不再适用，必须说明覆盖关系并提供等效的用户面、生命周期与失败路径验证。

### 8.3 观测与验收分开

沿用[开发指南的性能流程][guide]与[隔离测试入口][tests]：固定优化配置、工具链、环境与负载，
冻结binary，确认owned PID/FD与实际完成边界，保留原始证据、失败、栈质量和observer限制。
不从不同版本或不同条件拼接通过项，不以局部CPU下降抵消其他端点退化。

讨论时已经明确的用户预算是 latency avg/P95 和 throughput 退化严格小于5%；当时采用每配置
1 warmup + 5 measured、latency每record20操作。本文不修改该口径，也不将新的统计、绑核或采样
方案默认视为获准。功能、资源、普通性能和整体迁移门禁必须分别满足，best practice不是验收证据。

## 9. 讨论结束时仍未闭合的问题

2026-09-16 的 `d0a4ac4d` 检查点有局部正确性批准及用户面回归证据，但正式性能仍未达标：
输入avg/P95退化约29.00%/69.21%，single-pane吞吐退化约6.40%；9/12端点通过，
最新候选的独立内部资源报告仍有缺口。此处仅为解释本文上下文，后续状态请查[主题记录][progress]。

仍需明确：

1. raw TTY额外尝试、兼容扫描、业务维护、buffer/copy与调度尾部，各贡献多少剩余差距？
2. single-pane剩余吞吐损失的主导项是什么，能否与输入问题区分？
3. 原生模型保留哪些单owner阶段，如何显式表达跨消费者进度而不复制旧事件协议？
4. I/O任务、核心消息与字节预算取何种粒度，怎样避免新增排队和全局阻塞？
5. 取消、shutdown、fork/exec与FD迁移如何保持现有用户语义和资源回收？

因此结论是：**原生Tokio模型可以从结构上消除相当一部分兼容摩擦，是更对症的设计方向；
但净收益、剩余瓶颈及最终达标必须验证，不能承诺“彻底使用Tokio就自动解决所有问题”。**

## 10. 参考与证据索引

源码链接用于定位责任边界，具体函数以实际版本为准。`_ref/`证据可能只存在于开发工作区，
不一定随普通checkout分发；本文保留了关键判断与限制，原始hash、完整命令和运行流水不在此复制。

### 项目契约与当前源码

- [开发指南][guide]、[隔离测试入口][tests]、[用户差异][diff]、[兼容边界澄清][compat]。
- [EventHost与调度][reactor]、[兼容buffer/I/O后端][backend]、[Buffer实现][buffer]。
- [raw TTY][tty]、[pane回调][window]、[control消费][control]、[IPC/主循环][proc]、
  [server维护][server]、[client与pane buffer维护][server-client]。
- [固定libevent buffer.c][libevent-buffer]：`evbuffer_read`、`evbuffer_write_iovec`、`evbuffer_drain`。

### 调查证据

- [最新讨论检查点与完整证据][current-evidence]、[测量边界修正][measurement]。
- [slow-control工作量][control-profile]、[交付资格与错误路径][eligibility]。
- [公平性修复][fairness]、[短读后drain开销][short-read]、[staging成本][staging]。
- [短命client注册生命周期][client-life]、[逐字节句柄解析][handle-cost]、[debug append成本][append-cost]。
- [input_ctx对齐][alignment]。

### Tokio 1.53.1 官方契约

- [AsyncFd][tokio-asyncfd]：readiness、假阳性、方向性清除、注册与底层对象。
- [Runtime][tokio-runtime]、[LocalSet][tokio-localset]：执行线程、`!Send`任务与公平性前提。
- [Cooperative scheduling][tokio-coop]、[yield_now][tokio-yield]：协作而非任意抢占。
- [Bounded mpsc][tokio-mpsc]、[Sender][tokio-sender]、[select!][tokio-select]：容量、permit与取消。
- [spawn_blocking][tokio-blocking]：阻塞工作、并发与不可强制取消的边界。

[guide]: devguide.md
[tests]: ../tests/README.md
[diff]: ../DIFF.md
[agents]: ../AGENTS.md
[progress]: ../_ref/progress/tokio-migration/README.md
[compat]: ../_ref/progress/tokio-migration/evidence/user-surface-compatibility-decision.md
[reactor]: ../src/runtime/reactor.rs
[backend]: ../src/runtime/backend.rs
[buffer]: ../src/runtime/buffer.rs
[tty]: ../src/tty.rs
[window]: ../src/window.rs
[control]: ../src/control.rs
[proc]: ../src/proc.rs
[server]: ../src/server.rs
[server-client]: ../src/server_client.rs
[libevent-buffer]: ../_ref/code/libevent-2.1.13/buffer.c
[current-evidence]: ../_ref/progress/tokio-migration/evidence/wp9-confirm-after-data-20260916/README.md
[measurement]: ../_ref/progress/tokio-migration/evidence/wp9-deferred-performance-20260916/README.md
[control-profile]: ../_ref/progress/tokio-migration/evidence/wp9-deferred-performance-20260916/control-profile/report.md
[eligibility]: ../_ref/progress/tokio-migration/evidence/wp9-eligibility-checked-20260916/README.md
[fairness]: ../_ref/progress/tokio-migration/evidence/wp8-tokio-fairness-repair.md
[short-read]: ../_ref/progress/tokio-migration/evidence/wp9-pty-short-read-optimization.md
[staging]: ../_ref/progress/tokio-migration/evidence/wp9-read-staging-20260916/README.md
[client-life]: ../_ref/progress/tokio-migration/evidence/client-lifecycle-20260916/report.md
[handle-cost]: ../_ref/progress/tokio-migration/evidence/wp8-tokio-handoff-throughput-repair.md
[append-cost]: ../_ref/progress/tokio-migration/evidence/wp9-debug-input-timeliness.md
[alignment]: ../_ref/progress/tokio-migration/evidence/alignment-correction-20260916T041844+0800/report.md
[tokio-asyncfd]: https://docs.rs/tokio/1.53.1/tokio/io/unix/struct.AsyncFd.html
[tokio-runtime]: https://docs.rs/tokio/1.53.1/tokio/runtime/index.html
[tokio-localset]: https://docs.rs/tokio/1.53.1/tokio/task/struct.LocalSet.html
[tokio-coop]: https://docs.rs/tokio/1.53.1/tokio/task/coop/index.html
[tokio-yield]: https://docs.rs/tokio/1.53.1/tokio/task/fn.yield_now.html
[tokio-mpsc]: https://docs.rs/tokio/1.53.1/tokio/sync/mpsc/index.html
[tokio-sender]: https://docs.rs/tokio/1.53.1/tokio/sync/mpsc/struct.Sender.html
[tokio-select]: https://docs.rs/tokio/1.53.1/tokio/macro.select.html
[tokio-blocking]: https://docs.rs/tokio/1.53.1/tokio/task/fn.spawn_blocking.html
