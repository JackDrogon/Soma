# 原生 Tokio 执行架构替换计划

## 这份文档是什么，不是什么

这是一份**提议中的实施计划**。它描述如何把 Soma 内部那套 libevent 形状的执行协议，换成以 实际 I/O
进展、资源所有权和显式依赖驱动的原生 Tokio 结构。

它**不是**：

- 已经实施的变更；本文只确定后续实施顺序、边界与门禁。
- 性能通过结论。历史 FAIL 全部保留，不预先承诺性能提升比例。
- 迁移完成声明或旧记录的修订。`docs/` 与 `_ref/progress/tokio-migration/` 保持原样。

### 已由负责人拍板的方向（本文全篇据此书写）

- **应用自身的 C ABI、C 内存布局要求与内部 self-FFI 不再是需要维持的约束。** 领域之间走普通 Rust
  调用和领域自有类型，不再经 `extern "C"` / `no_mangle` 兜圈子。
- 内存与资源交给原生容器和 RAII：`Vec`、`VecDeque`、`BTreeMap`、`Box`、`Rc`，以及带 Drop 的 owned
  类型；描述符用 `OwnedFd` / `BorrowedFd` 与 typed API 表达，不用裸 `RawFd` 字段。
- 因此，凡是"C 父对象只能存 POD"、"给 C 消费者保留 raw-owner 适配器"、"删符号前要先确认外部
  staticlib 消费者"这类**兼容性闸门，在本轮一律作废**。它们被负责人的边界决定取代，
  而不是被"仓库里搜不到消费者"证明掉；本文不做这种声称。
- 退休不再需要的 staticlib 产物与导出符号，是 Rust 调用迁移完成后的**清理动作**，不是对外维护一套 C
  SDK 的承诺，也不是本计划的前置盘点项。

这条边界**不**推出两件事，本文也不声称：

- **不承诺依赖树里零 libc。** std、Tokio、rustix、nix 内部怎么调 syscall 是它们的实现细节。
- **不承诺零 `unsafe`。** 剩余 unsafe 收敛到有明确不变量的外部边界处，数量不作为验收指标。

**真正的 OS 字节契约与应用布局是两回事。** 现有私有 imsg 线格式要原样保留，做法是**显式 codec**
（读写字段、定长编码、显式校验），**不是** `repr(C)` 结构加 `transmute`。 同理，termios、winsize、
cmsg 这些内核结构由 typed crate 表达，不由应用结构体冒充。

技术判断依据是 [Tokio 架构分析](../docs/tokio-architecture-performance.md)。那份文档只解释
根因与边界，不给排期；本文补上排期、切分与退出条件，不重写它的结论。依赖候选、API 签名核实与 rmux
只读参考的证据，见
[本主题调研记录](../_ref/progress/tokio-native-architecture/README.md)，本文只引用结论，不复述审计过程。

约束来源：[AGENTS.md](../AGENTS.md)、[开发指南](../docs/devguide.md)、
[测试入口](../tests/README.md)、[用户差异](../DIFF.md)。

### 范围修订与执行状态（2026-09-26）

**范围修订（负责人 2026-09-22 决定）**：本计划收窄为 **Tokio native 化**，即 runtime/task、I/O/FD/
背压、signal/deadline、join/cancel/shutdown 与之直接相关的实现和功能、资源、性能验收。
下文把应用整体 Rust native 化列为完成前提的条目，不再是本计划的完成条件，移交给后续重写：
§3.1 的 parent 闭包与领域 self-FFI、WP8 的 C 变参桥、`OwnedLine` 与 parent C allocation 迁移、
WP9 与第 16 节第 7、9 条中的应用 C ABI/layout/self-FFI/malloc shell 归零。有具体运行时因果依赖的
改动仍在本计划内。**性能门（任务 38）已暂停**，重写完成后再继续，现状与复盘见
[性能优化复盘](../docs/perf-optimization-review.md)，压测工具见 [`tests/perf/`](../tests/perf/README.md)。

| 阶段 / 任务 | 状态 |
| --- | --- |
| A–G（WP0–WP7，任务 1–31） | 完成：单驱动角色循环、`JoinSet` 监督、原生 peer/listener 与 owned `SCM_RIGHTS`、TTY 活动与恢复、job/file 与 exec 边界、pane/pipe/control 闭环 |
| §2.7 热 I/O 融合 | endpoint 与 peer 融合完成；deadline 轮末合并无净收益已回退；全量扫描删除与 client 初始化/RSS 属性能工作，随性能门暂停 |
| H（WP8，任务 32–35）运行时部分 | 完成：`EventHost`、`HostCore.ready`、`ACTIVE`、LegacyTail、`soma_event*`/`soma_bufferevent*`/`soma_evbuffer*`、`backend.rs`/`reactor.rs` 与 `layout_consistency_tests.rs` 已删除；残留的 `EV_*`/`EVLOOP_*` 常量已删除 |
| H（WP8）应用部分 | 移交重写（见上） |
| 任务 36 功能门 | PASS：`just verify --full`，上游 151/151，0 warning |
| 任务 37 资源门 | PASS：冻结 probe 构建、30 条 production proof、隔离 probe、`native_resource_acceptance` |
| 任务 38 性能门 | 暂停；对固定 C tmux 仍未全面领先 |
| 任务 39 | `staticlib` crate 类型已删除（无消费者）；layout 守卫早已退休；应用导出符号随应用部分移交重写 |
| 任务 40 | 本节即计划侧结清；USDT `transport-poll-*` 覆盖范围已在 `docs/perf-observability.md`（原 `scripts/perf/README.md`）更新 |

第 16 节判据在收窄范围下：1–5、8 成立；6 的功能与资源成立、性能暂停；9 的 shared window 由集中
registry + typed link 保持，对象分配归重写；7 与 10 的应用 ABI 部分归重写，layout 测试与
`staticlib` 已清理。逐次命令、结果与证据路径见
[本主题记录](../_ref/progress/tokio-native-architecture/README.md)。

---

## 1. 执行基线：现在的状态和历史记载的差别

动手前必须先对齐事实，历史文档里的表述有不少已经过期。

**已经是事实的：**

- Tokio `=1.53.1` 是唯一后端。`Cargo.toml` 的 `default = []`，唯一可选 feature 是
  `usdt-probes`；tokio 只开 `rt`、`net`、`time`、`signal`，dev 侧额外 `test-util`。 没有后端选择
  feature，也没有 libevent 链接或 fallback。
- `src/lib.rs` 已经是私有的 path-based `mod src`，下挂 `app`、`mux`、`control`、`process`、
  `terminal`、`ipc`、`command`、`config`、`format`、`environment`、`events`、`platform`、`ui`；
  `runtime` 是独立的顶层私有模块，对外只有 `pub fn run()`。
- `_ref/progress/tokio-migration/README.md` 记录：2026-09-17 功能型迁移结项，独立复核 APPROVE/HIGH
  无阻塞项，**性能预算与原生优化明确延期**。

**已经过期的表述：**

- 分析文档第 2 节说“Tokio 与 legacy 是编译期选择的后端”。这是写作当时的状态，现在只有一个
  后端。该文档不改，本计划在此处显式纠正。
- 分析文档尾部的源码链接指向 `../src/tty.rs`、`../src/window.rs` 这类分组前的旧路径。
  本计划一律使用当前路径：`src/terminal/tty.rs`、`src/mux/window.rs`、`src/control/mod.rs`、
  `src/app/server_client.rs`、`src/process/proc.rs`、`src/ipc/imsg_buffer.rs`。
- [Rust 惯用化计划](rust-idiom-migration.md) 的复选框基本还停在 Wave A，但源码里领域分组
  已经落地。**复选框不是验收状态**，也不能据此宣称该计划做完了或没开始。执行前以源码为准
  做一次基线核对，不回头改那份计划的勾选。

**当前的执行结构：** runtime 不是每轮重建。`src/runtime/mod.rs` 构造一次 current-thread
Runtime，`src/runtime/reactor.rs` 的 `event_loop` 反复调用
`self.runtime.block_on(wait_batch(...))`。可见的额外步骤包括 block_on 进出、 `wait_batch` 里的
pre-poll/yield/recollect，以及 `dispatch_ready` 先释放借用再同步执行 callback
的两层调度。`src/runtime/backend.rs` 的 `Backend`、 thread-local `ACTIVE`、`start` / `shutdown` 与
`soma_*` 导出， 是兼容协议的实体；各项对当前性能差距的贡献仍需测量。

**术语必须分清，后文一律照此使用：**

- `ACTIVE`（`src/runtime/backend.rs`）是**线程局部的 owner 槽**，存放当前进程角色那一个
  `Rc<Backend>`。它**不是队列**，里面没有待派发的事件。
- `HostCore.ready`（`src/runtime/reactor.rs`）才是**就绪队列**，`VecDeque<EventToken>`，由
  `mark_ready` 一类路径入队、由 `dispatch_ready` 消费。

两者都要退休，但退休理由不同：`ACTIVE` 退休是因为根所有权要变成显式传递的值， `ready`
退休是因为收集/派发那一层本身要消失。把它们混成一个"ACTIVE 队列"会让 工作包退出条件失去可判定性。

---

## 2. 目标架构

### 2.1 单驱动的角色主循环

在**最终 bootstrap 和 daemon fork 之后**，按进程角色建立一个 current-thread `Runtime` 外加一个
`LocalSet`，只驱动一次：

```text
runtime.block_on(local.run_until(role_main(role_ctx)))
```

`role_main` 是 server 或 client 的完整生命周期。整个进程只有这一个 runtime、一个驱动点。
**不允许**嵌套 `block_on`，不允许在别处再建 runtime，也不允许 `spawn_local` 一个 raw callback。

### 2.2 唯一的业务状态变更者

`ServerCore` 或 `ClientCore` 是唯一能改业务状态的地方。它的方法**全是同步的**：

- parser、grid、render、command 处理保持同步且有界，不改成 `async fn`。
- 不在 await 点上跨持可变 core 借用、C2Rust 全局或 `RefCell` 借用。等待结束、借用释放之后
  才进入派发，这一点沿用 `dispatch_ready` 现在就有的纪律。
- 同步领域之间**不架 channel**。command 调 mux、mux 调 terminal 仍然是直接函数调用。

core 自己不等待。`RoleDriver` 在 core 借用之外等待进展，再把 `Core` 与窄接口 `IoContext`
作不重叠借用传给普通 Rust 方法。`job_run`、`proc_add_peer`、mux、input、control 等调用链
沿用直接调用，不查全局或 TLS，也不在 core 内 `await`。需要异步 stop/join/flush 的操作返回
`PendingContinuationId`，由 driver 在屏障完成后恢复；这套返回值同样覆盖不走 cmdq 的调用方。

下面只说明接口形状，是**提议代码，不保证已经可编译**；实现不扩展成 actor 或 trait 框架：

```rust
struct RoleDriver {
    core: Core,
    io: IoState,
}

struct IoState {
    resources: IoResources,
    deadlines: Deadlines,
    tasks: JoinSet<IoTaskExit>,
    task_owners: HashMap<TaskId, TaskOwner>,
}

struct IoContext<'a> {
    resources: &'a mut IoResources,
    deadlines: &'a mut Deadlines,
}

enum CoreStep {
    Complete,
    Pending(PendingContinuationId),
}

fn dispatch(driver: &mut RoleDriver, event: DriverEvent) -> CoreStep {
    let RoleDriver { core, io } = driver;
    core.handle(event, &mut io.context())
}
```

### 2.3 长寿命资源任务

每个长期存在的资源（一个 PTY、一个 peer socket、一个 TTY、一个 job 流、一个 listener）
对应一个长寿命任务。双向资源只用**一个双工任务**负责两个方向的就绪、部分读写、EOF 和错误，
不能因输出容量等待而停止反向读取或控制处理。

任务**绝不**持有业务对象、**绝不**持有指向 core 的指针或引用。它只持有：

- 一个**租约**：原生 socket 用 `TransportLease`，PTY/TTY 等裸描述符用 `FdLease`（见 4.5）
- 自己拥有的字节 chunk，以及各自独立的读进度与写偏移
- 本任务身份：`ResourceId` + generation + `IoEpoch`
- 传输局部状态：部分帧、取消信号、待归还的额度

任务持有的是**自己的 I/O 局部状态和租约**，它**不持有自己的 `JoinHandle`**。 join 账本由
`RoleDriver` 的 `JoinSet` 统一保管（见 4.5）。

### 2.3.1 标识与状态一律强类型

| 用途          | 表示                                                    | 约束                                                      |
| ------------- | ------------------------------------------------------- | --------------------------------------------------------- |
| 公开 ID       | `SessionId` / `WindowId` / `PaneId` newtype             | 零值合法（`$0`/`@0`/`%0`），格式与展开语义不变            |
| 内部资源槽    | `ResourceId` + generation                               | 零值与 stale generation 一律拒绝；不是 fd，不是公开 ID    |
| 一次 I/O 接管 | `IoEpoch`                                               | 每次任务接管/重新接管递增，与槽 generation **分开计数**   |
| 状态与标志    | enum / 具名 bitflags                                    | 不用裸 `int` 位运算表达 `TTY_STARTED`、`Closing` 这类状态 |
| 偏移          | 来源 / 已编码 / 已消费 / 已物理写出 offset **四个类型** | 互不隐式转换，见 2.5 与第 7 节                            |
| 非 UTF-8 文本 | `Vec<u8>` / `OsString` / `CString`（按用途选）          | 保留原始字节，不在内部路径上强制 UTF-8 校验               |

这三套 ID 不得互相强转。公开 ID 与业务对象的归属映射由 core 维护，`ResourceId` 与任务身份的映射由
`RoleDriver` 维护，两张表分开。

**共享 window 走集中注册表 + typed link**：window 对象唯一存放在 registry 里，session 侧持有 typed
link；**不**采用 clone window 再逐 session 重新同步的模型（rmux 的 group 同步是那种模型，不适用于
Soma 的真共享语义）。

容器先用标准库。稳定地址由实际借用或自引用契约证明，不能拿性能测量代替内存安全论证；
只有该契约确有需要时才引入 pinning。自定义 arena 还须证明既有容器或成熟方案不能满足要求。

**不按 readiness 建任务，不按字节或按键建任务。** 每次 readiness、每个字节、每次按键都 spawn
一个任务或发一条消息，是分析文档第 7 节点名的伪原生化。

### 2.4 core 与任务之间的消息

消息表达**实际进展**，不是改名后的 `EV_READ/EV_WRITE`：

- `ReadChunk`：真实读到的字节、来源 `ResourceId`、`IoEpoch`、读序号
- `WriteProgress`：`ResourceId`、`IoEpoch`、写序号和单调推进的已物理写出 offset
- `Eof` / `IoError`：同样携带 `ResourceId`、`IoEpoch`、方向与终止序号
- 容量与关闭语义：额度归还、资源退休

IPC 的 owned 值必须让 frame 与资源在类型上不可拆散：

```rust
struct AcceptedConnection {
    stream: tokio::net::UnixStream,
    peer: PeerCredentials,
}

struct PeerMessage {
    header: ImsgHeader,
    body: Vec<u8>,
    fd: Option<OwnedFd>,
}
```

`AcceptedConnection` 进入 listener handoff 后即拥有 stream。`PeerMessage` 只在完整解码一帧后构造，
其中的 fd 来自 rustix ancillary owned iterator，并与该帧的 header、owned bytes 一起移动。
满队列时保留 owned frame/fd 为 pending 值并停止继续读取，不能丢弃有效消息。 只有 stale
epoch/generation、畸形 frame、解码失败或既有关闭策略要求丢弃时，才 drop owned 值并 安全释放
payload/fd，不保留悬空整数。基线对多余或截断 ancillary fd 的处理逐例照搬；本计划不新增
一条笼统的“出现多余/截断 fd 就拒绝连接”规则。

生命周期和控制类消息走**独立的有界路由**，不能排在数据队列后面。

### 2.5 内部协议与拓扑（提议，尚未实现）

channel **只出现在一个地方**：core 与资源任务之间的边界。同步业务域之间一条都不加。 拓扑就三件东西：

1. **公共数据入口**：一条有界 mpsc，所有资源任务把 `ReadChunk`/`WriteProgress` 送进来，core
   单点消费。
2. **每资源一条有序输出请求通道**：core 把要写的字节交给某个资源任务，单向、保序。
   跨资源之间不承诺任何顺序。
3. **可独立服务的生命周期道**：EOF、错误、取消、关闭使用每资源一个持久状态记录， 由独立通知唤醒
   `RoleDriver`；状态才是事实源，通知只提示重新检查。
   状态只做合法的单调推进，不能覆盖尚未处理的错误或终止事实；容量按资源数单独记账，
   不借用数据入口额度。数据入口饱和时仍须能推进取消与回收。

**控制信息不得丢**：任何"满了就丢"的策略只允许用于**可重建的纯提示**。计数型事实 （典型如 SIGUSR2
的投递次数）**不能合并成 bool**；合并成"有没有发生过"会改变 `proc.rs` 侧的处理次数语义。

**顺序保证靠 epoch + 序号，不靠通道优先级：**

- 每个资源、每个 `IoEpoch`、每个方向独立递增序号；progress 与 terminal fact 都带这三个维度。
- `ReadChunk` 按资源的读方向递增序号；EOF/读错误携带该方向的终止序号。
- 终止序号等于最后一个已交付 chunk 的序号 +1；`WriteProgress` 更新独立的写偏移。
- core 只有在收齐到终止序号之前的全部 chunk 后才认定该来源结束。这样即使 EOF 或关闭
  从生命周期道抢先到达，也**不可能越过还在数据道里的字节**。
- join 结果可以先于数据消息被 driver 收割，但只能记录 terminal fence；在该 epoch 对应序号
  尚未消费完之前，不得提前向 core 发布“完成”。

**背压与所有权：**

- 携带字节的输出请求 `try_send` 失败时，payload **留在 owner 手里**（owner backlog），
  不丢弃、不阻塞 core。
- **permit 不是存储。** 通道额度只保证“有位置放一条消息”，不保证“有内存放这些字节”。
  破坏性读取之前必须同时取得消息槽位 permit、交接字节额度，以及真正的
  可失败字节存储（`Vec::try_reserve` 一类）。任一样拿不到，就**不做破坏性读取**，
  数据留在源头、已拿到的额度立即归还。
- 拿到存储之后的提交路径**必须不再分配**：读进已备好的容量，把 owned payload 移交给已持有的
  permit。这样失败只会发生在"还没消费源"的阶段。
- 一旦 `WouldBlock` 或 I/O 失败导致本次读取没有产生字节，**立刻归还**未用 permit 与预留容量。
  否则空闲资源会把入口容量占死。
- permit 与已备存储只允许在一次实际 read 尝试的短临界段内持有；任务等待 readiness、cancel
  或其他方向进展时不得囤积额度。输出容量等待必须与反向 read、control、cancel 并列选择。
- **四个状态各记各的，不得互相顶替**：已入队（owner 队列里）、已编码（control 编码到
  输出缓冲）、来源已消费（消费者 offset 推进、可回收）、已物理写出（内核已收）。
  用其中任何一个冒充另一个，都会改变第 7 节列出的语义。

**不新增任何公开上限**，也不为 pipe 新设产品级水位。显式的交接字节/条数上界与在途状态
数量是**内部实现细节**，但必须在 WP2 里**冻结成常量并被测试固定**，才允许进生产路径。 初始 I/O
量子取现有 `MAX_SINGLE_IO = 16 KiB`（`src/runtime/backend.rs`）。mpsc
的容量只约束**条数**，拿它证明整个 RSS 有界是错的（见第 6.1 节）。

不引入通用 actor 框架、不做泛型化的消息总线。以上三件东西加序号规则就是全部协议。

**双工状态不可压成一个 closing bool：** 传输任务分别维护 `read_eof`、`write_drained` 和
`shutdown_wr_done`；只有 job/pane 的领域 owner 另外维护 `child_reaped`，普通 peer 不等待子进程状态。
读 EOF 不取消待写数据；drain 包含已接纳的 owner backlog 和已提交任务的输出，不能仅以通道暂时为空
判定完成。关闭写端携带最后一个已接纳输出序号，任务按序处理到该 fence 后才按既有契约执行
`SHUT_WR`；`JOB_KEEPWRITE` 等例外不变。SCM_RIGHTS 在一帧首次成功发送出
任意字节后即记为已发送，后续部分发送不再附带；在首次成功前失败时仍由该 frame 拥有并释放。

**listener handoff 也有硬上界：** 高层 accept 路径最多持有一个尚未交付的
`AcceptedConnection`；handoff 被阻塞时停止继续 accept，同时仍服务 cancel、退避 timer 与 join。

### 2.6 一轮原生执行的概念时序

这是**概念顺序**，不是函数调用栈，也不是已实现的代码：

```text
await 实际进展 / deadline / 生命周期事件
  -> 有界的同步派发：字节、命令、消费进度
  -> 维护与回收：offset 回收、退休、重绘决策
  -> 发布：把输出交给资源任务、重新开放读许可
  -> 协作让出，回到等待
```

现有的语义偏序必须原样保留：`%begin`/`%end` 之间不发通知、维护在派发之后、
读许可在维护结论之后才更新。**不得**在 control 守卫区间内做任意批处理，
也**不得**用"把同步队列一次抽干"的方式绕开公平量子。

### 2.7 修订：热 I/O 融合（2026-09-25 负责人批准）

实测（`_ref/progress/tokio-native-architecture/exploration.md` 2026-09-25 节）表明，高频资源的
“任务 + channel”交接本身就是剩余性能差距的主要来源：pane 每读一块都要分配并清零 16 KiB、
经 channel 交给 core 再拷贝一次，读闸门的关/开各经 watch 唤醒任务一次；闸门关闭之前任务还会
连续再读，触发内核 `n_tty_read` 等待 flush。C/libevent 在同一个回调里直接读进 evbuffer 并解析，
读完即 disable。因此对**热路径资源**修订 §2.3–2.5：

- **范围**：先是 `NativeEndpoint` 承载的 pane PTY、pipe-pane 描述符和 control stdio；peer socket
  在其后。job、listener、TTY restore 等低频或需要隔离的资源仍用 §2.3 的任务。
- **归属**：融合资源的 registration 由 core 侧 owner 直接持有，不 spawn 任务。读、写、EOF、错误
  都在 core 的同步派发里完成，数据直接读进 owner 的最终缓冲，不经 channel，也不逐块分配。
- **就绪**：每个融合资源用一个只携带自身身份的 waker 注册 readiness，被唤醒时把身份放进
  core 的就绪表并唤醒角色任务；角色每次唤醒只处理就绪表中的资源，不轮询全部资源。
  waker 不访问 core。只有真实 `WouldBlock` 才清 readiness；短读或量子用尽不清，
  而是留在就绪表里等下一轮。
- **读许可**：语义与 upstream 的 disable/enable 相同，即读一次、消费、维护，之后才重新允许读；
  不允许在未消费时连续读取。
- **不变的约束**：§6 的四种 offset、背压与额度、`CONTROL_BUFFER_LOW`、`%begin`/`%end` 守卫、
  公平量子、§10 的数据先于 EOF 生效、SCM_RIGHTS 帧所有权和 TTY 恢复顺序全部保留。
  融合资源没有任务可 join，它的关闭屏障改为“最后一次派发已返回、借用已释放、registration
  已退休、规定的 drain 已完成”。
- **阶段**：每一阶段先过行为门，再单独测量它声称会改变的指标；无净收益即回退。
  顺序为 endpoint（pane/pipe/control）→ peer → deadline 轮末合并 → 去掉按事件的全量扫描 →
  client 初始化与 RSS。

---

## 3. 范围

### 3.1 在范围内

替换内部那层 libevent 形状的执行机制：EventHost 的收集、`HostCore.ready` 就绪队列与派发、 `ACTIVE`
这个线程局部根 owner 槽、 `soma_event*` 与 `soma_bufferevent*` 兼容 API、`soma_evbuffer*`
注册表热路径、 callback 式 I/O 包装，以及依赖这些机制的 FD、timer、signal 组织方式。

范围同时包括完成这条执行链所必需的 Rust 原生化闭包，而不只是 I/O sidecar：

- `client`、`session`、`window`、`pane`、`job`、`control` 的唯一共享类型、强类型 ID/enum、字段访问、
  构造与销毁，以及调用方签名传播；不保留第二套跨域 C 壳类型
- 领域间 self-FFI 改为直接 Rust 调用，包含 `job_run`、`proc_add_peer`、mux/input/control 和非 cmdq
  生命周期调用方的参数、返回值与 continuation 传播
- 每个 parent 对象的分配、使用、drop 与所拥有资源同包闭合；仍由 malloc/free 管理的 shell
  不能作为“已完成的 native owner”留到计划终点
- 集中 model registry 中唯一的 window 对象及 session 的 typed link，保持 shared-window 语义；public
  ID（零合法）、内部 generational key、任务 `IoEpoch` 三者分离

稳定地址只在已有跨调用借用或其他**已证明的生命周期契约**确实需要时采用 pin/arena；性能观测
可以决定布局取舍，不能证明内存安全或稳定地址正确性。

### 3.2 明确不在范围内

- 不是又一次“装 Tokio”或删依赖。Tokio 早就是唯一后端。
- 不是把业务改成全 async，也不借机完成与本执行/所有权闭包无关的 Rust 惯用化任务。
- 不引入多线程执行模型、线程池或新的并发结构。
- 不改任何用户可见面：CLI、配置、按键、control 分帧与顺序、生命周期、错误、超时、 水位语义一律不动。
- 不加 native fallback、后端开关、Tokio/mio fork、新的公开调参项，不重写协议。
- 保留现有私有 imsg 线格式和握手，同时**不**声称与上游 tmux 二进制互操作。

### 3.3 固定输入

tmux `e880cf63e0a9fe095d7c5d313761520fb1a8653c`（`next-3.9`），Linux x86_64 GNU，
`nightly-2026-03-03`，Tokio `=1.53.1`。官方契约引用锁定版本文档，不引用 latest：
[AsyncFdReadyGuard](https://docs.rs/tokio/1.53.1/tokio/io/unix/struct.AsyncFdReadyGuard.html)、
[select!](https://docs.rs/tokio/1.53.1/tokio/macro.select.html)，其余见分析文档第 10 节。

### 3.4 依赖选型：候选与已核实的签名

这些是**候选**，不是已经做出的 `Cargo.toml` 改动；版本是核实签名时所用版本。没有“只许一个 crate”的
禁令：按契约匹配度逐域选，一个域用 rustix、另一个域用 nix 是允许的。crate 内部怎么调 libc 是其实现
细节，不构成拒绝理由。

- **Unix socket / listener**：Tokio `=1.53.1` 的 `UnixStream` / `UnixListener`。原生类型实现
  `AsFd`， 提供 `from_std` / `into_std`；不再包 `AsyncFd`，不经裸 fd 中转
- **readiness 内的自定义 syscall**：同一 stream 的 `try_io`，作为 SCM_RIGHTS 入口，不另开 fd 注册
- **SCM_RIGHTS 收发**：rustix `1.1.5` 的 `SendAncillaryMessage::ScmRights` /
  `RecvAncillaryMessage::ScmRights`。发送侧用 `&[BorrowedFd]`，接收侧用 `AncillaryIter<OwnedFd>`；
  `RecvAncillaryBuffer` 建在 Rust 持有的 `[MaybeUninit<u8>]` 上并带 `Drop`
- **控制缓冲区尺寸**：根宏 `rustix::cmsg_space!`，不手写 C 风格 cmsg 计算
- **termios / winsize / 基础 I/O**：优先 rustix `1.1.5` typed API。与 nix `forkpty` 共用的终端快照，
  则统一使用 nix 的 `Termios` 获取、传递与恢复；不在两套库类型间做布局强转或维护复制的 ABI 壳。
  winsize 等纯数值按字段语义转换，调用方不操作裸 ioctl 参数
- **fork / forkpty / waitpid**：nix `0.31.3`。`unsafe fn forkpty` 接受可转为 `Option<&Winsize>` /
  `Option<&Termios>` 的参数并返回 `Result<ForkptyResult>`；不存在“必须走闭包”的限制

明确的否定项，写下来避免重复走弯路：

- rustix **没有**名为 `ioctl` 的 feature，别按那个名字配。
- rustix 那个名字被 mangle 的实验性 runtime 模块**不是**普通应用 API，不采用。
- 不引入 actor、cancellation-token、bytes 一类"顺手加"的库（见 6.4）。

### 3.5 进程接口与 exec 接入决定

领域层提交 owned `SpawnSpec`，其中包含原始 argv/env 字节、cwd 候选、终端设置和继承策略。 process
域在父侧生成 `PreparedSpawn`：拥有参数与环境存储、每个候选的准备结果，以及 child 所需的
只读视图。成功 fork 后返回 typed child identity 与 owned transport；child 只借用预构造数据，
不返回业务调用栈、不分配、不进 runtime、不运行 owned 数据的 Drop、不日志或触发 probe。 exec
失败走既有异步 child 退出路径，不增加父侧 exec 错误管道；SIGCHLD 仍由唯一 reaper 回收。

**已排除直接替换的接口：** nix 的高层 exec 辅助在调用时收集指针 `Vec`，不能直接放进 child；
`Command::spawn` 路线带同步 exec 错误报告，`tokio::process` 还会引入另一套 child 回收责任。
不能仅因它们提供 Rust API 就忽略这些语义差异。

**已批准并采用的接入决定：** 不再引入 exec 专用依赖或 vendored patch。父侧直接复用已有
null-terminated argv/envp 指针表，按选定 envp 预构造 PATH 候选，并只为每个候选可失败地预建
`ENOEXEC` shell fallback 参数表。child 只在一个经审计的 unsafe 边界调用现有 `nix` 公开重导出的
`libc::execve`；不手写 `extern "C"` 声明，不在 child 构造容器，也不改变父进程环境。

选择该边界而不是高层 `execvpe`，是因为后者从调用进程环境读取 `PATH`，不是从传入 envp 读取；
Soma 必须保持各 cwd/PWD 候选自己的选定环境。父侧准备还保留 glibc 搜索规则：`EACCES` 继续并在
穷尽后优先返回、`ENOEXEC` 使用 `/bin/sh`、特定缺失类 errno 继续；若所有 PATH 项都因过长而未调用
`execve`，则保留进入搜索时的 errno，与固定 GNU 基线一致。

**WP2d 是该决定的 conformance 门。** 以下证明必须持续成立：

1. raw argv/env、login-shell argv0、cwd/PWD 候选与父环境保持不变；特别覆盖 caller PATH 与选定 envp
   PATH 不同、空/未设置 PATH、相对路径及 cwd 变化。
2. `EACCES` 搜索继续、`ENOEXEC` shell 回退和最终 errno/child exit 与固定基线一致。
3. 数据与指针表的选中/未选中准备失败逐项遵循 [DIFF.md](../DIFF.md)，parent 不因该失败退出。
4. child 无分配、无 owned Drop、无 runtime/log/probe；正常与 exec 失败都由负控证明。
5. 无新增同步错误管道；信号 disposition/mask、stdio/其他描述符继承、EOF 与唯一 reaper 的结果相同。

该决定只批准上述窄 OS/child-trampoline 边界；不放宽其他应用 FFI、自行复制 libc 声明、child
分配/析构或同步 exec 错误管道的禁令。

---

## 4. 所有权边界：原生 Rust 所有权链

### 4.1 根持有什么，任务借到什么

资源的**根**由 `RoleDriver` 持有，按 OS 对象性质分三类：

- peer、job socketpair / listener：根是
  `Rc<tokio::net::UnixStream / UnixListener>`，任务使用私有、非 `Clone` 的 `TransportLease`
- PTY、TTY、pollable pipe：根是 `Rc<OwnedFd>`，任务使用私有、非 `Clone` 的 `FdLease`
- regular/null/full/zero 文件：同步 owner 直接持有 `OwnedFd`，没有 readiness 租约

规则：

- 原生 socket 已经自带 Tokio 注册，**不再另外包 `AsyncFd`**，也不经裸 fd 中转。自定义
  syscall（SCM_RIGHTS）走同一个 stream 的 `try_io`，**不做第二次注册**。
- 无 Tokio 原生类型的 pollable 描述符，由**当前 epoch 的那一个任务**建立唯一的 `AsyncFd<FdLease>`
  注册。 同一时刻同一资源只有一个注册，没有"读一个写一个"。
- `FdLease` 在**私有可见性内**实现 `AsRawFd` 以满足 `AsyncFd` trait，同时实现 `AsFd` 供 typed
  syscall 使用；业务字段不保存 raw integer ownership。core **只见 ID**，永远见不到 endpoint
  对象、`AsyncFd` 或裸指针。
- job 端点按真实对象分类：socketpair 使用 `UnixStream`，不因 job 域而被笼统叫作 pipe；PTY、TTY 和
  pollable pipe 使用 `AsyncFd<FdLease>`。regular/null/full/zero 走有界直接
  I/O，明确接受可能阻塞内核线程 的风险，绝不构造 `AsyncFd`。
- 不做 dup fallback。唯一所有权拿不到就是**不变量失败**（见第 10 节），不是降级路径。只有既有的
  identify / stdio 语义本身要求复制描述符的地方才允许 dup，且要逐处写明来由。

**两类根在任务异常后的注册释放不同，但业务结论相同：该 epoch 已终止失败：**

- 原生 stream 的注册属于 `Rc<UnixStream>` 这个根。任务 panic、租约被 drop 之后，注册仍随根
  存活，直到根被转换或 drop；这只让 driver 有能力做确定性 close/restore，**不允许**无损交给
  新任务透明续跑。
- `AsyncFd<FdLease>` 的注册属于任务。任务被 join 之后注册随之消失，新 epoch 必须重新注册。

data task panic 一律是 terminal fault：driver 保留根用于清理，失败 pending continuation，且不重放
未确认写；只有显式的 `Suspended -> Active` 或已定义 handoff 才能在 join 后创建新 epoch。

`UnixStream::from_std` 会**消费**传入的 std stream；构造失败时那个 stream 已被消费并随之关闭。
所以描述符要在**进入 from_std 之前**就准备好（非阻塞、凭据检查都在 admission 阶段完成）。
本文**不**做"所有构造错误都保留 fd"这种笼统声称。

### 4.2 同一物理 FD 必须整体切换

某个 FD 的 read、write、注册、close、传递必须在同一个工作包里一起搬。禁止：

- 同一 FD 建两个 `AsyncFd`（读一个写一个）
- 旧 callback 读加新任务写的混合态
- 同一流上出现两个读者，或写顺序不唯一

每条流：单读者、单写序。当前 `RawFdRef` 是借用而非 owner，切到 `OwnedFd` 时必须同时把旧的 close
责任移走，不能双重关闭。

### 4.3 复用已有设施

- `std::os::fd::OwnedFd` / `BorrowedFd`，不自造
- `src/runtime/fd.rs` 的描述符分类
- `src/runtime/buffer.rs` 的可失败字节存储。它的 malloc/free `OwnedLine` 是**待移除桥**，
  和它的调用方一起迁移到原生 `Vec<u8>` 存储；不作为长期例外保留
- `src/runtime/signal.rs` 的计数接收器
- `src/runtime/bootstrap.rs` 的原始信号掩码
- `src/runtime/slots.rs` 的 generation 安全思路
- `environment` 域已有的 `BTreeMap` / `CString` / `Box` 用法，以及 `process` 域的
  `PreparedEnvironment`，是本轮可直接沿用的既有原生思路

### 4.4 过渡期的安全约束（不是目标形态）

迁移是分批的，所以中途一定会存在**还没转换的 C 分配对象**。对它们只有一条安全约束：

> 仍由 calloc/free 管理的对象**不得嵌入需要 Drop 的字段**。

这是一条**临时安全护栏，不是架构设计**。同一个对象的分配、使用、销毁必须**作为一个闭合范围
一起迁移**：闭合完成之后，才允许往里放 `OwnedFd`、`Vec`、`JoinSet` 这类带 Drop 的成员。先加 Drop
字段、再指望以后补上销毁路径，是被禁止的顺序。

C 变参字节格式化桥、`OwnedLine` 这类适配也按同一规则处理：**和它的调用方一起走**，
不单独留成"以后再说"的永久适配层。

### 4.5 根所有权与资源协议

`RoleDriver` 由 `role_main` 的 async 状态以值持有，生命周期就是角色主循环的生命周期。 它通过 `Core`
与 `IoState` 持有以下状态：

1. 同步的 `ServerCore` / `ClientCore`（独占持有，非 `Rc`、非全局）
2. `IoResources`：`ResourceId` → 根 endpoint（4.1 的对应类别）、输出通道句柄、
   取消入口、生命周期状态、`IoEpoch`
3. `JoinSet<IoTaskExit>`：**所有**资源任务与终端恢复任务都在这一个集合里
4. `TaskId` → `{ ResourceId, generation, IoEpoch, kind }` 的反查表
5. driver-owned `Deadlines`；每资源的传输进度记录由相应 `IoResources` entry 持有，不另建全局事实源

这条替代了 `ACTIVE` 那个线程局部 owner 槽：根不再是"谁都能 `with` 一下拿到的全局"，
而是一条明确的所有权链。**不得**新建全局单例、`static`、`OnceCell` 或新的 TLS 来替代它。

**收割协议：**

- `RoleDriver` 只有在 `JoinSet` **非空**时才把 `join_next_with_id` 放进等待分支；空集合不得轮询
  `join_next_with_id`，否则会立即返回并形成 idle busy loop。非空时它与数据入口是**并列**分支，
  不排在数据之后；数据入口饱和时任务完成仍能被收割。
- 每轮收割条数有界，避免一次退出风暴独占循环。
- 反查表把 `TaskId` 翻译成资源身份；epoch 不匹配的退出结果按"过期 epoch"处理，只回收 owned
  结果，不回写业务状态。当前 epoch 的 panic/cancel 确定性关闭该资源、释放额度并失败所有等待它的
  continuation；不做 replay。
- **任务 panic 不触发重放，也不透明重启。** 按资源类型映射成该域的终端故障或正常失败清理路径。
  写方向已提交但未确认的字节**不重发**：重发会重复副作用，这比失败更糟。panic
  一律留下可核查的记录，不静默。

`ServerCore` / `ClientCore` 本身在迁移过程中逐域收敛为原生 Rust 对象图（见第 15 节的阶段映射）。
本计划不承诺零 `unsafe`。

---

## 5. 过渡策略：有限的 LegacyTail

采用**有明确删除条件的过渡调度层**，不一次性重写全部执行路径。

### 5.1 第一步只搬 Runtime

先做纯机械的移动：把 `Runtime` 从 `EventHost` 里拿出来，交给角色主循环。把**异步等待**与
**同步派发**拆开。维护顺序保持现状，**这一步一个资源都不切**。

结果是：只有一个 runtime、一个驱动点，`event_loop` 不再自己 `block_on`。

### 5.2 LegacyTail 是缩小中的旧实现

尚未迁移的部分继续用**实际的旧实现**，包成一个叫 LegacyTail 的东西。它是一份会不断缩小的
存量代码，**不是一个新写的通用兼容引擎**。不要为它设计插件点或抽象层。

主循环用取消安全的等待同时推进原生任务与 legacy 就绪：

- 等待必须保留排队中的 legacy 激活与 revision，被取消不能丢
- 派发只在等待结束、借用释放之后进行
- legacy 尾巴在原生侧持续就绪时仍能获得服务，反之亦然
- 旧的 callback 专属 batch-tail 资格规则保留，直到对应资源的闭包搬走为止

### 5.3 逐族切换

每个还留在 LegacyTail 的 user、resource、timer 都进白名单，每条都带退休归属的工作包。
加负控：出现新的旧式注册，或者同一物理 FD 出现混合所有权，测试必须红。

每族切换时，同步删掉它的旧注册与 callback I/O。没有默认值开关，没有后端 toggle。
最后一个族切完，LegacyTail 整体删除。

**不承诺中间检查点更快，但也不预先赦免变慢。** 桥接期的检查点可以在**功能上判定完成**，
性能则一律记作**未接受**。每一次回退都要留档并查因，不因为"还在桥接期"就跳过归因。
本节**不设**新的损失预算，也不允许借桥接期绕开公平量子或 deadline 约束。 第 14
节的最终判定标准（对原始参照的 12 个端点，每个退化严格小于 5%）不因本节放宽。

---

## 6. 字节、进展与背压的精度要求

### 6.1 容量不等于字节

有界 mpsc 限制的是**消息条数**，不是字节量。内存账必须分别记：分配容量、读预留、 排队
chunk、驱动在途、共享保留的底层数据、已编码输出、待发积压。 **一处记账，不重复计数。**

### 6.2 取消安全

- 破坏性读取之前，先预留消息槽位和字节额度；或者明确持有 pending chunk 由自己负责
- `select(send(data), cancel)` 不得丢字节。用 `reserve` 拿槽位再转移 payload；
  注意取消等待也会失去排队位置
- 写偏移**持久保存**，不要每轮 select 重建 `write_all`/`read_exact` future。 按官方 select
  文档，这两者不是取消安全的
- 队列满时返回**拥有的 payload** 或保留在 owner backlog，不是丢数据

### 6.3 公平与量子

每轮限定工作量与字节量。热 FD、冷 FD、signal、timer、command、render 都要有服务机会。 只放一个
`await` 或 `yield_now` **不构成公平性证明**，需要显式的处理粒度。

core 不得 await 慢输出。初始 I/O 量子取现有 `MAX_SINGLE_IO = 16 KiB`
（`src/runtime/backend.rs`）。要区分**内部**每轮/交接上界与**用户**水位策略，
前者是实现细节，后者是契约。不新设全局 pane/client 上限。

内部上界虽是实现细节，但**必须是冻结的、可测试的具体值**：每次交接的字节上限、条数上限、
在途状态的最大条目数，都在 WP2 里定成常量并配上负控测试；**没冻结完就不许进生产路径**。
"反正有界"不是上界。

### 6.4 额度、分配失败与失败策略

增量持有 permit 时，OOM 与失败路径必须归还额度。单次请求不得大于总预算。permit
与字节存储的配对规则见 2.5，此处不重复。

优先用 Tokio 有界 channel，需要开 `sync` 与 `macros` feature；`io-util` 只在真有用途时加。
默认**不**引入 `full`、`process`、`fs`、`rt-multi-thread`，也不顺手引入 actor、cancellation 或 bytes
之类的库。

**分配失败要分两层看，不要混成一句"契约不匹配"：**

1. **内部实现形状的失败**：被删除的分配点不必在新实现中逐一复刻。但旧 `event_add` 的失败若影响
   用户可见的定时、进展或错误结果，就属于下面的领域契约，不能只因旧函数被删便一并豁免。
2. **公开面或领域可恢复结果**：例如 `buffer.rs` 可失败增长背后、用户能观察到的错误返回、`DIFF.md`
   已记录的环境准备 OOM 行为。这类**必须保留**，且保留的是**领域层的结果**，不是某个具体分配点。

据此，资源 admission 阶段（建任务、建 channel、建容器）的失败处理要**逐处显式定策**：每一处都写明是
`Result` 上浮、还是判定为不可恢复的致命路径，并配上与该域行为一致的测试。
"标出不匹配"不够，要落到策略。**任何生产切片都不得携带未经说明的"可恢复变 abort"改动。**

---

## 7. 关键的内存兼容性说明（不可省略）

固定 C 与当前实现的 `server_client_check_pane_buffer`（`src/app/server_client.rs`） **没有独立的慢
pipe 高水位**：

- `attached_clients == 0` 时把局部变量 `off` 置 `0`， 也就是**保持读闸门开着**，函数末尾据此
  `bufferevent_enable(EV_READ)`。**不是**把消费者 offset 归零；后续正常的回收与 offset
  重基逻辑仍会执行。detached pane 继续读取， 靠的正是这个"没有 attached client 就不要关读"的分支
- pipe offset 在**入队到自有 pipe 缓冲时**推进，不是物理写出时
- control 的 source offset 在**编码进输出时**推进，不是物理 flush 时；排队 offset 是另一回事

因此：

- 用单一“已写出字节”ACK 替换这些 offset，**会改变行为**
- 为了某个队列上限就暂停 pane，**会改变行为**

必须原样保留：`src/control/mod.rs` 中的 512 / 8192 / 32，age/pause/too-far-behind 规则，`all_blocks`
顺序，以及 `%begin`/`%end` 之间不发通知的守卫和空写回调触发的编码时机。

这三个数的含义要说准，**不要**在原生实现里把它们当成新的硬上限：

- 512 是**低水位**，即"输出掉到这个量以下就该继续产出"的触发点
- 8192 是**期望填充目标**，不是编码后数据包的字节上限
- 32 是**最小的源数据编码配额**，不是物理 write 大小或总字节封顶

按现有规则，编码单元与最小量子都**可以越过 8192 这个目标**，这是既有行为。把它们
改写成"编码包不得超过 8192"或"总排队不得超过 8192"，都是行为变更，不允许。

原生的**交接缓冲与预读缓冲可以有界**，但这不等于现有 pipe/业务积压因此全局有界。
计划要做的是：把保留积压**纳入诊断证据并暴露出来**，不宣称总 RSS 有上限。

新增 pipe 的停读、丢弃或退出策略是**独立的产品选择**，需要负责人单独批准，不得作为
保持现有行为的默认前提，也不是本计划的阻塞项。

单一 pane 读者向多个消费者扇出；来源回收 = 相关消费者 offset 的最小值；物理输出积压的
生命周期单独管理。attached-normal、paused-control、detached 三种情形的现有行为逐一对齐。 除既有的
pause/discard/exit 契约外不得静默丢 control 数据；同时也不要反过来宣称旧契约从不丢弃。

---

## 8. 就绪语义与设备行为

- 假就绪与 `WouldBlock` 留在 I/O 任务内部处理，**不得**因此触发一次 core 维护轮转
- 只依据真实 `WouldBlock` 清除**被阻塞的那个方向**；短读**绝不**清缓存
  （[AsyncFdReadyGuard](https://docs.rs/tokio/1.53.1/tokio/io/unix/struct.AsyncFdReadyGuard.html)）
- 保留“正短读结束本轮量子、先交付再重试”的现有做法。这是已闭环的修复，避开了 n_tty 的 flush
  等待（分析文档 R5）。**不**在交付前加 `poll(0)`，**不**把消灭 EAGAIN 当目标
- pane 每批成功读取后耗尽本批读许可，等 core 完成消费者处理、解析和维护，再取得下一批许可。
  正短读后不能只把消息入队就立即继续读；须让对应业务处理边界先推进，避免复现 R5 的时点问题
- EINTR 按暂态处理；EOF 前的数据、EIO、部分读写和真实错误各自显式处理
- `src/runtime/fd.rs` 把 regular/null/full/zero 归为 Immediate，保持不变。不强行给它们套
  `AsyncFd`，不引入 `tokio::fs`
- 初期保留有界的直接 I/O 分支，并**承认**它可能在内核里阻塞。不宣称所有文件都非阻塞
- 只有在有实测需求，并完成 fork 与所有权审计之后，才考虑把文件 I/O 移到 worker 或线程。 不预防性地用
  `spawn_blocking` 或 `tokio::process`

---

## 9. 信号与定时器

### 9.1 信号

复用 `src/runtime/signal.rs` 现有的 `SignalReceiver`：**计数器先于 Tokio listener 安装**，
`claim_signal` 保证每个信号在进程内**只认领一次**。原生化不重建这套认领逻辑，只是把 "谁来消费计数"从
EventHost 换成 `RoleDriver`。

必须保持不变的：

- 角色信号的交付顺序与计数边界，核对 `reactor.rs` 的 `ROLE_SIGNALS` 和 counted dispatch
- `proc.rs` 的 `PROC_SIGNAL_DEFAULTS_BEFORE_BACKEND` / `..._AFTER_BACKEND` 是子进程 disposition
  恢复分组，不是事件派发顺序；其内容与恢复时点另行保持
- SIGUSR2 的**次数**语义。计数不得合并成 bool，也不得因为队列满而丢
- SIGCHLD 只做**唤醒**；真正的回收是被唤醒之后用非阻塞 `waitpid` 循环抽干
- `src/runtime/bootstrap.rs` 记录的原始信号掩码与恢复时点

### 9.2 fork 与 runtime 的关系（容易说错的一点）

runtime 在**最终 bootstrap fork 之后**创建，这句话**不等于**此后没有 fork。 pane
进程、job、run-shell、popup 都还会在 server 运行期间 fork。因此：

子进程 trampoline（`src/process/{mod,pane}.rs`、`src/process/job.rs` 的 fork 后路径）
继续保持最小：**不分配、不进 runtime、不写日志、不跑 Drop、不触发 probe**。 WP6 与 WP7
必须复核依赖和运行时辅助线程的实际情况，不能仅凭 current-thread builder
就宣称进程没有其他线程，或既有 fork 审计可以无条件沿用。

### 9.3 定时器

timer 分两类，归属不同，**不要合成一套通用设施**。

**(a) I/O 任务局部的 timer**：只影响某个资源自己的 I/O 行为（例如 listener 的 EMFILE 退避）。
留在那个任务里：一个可重置的 `Sleep`（`sleep_until` + `reset`）加一个 revision 号。

**(b) core-only 的 timer**：到期后要动业务状态，而业务状态只能由同步 core 改。 典型是
`src/mux/session.rs` 的 `lock_timer`，由 `session_update_activity` 设置或取消、随 session
销毁释放，以及 status、alerts、names，以及 TTY 按键/escape 和 input parser timeout。解析状态仍在同步
core， 这些 timer 也归 driver；不能为了 owner-local Sleep 把业务解析搬进 I/O task。

**决定：** `RoleDriver` 持有一个**专用的 typed deadline facility**，只做一件事：

- 一张 `Vec<DeadlineRecord>` owned 记录表：`{ deadline, owner, revision, kind, dispatch_order }`；
  owner 是强类型，`dispatch_order` 按基线同刻派发规则赋值，不依赖 Vec 的物理位置
- **一个**可重置的 `Sleep`，始终对准当前**最早到期**的那条记录
- 首次注册先 `try_reserve(1)`，成功后插入；已存在记录的重排只原位改
  deadline/revision，不分配，再线性 重算最早项并 `reset` 那个 `Sleep`
- 取消或 owner 销毁时立即 `swap_remove`，重算 `(deadline, dispatch_order)` 最小项；
  空表不轮询已到期的 Sleep，也不以虚假的远期 deadline 占位
- 到期时**有界**地取出已到期记录，交给 core 的具名同步处理函数派发

明确不做的：

- **不是**通用 EventHost。表里没有 FD，没有 callback 指针，没有按句柄查找的热路径；`kind`
  是有限的枚举，处理函数是具名的 Rust 函数。
- **不**为每个 timer spawn 任务，**不**用全局 interval 做统一 tick，**不**采用 `interval`
  的补跑策略。
- **不**允许留下过期条目：owner 销毁或 timer 取消时**立即**从表里删除。已触发但 revision
  过期的完成结果一律丢弃，不得回调到已销毁的 owner。

**分配与 OOM：** 只有新增记录可能扩容。`try_reserve` 失败时不安装半条 timer， 按 6.4
追踪到调用方的领域结果，保留用户可观察的失败处理。原位重排一个**已存在**的记录具有实际的
非分配机制，这一点要用 allocator fault 负控测到；不引入 timer-per-task，也不积累 stale heap entry。

**语义逐项保留：** 每个 timer 的重新计时起点、相对/绝对时间、周期语义、同一时刻多条到期时的
**触发来源与顺序**都按现状保留，由 WP0 的 timer 清单逐条对照。

`session_update_activity` 中的取消是 disarm，不是 session 销毁；清单必须分别记录 disarm 与 owner
drop。 父对象触发的 rearm、TLS 查找、注册表间接寻址全部消除（WP8）。

---

## 10. 生命周期、关闭与交接协议

关闭不是"把所有东西 flush 一遍"。资源生命周期是一个显式状态机，每一步都可判定。

### 10.1 资源状态机

```text
Active --(意图)--> Quiescing --> Suspended --(resume)--> Active（新 IoEpoch）
                         |-----> Closed
                         |-----> HandedOff
                         |-----> Faulted（任务 panic / 不变量失败）
```

`Quiescing` 携带**意图**：是要挂起（`MSG_SUSPEND`）、要彻底关闭，还是要把 endpoint 交给下一个
epoch。意图决定后续步骤，不靠后面再猜。失败的任务单独记账，**不**混进正常完成集合。

### 10.2 Quiescing 要做的事

1. **关闭 admission**：不再接受新的输入、新的连接、新的输出请求；已接受项仍有明确 owner
2. **保存 typed continuation**：本次关闭之后还要做什么，用具名类型记下来，不用布尔组合
3. **冻结写账本**：已接受、已确认、残留三类分别冻结。第 7 节那套 offset 语义在这里同样适用，
   不得用其中一个冒充另一个
4. **按资源各自的策略排空或丢弃**：pipe、control、peer、job 的 drain/discard 契约各不相同，
   **逐个沿用现有行为**，不统一成一条"全部 flush"
5. 只取消不再参与本次 drain/restore 的等待与 timer；完成 drain、TTY restore、退避或关闭语义所必需的
   timer 保留到对应阶段结束，随后立即从 9.3(b) 表删除
6. 正常退出的任务返回 `IoTaskExit`：最终传输读/写序号、物理写进度与**仍拥有的残留 payload**。 driver
   将其与 core 的入队/编码/消费账本合并；任务不伪造不归它所有的业务 offset
7. driver 先记录 terminal sequence fence，join 并吸收所有 owned 返回值，再按意图 handoff、close
   或恢复 continuation；data queue 中 fence 之前的 progress 未消费完时不得提前完成 continuation

### 10.3 join 才是屏障

`abort()` 只是**取消请求**，它不证明任何东西。真正的屏障是 **join**：join 返回之后，
才能断定那个任务持有的 guard、permit、注册和租约都已经释放。

- `RoleDriver` 必须在 `LocalSet` **仍在被驱动**时 join，然后才 drop 根、才 drop runtime。先 drop
  runtime 再把句柄析构当成有序关闭，是错的。
- **槽 generation 与任务 IoEpoch 分开递增。** 业务身份作废走 generation，I/O 接管换代走 epoch。
- 过期 payload（包括里面可能携带的 `OwnedFd`）必须能**安全 drop**，drop 路径**不得**回访已销毁的
  core 对象。

### 10.4 交接只在 join 之后

endpoint 的交接（换任务、换 epoch、移交给别的角色）**只有在该根的所有任务与恢复任务 join、 全部
lease 释放之后**才发生，形式是 `Rc::try_unwrap` 取回唯一所有权。

`try_unwrap` 失败意味着还有别人握着这个根，那是**不变量失败**，按错误处理。**不做隐藏的 dup 兜底。**
描述符复制只出现在既有 identify / stdio 语义本身要求的地方，不用来绕开所有权规则。

### 10.5 同步拆除/重建的调用方要改成两段式

现在有一批调用方是"同步地拆掉再建起来"（endpoint 关闭、respawn、control 重置）。
原生化之后，中间隔着一次真正的 join，所以这些调用方**全部**改成两段式：**发出意图 → join/close 完成
→ 执行 continuation**。

这包括**不走 cmdq 的调用方**，不能只改命令队列那一侧。

两段式不能把原来同步操作的半完成状态暴露给其他命令。core 用 owned pending-operation 记录保存 目标
key、已提交视图和待提交结果，不跨 await 持有对象借用；涉及同一对象的冲突命令按原队列顺序
延后，不相关的 client/pane 继续推进。查询只读取已提交状态。完成本次操作所需的 I/O、reaper、restore
事件仍交给该 pending operation，不能被冲突命令队列挡住。失败按原路径落地，不擅自改成全量回滚。

continuation 在 join/close 之后、命令判定完成之前，**按现有顺序执行恰好一次**：
`control_reset_pane`、`spawn_fire_pane_created`、session-group 同步、redraw、status。
测试必须覆盖：子进程退出、管道排空、join 三者的不同先后顺序。

### 10.6 TTY 的精确拆除与恢复路径

`tty_stop_tty`（`src/terminal/tty.rs`）现在的实际顺序是：清 `TTY_STARTED`、删三个 timer
与读写事件、清 `TTY_BLOCK`、`TIOCGWINSZ`、`tcsetattr`、按固定顺序写恢复字节、
最后把描述符设回阻塞。其中 **winsize 查询失败与 `tcsetattr` 失败都会提前 return**，
后面的恢复字节不会写。

原生形态：

1. 先 join 并注销该 TTY 的活动 I/O 任务，普通读写在此之后不再发生
2. 在**同一个 `JoinSet`** 里 spawn 一个**被追踪的** `TtyRestore` 任务。它只持有一个 owned
   `RestorePlan` 加一个 `FdLease`。依赖新 winsize 行数的能力参数与 typed capability 保留到 winsize
   查询成功后再编码，不能预先猜行数并固化 CSR 字节。它**不**持有
   `AsyncFd`，**不**持有任何业务对象，更不持有裸 `*mut tty`
3. 任务内顺序照旧：winsize ioctl → `tcsetattr` → 同序的 best-effort 控制字节 → 最后设回阻塞。
   **前两个提前 return 分支原样保留**
4. `tty_raw`（`src/terminal/tty.rs`）现有的重试上界不变：**最多 5 次，重试时请求 100
   微秒延迟**，`EAGAIN` 以外的错误立即停。区别只是等待改成 async，让角色在此期间还能服务别的资源。
   Tokio timer 精度不构成“精确 100 微秒”等价证明；以固定环境观察到的重试次数、顺序与用户行为
   兼容为验收。**不新增超时，不引入阻塞读写**
5. 这个恢复任务必须在 `MSG_SUSPEND` / suspend 完成上报之前、或在关闭完成之前 **join**
6. 恢复之后若要继续用（resume）：先把描述符设回非阻塞，再**注册新的 epoch**，然后才做 tty start /
   redraw。**不得**假设注册在"设回阻塞"这段期间保持有效

异常处理分两种，不要混：

- **活动任务 panic**：根仍在 driver 手里，恢复照常进行。这正是 4.1 里"注册归属"要分清的原因
- **恢复任务 panic**：这是角色级不变量失败，显式上报，不静默吞掉

`TTY_BLOCK` 使用资源 entry 持有、仅向其任务与 `IoContext` 开放的权威 `TransportProgress`。
单线程下计数通过私有 `Cell` 更新，借用不跨 await；任务不因此获得任何业务对象的可变访问。
记录已提交任务的累计字节、累计物理写出字节、累计逻辑丢弃字节，以及 chunk 序号和局部 write cursor。
core 看到的积压 = 尚未提交的 owner backlog + 已提交 - 已物理写出 - 已逻辑丢弃。 每次 syscall
返回后、yield 或发送 ACK **之前**先记物理写出；ACK 不再把该数量扣第二次。

需要丢弃时，`IoContext` 同步冻结最后已提交的 chunk 序号为 `discard_cutoff`，计算并登记该前缀中
尚未写出的新增丢弃量，同时丢弃对应 owner backlog；core 按这个结果更新既有 discarded 计数器。
任务下一次 write 前先移除 cutoff 内的残留字节，不重复计数，不触碰 cutoff 之后的新输出。
这个操作只适用于既有 TTY 丢弃策略，不推广到 pipe/control。回归覆盖 ACK 延迟、连续两次 discard、
部分写、discard 后新输出和阈值附近行为，证明计数与重绘时机符合固定基线。

### 10.7 迟到的确认

业务身份先作废（generation 递增），生命周期记录仍按原身份保留，用来收取迟到的 join 结果或
终端确认。已接收的数据按该资源的关闭契约继续处理或明确丢弃，不能因 generation 失效悄悄遗漏；
**不得**回访已释放的业务对象。

进程 abort、`_exit` 或未处理信号不保证运行析构。`Drop` 也不能执行异步 flush，
本计划不声称这些进程终止路径具备有序恢复保证。

### 10.8 既有契约一条不改

- client detach 或 client 丢失只关闭该 client 的资源，不把持久 session/pane 当子任务取消； server
  是否退出仍独立遵循 `exit-empty`、`exit-unattached` 等既有策略
- 解除 session/window 链接时，不提前销毁仍被其他 session 引用的 window；显式 kill-pane / kill-window
  则按命令本身的目标语义处理，不混同于解除一个链接
- job 的 **EOF** 与**子进程回收**分别记账，顺序可验证，不用其中一个推断另一个
- `-C` / `-CC` 的退出路径保留：`src/app/client.rs` 调用 `src/control/mod.rs` 的
  `control_wait_exit`，其握手、分帧与终端恢复检查原样保留

**不新设**任何产品级关闭超时。现有的等待与退避规则是什么就是什么。

---

## 11. 工作包

共 10 个包。名称和内部拆分可以调整，**顺序不能乱**。

### WP0. 冻结基线与盘点

- 依赖：无
- 现状文件：`src/runtime/*`、`Cargo.toml`、`_ref/progress/tokio-migration/`
- 动作：
  - **重新构建并实际运行**一次当前行为基线，不是把已有二进制和旧清单拷过来。跑的是 第 13
    节定义的当前功能与资源门禁，冻结实际构建的只读二进制。逐项判定并分类原始失败，
    不把“跑过”当作通过，也不重跑刷绿；无法解释的基线失败阻塞对应受影响切片
  - 身份分三项**分别记录**：源码身份（commit / 工作区状态）、profile（debug / release / probe
    cfg）、产物哈希。三者不得合并成一个"基线"标签
  - 建立新主题目录 `_ref/progress/tokio-native-architecture/`（`README.md` + `exploration.md`）
  - 产出四份盘点：FD/资源所有权清单、callback 调用点清单（含纯 buffer 使用者）、 timer
    清单（owner、deadline、revision、取消规则、属于 9.3(a) 还是 9.3(b)）， 以及**原生化闭合账本**
  - **原生化闭合账本**按对象列，不按 token 计数。每个条目记：C 分配点与释放点、 以 `c_int`
    形式存在的 fd 字段、跨域的 self-FFI 调用边界、归属的工作包。 **对 `RawFd`
    做字符串计数是无效证据**，因为漏掉 `c_int` 字段
  - 盘点 `crate-type` 里的 `staticlib` 与现存导出符号，**目的是安排清理顺序，不是确认外部消费者**。
    负责人已确定应用级 C ABI 不再维持，所以这里**没有"未确认即阻塞"这道门**；
    本文也不用"仓库里搜不到引用"去反证不存在消费者
  - 从一开始就建立映射表：**计划退休的每一条旧测试 → 等价的新证明**。不允许先删后补。
    `src/layout_consistency_tests.rs` 的布局断言**明确在这张表里**（映射规则见第 13 节）
  - 核对源码实际状态与旧计划复选框的差异，只记录不修改
- 退出：基线**实际跑过**且结果（含失败项）已落盘；四份清单可复核；
  旧测试→新证明映射表初版成形；LegacyTail 白名单初版成形

### WP1. 验证与性能工具就绪

- 依赖：WP0
- 现状文件：`_ref/progress/tokio-migration/script/`（只读，**不得改动**）
- 动作：把 `run-performance-balanced-comparison.sh`、`performance_baseline.py`、
  `pane_workload.py`、`compare-performance.py`、`summarize-performance-baseline.py`， 以及
  `test-user-performance-budget.py`、`test-resource-acceptance.py` 适配到 **新目录**
  `_ref/progress/tokio-native-architecture/script/`。保留来源哈希，调整输出根、 资源 schema
  与身份字段；**计算方式、激励负载、采样规则一律不动**。 真正通用的部分才考虑进 `scripts/perf/`
- 退出：负控在**新适配器**上跑红/跑绿符合预期，不是只跑历史测试；原主题目录零改动

> 老脚本硬编码旧证据路径，资源比较器期望 legacy/tokio 双 schema。直接拿现在的二进制灌进去
> 然后宣布通过，是无效的。

### WP2. 提取语义化核心操作与契约

- 依赖：WP0
- 现状文件：`src/runtime/reactor.rs`、`src/runtime/buffer.rs`、`src/runtime/fd.rs`、
  `src/app/server_client.rs`、`src/terminal/tty.rs`、`src/mux/window.rs`、
  `src/control/mod.rs`、`src/process/proc.rs`
- 动作中 2a、2b、2c 依次关闭；2d fixture 在 2c 后可与 WP3 并行，但实际 exec 接入选择门必须先于 WP6。
  本包**不切换生产 I/O**：

**2a. 类型唯一与同步调用路径**

- 为公开 ID、内部 generational key、`IoEpoch`、状态 enum、四种 offset 建立唯一 canonical type，
  删除本包范围内的重复壳；零值公开 ID 保持合法，stale 内部 key 必须拒绝
- 把处理字节、执行命令、推进消费者进度从 syscall/readiness callback 分离为普通 Rust 方法； 旧
  callback 暂时调用新方法。`job_run`、`proc_add_peer`、mux/input/control 与非 cmdq 调用方
  的签名改为直接 Rust 类型和 `CoreStep`/typed continuation，不经 self-FFI 或隐藏全局
- 输出：类型 owner 表、调用图、所有待 WP4–WP8 删除的 adapter 清单
- 退出：每个概念只有一个定义；直接调用测试与旧 callback 行为相等；调用图无新 channel/TLS

**2b. 协议、context、deadline 与生命周期 fixture**

- 定义并测试 `AcceptedConnection`、`PeerMessage`、`ReadChunk`、`WriteProgress`、terminal fence、
  `IoContext`、`PendingContinuationId`、`IoTaskExit`、`TransportProgress` 与 `DeadlineRecord`
- 冻结交接字节上限、条数上限、在途状态上限和 16 KiB 初始 I/O 量子；为 bytes + message + permit
  三重预留、无 idle permit、满队列 owned 返回、stale epoch、malformed owned drop 建 fixture
- 用 `Vec` + `try_reserve` 实现 deadline 注册 fixture，证明 reset 非分配、cancel/destroy 立即移除、
  earliest `Sleep` 重置与同刻 bounded dispatch 顺序
- 输出：协议常量、typed 状态机、生命周期/失败矩阵；仍不接生产资源
- 退出：所有正负控通过，四个 progress domain 不互相代替，terminal fence 不越过待处理数据

**2c. native ownership 前提**

- 定义私有非 `Clone` 的 `TransportLease`/`FdLease`、`IoResources` root、`TaskId` metadata 与 model
  registry typed link；验证 UnixStream/Listener 不二次注册、pollable fd 单一 `AsyncFd<FdLease>`、
  Immediate fd 无 `AsyncFd`、`Rc::try_unwrap` 只在全部 lease join 后成功
- 按 client/session/window/pane/job/control 逐对象列出 parent 分配、字段访问、调用者与 drop
  closure， 给 WP4–WP8 指派 owner；不把 malloc-owned shell 算完成
- 输出：可被后续包消费的 ownership closure 表与禁止混合所有权负控
- 退出：每个后续生产切片都有明确 root、lease、join、drop 与 parent closure 前置

**2d. process exec conformance fixture**

- 构造 parent-built argv/env、PATH/EACCES/ENOEXEC、cwd/fd/signal/reaper 与 DIFF OOM fixture；
  这里只冻结契约，不宣布候选 API 通过
- 退出：fixture 能在 WP6 前验证 3.5 的每一项，失败会阻塞 process 生产切换

提议落点仍是 `src/app/driver.rs`（driver/context）、`src/runtime/io.rs`（owned FD/部分 I/O）与
`src/runtime/flow.rs`（协议/额度）；领域特有实现留在各自 owner。不得顺手重写无关 parser。

### WP3. 单驱动角色循环、信号与监督边界

- 依赖：WP2a–WP2c；WP2d 的 process 验证不阻塞这一机械调度切片
- 现状文件：`src/runtime/mod.rs`、`src/runtime/reactor.rs`、
  `src/app/server.rs`、`src/app/client.rs`、`src/process/proc.rs`
- 本包内分**三个先后检查点**，不得合并：

**3a. 单一外层 runtime，资源全部不动**

- 最终 bootstrap fork 完成后，角色启动边界持有从 `EventHost` 移出的 `Runtime`
- 外层只调用一次 `runtime.block_on(local.run_until(role_main(..)))`
- `role_main` 持有 `RoleDriver`，异步等待与同步派发分离
- `client_send_identify` 的输出 flush 完成后才越过 async barrier，进入原 `proc_loop` 对应的循环阶段
- 重写 `proc_loop`（`src/process/proc.rs`，现在是 `event_loop(EVLOOP_ONCE)` 后跟
  维护回调的循环）。**明确包含在本包内**：它不能保留成一个内层循环，否则就是嵌套驱动
- 每轮数据、signal、deadline、legacy 与 join 都有明确 dispatch 量子，maintenance 顺序不变
- 遗留资源**一条都不切**，继续走 LegacyTail
- 退出：全进程只有一个 runtime、一个驱动点，无嵌套 `block_on`、无内层事件循环；
  维护顺序与切换前逐项一致；**热的原生工作不会饿死 LegacyTail**（只要它还在）有定向测试；
  取消路径下排队中的旧激活不丢失，有定向测试

**3b. 接管信号派发**

- 采用**已经安装好的** `SignalReceiver` owner（`src/runtime/signal.rs`），
  **不重建**进程级认领。`claim_signal` 只认领一次这条不变
- 退休旧的信号注册路径，把计数型信号的**派发**转交给 `RoleDriver`
- 退出：signal 计数与 SIGUSR2 次数语义不变；SIGCHLD 唤醒 + 非阻塞 waitpid 抽干顺序不变；
  角色信号交付顺序不变；`PROC_SIGNAL_DEFAULTS_*` 的 disposition 恢复语义不变；旧事件注册消失

**3c. 监督与完整 shutdown**

- 接入 `JoinSet` 与 `TaskId -> { ResourceId, generation, IoEpoch, kind }` 元数据；仅在非空时选择
  `join_next_with_id`，并持续独立于饱和数据队列收割 bounded batch
- panic/cancel、stale exit、terminal fence 与 pending continuation 的失败/完成规则按 4.5、10.2
  接线； 不重放未确认写，不透明重启
- 把 `proc_exit`（`src/process/proc.rs`）flush/shutdown、client `-C`/`-CC` restore/exit handshake、
  LocalSet 内 join 后 drop root/runtime 纳入 `role_main` 的唯一退出边界
- 退出：空 `JoinSet` 无 busy loop；满数据队列时 join/signal/cancel 仍推进；启动 flush 与退出恢复
  有定向测试，所有存活任务在 runtime drop 前得到 join 或明确 terminal failure

### WP4. peer IPC、SCM_RIGHTS、listener

- 依赖：WP3
- 现状文件：`src/process/proc.rs`、`src/ipc/imsg.rs`、
  `src/ipc/imsg_buffer.rs`、`src/app/client.rs`、`src/app/server.rs`、 `src/app/server_client.rs`
- 动作：
  - peer/listener 根改为 `Rc<UnixStream/UnixListener>`，同一 native socket 用 `try_io` 处理
    `sendmsg`/`recvmsg`，**不包 `AsyncFd`**；一个双工 peer task 同时推进 read/write/control/cancel
  - codec 产出 `PeerMessage { header, body, fd }`，接收 ancillary 只从 rustix owned iterator 取
    `OwnedFd`；header/body/fd 对应同一精确 frame。部分帧、maxsize、版本、peer 凭据保持不变
  - ancillary FD 在部分发送、重试、接收失败的所有路径上**恰好一次**归属；首次成功发送任意 frame
    字节后不再附带 descriptor。额外/截断 fd 严格复现基线的关闭/保留行为，不新增拒绝
  - peer 与 listener 的切换要覆盖**创建、传递、关闭**三条路径，涉及
    `src/app/client.rs`、`src/app/server.rs`、`src/app/server_client.rs`、
    `src/ipc/imsg.rs`、`src/ipc/imsg_buffer.rs`
  - listener 交付 `AcceptedConnection` owned 值；handoff 堵塞时最多保留一个 pending stream 并 停止
    accept。EMFILE/ENFILE 局部退避、accept error 清理与取消仍可推进
  - peer 的 read EOF、write drain、`SHUT_WR` 分开记账，不引入 child reaped 条件；输出容量等待不得
    饿死反向 read 或 control。满队列保留 pending frame/fd，stale/malformed 才按契约释放
  - **`proc_send` 的旧恢复条件不再照搬。** 原来的"compose 前队列为空**或** write interest
    实际缺失"是 libevent 形状下的表达，在原生设计里没有对应物。要保留的是**行为**：
    - 任何非空的自有出站队列，要么有进展，要么有一个**浮出到上层的终端失败**
    - 发布失败或初始化失败之后**不得卡死**
    - **不得**每帧重新注册
  - 同时退休 `proc_update_event`、`event_pending` 查询与兼容层 write-interest 状态
- 退出：socketpair 分帧、SCM_RIGHTS 单次传递/额外与截断处理/FD 复用、listener 满 handoff、
  read/write starvation 与错误清理测试通过；CLI/bootstrap/client-peer 生命周期回归通过； 所有 native
  socket 无额外 `AsyncFd`，上面三条队列进展性质各有定向测试

### WP5. 原始 TTY 生命周期与按键 timer

- 依赖：WP4（TTY 的 FD 获取与移交挂在 peer/identify 的所有权上）
- 现状文件：`src/terminal/tty.rs`（`tty_stop_tty`、`tty_raw`）、`src/terminal/tty_keys.rs`
- 动作：
  - 闭合 client/TTY parent 的 allocation、字段访问、单任务读写、owned fd、销毁与 drop；活动任务
    使用唯一 `AsyncFd<FdLease>`，join 后注册释放，不能留下 malloc shell 作为 owner
  - 实现 10.6 的 tracked `TtyRestore`：owned `RestorePlan + FdLease`，winsize → `tcsetattr` →
    restore controls → blocking 最后执行；保留 winsize/tcsetattr early return，并等 fresh winsize 后
    才编码依赖行数的 typed capability
  - restore 必须 join 后才发 `MSG_SUSPEND` 或 close complete；resume 设 nonblocking、创建新 epoch、
    注册、start/redraw。活动 task panic 走 terminal cleanup，restore panic 是角色不变量失败
  - 实现 `TransportProgress` 的 syscall-before-yield 更新、ACK 去重计数与 next-write discard
    cutoff； escape/按键 timer 随同步解析状态进入 driver 的 core deadline facility，不交给 I/O task
    改业务状态
- 退出：32 项真实 PTY 检查通过；detach/suspend/resume、异常退出、已处理信号、active panic 的
  终端状态恢复通过；最多五次/请求 100us 的 retry 行为兼容；阈值附近 ACK 延迟回归证明
  `TTY_BLOCK`/discard 不双计数、不丢已写字节、fresh winsize 生效；TTY root/drop 账本闭合

### WP6. 独立 job 与文件流

- 依赖：WP4；process 生产切换持续受 WP2d fixture 上的 3.5 exec conformance checkpoint 约束
- 现状文件：`src/process/job.rs`（`job_run`、`job_free`、`job_transfer`）、`src/app/file.rs`
- 动作：
  - 闭合 process/job/file parent 的 allocation、字段访问、调用签名、owned descriptor 与 drop；
    `job_run` 等直接接受 Rust 类型并经 `IoContext` 发布资源，不再 self-FFI
  - job stdout/stderr、`job_transfer`、popup、format job、client 文件操作改为任务化；按真实对象 区分
    socketpair、pollable pipe 与 Immediate fd，不把 job socketpair 一概当 pipe
  - 双向端点任务维护 read EOF、write drain、`SHUT_WR`，领域 owner 另外接收唯一 reaper 的 child
    exit；typed handoff 只在 join 后 `Rc::try_unwrap`，失败为不变量错误，不 dup 降级
  - regular/null/full/zero 保持有界直接 I/O，明确记录阻塞风险；绝不套 `AsyncFd`
  - 维持 3.5 已批准 exec 边界的 conformance；`src/process/{mod,pane}.rs` child 路径继续 fork
    后不分配、不日志、不进 runtime、不跑 Drop、不触发 probe；DIFF 环境 OOM 差异不变， 不把永久手写
    OS 调用边界扩大为默认 FFI 豁免
- 退出：exec checkpoint 全项通过；job 输出 EOF/half-close/子进程回收的所有先后组合可验证； 满
  mailbox cancel/join 与 typed handoff 清理通过；run-shell/if-shell/pipe-pane/spawn conformance
  回归通过；process/job/file root 与 parent drop 账本闭合

### WP7. pane PTY + pipe + control 的整体切换

- 依赖：WP5、WP6
- 现状文件：`src/mux/window.rs`（读回调：pipe 入队并推进 pipe offset，逐个
  `control_write_output`，`input_parse_pane`，关闭读兴趣）、
  `src/app/server_client.rs`、`src/control/mod.rs`、
  `src/terminal/input.rs`、`src/terminal/input_keys.rs`、`src/command/cmd_pipe_pane.rs`、
  `src/mux/spawn.rs`、`src/control/notify.rs`
- 动作：这是一个反馈环，必须**作为一个完整里程碑**切换。范围包含三个方向，缺一不可：
  - **pane 读**：单读者扇出到普通显示、pipe、control；最小消费者 offset 决定回收；
    来源读许可由回收结论驱动（对应 `server_client_check_pane_buffer` 的读闸门）
  - **pane 写**：按键输入与回复写回（`input.rs`、`input_keys.rs` 及其调用点）同批切换。
    只切读不切写会留下半套所有权
  - **control 输出产出的显式调度**：由"有待发数据 + 写端有容量/有进展"驱动编码， **取代**
    `src/control/mod.rs` 现有的空写回调触发编码路径
  - 配套的关闭、respawn、EOF 路径同批处理：`cmd_pipe_pane.rs`、`spawn.rs`、`notify.rs`
  - 闭合 pane/pipe/control 及其 client/session/window 调用方的 root ownership：window 只在集中
    registry 存一份，session 持 typed link；unlink 一个 session 不 drop 仍被共享的 window
  - respawn、control reset、pane close 与非 cmdq 调用方统一返回 typed continuation；quiesce 关闭
    admission，按域 drain/discard，记录 terminal fence，join 后恰好一次 resume continuation
  - 对 pending lifecycle 操作保留已提交模型视图和目标 key，串行处理冲突命令，保持其他 client/pane
    可运行；定向验证并发 respawn/kill/查询、client 丢失与失败路径不会看到半完成对象
  - 第 7 节列出的所有语义原样保留
  - 耦合的准备工作**可以**先在旧驱动下构建并测试，但**生产闭环必须整体切换**，
    不允许生产路径上出现半套语义
- 退出：字节、顺序、分帧与切换前**逐项相等**；慢消费者场景 + 同时存在其他 client； 真实交互式
  I/O（按键 → 回显 → 回复）；resize；linked window 与 detach 行为；control 背压/断连 e2e、慢 control
  与慢 pipe、detached pane 行为、`%begin`/`%end` 通知守卫全部符合现有契约；非 cmdq respawn 的
  join/continuation 顺序、shared-window survival、 满 mailbox cancel/join
  通过；保留积压在诊断中可见。**只比字节计数不算通过**

### WP8. 剩余 caller closure、timer/buffer 与兼容层删除

- 依赖：WP7
- 现状文件：`src/runtime/backend.rs`、`src/runtime/reactor.rs`，以及 command/ui/format/input/app
  中的纯 buffer 调用点
- 动作：
  - **按 WP0 的 timer 清单逐条迁移，一条不留**：纯 I/O-local（如 accept 退避） 保留在任务内的
    `Sleep + revision`；按键/input escape、status/alerts/names/session 等 core-only timer 进入
    9.3(b) 的 driver-owned deadline facility。`session_update_activity` 的取消按 disarm
    迁移，不能误当 owner destruction
  - **按 WP0 的调用点清单**把全部纯字节使用者（command、ui、format、input、app） 改走直接字节
    API，消除 `soma_evbuffer*` 注册表热路径
  - 闭合剩余格式化、C 变参字节桥、`OwnedLine`、caller adapter 与 parent C allocation：原生
    `Vec`/`VecDeque`/`Box` owner 连同 construction/use/drop 一次迁完；所有领域 self-FFI 改直接调用
  - 删除 `EventHost` 调度、`HostCore.ready` 就绪队列、`src/runtime/backend.rs` 的 `ACTIVE` 线程局部
    owner 槽、LegacyTail，以及 `soma_event*` / `soma_bufferevent*` / `soma_evbuffer*`
    导出和不再需要的 C-layout shell。应用级 C ABI 已明确不保留，删除不设 external-consumer gate
  - 移动代码时同步更新 `third_party/tmux-sources.tsv` 的来源映射、许可通知与测试路径
- 退出：生产路径不再有 EV_ 兼容调用、就绪队列路径、`ACTIVE` 访问或逐字节句柄解析； LegacyTail
  删除完毕；timer、caller、C allocation 与 self-FFI 清单全部归零；每条被删的旧断言都有已映射的
  真实安全性测试接住（**不接受**"EventHost 指标为零"这种因为对象没了才为零的假证据）
  `src/layout_consistency_tests.rs` 只有在对应 application layout 已被 canonical Rust identity、
  ownership/drop 与行为测试替代后才能逐条退休；不冻结旧 C offset，也不先删测试后补证明

### WP9. 最终门禁与清理

- 依赖：WP8，且性能判定需要 WP0 的基线记录与 WP1 的适配工具都已就位
- 动作：三道门**分别**执行并记录，失败不得互相抵消：
  1. **功能门**：固定 tmux 可见行为、DIFF、typed protocol/lifecycle、shared window、TTY、process、
     control 与 startup/shutdown 全部通过
  2. **资源门**：task/fd/permit/byte/join/root 数量在静默、关闭前后符合 owner 账本，panic/cancel/
     stale/malformed/OOM 负控能暴露泄漏或双重释放
  3. **性能门**：严格按第 14 节原始参照、9 配置、12 endpoint 判定，不用功能通过覆盖性能失败
- 将源码守卫和 application layout/ABI 测试逐条映射到 canonical type uniqueness、typed descriptor、
  direct-call、construction/drop 与行为证明；映射成立后退休 C layout/self-FFI/staticlib 断言
- 删除不再需要的 `staticlib` crate 产物、应用导出符号与 C-core adapter；这是已授权架构选择后的
  清理，不做外部消费者确认门。OS 能力经 std/Tokio/typed Rust API 访问；必要 unsafe 写明不变量，
  不以“真实 OS 边界”为理由永久保留应用手写 FFI；依赖内部实现不受这项应用架构要求限制
- 更新 README、开发指南、测试入口、来源映射、源码注释与 probe 契约；不改写历史架构快照或
  旧主题记录；结清 WP0 的 ownership closure 与旧测试→新证明映射表
- 退出：三类结果各自成立；production source 中 unique type/direct-call/owned resource guards 通过；
  closure、adapter、legacy、layout replacement 与清理账本全部归零；不存在 application C ABI、
  self-FFI、malloc-owned parent shell 或 final C-core adapter

### 依赖与并行

```text
WP0 -> WP2a -> WP2b -> WP2c -> WP3a -> WP3b -> WP3c -> WP4 -> WP5 -> WP7 -> WP8 -> WP9
                      WP2c -> WP2d fixture -> WP6 接入选择门 -> WP6 -> WP7
                                                       WP4 -> WP6
WP0 -> WP1 -----------------------------------------------------------------> WP9
```

- WP0 → WP1、WP2 可并行
- WP2a–2c → WP3；WP3 内部 3a → 3b → 3c。没有 canonical type/context、ownership root 与 lifecycle
  fixture，不得建立生产 driver
- **WP4 在 WP5 之前**。TTY 的 FD 获取与移交建立在 peer / identify 的所有权之上， 因此 IPC 与 TTY
  的生产接线串行推进；native socket/owned frame/listener handoff 未通过不得交付 TTY fd
- **WP6 依赖 WP4 与 WP2d 的实际通过**：client 文件流经过 peer 路径，spawn 必须先满足 exec
  conformance；独立 job 并非全部经过 IPC，也不能绕开该 process checkpoint
- WP5 与 WP6 只有在共享的注册表接口已经稳定、且两边写入的文件互不相交时，
  才可以并行**其中互不重叠的部分**；重叠部分仍然串行
- WP7 依赖 WP5 与 WP6 的 root/drop、restore、half-close/reap 与 continuation closure 全部完成
- WP8 依赖 WP7；只有所有生产资源都有 native owner，才可删除 LegacyTail/backend/ACTIVE
- **WP9 依赖 WP8 与 WP1**（性能与资源判定要用 WP1 的适配工具，否则那份 harness 工作 就挂空了），并且
  WP0 的基线必须在任何生产判定之前就已存在；source/layout guard 只有对应 native proof 已存在
  才能退休，staticlib 清理只能发生在 direct-call/self-FFI closure 归零之后

**不要**并行编辑同一批共享类型族、资源注册表或 probe schema。

---

## 12. 因果映射与证伪条件

这些是**待检验的假设**，不是已测结论，也不宣称是唯一根因。每一行的"目标"都要能被
对应那一列的观测推翻。

| 编号 | 结构变化                                 | 要检验的目标（不是承诺）                                                                | 什么观测能推翻它                                                                                                                                                    |
| ---- | ---------------------------------------- | --------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| R1   | 就绪重试留在 I/O 任务内                  | 仅因 `WouldBlock` 发生的 core 轮转归零；EAGAIN 次数仍是成本观测项，不要求归零           | 无进展就绪仍触发 core 轮转，或同等有效工作下管理成本没有减少                                                                                                        |
| R2   | 显式表达待写数据、容量、可写性、消费进度 | 反馈环可审计：消费进度、回收、pause/resume 与顺序都能逐项对上，并且能分清有用工作与空转 | 消费量/回收时点/pause 触发/交付顺序与切换前不一致。**注意**：各 window 的读取字节数本来就是可变形状（历史文档已明说），只看这个数字不同**不构成**反馈环被破坏的证据 |
| R3   | 去掉一层收集与派发                       | 每轮固定管理工作下降，**且**冷 FD 与 signal 都不出现饥饿。两条要同时成立                | 管理工作没降，或者冷路径/signal 被饿到                                                                                                                              |
| R4   | 注册与长期 FD owner 对齐                 | 注册次数与 **FD 生命周期**成正比，而不是与消息数成正比                                  | 注册次数仍随消息量增长。**不承诺**在已修复的代码之上还能再降总量                                                                                                    |
| R5   | 保留短读结束量子与先交付后重试           | 同一负载下，交付前的**重读/等待次数**不增加                                             | 同一负载成对比较时，交付前的重读或 poll 等待增加。**单独看到 `wait_for_completion` 出现在栈上并不能证明有问题**，必须是成对的同负载对比                             |
| R6   | 合适粒度接口与可复用有界 buffer          | **每有效字节**的分配次数与拷贝次数下降                                                  | 每有效字节的分配/拷贝没降。不用"CPU 持平但 RSS 上升"去反推原因，那个组合可以有多种解释                                                                              |
| R7   | 直接字节 API 取代逐字节句柄解析          | 注册表查找次数下降，同类输入的处理时间下降                                              | 查找次数或处理时间没降。原生路径**没有** callback，所以不存在"callback 时间"这个指标                                                                                |
| R8   | 保持已知对齐，不做普遍 padding           | 不重新踩 cache line cliff                                                               | cycles 上升而 instructions 近似不变时调查地址与缓存；须布局对照才能归因                                                                                             |
| M1   | 测量安全措施                             | 结论可归因                                                                              | 证据落盘进入计时、observer 改变方向、样本被挑选                                                                                                                     |

每个工作包都要写清自己对应哪些因果编号，以及什么观测能推翻假设。
**不写数字承诺，也不声称本文的任一项是某个现象的排他性根因。**

---

## 13. 验证

### 13.1 本轮不跑任何产品测试

这份文档只做规划。下列命令是**未来**执行时使用的入口，不是已经跑过的结果。

### 13.2 频率

- 每次原子编辑：只跑定向检查与相关源码守卫，不跑全量
- 每个阶段收尾（第 18 节的阶段门禁）：`just verify --full`，相对基线不新增失败才进入下一阶段
- 性能对比：只在基线与最终验收两个时点跑，阶段门禁不做性能判定

### 13.3 命令

已核实存在的入口：

- `cargo check --workspace --locked --all-targets --all-features`
- `cargo test --workspace --locked --lib runtime::`
- `cargo test --locked --test process_spawn --test process_bootstrap --test control_disconnect --test control_backpressure`
- `just verify`（四项选定上游用例的快速通道，不是完整集）
- `just verify --full`
- `cargo test --workspace --locked --release --all-targets`
- `cargo test --workspace --locked --all-targets --all-features`
- `cargo build --workspace --locked --release`

e2e 脚本逐条调用，形如 `bash tests/e2e/cli-smoke.sh --binary "$SNAPSHOT"`，另有
`run-pty.sh`、`control-disconnect.sh`、
`control-backpressure.sh`、`process-spawn.sh`、`bootstrap.sh` 五个同样用法。 上游回归：
`bash tests/upstream/run-regress.sh --source "$TMUX_SOURCE" --binary "$SNAPSHOT" --jobs 64 --all`。

资源探针单独构建：`RUSTFLAGS="--cfg soma_internal_resource_probe" cargo build --locked`，
冻结诊断二进制后跑 `bash tests/e2e/resource-probe.sh --binary "$RESOURCE_SNAPSHOT"`。

`$SNAPSHOT`、`$RESOURCE_SNAPSHOT`、`$TMUX_SOURCE` 是**占位符，不是可以直接跑的字面值**。
使用前必须先解析成**已冻结、已记哈希**的具体输入（见 WP0 的三项身份记录），并核对： 筛选出的用例数 >
0，且完成数 == 筛选数。数量对不上就是失败，不是"跳过"。

旧的源码守卫里有一部分是按 facade 的存在写的（例如检查某个导出仍在）。这类守卫
**必须先有等价的新映射**，然后才更新；不允许先松绑再补。

新增的原生测试落点（`tests/` 下的新文件）在本文里都是**提议的新路径**，不声称已存在。

**不要求**在无关的生成代码完成迁移之前对全树跑 `cargo fmt` 或 `clippy`。定向检查即可。

所有运行沿用 bwrap 隔离、受控 `TERM`/locale/shell/80x24、不可变哈希、固定上游清单、 自有
socket，sandbox 不可用时不回退宿主。全部命令带明确超时上界。

### 13.4 风险到工作包的测试矩阵（未来，不是现在）

| 风险 / 不变量                         | WP      | 可观察测试与失败判据                                                                                     |
| ------------------------------------- | ------- | -------------------------------------------------------------------------------------------------------- |
| canonical type 唯一、direct-call      | WP2/WP8 | source guard 拒绝重复公开/内部 ID、重复 owner type、领域 self-FFI、raw integer ownership                 |
| stale key 与 stale epoch              | WP2     | 槽复用后旧 key 被拒；旧 epoch progress/terminal/owned fd 只清理，不回写新对象                            |
| consume 前 fallible storage           | WP2     | message/bytes/permit 任一预留注入失败时源未被读取且额度全还；idle waiter 不占 permit                     |
| deadline reset/cancel/earliest        | WP2/WP8 | core-only timer reset allocator fault 下不分配；cancel/destroy 立即消失；最早项与同刻 bounded 顺序正确   |
| listener 与 SCM_RIGHTS owned transfer | WP4     | pending accept 上限为 1；部分 send 仅附 fd 一次；额外/截断/畸形/满队列路径按基线并无 fd 泄漏             |
| 双工 read/write/control 饥饿          | WP4/WP6 | 输出 mailbox 满时反向 read/control/cancel 继续；读 EOF 不越过数据，write drain 后才按约 SHUT_WR          |
| 满 mailbox 的 cancel/join             | WP3–WP7 | 数据饱和时 join/signal/lifecycle 仍 bounded 推进，pending continuation 成功或明确失败                    |
| TTY suspend/panic/restore             | WP5     | active panic 后 retained fd 完成清理；restore 顺序、early return、join-before-suspend 与 resume 新 epoch |
| TTY discard 与 fresh winsize          | WP5     | ACK 延迟且接近 block 阈值时无双计数/误丢；discard cutoff 前已写字节保留；CSR 使用恢复时真实 rows         |
| exec/spawn 与 job/file 生命周期       | WP6     | 3.5 全项、Immediate 无 AsyncFd、EOF/half-close/reap 全排列、typed handoff 无 dup fallback                |
| 非 cmdq respawn continuation          | WP7     | stop/drain/join 后恰好一次 respawn/reset；child exit、pipe drain、join 不同先后顺序结果一致              |
| 四个 progress domain 与 control 常量  | WP7     | source/encoded/consumed/physical 分账；512/8192/32 与 `%begin`/`%end` 行为逐项对照，不当作硬 cap         |
| shared-window 生命周期                | WP7/WP8 | 两 session 链接同一 window；unlink/kill/detach 后唯一 registry owner 与 pane 存活/销毁符合基线           |
| client startup 与 role shutdown       | WP3/WP9 | identify flush barrier 前不入循环；proc_exit flush/shutdown 与 `-CC` restore 顺序可观察                  |
| application layout 测试替代           | WP8/WP9 | `layout_consistency_tests.rs` 每条先映射 canonical identity/ownership/drop/behavior proof 再退休         |
| 资源计数与失败清理                    | WP4–WP9 | 静默/关闭前后 task、fd、permit、bytes、join、root 计数；注入 panic/cancel/OOM/leak 时负控变红            |

热/冷 FD、signal、timer 与 command/render 的公平服务贯穿 WP3–WP9；每个里程碑都要证明 bounded
dispatch 下冷路径可推进，不能只靠一次 `yield_now`。

旧的 EventHost/arm/lease 断言在删除**之前**，必须先映射到等价的行为或资源测试。 runtime
不重建、内部队列布局这类断言本身不是用户 ABI，可以替换。

资源探针**不因为 EventHost 消失就删掉**。schema 换成**原生实现里真实存在的东西**：
存活任务数、持有的 FD 数、已发/未用的 permit 数、待处理字节数、join 账本条目数。

探针要能回答三个时点的**真实事实**，不是"没有对象所以是零"：

- 静默之后（无 I/O 活动时，仍应有确定的资源集合）
- 关闭之前（该有的还在）
- 关闭之后（该释放的确实释放了，恰好一次）

每条都要配负控：故意泄漏一个任务、故意不归还一个 permit、故意漏掉一次注销，探针必须变红。
重复创建/销毁后须回到本次同身份的静默基线，不能只证明进程最终退出；关闭后各类资源按
所有权契约归零，仍合法存活的进程级状态单列，不用新旧架构的原始对象数直接相等作标准。

USDT 保持纯标量。删除 dispatch/wait 探针时，**显式写出 collector 契约版本号**，
并说明哪些现存观测器兼容、哪些不兼容；不为了让旧收集器变绿而发假兼容事件。

产物落位：新主题目录 `_ref/progress/tokio-native-architecture/` 与 `_ref/tmp/`； Cargo 用默认
`target/`；不改旧主题归档；不隐式 git 提交。

---

## 14. 性能口径

9 个配置：idle 1/8/32 pane-client；单 pane 与四 pane 各 16 MiB 等量吞吐； 慢 control 8 MiB；慢 pipe
1 MiB；pane/job/peer/timer 生命周期；输入 + resize + timer。

每配置 1 warmup + 5 measured。延迟每 record 20 次操作，在 5×20 上取平均与 nearest-rank
P95；吞吐取固定总字节 / 总时长。

12 个端点（5 组延迟的 avg/P95 共 10 项，加 2 项吞吐），**每个端点退化严格小于 5%**， 正好 5%
判失败。普通 release（opt-level 3），不带 probe 或诊断 cfg，默认调度， 不改亲和性或频率策略。性能与
profiling 分开跑，覆盖 client/server/pane 子进程。

**参照系是关键：** 固定 C 是行为权威。历史性能基线是一个冻结的迁移前 libevent 变体，
使用前必须核对它真实的二进制、profile 和清单是否还在、是否可比。当前 facade 也要冻结一份
用于增量比较，**但不能拿当前二进制当作 5% 预算的唯一参照**，那等于把旧的 FAIL 洗掉。

口径要说准：历史上 facade 相对迁移前基线的回退是**已证实的**；但**领域分组之后的当前
二进制，本轮并没有测过**。所以当前冻结件只能当**增量比较的起点**，不得被描述成
"已知更慢"或"已知同等"。它的绝对位置要等真跑过才有结论。
找不到可比的原始参照时，预算判定**阻塞**，既不算通过，也不允许为此重建后端 feature。

本次规划已只读核对历史参照仍存在：
`_ref/progress/tokio-migration/evidence/wp9-handoff-performance-20260916/legacy-tmux` 及历史快照的
SHA-256 均为 `4910d74ed858455c2ae51e21a6c863ad1e4759846e7d1d5cfe79592464e329e6`，与
[原配对 manifest](../_ref/progress/tokio-migration/evidence/performance-comparison-data/20260916-postcallback-budget-release/pair-manifest.json)
一致。这只证明参照文件身份；执行时仍须核对构建与环境可比性，不代表新的性能结果。

原始失败和噪声照实保留，不挑样本、不以噪声豁免、不重跑刷绿。

---

## 15. 与 Rust 惯用化计划的关系

[rust-idiom-migration.md](rust-idiom-migration.md) 仍是历史上批准的域迁移路线，但本计划对执行架构
闭包内的交叉项拥有实施 owner。旧任务不作为本计划的外部阻塞者，也不会因本计划某个 WP 通过而
自动标成全部完成；执行时在新主题记录里记“本计划已覆盖的交付物”，不回改旧计划复选框。

| 旧任务 | 在本计划中的 owner / 交付物                                                                |
| ------ | ------------------------------------------------------------------------------------------ |
| 9–10   | WP2/WP8：唯一共享类型、native container、直接 Rust 调用与 caller/self-FFI closure          |
| 17     | WP2d/WP6：process/job/file owner、spawn/exec conformance、half-close/reap/drop closure     |
| 20     | WP5：TTY owned fd、活动任务、restore、block/discard、timer 与完整 parent drop              |
| 22     | WP4：native Unix socket/listener、owned frame/SCM_RIGHTS、peer/client 生命周期             |
| 23     | WP7：control 编码/反馈/关闭、pane/pipe offset 与 continuation                              |
| 24     | WP2/WP3/WP8：runtime/context/deadline、单驱动、backend/LegacyTail 删除                     |
| 25–28  | WP4–WP8：client/session/window/pane/job/control 的 root、typed link、construction/use/drop |
| 29     | WP8/WP9：剩余 C allocation/layout/adapter、staticlib/export 清理与 native proof gate       |

同一概念只能由上表指定的 WP 建一次；旧任务若还有不属于执行闭包的内容，继续留在旧计划，不能拿来
延后这里必需的 owner、签名传播或销毁路径。反过来，本计划也不宣称完成旧任务的无关部分。

---

## 16. 退休的定义（完成判据）

完整替换成立，需要同时满足：

1. 生产路径没有 EventHost 调度、没有 EV_ 兼容调用
2. `HostCore.ready` 就绪队列已删除，`src/runtime/backend.rs` 的 `ACTIVE` 线程局部 owner 槽已被
   `RoleDriver` 的显式所有权取代（两者是不同的东西，分别判定）， 没有逐字节句柄路径
3. 任务里没有 callback 式 I/O 包装
4. 旧调用点清单全部归零，含 command/ui/format/input 里的纯 buffer 使用者
5. 没有无限期存在的桥；LegacyTail 已物理删除
6. 功能、资源、性能三类结果分别成立，不互相顶替
7. 应用内部没有 C ABI/layout/self-FFI、malloc-owned parent shell 或 C-core adapter；只允许 typed
   crate/std 内部实现细节，以及经审计的 Rust OS/child-trampoline 调用边界；不保留应用手写 FFI 豁免
8. 新诊断保持纯标量 USDT；删除 dispatch/wait 探针时显式更新并标注 collector 契约版本，
   **不**为了让旧收集器变绿而发假兼容事件
9. client/session/window/pane/job/control 各自只有 canonical Rust identity、native container、 明确
   root/drop；shared window 由集中 registry + typed link 保持，不复制业务对象
10. `src/layout_consistency_tests.rs` 的 application layout 断言已逐条由 identity/ownership/drop/
    behavior 测试替代，不把 C offset 冻结成永久契约；不再需要的 staticlib/export 已删除

---

## 17. 执行起点与真正的前置

本文只规划、不实现。进入实施排期后从 WP0 开始，终点是 WP9，**不是**某个更小的子集； 本文开头已确定的
native Rust 边界不再设置第二次批准门。

已经有默认答案、不再当作待决问题的：

- **WP1 的落点**：默认放新主题目录 `_ref/progress/tokio-native-architecture/script/`。
  真正通用的部分才考虑上移到 `scripts/perf/`。这是执行细节，不需要事先拍板
- **原始性能参照是否还在、是否可比**：这是 WP0/WP1 里**可以查出来的事实**，
  不是负责人的意见。查得到就用，查不到就按下一条处理
- **找不到可比参照的后果**：只阻塞**性能认证**这一项，不阻塞规划、不阻塞功能与资源门禁、
  也不构成重建后端 feature 的理由
- **慢 pipe 的全局内存策略**：本计划**不假设**要新增任何这类策略。现有行为原样保留。
  真要做，那是独立的产品提案
- **桥接期的回退幅度**：不设阈值（见 5.3）。桥接期的性能一律记作未接受，回退全部留档查因

3.5 的 exec API/实现选择已确定为父侧准备加单一 `nix::libc::execve` 边界，并由 WP2d fixture
持续约束；这不是永久手写 execvp FFI，也不授权扩大 OS 边界。

只有实际证据表明某迁移点无法同时保持固定 tmux 用户可见行为与 [DIFF.md](../DIFF.md) 时，才把
那一个具体取舍提交负责人决定。staticlib 外部消费者、应用 C ABI/layout 与 C-parent/raw-handle
兼容不是待决问题，也不构成阻塞或豁免。

---

## 18. 实施任务清单

本节把第 11 节的 WP0–WP9 展开成可执行任务。使用规则：

- 编号即默认执行顺序；依赖列出的是必须先完成的任务编号。只有显式标注可并行的任务才允许并行
- 每个任务是一个可独立提交的切片，完成后仓库可构建；单个任务只跑与改动相关的定向检查
- **阶段门禁**：一个阶段的任务全部完成后跑一次 `just verify --full`，相对任务 1 的基线不新增失败，
  才进入下一阶段。阶段内不重复跑全量
- **性能只在最后验收一次**（任务 38）。桥接期与各阶段一律不做性能判定，回退留档查因即可（见 5.3）
- 阶段门禁看不到的检查才在任务里单列"专项"；其余行为判据不在这里重复，按第 13 节的测试矩阵执行
- 准备性任务不改生产运行路径；把行为切到原生路径的任务单独成片
- 每个任务在 `_ref/progress/tokio-native-architecture/` 登记实际命令、结果与失败项

### 阶段 A：基线与工具（WP0–WP1）

本阶段不改生产代码，阶段门禁就是任务 1 跑出的基线本身。

**1. 冻结并实际跑通当前基线**

- 依赖：无
- 动作：按第 13 节的入口重建 debug/release 与 probe cfg 产物并冻结为只读参照；实际跑一遍
  `just verify --full` 与资源探针；分别记录源码身份、profile 与产物哈希；逐项判定并分类原始失败
- 专项：无法解释的失败必须标记为对应切片的阻塞项，不计入"已知红"

**2. 产出四份盘点清单**

- 依赖：1
- 动作：按对象记录 FD 与资源所有权（创建、注册、读写、关闭、传递）；列出全部 callback 调用点， 含
  command/ui/format/input 里的纯 buffer 使用者；按 9.3 给每条 timer 标类别与 owner；按对象记录 C
  分配/释放点、整型描述符字段、self-FFI 边界与 staticlib/导出清理顺序
- 专项：每条都要能指派到后续任务，不留"其余同理"；disarm 与 owner drop 分开记

**3. 建立旧测试到新证明的映射表与 LegacyTail 白名单**

- 依赖：2
- 动作：为每条计划退休的断言（含 `src/layout_consistency_tests.rs` 的 application layout 断言与
  facade 存在性守卫）登记等价新证明；为每个 legacy 注册项登记退休任务
- 专项：映射表无空项，不允许先删断言后补测试

**4. 适配性能与资源工具到新主题目录（可与阶段 B 并行）**

- 依赖：1
- 动作：把性能对比与资源验收脚本适配到 `_ref/progress/tokio-native-architecture/script/`，保留
  来源哈希，只改输出根、资源 schema 与身份字段
- 专项：负控在新适配器上能变红、正常场景变绿；原主题目录零改动。本任务只备好工具，不做性能判定

### 阶段 B：类型、协议与所有权前提（WP2a–WP2d）

**5. 建立 canonical 标识与状态类型**

- 依赖：3
- 动作：实现 2.3.1 的公开 ID newtype、带 generation 的 `ResourceId`、`IoEpoch`、状态 enum 与具名
  bitflags、四种 offset 类型；删除本任务范围内的重复定义
- 专项：source guard 能拒绝重复定义与三套 ID 互转

**6. 业务操作脱离 callback，跨域调用改直接 Rust 签名**

- 依赖：5
- 动作：把处理字节、执行命令、推进消费者进度提取为可直接调用的方法，旧 callback 改为调用它们；
  `job_run`、`proc_add_peer` 与 mux/input/control、非 cmdq 生命周期调用方改用领域类型、`CoreStep` 与
  typed continuation
- 专项：不新增 channel、线程局部状态或隐藏全局

**7. 冻结内部协议类型与上界常量**

- 依赖：5
- 动作：实现 `AcceptedConnection`、`PeerMessage`、`ReadChunk`、`WriteProgress`、terminal fence、
  `IoTaskExit`、`TransportProgress`、`IoContext`、`PendingContinuationId`；把交接字节上限、
  条数上限、在途上限与单次 I/O 量子定成具名常量

**8. 实现额度与破坏性读取协议**

- 依赖：7
- 动作：实现消息槽位 permit、交接字节额度与可失败字节存储的联合预留；满队列保留 owned 值并停读、
  stale epoch 丢弃、malformed owned drop
- 专项：三种预留各注入一次失败，确认源未被消费且额度全还

**9. 实现 core-only deadline facility**

- 依赖：5
- 动作：按 9.3 实现记录表：首次注册可失败预留、已存在记录原位重排、取消用尾项交换移除、单个可 重置
  sleep 对准最早项、同刻按登记顺序派发、空表不轮询
- 专项：分配失败注入下重排不分配

**10. 建立所有权骨架并产出 ownership closure 表**

- 依赖：7
- 动作：按第 4 节实现私有且不可克隆的 `TransportLease` 与 `FdLease`、`IoResources` root、`TaskId`
  元数据与 model registry typed link；为 client、session、window、pane、job、control 列出 parent
  分配点、字段访问者、调用方与 drop 闭包，逐条指派接管任务
- 专项：lease 未全部释放时唯一所有权回收失败并按不变量错误处理；malloc-owned shell 不计入完成

**11. 建立 exec 与 spawn conformance fixture（可与阶段 C 并行）**

- 依赖：10
- 动作：构造 3.5 要求的场景：父侧预构造 argv/env、调用方 PATH 与选定 envp PATH 不同、空或未设
  PATH、相对路径与 cwd 变化、权限拒绝与格式错误、描述符继承、信号 disposition、唯一 reaper， 以及
  DIFF 记录的准备失败
- 专项：fixture 能逐项判定 3.5 的五条要求，并能在预期缺陷下明确判红

**12. 完成 exec 接入选择门**

- 依赖：11
- 动作：用 fixture 评估候选 API，逐条核对父侧分配是否可失败、PATH 取值语义是否符合要求；输出
  采用的精确 API 与版本及其准备方式，或逐条拒绝理由与替代方案
- 专项：结论落盘。未通过即阻塞任务 26 与 WP6 生产切换，不以应用手写 FFI 顶替

### 阶段 C：单驱动点与任务监督（WP3a–WP3c）

**13. Runtime 移出 EventHost，建立单一驱动点**

- 依赖：10
- 动作：最终 bootstrap fork 之后由角色启动边界持有 runtime，外层只做一次阻塞运行；角色主函数持有
  `RoleDriver`，异步等待与同步派发分离；本任务不切任何资源
- 专项：全进程只有一个 runtime 与一个驱动点，无嵌套阻塞运行

**14. proc_loop 并入角色主循环，接入启动屏障与派发量子**

- 依赖：13
- 动作：`src/process/proc.rs` 的循环并入角色主循环，不保留内层事件循环；client 的 identify flush
  改为异步屏障；数据、signal、deadline、legacy、join 各有派发量子
- 专项：热的原生工作不饿死 LegacyTail，取消路径下排队中的旧激活不丢

**15. 信号派发转交 RoleDriver**

- 依赖：14
- 动作：沿用已安装的信号接收器，退休旧注册路径，把计数型信号派发交给 driver

**16. JoinSet 监督与角色退出边界**

- 依赖：14
- 动作：接入 `JoinSet` 与 `TaskId` 到资源身份的反查表，只在非空时参与选择，每轮有界收割，按 4.5 处理
  panic、cancel、stale exit 与 terminal fence；把 `proc_exit` 的 flush 与 shutdown、control client
  的终端恢复与退出握手、join 之后 drop root 与 runtime 并入唯一退出边界
- 专项：空 `JoinSet` 不产生空转；数据入口饱和时 join 仍推进；runtime drop 前所有任务已 join 或已
  记为终端失败

### 阶段 D：IPC 与 peer 传输（WP4）

**17. peer 与 listener 根切换为 native Unix socket**

- 依赖：16
- 动作：根改为 native stream 与 listener，发送与接收走同一 stream 的 try-io；一个双工任务同时
  推进读、写、control 与 cancel
- 专项：不再叠加额外 `AsyncFd`；输出容量等待不饿死反向读与 control

**18. imsg codec 产出 owned frame 并 owned 传递 SCM_RIGHTS**

- 依赖：17
- 动作：显式 codec 读写 header 字段并产出 `PeerMessage`，部分帧、maxsize、版本与 peer 凭据检查不变；
  接收侧只从 owned 迭代器取描述符并与该帧绑定，发送侧在首次成功发出任意字节后不再附带描述符
- 专项：线格式逐字节不变；部分发送、重试、接收失败各路径恰好一次归属，无描述符泄漏或重复关闭

**19. listener handoff 与退避**

- 依赖：18
- 动作：listener 交付 `AcceptedConnection`；handoff 阻塞时最多保留一个 pending stream 并停止
  accept；保留描述符耗尽退避与 accept 错误清理
- 专项：pending accept 上限为 1；阻塞期间 cancel、退避 timer 与 join 仍能推进

**20. 退休旧的写兴趣与注册查询**

- 依赖：18、19
- 动作：按 WP4 的行为要求重写 `proc_send` 的恢复条件；退休 `proc_update_event`、pending 查询与
  兼容层的写兴趣状态
- 专项：非空出站队列要么有进展、要么浮出终端失败；不每帧重新注册

### 阶段 E：TTY（WP5）

**21. TTY 活动任务与 parent closure**

- 依赖：17
- 动作：把 client 与 TTY parent 的分配、字段访问、读写、owned 描述符与 drop 一并闭合；活动期
  只保留一个注册
- 专项：join 之后注册释放；不留 malloc-owned shell 充当 owner

**22. 实现 TtyRestore**

- 依赖：21
- 动作：按 10.6 在同一 `JoinSet` 内 spawn 受跟踪的恢复任务，只持 owned 恢复计划与 lease；顺序为
  窗口尺寸查询、termios 恢复、同序控制字节、最后设回阻塞；依赖行数的能力等尺寸查询成功后再编码
- 专项：保留两个提前返回分支；恢复任务在上报挂起或完成关闭前 join；活动任务 panic 后仍能完成恢复

**23. 实现 TransportProgress 与丢弃口径**

- 依赖：21
- 动作：按 10.6 记录已提交、已物理写出与已逻辑丢弃字节；系统调用返回后先记写出再让出或发确认；
  丢弃时冻结 cutoff 并同步登记新增丢弃量
- 专项：确认延迟且接近阈值时不双计数、不丢已写字节

**24. 按键与 escape timer 迁入 core deadline facility**

- 依赖：9、21
- 动作：解析相关 timer 改为 driver 持有的 typed deadline，保留原重新计时起点与同刻顺序
- 专项：I/O 任务不改业务解析状态

### 阶段 F：进程、job 与文件（WP6）

**25. process、job、file 的 parent closure 与端点任务化（满足第 11 节条件时可与阶段 E 并行）**

- 依赖：17
- 动作：闭合这些对象的分配、字段访问、调用签名、owned 描述符与 drop，`job_run` 等直接接受领域类型
  并经 `IoContext` 发布资源；按真实对象分类 socketpair、pollable pipe 与 Immediate 描述符，双向
  端点单任务维护读 EOF、写 drain 与写端关闭，领域 owner 单独接收子进程退出
- 专项：该域不再有 self-FFI 与 malloc-owned parent；Immediate 描述符没有 `AsyncFd`

**26. 落地 exec 接入实施**

- 依赖：12、25
- 动作：按选择门结论实现 `SpawnSpec` 到 `PreparedSpawn` 的父侧准备与 child 调用；child 路径保持
  不分配、不进 runtime、不跑 Drop、不写日志、不触发 probe
- 专项：任务 11 的 fixture 全项通过；DIFF 记录的准备失败行为不变；未新增同步错误管道

**27. job_transfer 改为 typed handoff**

- 依赖：25
- 动作：移交只在旧任务 join 之后回收唯一所有权
- 专项：回收失败按不变量错误处理，无描述符复制降级

### 阶段 G：pane 反馈环（WP7）

**28. 在旧驱动下构建 pane 读扇出与 offset 回收**

- 依赖：23、25
- 动作：实现单读者扇出到显示、pipe 与 control，最小消费者 offset 决定回收，读许可由回收结论驱动；
  先在旧驱动下验证
- 专项：四个 progress domain 分账正确

**29. 在旧驱动下构建 pane 写与 control 编码调度**

- 依赖：28
- 动作：按键输入与回复写回改用新接口；control 编码由待发数据与写端进展驱动，取代空写回调触发
- 专项：编码单元与批量阈值的含义不变，不当作硬上限

**30. 闭合 model root 与共享 window registry**

- 依赖：10、28
- 动作：window 只在集中 registry 存一份，session 持 typed link；闭合 pane、window、session 的
  构造、访问与销毁
- 专项：unlink 一个 session 不 drop 仍被共享的 window

**31. pane、pipe 与 control 生产闭环整体切换**

- 依赖：29、30
- 动作：一次性把读、写、control 编码与配套关闭、respawn、EOF 路径切到原生驱动；非 cmdq 调用方
  统一返回 typed continuation；pending operation 按原队列顺序串行处理冲突命令
- 专项：字节、顺序与分帧逐项相等；慢消费者与 control 背压符合契约；respawn continuation 恰好
  执行一次

### 阶段 H：桥接层清理（WP8）

**32. timer 清单归零**

- 依赖：24、31
- 动作：按任务 2 的 timer 清单逐条迁移；纯 I/O-local 保留在任务内，core-only 进入 driver 的 deadline
  facility
- 专项：清单归零，disarm 与 owner drop 分别落位

**33. 纯 buffer 使用者改直接字节 API**

- 依赖：31
- 动作：按任务 2 的调用点清单，把 command、ui、format、input、app 里的纯字节使用者改走直接字节 API
- 专项：注册表热路径消失

**34. 剩余 C allocation 与 caller adapter 闭合**

- 依赖：33
- 动作：迁移剩余的格式化与变参字节桥、owned line 类型、caller adapter 与 parent C allocation；
  同一对象的构造、使用与销毁一次迁完
- 专项：任务 2 的账本归零；未新增长期存在的 FFI 适配层

**35. 删除兼容层**

- 依赖：32、34
- 动作：删除 EventHost 调度、就绪队列、线程局部 owner 槽、LegacyTail 与不再需要的导出与 C-layout
  shell；同步更新来源映射、许可通知与测试路径
- 专项：生产路径没有兼容事件调用、就绪队列、线程局部 owner 访问或逐字节句柄解析

### 阶段 I：最终验收（WP9）

本阶段就是最终验收，不再另设阶段门禁。功能、资源、性能三类结果各自成立，不互相顶替。

**36. 功能门**

- 依赖：35
- 动作：按第 13 节执行功能类检查，覆盖固定 tmux 可见行为、DIFF、typed 协议与生命周期、共享
  window、TTY、process、control、启动与退出
- 专项：原始失败照实保留并分类

**37. 资源门**

- 依赖：35
- 动作：按新 schema 运行资源探针，覆盖静默、关闭前与关闭后三个时点，以及注入 panic、cancel、
  分配失败与泄漏的负控
- 专项：计数符合 owner 账本；每条负控都能变红

**38. 性能门（全程唯一一轮）**

- 依赖：4、35
- 动作：按第 14 节的配置矩阵、端点集合与原始参照执行；参照不可比时按第 17 节处理
- 专项：每个端点退化严格小于预算；不以功能通过覆盖性能失败

**39. guard 映射退休与 staticlib、导出清理**

- 依赖：36、37
- 动作：按任务 3 的映射表逐条退休 layout、ABI 与 facade 守卫；删除不再需要的 staticlib 产物与
  导出符号
- 专项：没有"未映射即退休"的条目

**40. 文档与账本结清**

- 依赖：38、39
- 动作：更新 README、开发指南、测试入口、来源映射、源码注释与 probe 契约；结清 ownership closure
  表与旧测试映射表；不改写历史快照
- 专项：第 16 节十条判据逐条成立，且各有证据链接

### 提交与回退

每个任务单独提交，提交信息写明任务编号与实际跑过的检查；准备性任务与生产切换不混在同一提交里。
任务失败时回退该任务的提交，不把半切换状态留在主干。
