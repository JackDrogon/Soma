# 统一资源层与回合调度设计（第三版，已批准）

本稿整合 2026-11-02 的全部讨论，以及用户在 Liais LIA-599 上做出的四项决定；实施见 Epic SOMA-E4（LIA-600 至 LIA-607）：

| 决策 | 用户的选择 |
|---|---|
| 资源层 1/4：job、文件流、TTY 也在回合内融合服务 | A 默认全部融合 |
| 资源层 2/4：imsg 解码放在协议 crate | A 协议 crate 解码 |
| 资源层 3/4：传输与编解码用标准 trait | **B 采用 `AsyncRead`/`AsyncWrite` 与 `Decoder`/`Encoder`**。备注：「现在已经用了Tokio，现在用我觉得多一些会更好。之后可能我们也会支持tls/ws/sse或者http这些」 |
| 资源层 4/4：核心反应统一成按阶段调度的完成式任务 | A 统一成任务 |

- 现状普查（每条带 file:line）：`_ref/progress/resource-layer/evidence/census.md`
- 外部参考（带原始链接）：`_ref/progress/resource-layer/evidence/references.md`
- 文中代码都是示意，精确签名在迁移的第一步「地基」里确定。
- 现状怎样一步步变成第三版、每处为什么这样改，见第 8 节；全部取舍汇总在第 18 节。
- 约束、痛点、迁移步骤都用关键词称呼（例如「次序确定」「流程切碎」「地基」），定义分别在第 1 节和第 16 节。

## 0. 一页看懂

**一句话**：Soma 的核心是一个确定性的单写者反应系统。外部操作完成后，核心按固定的阶段，用 async 任务接着往下做；读写走 Tokio 的标准
接口；tmux 兼容面只是接在核心上的一个前端。

图 0-1：分层总览

```mermaid
flowchart TB
    FE["前端：tmux 前端，以后的 HTTP、WebSocket"]
    RE["反应：会话、会等待的命令、流程"]
    RULES["规则：同步，不做 IO"]
    OPS["操作：read、write、close、wait"]
    TABLE["资源表：日志、写队列、等待者"]
    PUMP["读写循环：读写任意流"]
    RT["soma-runtime：PTY、fd、socket 的流"]
    TOKIO["Tokio、tokio-util、bytes"]
    FE --> RE
    RE -->|两次 await 之间| RULES
    RE -->|await| OPS
    OPS --> TABLE
    TABLE --> PUMP
    PUMP --> RT
    RT --> TOKIO
```

各层的内容：前端是协议适配（tmux 的命令语言与 cmdq、control mode、imsg client 协议；以后的 HTTP/SSE、WebSocket）；反应是 async 任务，
由 soma-turn 按阶段调度；规则是 mux、pane-io 记账、emulator、format、control 编码这些同步代码；操作、资源表和读写循环在 soma-resource；
soma-runtime 提供 `PtyStream`、`FdStream`、`PeerSocket`、信号与 `role_main`。

八个概念，资源侧四个、调度侧四个：

| | 概念 | 一句话 |
|---|---|---|
| 资源侧 | 流 Stream | 任何 `AsyncRead + AsyncWrite`：Tokio 自带的类型，或 Soma 包在 fd 外面的小适配器 |
| | 读写循环 Pump | 每个流一个通用任务，替所有者执行读写：读进入口日志、把写队列写出去 |
| | 句柄 Handle / 引用 Ref | `Handle<K>` 是唯一所有者，丢弃即关闭；`Ref<K>` 可复制，资源关闭或换代后自动失效 |
| | 操作 Operation | 发起后 `.await` 等完成：`read`、`flushed`、`close`、`wait`、`accept`；`write` 只入队、立即返回 |
| 调度侧 | 任务 Task | 一段 async 代码；两个 `.await` 之间的同步代码是一个原子步骤 |
| | 阶段 Phase | 回合里固定顺序的一步；每个任务有一个「家阶段」，只在那里运行 |
| | 作用域 Scope | 任务的生命周期边界（server、client、pane、队列 item）；关闭即取消其下全部任务 |
| | 条件 Condition | 领域状态上的等待，例如「这个 pane 可以再读了」；状态变化时唤醒 |

读代码只需记住四条规则：

1. **两个 `.await` 之间是原子的**：这一步执行时没有别的任务插进来；每个 `.await` 之前核心状态都一致，所以在任何 `.await` 处取消都安全。
2. **缓冲归资源**：入口日志和写队列在资源表里，操作不借用调用方的缓冲，丢弃一个进行中的操作不会丢数据。
3. **一个资源只有一个 `Handle`**：所有者丢弃它即请求关闭；其他代码只持 `Ref`。
4. **任务只在家阶段运行**：不论被谁唤醒，都等回合走到它的家阶段才执行。

图 0-2：一次 pane 输出的完整经过（第 6 节有代码）

```mermaid
sequenceDiagram
    autonumber
    participant K as Tokio
    participant P as PTY 读写循环
    participant T as 资源表
    participant O as pane 会话
    participant M as client 维护
    K->>P: 可读，唤醒
    Note over P,O: endpoint 阶段
    P->>T: 读 16 KiB 进日志
    P->>O: read 完成
    O->>O: pane_output，关读闸
    Note over M: client 维护阶段
    M->>T: 裁掉已读前缀
    M->>O: 开读闸，唤醒
    Note over P,O: 下一回合 endpoint 阶段
    O->>T: 发起 read
    T->>P: 唤醒读写循环，接着读
```

`pane_output` 是同步规则：pipe 转发、control 输出、parser 解析，次序与现在相同。

下面三张用例图说明 Soma server 为谁做什么。方框是参与者，圆角框是用例，用例都在 Soma server 之内；虚线是以后的。

图 0-3：用例图（一）：人

```mermaid
flowchart TB
    USER["终端用户"]
    CC["control 客户端"]
    ATTACH(["attach / detach"])
    KEYS(["输入按键"])
    CMD(["执行命令"])
    VIEW(["看到 pane 输出"])
    NOTIFY(["收 %output 与通知"])
    USER --- ATTACH
    USER --- KEYS
    USER --- CMD
    USER --- VIEW
    CC --- CMD
    CC --- NOTIFY
```

图 0-4：用例图（二）：程序与系统

```mermaid
flowchart TB
    PROG["pane 里的程序"]
    OS["操作系统"]
    WEB["以后的 Web 客户端"]
    READPTY(["输出被读走"])
    REAP(["子进程被回收"])
    SUB(["订阅事件"])
    PROG --- READPTY
    OS --- REAP
    WEB -.- SUB
```

图 0-5：用例图（三）：用例之间的包含（«include»）与扩展（«extend»）

```mermaid
flowchart LR
    CMD(["执行命令"])
    PARSE(["解析命令"])
    RUNSH(["run-shell"])
    PIPE(["pipe-pane"])
    LIFE(["kill / respawn"])
    JOB(["等 job 结束"])
    REAP(["回收子进程"])
    CMD -.->|«include»| PARSE
    RUNSH -.->|«extend»| CMD
    PIPE -.->|«extend»| CMD
    LIFE -.->|«extend»| CMD
    RUNSH -.->|«include»| JOB
    JOB -.->|«include»| REAP
```

**图的索引**（按 UML 图的种类）：

| 种类 | 图 |
|---|---|
| 用例图 | 0-3、0-4、0-5、4-7 |
| 类图 | 4-4、4-5、4-10、5-11、8-3、8-4 |
| 状态图 | 4-2、5-2、5-10、6-3、6-7、6-8、8-6、8-8 |
| 活动图 | 4-6、5-4、6-4、6-5、8-9 |
| 顺序图 | 0-2、4-8、5-5、5-8、5-9、6-1、6-2、6-9、7-1、7-2、7-3 |
| 定时图 | 5-6、6-6、8-7 |
| 流程图与结构图 | 0-1、1-1、1-2、2-1、3-1、4-1、4-3、4-9、5-1、5-3、5-7、8-1、8-2、8-5、10-1、11-1、11-2、16-1 |

图按 mdv 能正确渲染的写法画：mermaid 没有用例图和活动图，用 flowchart 按 UML 记法画（圆角框是用例；圆圈是开始，双圈是结束，
菱形是判断，「分叉」「汇合」表示并行）；mdv 不支持 gantt，定时图用表格画，横向是时间，每行一条生命线；不用子图，分组写在标签或图下的
文字里。

## 1. 问题

### 1.1 tmux 是什么，必须满足什么

tmux 是一个进程：管理一批外部对象，按确定的次序对它们的进展做出反应，并维护 session、window、pane、client 模型。由此得出六条硬约束，后文用加粗的名字引用：

| 约束 | 含义 | 来源 |
|---|---|---|
| **次序确定** | 用户可见的次序由「事件到达的次序 + 回合里固定的阶段」决定（`%begin`/`%end`、`%output`、通知） | tmux 语义 |
| **无损背压** | pane 输出无损；背压靠停读，写缓冲满了怎么办由所有者按策略决定 | tmux 语义 |
| **单一所有者** | 模型只有一个所有者、在一个线程上，不用锁 | 正确性与可推理性 |
| **不泄漏** | fd、子进程、pin 不泄漏，关闭有固定次序 | 资源安全 |
| **不卡住** | 任何等待都不卡住其他 client | 交互性 |
| **可测** | 不用真实 fd 也能测规则和流程 | 可维护性 |

### 1.2 长期方向

用户 2026-11-02 补充：之后会用多线程；会像 rmux 那样接入更多协议，行为不一定与 tmux 一致，会有更多扩展。

| 方向 | 要求 |
|---|---|
| **多线程** | 多线程以后，次序仍然确定，模型仍然单写者 |
| **多协议** | 资源层、调度层与协议无关；tmux 兼容面只是前端之一；TLS、WebSocket、SSE、HTTP 能直接用 Tokio 生态 |
| **只留接缝** | 现在只留接缝，不预先实现线程、协议或插件框架（根 `AGENTS.md` §1：不做投机设计） |

### 1.3 现状的痛点

图 1-1：现在的三种 IO 模型与 11 个唤醒源

```mermaid
flowchart TB
    FUSED["融合 endpoint"]
    PEER["融合 PeerLink"]
    TASK["任务 + channel"]
    SYNC["同步直写"]
    OTHER["信号、定时器等"]
    EQ["endpoint 队列"]
    PQ["peer 队列"]
    CH["join 与 5 个 channel"]
    NONE["不经过 driver"]
    DRV["driver 轮询 11 个源"]
    FUSED --> EQ
    PEER --> PQ
    TASK --> CH
    SYNC -.-> NONE
    EQ --> DRV
    PQ --> DRV
    CH --> DRV
    OTHER --> DRV
```

| IO 模型 | 服务的资源 |
|---|---|
| 融合 endpoint（`NativeEndpoint`） | pane PTY、pipe、control stdio |
| 融合，第二套实现（`PeerLink`） | client socket |
| 任务 + 专用 channel | listener、job、client 文件、TTY |
| 同步直写 | 不可 poll 的文件、ioctl、日志 |

11 个唤醒源：信号、最早的定时器、pending work、task join、data/accepted/tty/job/file 五个 channel、endpoint 与 peer 两个就绪队列。

图 1-2：今天要弄清 run-shell 何时完成，得跨 4 个 crate、6 个文件

```mermaid
flowchart TB
    A["handlers：exec 存状态、登记 owner"]
    B["app：信号阶段回收子进程"]
    D["app：job 阶段 dispatch_jobs"]
    C["job：job_check_died 标记已回收"]
    E["job：drive_job 判断都到齐"]
    F["handlers：jobs::complete 按 owner 分派"]
    G["handlers：run_shell::complete 打印"]
    H["queue：continue_item 清等待标志"]
    A -.->|登记的 owner| F
    B --> C
    C --> E
    D --> E
    E --> F
    F --> G
    G --> H
```

| 一步 | 文件 |
|---|---|
| exec：存 `RunShellState`，登记 `JobOwner::RunShell(key)`，返回 Wait | `soma-handlers/src/flow/run_shell/run_shell.rs` |
| 信号阶段：`server_child_signal` → `reap_child` | `soma-app/src/role/server.rs` |
| `job_check_died` 置 `child_reaped`；`drive_job` 判断 terminal 且 `child_reaped` | `soma-job/src/job_registry.rs` |
| `dispatch_jobs`：先派发 job 事件，再逐个 drive | `soma-app/src/driver.rs` |
| `complete`：查 `JobOwners`，得到 `RunShell(key)` | `soma-handlers/src/jobs.rs` |
| `run_shell::complete` 打印输出与退出码，`continue_item` 清等待标志 | `run_shell.rs`、`soma-queue/src/queue_store.rs` |

| 痛点 | 现状 | 证据 |
|---|---|---|
| **驱动不统一** | 三种 IO 模型、三份写缓冲、两套终止原因、11 个唤醒源 | `soma-app/src/driver.rs:144-176,617-705` |
| **领域碰传输** | 领域持有 `NativeEndpoint`、用 `Rc<RefCell>` 共享 endpoint、自己做 ioctl | `soma-pane-io/src/pane_io.rs`、`soma-control/src/transport/control_endpoint.rs:10-22` |
| **生命周期重复** | 两份关闭屏障，各类资源各有一套关闭 | mux 的 `PaneCloseSet`、`control_transport.rs:361-363` |
| **流程切碎** | 一条命令的流程散在多个 crate（图 1-2） | `soma-handlers/src/jobs.rs:65-103`、`soma-job/src/job_registry.rs:318-454` |
| **重入** | 回调执行到一半可能删掉别人的 owner | `driver.rs:853` 注释「Each leaf checks for owners removed by reentrant callbacks」 |
| **同步直写无规则** | 哪些 IO 可以在回合里同步做，没有规则 | 普查第 5 节 |

## 2. 设计原则

| 原则 | 回应 |
|---|---|
| 单写者核心，次序在事件进入核心时确定一次 | 次序确定、单一所有者、多线程 |
| 完成式（Proactor 风格），不写回调：发起、等待、继续写在同一个函数里 | 流程切碎、重入 |
| 读写走标准接口：`AsyncRead`/`AsyncWrite` 是变化点，编解码用 `Decoder`/`Encoder` | 多协议、用户决定「标准 trait」 |
| 资源层只到字节与描述符，协议在前端解码 | 多协议、用户决定「协议 crate 解码」 |
| 规则同步、反应异步：领域函数不 await，任务在两步之间调用它们 | 单一所有者、可读性 |
| 所有权即生命周期：RAII 加结构化并发 | 不泄漏、生命周期重复 |
| 融合：IO 在角色线程的回合里完成，不经 channel、不逐块拷贝 | 次序确定、用户决定「默认全部融合」 |

图 2-1：从约束与痛点推出机制（每个机制都能追溯到它要满足的东西）

```mermaid
flowchart LR
    ORDER["次序确定"] --> PHASES["固定阶段 + 家阶段"]
    OWNER["单一所有者"] --> SINGLE["单写者核心，任务只在角色线程运行"]
    LOSSLESS["无损背压"] --> PULL["有挂着的 read 才读，写队列策略在领域"]
    LEAK["不泄漏"] --> RAII["Handle 唯一所有 + 作用域 + RAII"]
    STALL["不卡住"] --> NOWAIT["操作异步完成，write 只入队"]
    TESTABLE["可测"] --> DOUBLES["标准 trait 的测试替身，规则是纯函数"]
    SPLIT["流程切碎"] --> ONEFN["一条命令一个 async fn"]
    REENTRY["重入"] --> ENQUEUE["唤醒只入队"]
    DRIVERS["驱动不统一"] --> ONEPUMP["一种读写循环、一张资源表"]
    PROTO["多协议"] --> STDIO["标准读写与编解码 trait，tmux 是前端之一"]
    THREADS["多线程"] --> INGRESS["次序在入口确定，Bytes 块、Send waker"]
```

## 3. 分层与 crate

图 3-1：crate 依赖（箭头从使用者指向被依赖者）

```mermaid
flowchart TB
    APP["soma-app：组装根、阶段表"]
    FRONT["tmux 前端 crate"]
    RUNTIME["soma-runtime：流、信号、等待"]
    DOMAIN["领域 crate"]
    RESOURCE["soma-resource：句柄、操作、表、读写循环"]
    TURN["soma-turn：任务、阶段、作用域"]
    TOKIO["tokio、tokio-util、bytes"]
    ATASK["async-task"]
    APP --> FRONT
    APP --> RUNTIME
    FRONT --> DOMAIN
    DOMAIN --> RESOURCE
    DOMAIN --> TURN
    RUNTIME --> RESOURCE
    RUNTIME --> TURN
    RESOURCE --> TOKIO
    TURN --> ATASK
```

| crate | 状态 | 内容 | 依赖 |
|---|---|---|---|
| `soma-resource` | 新 | 句柄与种类、资源表（入口日志、写队列、等待者）、操作、读写循环 | tokio 的 IO trait、tokio-util（`io`、`codec`）、bytes |
| `soma-turn` | 新 | 调度器、阶段、作用域、条件；`DeferredFrees` 从 runtime 移入（RAII 守卫要用） | std、`async-task` |
| `soma-runtime` | 改 | `PtyStream`、`FdStream`、`PeerSocket` 等适配器，信号唤醒，runtime 启动 | 上面两个、tokio |
| 领域 crate | 改依赖 | 不再依赖 `soma-runtime` | `soma-resource`、`soma-turn` |
| tmux 前端 crate | 不搬 | 文档上标为「tmux 前端」 | 同上 |
| `soma-app` | 改 | 组装根、`Io`、阶段表与 `role_main` | 全部 |

结构决定：`soma-resource` 讲「IO 是什么意思」，`soma-turn` 讲「什么时候做」，`soma-runtime` 讲「fd 怎么接到 Tokio 上」，三个概念各一个
crate。只有 `soma-runtime` 碰 fd；Tokio 仍用原版（根 `AGENTS.md` §1）。

## 4. 资源侧

### 4.1 句柄与引用

```rust
/// The single owner of a resource; dropping it requests a close.
pub struct Handle<K> { r: Ref<K> }

/// A copyable name for a resource; it goes stale once the resource closes or is replaced.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Ref<K> { id: ResourceId, epoch: IoEpoch, kind: PhantomData<fn() -> K> }

// Kinds name what the resource is to the OS, never who owns it.
pub enum Pty {}  pub enum Tty {}  pub enum Fd {}  pub enum Socket {}

// Capabilities decide which operations a kind accepts.
pub trait ByteStream {}                   // Pty, Tty, Fd, Socket: queued reads and writes through the I/O loop
pub trait WriteHalfClose: ByteStream {}   // Fd, Socket: shutdown of the write direction
```

图 4-1：谁拥有、谁引用

```mermaid
flowchart TB
    REC["pane 记录：PTY 的 Handle"]
    SEND["send-keys：PTY 的 Ref"]
    SESS["pane 会话：PTY 的 Ref"]
    ENTRY["资源表项：PtyStream、日志、写队列、等待者"]
    PUMPT["读写循环：每轮借用表项的流"]
    REC -->|拥有| ENTRY
    SEND -->|write| ENTRY
    SESS -->|read| ENTRY
    REC -->|拥有| PUMPT
    PUMPT -->|读写| ENTRY
```

对一条流的全部操作都挂在 `Port<K>` 上：它是「资源表 + 这条流的名字」，`Rc<Io>` 加 `Ref<K>`，可以克隆。任务手里拿的是
`Port`，领域记录里存的是 `Handle` 或 `Ref`：

```rust
/// One stream as its tasks and owner act on it; keeps the table alive, never the stream.
#[derive(Clone)]
pub struct Port<K> { io: Rc<Io>, r: Ref<K> }

impl Io      { pub fn port<K>(self: &Rc<Self>, r: Ref<K>) -> Port<K>; }   // name -> operations
impl<K> Handle<K> { pub fn port(&self) -> Option<Port<K>>; }               // owner -> operations, while the table lives
```

| 类型 | 谁持有 | 能做什么 |
|---|---|---|
| `Handle<K>` | 领域记录（pane、client 的 control 状态） | 唯一所有者：`close`、`detach`，丢弃即关闭 |
| `Ref<K>` | 需要记住「是哪条流」的地方 | 可复制的名字，不持有表，不会成环 |
| `Port<K>` | 读写循环与会话任务；同步调用方临时取一个 | `read`、`write`、`decode`、`drained`、`with_unread`……以及 `io_loop` |
| `Io` | 根与 `Port` 共享 | 只管表本身：`open`、`port`、`payload` |

例如 control 的输入会话只拿一个 `Port<Fd>`，不再同时传 `io` 和 `r`：

```rust
let line = input.read().await?;            // was: io.read(r).await?
while let Some(line) = input.decode(&mut lines)? { /* ... */ }
spawner.spawn_io_loop(tasks, "control-input-io", ENDPOINT, input.clone().io_loop());
```

- 种类按 OS 性质命名，资源层不出现领域词。pane 的 pipe 和 job 的流都是 `Handle<Fd>`，区别只在它们存在哪个记录里。
- 对过期的 `Ref` 做操作：读和等待返回 `Closed`，写被忽略。与现在 `ResourceEpoch` 的语义相同。
- `-CC` 的两个方向共用一个资源，就是同一个 `Handle`，不再需要 `Rc<RefCell<NativeEndpoint>>`。

#### 种类与能力

每种资源能做什么，由它的种类决定，写在 `Port<K>` 的方法上（签名见 4.4）：

| 种类 | OS 上是什么 | 在 Soma 里是谁 | 字节读写 | 带 fd 的读写 | 同步控制 |
|---|---|---|---|---|---|
| `Pty` | PTY 主端 | pane 的终端；以 PTY 启动的 job | 有 | — | 设窗口尺寸（含像素）、有无待读输入、前台进程组、会话首进程 |
| `Tty` | client 经 identify 传来的终端 | attached client 的 TTY | 有 | — | 读窗口尺寸、读与应用 termios、丢弃待写输出、阻塞模式、直写 |
| `Fd` | pipe、普通文件或设备 | pipe-pane、job 的 pipe、control 的 stdio、client 文件 | 有 | — | 写半关 |
| `Socket` | 已连接的 Unix socket | client 与 server 之间的 peer | 有 | 有（SCM_RIGHTS） | 写半关 |
| 监听（`Listener`） | 监听中的 Unix socket | server 的 socket | — | — | 只有 `accept` |
| 子进程（`ChildWait`） | pid | pane、job 背后的程序 | — | — | 只有 `wait` |

后两行不是流表的种类：监听不是字节流、只有一个使用者（4.2）；子进程在资源表里有自己的小表（第 16 节「子进程等待」）。

**为什么同步控制是按种类的方法，而不是把 fd 借给调用方。** 上游在这些地方同步做系统调用：resize 时 `TIOCSWINSZ`、attach 时
`tcsetattr`、销毁 pane 前 `FIONREAD`、job 写完后 `shutdown`。Soma 保留同步，但系统调用只发生在 runtime 的流适配器里，在它自己的
fd 上；资源层只规定「能做什么」。如果把 fd 借出去（早期的做法），系统调用就散到各个领域，领域要认识 termios、ioctl 这些 OS 细节，
测试也只能用真 fd；现在领域测试换一个实现了同样方法的内存流即可。

- **能力错配在编译期报错**：`Port<Fd>` 上没有 `set_terminal_size`，`Port<Pty>` 上没有 `apply_termios`，只有 `Port<Socket>` 能带 fd。
- **返回 `Option<io::Result<T>>`**：`None` 表示流已经关了（所有者丢了 `Handle`），调用方保持上游「fd 不在就跳过」的行为；
  `Some(Err)` 是系统调用本身失败，fatal 还是忽略由调用方按上游决定。
- **加一种控制**：`Stream` 上加一个默认返回 `Unsupported` 的方法，对应的适配器实现它，再在需要它的种类的 `Port` 上暴露。

例子：

```rust
// pane resize (upstream window_pane_send_resize): TIOCSWINSZ on the pane's own PTY
if let Some(Err(error)) = pty.set_terminal_size((columns, rows), cell_pixels) {
    fatal!(error, "ioctl failed");                     // upstream: fatal; a closed PTY (None) is skipped
}

// tty restore after its I/O loop has stopped (upstream tty_stop_tty): ordered, synchronous, give up on the first failure
let Some(Ok(size)) = tty.terminal_size() else { return };
if !matches!(tty.apply_termios(&saved), Some(Ok(()))) { return; }
tty.write_immediate(reset_sequence);
```

图 4-2：一个流资源的生命周期

```mermaid
stateDiagram-v2
    [*] --> Open: open
    Open --> Draining: Drain
    Draining --> Closing: 写完
    Open --> HalfClosed: ShutdownWrite
    HalfClosed --> Closing: EOF 或关闭
    Open --> Closing: Discard
    Open --> Failed: IO 错误
    Failed --> Closing: 关闭
    Closing --> Closed: 删除表项
    Closed --> [*]
```

| 迁移 | 含义 |
|---|---|
| `open` | 建表项（流放进表项）、启动读写循环 |
| `Drain` | `close(Drain)`：写完再关 |
| `ShutdownWrite` | `close(ShutdownWrite)`：写完后只关写方向，读到 EOF 或所有者关闭时再进入 Closing |
| `Discard` | `close(Discard)` 或丢弃 `Handle`：丢弃待写字节，当场删除表项 |
| IO 错误 | 不可恢复的错误，等所有者关闭 |
| 删除表项 | 表项里的流随之丢弃，fd 当场关闭，唤醒全部等待者；读写循环下次运行时发现表项已不在，自行结束 |

流放在表项里、而不是由读写循环任务独占，是为了让关闭与上游同时：上游 `window_pane_destroy` 同步关 fd，今天的关闭屏障也在同一回合
完成。如果流在读写循环任务里，`Discard` 要等读写循环任务下一次被调度才能丢弃流，关闭就晚了一个回合。同步的 ioctl（`TIOCSWINSZ`、
`FIONREAD`）也直接借用表项里的流。

### 4.2 流：标准接口

资源层只认标准接口：流是 `AsyncRead + AsyncWrite`，再加 4.1 那张表里的同步控制。runtime 为每类描述符提供一个适配器：

| 种类 | 适配器（runtime） | 说明 |
|---|---|---|
| `Pty` | `PtyStream` | PTY 主端在从端最后关闭时报 `EIO`，视为 EOF；实现 `Pty` 的同步控制 |
| `Tty` | `TtyStream` | attached client 的终端；阻塞模式由所有者决定（打开时不改），实现 `Tty` 的同步控制 |
| `Fd` | `FdStream` | pipe-pane、job 的 pipe、control 的 stdin/stdout；实现写半关 |
| `Socket` | `PeerSocket` | 自己做 `recvmsg`/`sendmsg`：每次读最多留一个随附 fd（与上游的控制缓冲相同，多余的关闭），写时 fd 只随它所在字节的第一次写出；fd 进出资源表项的 fd 队列 |
| `Fd`（不可 poll 的） | `BlockingFdStream` | 普通文件与 null/full/zero 设备（client 文件流、重定向到文件的 control stdin/stdout）。epoll 拒收这些描述符；它们总是就绪，读写在系统调用里同步完成，**会阻塞调用线程**。上游在 Linux 上关掉 epoll、用 `poll(2)`，同样在事件循环里同步写，写错误当场进写回调 |
| 监听 | 监听适配器，包成资源层的 `Listener` | `accept` 交出非阻塞、close-on-exec、**还没登记到 reactor** 的 fd，连接进流表时才登记一次。**不进流表**：它不是字节流，只有一个使用者。tmux 前端的 `ListenerSession` 在 peer 阶段循环 `accept`，把连接放进单槽移交，role 每回合 `take` 一个（与上游 `server_accept` 一次一个相同），取走后才接受下一个；EMFILE/ENFILE 退避 1 秒，其余错误交给 role `fatal`。丢弃 session 即取消任务、关闭 socket |

**怎样接到 Tokio：只登记一次。** 把 fd 交给 Tokio 的 reactor（`AsyncFd`）是一个 I/O 安全约定：登记期间 fd 必须一直有效、并由登记者
独占，Tokio 因此把它标成 `unsafe`。这个约定只与「fd 怎么接到 Tokio 上」有关，与 pane、tmux 协议都无关，所以它在 runtime 里只写一处，
上面每个可 poll 的适配器（流和监听）都经它登记，资源探针的存活见证也在这一处包上。上层既不写 `unsafe`，也不知道 reactor 的存在。

**fd 怎样变成资源：一个入口，一个扩展点。** 领域拿到 fd（新建的 PTY、identify 传来的终端、accept 来的连接）后只调资源表：

```rust
let pty: Handle<Pty> = io.open_descriptor(master, DescriptorClass::Pty)?;   // a stream entry in the table
let listener: Listener = io.open_listener(socket)?;                          // not a table entry
```

`DescriptorClass` 说明 fd 是什么（PTY 主端、pipe、终端、socket、按 fd 自己判断的文件），由角色建资源表时装进去的**打开器**
（`DescriptorOpener`，runtime 提供）选出适配器。所以领域与 tmux 前端只依赖资源层，不点名 `PtyStream` 之类的适配器，也不依赖 runtime；
测试的资源表不装打开器，只放内存流。以后新增一种资源（比如 TCP 监听），就是在打开器上加一个方法，资源表和调用方的其他代码不变。

图 4-3：接入新协议就是在标准接口上再套一层

```mermaid
flowchart TB
    PTY["PtyStream"]
    FD["FdStream"]
    SOCK["PeerSocket"]
    FILE["BlockingFdStream"]
    TCP["TcpStream"]
    TLS["tokio-rustls"]
    IF["AsyncRead + AsyncWrite"]
    PUMPX["读写循环"]
    WS["tokio-tungstenite"]
    HTTP["hyper"]
    PTY --> IF
    FD --> IF
    SOCK --> IF
    FILE --> IF
    TCP --> TLS
    TLS --> IF
    IF --> PUMPX
    IF --> WS
    IF --> HTTP
```

上面一排是现在的流，`TcpStream` 与 `tokio-rustls`（TLS）是以后的前端；资源层不用改。tmux 语义的流（入口日志、写队列、读闸）交给读写循环，
请求/响应式的新协议直接交给生态库自己的驱动：WebSocket 用 `tokio-tungstenite`，HTTP 与 SSE 用 `hyper`。

图 4-4：类图：句柄、种类与能力

```mermaid
classDiagram
    direction TB
    class Handle~K~ {
        -Ref r
        +close(io, mode) CloseOutcome
        +detach(io) OwnedFd
    }
    class Ref~K~ {
        -ResourceId id
        -IoEpoch epoch
    }
    class ByteStream {
        <<interface>>
        +read()
        +write()
    }
    class WriteHalfClose {
        <<interface>>
        +shutdown_write()
    }
    class Pty {
        +set_terminal_size()
        +has_pending_data()
        +foreground_process_group()
        +session_leader()
    }
    class Tty {
        +terminal_size()
        +termios()
        +apply_termios()
        +discard_output()
        +set_blocking_mode()
        +write_immediate()
    }
    class Fd
    class Socket {
        +next_frame()
        +write_with_fds()
    }
    class Accept {
        <<interface>>
        +poll_accept()
    }
    class Listener {
        +accept() OwnedFd
    }
    class DescriptorOpener {
        <<interface>>
        +open_stream(class, fd)
        +open_listener(fd)
    }
    Handle *-- Ref : 持有
    WriteHalfClose --|> ByteStream
    Pty ..|> ByteStream
    Tty ..|> ByteStream
    Fd ..|> WriteHalfClose
    Socket ..|> WriteHalfClose
    Listener *-- Accept : 持有
    DescriptorOpener ..> Accept : 建出
```

`Handle<K>` 与 `Ref<K>` 的 `K` 就是 `Pty`、`Tty`、`Fd`、`Socket` 四个种类；种类实现哪些能力接口、`Port<K>` 上有哪些方法，
决定了对它能调用哪些操作（4.1「种类与能力」）。监听不是种类：`Listener` 是一个独立的类型，持有 runtime 实现的 `Accept`，
由打开器建出。

### 4.3 读写循环：一个通用的读写任务

读写循环是资源层的任务，对任意实现了 `AsyncRead + AsyncWrite + Unpin` 的流都适用。流放在资源表项里（见图 4-2 下的说明），
读写循环每轮借用它，按表项里的意图做事，算法就是现在 `NativeEndpoint::service`（`soma-runtime/src/native_endpoint/native_endpoint.rs:1007-1108`）：
每轮先做一次写，再做一次读。

读写循环是 `Port::io_loop(self)`，代码就是一个显式循环：服务一轮，再等下一次唤醒。一轮交给表项自己的状态机
`Entry::service`：表项的状态和推进它的规则在同一个类型里。

```rust
/// One per stream, running in the stream's home phase; the task owns its port.
impl<K: ByteStream> Port<K> {
    pub async fn io_loop(self) {
        loop {
            // Step 1: one round; it registers stream readiness with this task's waker.
            if future::poll_fn(|cx| Poll::Ready(self.serve_round(cx))).await.is_break() {
                return;
            }
            // Step 2: sleep until new intent, stream readiness or the round's own leftover work wakes the task.
            self.wait_for_wake().await;
        }
    }
}

/// One round of the entry's intent; the I/O loop runs it once per wake.
impl Entry {
    fn service(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let stream = &mut self.stream;
        // Step 1: one write attempt out of the write queue; a short write keeps the rest.
        if self.wants_write() {
            match poll_write_buf(Pin::new(stream), cx, &mut self.outbox) {
                Ready(Ok(_)) => self.wake_flush_waiters_if_empty(),
                Ready(Err(e)) => return Ready(Err(e)),
                Pending => {}
            }
        }
        // Step 2: one read, only while an owner is waiting for one (upstream EV_READ).
        if self.wants_read() {
            self.log.reserve(READ_QUANTUM);
            match poll_read_buf(Pin::new(stream), cx, &mut self.log) {
                Ready(Ok(0)) => self.finish_read(Read::Eof),
                Ready(Ok(n)) => self.finish_read(Read::Data(n)),
                Ready(Err(e)) => return Ready(Err(e)),
                Pending => {}
            }
        }
        // Step 3: done once a requested close has drained.
        if self.close_ready() { Ready(Ok(())) } else { Pending }
    }
}
```

`serve_round` 借用一次表项、调一次 `service`，返回 `ControlFlow`：表项已删、流已释放或已失败就 `Break`；`service`
报完成或失败时分别调 `finish`、`fail` 后 `Break`；否则 `Continue`。`wait_for_wake` 把自己登记为表项的唤醒者，第一次 poll
必定挂起，所以每次 poll 恰好服务一轮，调度器「读写循环每回合至多一轮」的规则（§9）由此成立。

- `poll_read_buf` 与 `poll_write_buf` 是 tokio-util 的标准函数（<https://docs.rs/tokio-util/latest/tokio_util/io/fn.poll_read_buf.html>），日志和写队列都是
  `BytesMut`。
- 借用只在一次 poll 里，跨不过 `.await`。
- 每次读最多 `READ_QUANTUM` 16 KiB（`soma-runtime/src/io_terminal.rs:42`）。
- `Socket` 用带 fd 的变体：读后把收到的 fd 移进表项的 fd 队列；写时在挂了 fd 的位置用 `sendmsg` 一起发，fd 只随第一次成功发送附带。

图 4-5：类图：资源表、表项、读写循环与流（`Stream` 代表 `AsyncRead + AsyncWrite` 两个 trait）

```mermaid
classDiagram
    direction TB
    class Io {
        +open(stream) Handle
        +port(r) Port
        +payload()
    }
    class Port {
        -Rc~Io~ io
        -Ref r
        +read() Read
        +write(bytes)
        +drained(low)
        +decode(codec)
        +io_loop()
    }
    class Entry {
        -Stream stream
        -BytesMut log
        -BytesMut outbox
        -ReadState read
        -CloseMode close
        +service(cx) Poll
    }
    class Stream {
        <<interface>>
        +poll_read()
        +poll_write()
    }
    class PtyStream
    class FdStream
    class PeerSocket
    Io "1" *-- "*" Entry
    Port --> Io : 共享
    Port ..> Entry : 每次操作或 poll 借用
    Entry *-- Stream : 拥有
    PtyStream ..|> Stream
    FdStream ..|> Stream
    PeerSocket ..|> Stream
```

图 4-6：活动图：读写循环（每次唤醒、并且回合走到它的家阶段时服务一轮）

```mermaid
flowchart TB
    START((开始))
    GONE{"表项已删、流已释放或已失败？"}
    W{"写队列非空？"}
    PW["poll_write_buf 写一次"]
    R{"有人在等 read？"}
    PR["poll_read_buf 读 16 KiB"]
    DONE["完成操作，唤醒等待者"]
    C{"已请求关闭且写完？"}
    EXIT(((返回：释放流，必要时删除表项)))
    YIELD(["等待唤醒：就绪、新意图或本轮剩余的工作"])
    START --> GONE
    GONE -->|是| EXIT
    GONE -->|否| W
    W -->|是| PW
    W -->|否| R
    PW --> R
    R -->|是| PR
    R -->|否| DONE
    PR --> DONE
    DONE --> C
    C -->|是| EXIT
    C -->|否| YIELD
    YIELD --> GONE
```

部分写保留剩余字节；读到的字节追加进入口日志。

测试用 Tokio 的标准替身，不需要真实 fd：`tokio::io::duplex` 做双向内存流，`tokio-test` 的 `io::Builder` 按脚本给出读到的内容和期望写出的内容。

### 4.4 操作

```rust
impl<K: ByteStream> Port<K> {
    pub async fn read(&self) -> io::Result<Read>;                         // Data(n) | Eof
    pub fn withdraw_read(&self);                                          // disable EV_READ: drop the wish
    pub fn write(&self, bytes: &[u8]);                                    // enqueue, never waits
    pub async fn drained(&self, low: usize) -> io::Result<()>;            // queue <= low
    pub async fn flushed(&self) -> io::Result<()>;                        // drained(0)
    pub async fn written(&self) -> io::Result<usize>;                     // next write progress
    pub fn pending_write(&self) -> usize;
    pub fn with_unread<R>(&self, from: Offset, f: impl FnOnce(&[u8]) -> R) -> R;
    pub fn consume(&self, upto: Offset);
    pub fn decode<D: Decoder>(&self, codec: &mut D) -> Result<Option<D::Item>, D::Error>;
    pub async fn io_loop(self);
}
// Synchronous controls (4.1 "种类与能力"): the stream adapter runs the system call on its own fd.
// None means the stream is gone; Some(Err) is the system call's own failure.
impl Port<Pty> {
    pub fn set_terminal_size(&self, cells: (u32, u32), cell_pixels: (u32, u32)) -> Option<io::Result<()>>;  // TIOCSWINSZ
    pub fn has_pending_data(&self) -> Option<io::Result<bool>>;                                             // FIONREAD
    pub fn foreground_process_group(&self) -> Option<io::Result<u32>>;                                      // tcgetpgrp
    pub fn session_leader(&self) -> Option<io::Result<u32>>;                                                // tcgetsid
}
impl Port<Tty> {
    pub fn terminal_size(&self) -> Option<io::Result<Winsize>>;
    pub fn termios(&self) -> Option<io::Result<Termios>>;
    pub fn apply_termios(&self, settings: &Termios) -> Option<io::Result<()>>;
    pub fn discard_output(&self) -> Option<io::Result<()>>;                         // tcflush(TCOFLUSH)
    pub fn set_blocking_mode(&self, mode: BlockingMode) -> Option<io::Result<()>>;
    pub fn write_immediate(&self, bytes: &[u8]) -> Option<io::Result<usize>>;      // bypasses the write queue
}
impl<K: WriteHalfClose> Port<K> {                                                   // Fd, Socket
    pub fn shutdown_write(&self) -> Option<io::Result<()>>;
}
impl Port<Socket> {
    // The frame claims the fd received with the read that holds its claim point (an imsg header's end).
    pub fn next_frame<D: Decoder>(&self, codec: &mut D) -> Result<Option<D::Item>, D::Error>
    where D::Item: DescriptorFrame;
    pub fn write_with_fds(&self, bytes: &[u8], fds: Vec<(usize, OwnedFd)>);  // fd travels with bytes[offset]
}
pub trait DescriptorFrame {
    fn descriptor_claim(&self) -> Option<usize>;   // bytes from the frame start to its claim point
    fn attach(&mut self, fd: OwnedFd);
}
impl ChildWait { pub async fn wait(&self) -> i32; }                            // raw wait status
// Not a stream-table entry (4.2): yields a nonblocking, close-on-exec fd the reactor has not registered yet.
impl Listener { pub async fn accept(&self) -> io::Result<OwnedFd>; }
impl Io {
    pub fn open_descriptor<K: ByteStream>(self: &Rc<Self>, fd: OwnedFd, class: DescriptorClass) -> io::Result<Handle<K>>;
    pub fn open_listener(&self, fd: OwnedFd) -> io::Result<Listener>;
}
// The extension point (4.2): a role installs one opener; a new kind of resource is a new method here.
pub trait DescriptorOpener {
    fn open_stream(&self, class: DescriptorClass, fd: OwnedFd) -> io::Result<Box<dyn Stream>>;
    fn open_listener(&self, fd: OwnedFd) -> io::Result<Box<dyn Accept>>;
}
impl<K: ByteStream> Handle<K> {
    pub async fn close(self, mode: CloseMode) -> CloseOutcome;               // consumes the owner
    pub fn detach<S: Stream>(self) -> Option<S>;                             // take the stream back out of the table
}
```

| 操作 | 何时完成 | 取消（丢弃 future） |
|---|---|---|
| `read` | 读写循环完成一次读，数据已在入口日志。同一资源同时最多一个 `read`；**没有挂着的 `read` 读写循环就不读**，这就是上游 EV_READ 开关 | 安全：已读的数据在日志里，没读的还在内核里；读意图保留，到下一次 `read` 取走结果 |
| `withdraw_read` | 同步撤回挂着的读意图（上游关 `EV_READ`）：不再读，内核里的字节留给别的读者。永久停读的会话（control discard、bad peer）必须撤回，只丢弃 `read` future 不够 | — |
| `write` | 立即返回（入队）；读写循环在可写时写出 | — |
| `drained`、`flushed` | 写队列降到给定的低水位以下；`flushed` 是低水位为 0 的特例（上游 `bufferevent_setwatermark` 的写低水位） | 安全 |
| `detach` | 同步：从表项取回流，删除表项；以后对同一个 fd 再 `open` 得到新 epoch（client 挂起时的 TTY） | — |
| `close` | `Discard` 当场删除表项、关 fd、丢弃待写；`Drain` 写完再关；`ShutdownWrite` 只关写方向；表项删除、fd 关闭后完成 | 关闭照常进行（`close` 已拿走所有者） |
| `Pty` 的同步控制 | 同步：resize 设窗口尺寸、销毁前问有无待读输入、格式展开取进程名与 cwd 时查前台进程组和会话首进程 | — |
| `Tty` 的同步控制 | 同步：attach 时应用 termios 并丢弃待写输出、resize 时读尺寸、读写循环停下后的 TTY 恢复（读尺寸 → 还原 termios → 直写复位序列 → 恢复阻塞） | — |
| `shutdown_write` | 同步：写队列排空后关写方向（job 的 stdin、peer 的 half-close）；读方向照常到 EOF | — |
| `open_descriptor`、`open_listener` | 同步：打开器建出适配器并登记到 reactor（监听立即登记，流进表时登记）；失败时 fd 关闭、错误原样返回；资源表没装打开器时返回 `Unsupported` | — |
| `next_frame` | 同步：从入口日志解出一帧，并配上它的 fd。fd 按读次序排队、标记所属那次读的字节范围；帧的认领点（imsg 是帧头末尾）落在哪次读里，就取那次读带来的 fd；解码越过整次读而无人认领的 fd 关闭。这与上游 `ibuf_read_process` 把一次 `recvmsg` 的 fd 交给本批第一个带 `IMSGF_HASFD` 的帧头相同 | — |
| `write_with_fds` | 立即返回（入队）；fd 按绝对写出位置排队，一次写只到下一个 fd 之前，fd 随它所在字节的第一次成功写出后关闭 | — |
| `wait` | 子进程被回收 | 安全 |
| `accept` | 有新连接 | 安全 |

图 4-7：用例图：谁用哪些操作（方框是调用方，圆角框是资源层提供的操作）

```mermaid
flowchart TB
    SESS["前端会话"]
    SYNC["同步命令"]
    CMD["会等待的命令"]
    FLOW["生命周期流程"]
    READ(["read"])
    WRITE(["write"])
    ACCEPT(["accept"])
    WAIT(["wait"])
    DRAIN(["flushed"])
    CLOSE(["close"])
    SESS --- READ
    SESS --- WRITE
    SESS --- ACCEPT
    SYNC --- WRITE
    CMD --- WAIT
    FLOW --- DRAIN
    FLOW --- CLOSE
    FLOW --- WAIT
```

例如：pane、peer、control 会话 `read` 后用 `decode`/`next_frame` 取帧，listener 会话 `accept`；`send-keys` 这类同步命令只 `write`；
run-shell 等 job 时 `wait` 子进程；detach 恢复 TTY 时 `flushed` 再 `close`，client 挂起时用 `detach`；control 输出用 `drained` 等低水位。

图 4-8：`read` 的一次往返

```mermaid
sequenceDiagram
    participant O as 所有者任务
    participant T as 资源表项
    participant P as 读写循环
    participant K as Tokio
    O->>T: read：登记意图与 waker
    T->>P: 唤醒读写循环
    O-->>O: Pending，让出
    P->>K: poll_read_buf
    K-->>P: Pending，挂上 waker
    K->>P: 可读，唤醒读写循环
    P->>K: poll_read_buf
    K-->>P: 读到 n 字节进日志
    P->>T: 完成读，唤醒所有者
    T-->>O: Data(n)
```

- **数据先于 EOF**：`Eof` 一定在这个方向最后一个 `Data` 之后。
- **背压**：读侧靠「处理完、维护完才发起下一次 `read`」；写侧无界，领域按 `pending_write` 执行自己的策略（control 的 `%pause`、
  tty 的丢弃后重画），与 tmux 一致。
- **消费接口与缓冲类型无关**：消费者只用 `with_unread`、`consume` 和自己的偏移。同线程时零拷贝；以后跨线程可以把日志切成 `Bytes`
  共享块交出去（`BytesMut::split_to().freeze()`），调用方不变。

### 4.5 编解码在前端：tokio-util 的 `Decoder`

图 4-9：imsg 帧与 fd 的配对（每次读带来的 fd 记下那次读的字节范围）

```mermaid
flowchart TB
    SOCKET["PeerSocket：recvmsg，最多留一个 fd"]
    LOG["入口日志：BytesMut"]
    FDQ["fd 队列：fd 加它那次读的范围"]
    DEC["ImsgCodec 解出整帧"]
    PAIR["next_frame：帧头末尾落在哪次读，就取那次的 fd"]
    FRAME["PeerMessage：头、载荷、fd"]
    DISPATCH["driver 的 peer 阶段：同步派发"]
    SOCKET -->|字节| LOG
    SOCKET -->|SCM_RIGHTS| FDQ
    LOG --> DEC
    DEC --> PAIR
    FDQ --> PAIR
    PAIR --> FRAME
    FRAME --> DISPATCH
```

例：一次读 `[0,6)` 带来 fd X，内容是「无 fd 帧 a」和「带 fd 帧 b」；下一次读 `[6,7)` 带来 fd Y，只有帧 c 的头的 1 字节；
再一次读 `[7,9)` 没有 fd，补齐 c。b 的帧头末尾在 `[0,6)` 里，拿到 X；c 的帧头末尾在 `[7,9)` 里，那次读没有 fd，c 不拿到 fd，
Y 关闭。上游 `ibuf_read_process` 对 c 也是这样：解析 c 的帧头时，Y 所在的那批读已经处理完了。

```rust
/// tmux imsg framing over the retained input; the fd is paired by `Port<Socket>::next_frame`.
impl Decoder for ImsgCodec {
    type Item = PeerMessage;       // implements DescriptorFrame: claims at WIRE_HEADER_LEN when IMSGF_HASFD
    type Error = io::Error;        // InvalidData for a malformed length; upstream ends the peer
    fn decode(&mut self, src: &mut BytesMut) -> io::Result<Option<PeerMessage>>;
}
impl ImsgCodec {
    /// Appends one frame; the sender's stage records the fd at the frame's offset (imsg_compose).
    fn encode(header: FrameHeader, payload: &[u8], descriptor: bool, dst: &mut BytesMut);
}
```

图 4-10：类图：编解码

```mermaid
classDiagram
    direction TB
    class Decoder {
        <<interface>>
        +decode(src) Item
    }
    class DescriptorFrame {
        <<interface>>
        +descriptor_claim() usize
        +attach(fd)
    }
    class ImsgCodec {
        +decode(src) PeerMessage
        +encode(header, payload, dst)
    }
    class PeerMessage
    class AnyDelimiterCodec {
        +decode(src) Bytes
    }
    ImsgCodec ..|> Decoder
    PeerMessage ..|> DescriptorFrame
    ImsgCodec ..> PeerMessage : 产出
    AnyDelimiterCodec ..|> Decoder
```

`Port` 的 `decode` 与 `next_frame` 接受任意 `Decoder`，在入口日志上原地解码；`next_frame` 另要求帧实现 `DescriptorFrame`。
编码不经过 `Encoder` trait：一帧的字节与它的 fd 要一起进写队列，`Encoder` 只管字节。

- imsg 编解码在 `soma-tmux-transport`；先读进缓冲，再循环逐条取出派发，与上游 `proc.c:87-107` 的 `imsgbuf_read` 加 `imsgbuf_get` 形状一致。
- control mode 的命令行用 tokio-util 的 `AnyDelimiterCodec`（按 `\n` 切，产出 `Bytes`，不要求 UTF-8，`new_with_max_length` 限制
  行长，<https://docs.rs/tokio-util/latest/tokio_util/codec/struct.AnyDelimiterCodec.html>）。`LinesCodec` 要求 UTF-8，不能用。
- pane 输出是原始字节，没有编解码，多个消费者按各自偏移借用同一段日志。
- 以后的请求/响应式协议（HTTP、WebSocket）直接把流交给生态库自己的驱动（图 4-3 下排），不经过读写循环。

### 4.6 与 Proactor 的对应

接口是 Proactor（POSA2），实现在 Tokio 的 epoll 之上。Boost.Asio 在 Linux 上也是这样：「implements the Proactor design pattern in terms
of a Reactor, such as select, epoll or kqueue」（<https://www.boost.org/doc/libs/latest/doc/html/boost_asio/overview/core/async.html>）。

| Proactor 角色 | Soma |
|---|---|
| 异步操作 | `read`、`flushed`、`close`、`wait`、`accept` |
| 操作处理器 | 读写循环（以及回收子进程的信号阶段） |
| 完成事件队列 | 各阶段的任务队列 |
| 事件分离器 | `role_main` 里唯一的 Tokio 级 await |
| Proactor（分派完成） | 回合：按阶段运行被唤醒的任务 |
| 完成处理器 | 不是回调，而是 `.await` 之后的那段代码 |
| 发起者 | 任务里写 `port.read().await` 的那一行 |

Asio 列出 Proactor 的缺点之一是发起与完成分离、控制流倒置；async/await 把发起、等待、继续写在一个函数里，消除了这一点。

## 5. 调度侧

### 5.1 任务

图 5-1：一个任务由若干原子步骤组成

```mermaid
flowchart TB
    S1["步骤 1：同步代码"]
    S2["步骤 2：同步代码"]
    S3["步骤 3：同步代码"]
    FIN(["返回"])
    X["取消只发生在 await 处"]
    S1 -->|await 操作 A| S2
    S2 -->|await 操作 B| S3
    S3 --> FIN
    X -.-> S2
```

取消只会发生在 `.await` 处，那时核心状态是一致的。

图 5-2：状态图：一个任务的一生

```mermaid
stateDiagram-v2
    state "排队" as Queued
    state "运行" as Running
    state "等待" as Waiting
    state "完成" as Done
    state "已取消" as Cancelled
    [*] --> Queued
    Queued --> Running: 家阶段到了
    Running --> Waiting: await 未完成
    Waiting --> Queued: 被唤醒
    Running --> Done: 返回
    Waiting --> Cancelled: 作用域关闭
    Queued --> Cancelled: 作用域关闭
    Done --> [*]
    Cancelled --> [*]
```

spawn 之后先进「排队」。「排队」是在家阶段的队列里等回合走到那一阶段；「运行」是两个 `.await` 之间的一个原子步骤；取消只会落在「排队」或「等待」上，
不会打断「运行」。

- 基于 `async-task`（smol-rs，4.7.1，Apache-2.0 OR MIT）：`spawn_local(future, schedule) -> (Runnable, Task)`；`schedule` 把 `Runnable`
  放进家阶段的队列，丢弃 `Task` 即取消（<https://docs.rs/async-task/latest/async_task/fn.spawn_local.html>）。
- 任务捕获角色根（`CoreOwner` 现在就以 `Arc<CoreState>` 持有，`soma-app/src/core_owner.rs:11-37`），资源表 `Io` 也在根里；每一步重新
  借出借用包，调用同步的领域函数。
- `RefCell` 借用不能跨 `.await`：`with_*` 闭包天然做不到；直接 `.borrow()` 的情况由 clippy `await_holding_refcell_ref` 挡住，在
  `[workspace.lints]` 设为 deny。
- panic 即 bug：不捕获，角色退出（根 `AGENTS.md` §4 不用 `catch_unwind`）。
- 每个任务有名字，census 列出活着的任务、所属作用域、家阶段和正在等的操作。

### 5.2 阶段

```rust
async fn role_main(role: &mut Role) -> io::Result<()> {
    loop {
        role.wait_for_progress().await;            // the only Tokio-level await: some task became runnable, a signal, a deadline
        for phase in role.phases() {               // fixed order
            role.produce(phase);                   // sync work of this phase: reap children, pop due timers, maintenance
            role.scheduler().drain(phase);         // run this phase's runnable tasks, FIFO, within its quota
        }
    }
}
```

图 5-3：server 的回合（阶段沿用现在 `process_turn` 与 `server_loop` 的次序，迁移时逐项对照，不重排）

```mermaid
flowchart TB
    WAIT(["等待：唯一的 Tokio 级 await"])
    SIG["信号"]
    PEERS["peer"]
    FREES["延迟回收"]
    TTYS["tty"]
    JOBS["job"]
    ENDPOINTS["endpoint"]
    PANELIFE["pane 生命周期"]
    FILES["format 启动、client 文件"]
    CMDQ["命令队列"]
    TIMERS["定时器"]
    MAINT["client 维护"]
    CONTROL["control"]
    EXIT["退出判断"]
    WAIT --> SIG
    SIG --> PEERS
    PEERS --> FREES
    FREES --> TTYS
    TTYS --> JOBS
    JOBS --> ENDPOINTS
    ENDPOINTS --> PANELIFE
    PANELIFE --> FILES
    FILES --> CMDQ
    CMDQ --> TIMERS
    TIMERS --> MAINT
    MAINT --> CONTROL
    CONTROL --> EXIT
    EXIT --> WAIT
```

| 阶段 | 做什么 |
|---|---|
| 信号 | 计数派发；SIGCHLD 时回收子进程，完成 `wait` |
| peer | socket 的读写循环、peer 会话、listener |
| 延迟回收 | `DeferredFrees` |
| tty | attached TTY 的读写循环与会话 |
| job | job 流的读写循环、输出收集 |
| endpoint | pane PTY、pipe、control stdio 的读写循环与会话 |
| pane 生命周期 | 销毁、respawn 流程 |
| format 启动、client 文件 | 各自的任务 |
| 命令队列 | `cmdq_next`：队列直接 poll 命令的 future，第一次 poll 在 `%begin`/`%end` 块内；被唤醒的等待命令在队列走到它时继续（6.2） |
| 定时器 | 按「(到期时刻, 次序)」派发，唤醒等定时器的任务与命令，再排空命令队列 |
| client 维护 | 检查 pane 缓冲、打开读闸、重画 |
| control | 生命周期与派发 |
| 退出判断 | 角色是否该结束 |

图 5-4：活动图：一个回合怎样排空各阶段

```mermaid
flowchart TB
    START((回合开始))
    NEXT{"还有阶段？"}
    PRODUCE["做本阶段的同步工作"]
    SORT["收件箱按家阶段分拣"]
    HAS{"有任务且配额未用完？"}
    PUMPQ{"本回合服务过的读写循环？"}
    DEFER["留到下一回合"]
    RUN["运行到下一个 await"]
    EDGE["回合结束：写暂存区并入写队列"]
    STOP(((等下一次唤醒)))
    START --> NEXT
    NEXT -->|是| PRODUCE
    PRODUCE --> SORT
    SORT --> HAS
    HAS -->|是| PUMPQ
    PUMPQ -->|是| DEFER
    PUMPQ -->|否| RUN
    DEFER --> HAS
    RUN --> SORT
    HAS -->|否| NEXT
    NEXT -->|否| EDGE
    EDGE --> STOP
```

依据：`soma-app/src/driver.rs:1616-1649`（信号 → peer → IO 与 task join）与 `soma-app/src/role/server.rs:587-634`。

回合是两张常量表，逐项执行：每个角色共用的进程回合（对应上游 `event_loop`），和 server 回合（对应 `server_loop()`，次序即图 5-3）。
跨阶段的事实（回合开始时冻结的计数、能否退出）放在一个回合对象上，不在阶段之间用局部变量传。

**家阶段规则**（图 5-5、图 5-6）：

- 每个任务 spawn 时就定了家阶段：读写循环与它的流同阶段；pane 和 pipe 会话在 endpoint 阶段；peer 会话在 peer 阶段。
  命令不进调度器：它的家是命令队列，由队列在排空时按上游的次序 poll（6.2）。
- 不论被谁唤醒（Tokio 的就绪，或回合里同步代码触发的条件），任务都进家阶段的队列，回合走到那一阶段才运行。家阶段在本回合已经过去，
  就在下一回合；任何唤醒都会请求一个回合，driver 不会睡死。
- 读写循环每回合最多服务一次，这就是现在的「同一个 endpoint 一回合只服务一次」（`driver.rs:873-876`）；本回合已服务过的读写循环再被唤醒，
  留到下一回合。其他任务在本阶段被唤醒就按先进先出接着运行，所以「所有者发起 `read` → 读写循环读 → 所有者处理」能在同一阶段完成，
  与现在「服务一次就回调 owner」的吞吐相同。互相唤醒的任务由阶段配额兜底。
- 每阶段配额 64（`driver.rs:96-101`），没跑完的留到下一回合。

图 5-5：两种唤醒，同一条规则

```mermaid
sequenceDiagram
    participant K as Tokio
    participant Q as endpoint 队列
    participant P as PTY 读写循环
    participant O as pane 会话
    Note over K,O: 回合之间，driver 在等待
    K->>Q: 可读，读写循环入队
    Note over Q,O: endpoint 阶段
    Q->>P: 运行读写循环，读进日志
    P->>Q: 唤醒会话，排在后面
    Q->>O: 运行会话，关读闸
    Note over O: 维护阶段开读闸，会话入队
    Note over Q,O: 下一回合 endpoint 阶段
    Q->>O: 会话发起 read
    O->>Q: 唤醒读写循环
    Q->>P: 读写循环本回合未服务，读
    P->>Q: 唤醒会话
    Q->>O: 会话处理
```

第一种唤醒来自 Tokio 的就绪，第二种来自回合里的同步代码（client 维护打开读闸）；两者都只是把任务放进家阶段的队列。

图 5-6：定时图：一次 pane 输出跨两个回合（横向是时间，每行一条生命线，格子里是那段时间的状态；mdv 不支持 gantt，所以用表格画）

| 生命线 | 回合 N：endpoint | 回合 N：命令队列、定时器 | 回合 N：client 维护 | 回合 N+1：endpoint | 回合 N+1：client 维护 |
|---|---|---|---|---|---|
| PTY 的读写循环 | 读一次 | 空闲：没有挂着的 read | 空闲 | 读一次 | 空闲 |
| pane 会话 | 处理 → 等读闸 | 等读闸 | 被唤醒，进 endpoint 队列 | 发起 read → 处理 → 等读闸 | 被唤醒 |
| 读闸 | 开 → 关 | 关 | 关 → 开 | 开 → 关 | 关 → 开 |
| 入口日志 | 追加 n 字节 | 不变 | 裁掉已读前缀 | 追加 n 字节 | 裁掉已读前缀 |

- **不重入**：唤醒只入队，不会在当前任务里面执行另一个任务，「重入」这个痛点随之消失。
- **确定性**：给定同样的唤醒序列，执行序列唯一；可以记录、重放，也可以用 `tokio::io::duplex` 与假的定时器驱动整个核心做测试（FoundationDB
  Flow 的做法：<https://apple.github.io/foundationdb/flow.html>）。

### 5.3 作用域

图 5-7：作用域树

```mermaid
flowchart TB
    SERVER["server"]
    CA["client A"]
    PANE["pane %1"]
    PEERS["peer 与 listener"]
    ITEM["run-shell 任务"]
    CTRL["control 会话"]
    TTY["TTY 读写与会话"]
    PP["PTY 读写与会话"]
    PIPE["pipe 读写与转发"]
    SERVER --> CA
    SERVER --> PANE
    SERVER --> PEERS
    CA --> ITEM
    CA --> CTRL
    CA --> TTY
    PANE --> PP
    PANE --> PIPE
```

run-shell 任务挂在发起它的队列 item 下，item 属于 client A。

- 关闭作用域就丢弃其下全部任务。任务里的 `Handle` 和 pin 守卫在 `Drop` 时把释放请求推进 `DeferredFrees`，回合边界执行，析构里不重入核心。
- client 断开、kill-server、pane 销毁都只需关闭对应的作用域，不再在每个终态点手写 release。

图 5-8：client 断开时，正在等的 run-shell 怎么收尾

```mermaid
sequenceDiagram
    participant S as peer 会话
    participant C as client 作用域
    participant R as run-shell 任务
    participant G as 守卫
    participant F as DeferredFrees
    S->>S: 读到 EOF
    S->>C: 关闭作用域
    C->>R: 丢弃 future
    R->>G: 局部变量析构
    G->>F: 推入释放请求
    Note over F: 回合边界执行
```

run-shell 停在 `job.finished().await`；守卫是 client pin 与 job 的 `Handle`，析构时只把 pin 释放和 job 关闭请求推进 `DeferredFrees`，
回合边界再执行，不在析构里重入核心。

**实施时修正（2026-11-03，LIA-606，以固定 C 为准）**：上面两图把「client 断开」画成关闭作用域、丢弃 run-shell 任务，这与上游不符。
C 的 `server_client_lost`（`server-client.c:374-450`）清 prompt、让文件完成为 EINTR、清 wait-for，但不取消 run-shell 的定时器或
shell job；run-shell 在启动时保留 client 引用，到请求释放才归还（`cmd-run-shell.c:158-177,300-314`）。所以命令任务的作用域跟随
**队列 item 的存储生命周期**，不是连接作用域的子作用域：断连按原领域路径终止 prompt、文件与 wait-for，已执行的 run-shell、
if-shell 照常跑完；item 真正被移除、工作被取消或角色关闭时才关闭它的作用域。守卫与 `DeferredFrees` 的释放方式不变。

### 5.4 条件

```rust
/// A wait on domain state; sync code calls notify whenever that state may have changed.
pub struct Condition { .. }

impl Condition {
    pub fn notify(&self);
    pub async fn until(&self, mut pred: impl FnMut() -> bool);   // checks first, then waits: no lost wakeups
}
```

用在不属于 IO 的等待：pane 读闸、control client 追上进度。命令的等待（wait-for 通道、prompt 关闭、pane 退出）不用它：这些是
一次性的事件，领域交出一次性的接收端，命令 await 它（6.2 的等待源）。

图 5-9：pane 读闸（`server_client_check_pane_buffer`，`soma-server/src/server_actions.rs:300-330`）

```mermaid
sequenceDiagram
    participant O as pane 会话
    participant G as 读闸
    participant M as client 维护
    participant C as control client
    O->>G: until 可读：不行，挂起
    Note over C: 落后，reads_blocked
    M->>M: 裁前缀，读闸仍关
    C->>C: 追上了
    M->>G: 不再 blocked，notify
    G->>O: 唤醒，进 endpoint 队列
    O->>O: 下一回合发起 read
```

图 5-10：状态图：pane 会话与读闸

```mermaid
stateDiagram-v2
    state "有挂着的 read" as Reading
    state "处理 pane_output" as Processing
    state "等读闸" as Gated
    [*] --> Reading
    Reading --> Processing: 读到数据
    Processing --> Gated: 关读闸
    Gated --> Reading: 维护打开读闸
    Reading --> [*]: EOF
```

control client 落后时，维护阶段不打开读闸，会话一直停在「等读闸」，PTY 里的输出留在内核里，不丢。

### 5.5 任务的定时器

任务里的定时等待也走领域定时器表：`cx.timer(deadline, order).await` 在表里登记一项，定时器阶段按「(到期时刻, 次序)」派发到它时唤醒任务。
`deadline` 从回合时刻算起（`driver.rs` 的 `process_turn` 注释：「Timers armed during this turn are due relative to the instant the role woke;
domains never read the clock」）。领域现有的定时器表（`soma-timer`、`soma-app/src/role_timers.rs`、冻结 revision 截断）保留。

不用 `tokio::time::sleep_until` 有两个原因：Tokio 对已过期的 deadline 在第一次 poll 就完成，延迟为 0 的 run-shell 会在 `%begin`/`%end`
块内启动 job，而上游要等下一轮循环；同一时刻到期的多个 sleep 的唤醒次序也不由「(到期时刻, 次序)」决定，违背「次序确定」。

### 5.6 实现示意：调度器、条件与 `read`

下面三段是迁移第一步「地基」要写的核心，合起来不到两百行；精确签名以实现为准。

**调度器**：`async-task` 负责任务的分配、waker 与取消，Soma 只写「放进哪个队列」和「什么时候跑」。

```rust
/// Per-task facts the scheduler needs; async-task stores them beside the future.
struct TaskMeta { name: &'static str, home: Phase, is_io_loop: bool, last_run: AtomicU64 }

pub struct Scheduler {
    inbox: Arc<Mutex<VecDeque<Runnable<TaskMeta>>>>,   // filled by wakers, from Tokio or from sync code
    queues: [VecDeque<Runnable<TaskMeta>>; PHASES],    // one FIFO per phase
    next_turn: Vec<Runnable<TaskMeta>>,                // already ran in this phase this turn
}

impl Scheduler {
    /// An ordinary task: it runs whenever woken, within its phase's quota.
    pub fn spawn<F>(&self, scope: &Scope, name: &'static str, home: Phase, future: F)
    where F: Future<Output = ()> + 'static {
        self.spawn_task(scope, name, home, false, future);
    }

    /// A stream's read/write loop: like `spawn`, but it runs at most once per turn.
    pub fn spawn_io_loop<F>(&self, scope: &Scope, name: &'static str, home: Phase, future: F)
    where F: Future<Output = ()> + 'static {
        self.spawn_task(scope, name, home, true, future);
    }

    fn spawn_task<F>(&self, scope: &Scope, name: &'static str, home: Phase, is_io_loop: bool, future: F)
    where F: Future<Output = ()> + 'static {
        let inbox = Arc::clone(&self.inbox);
        let role = self.role_waker.clone();
        let (runnable, task) = async_task::Builder::new()
            .metadata(TaskMeta { name, home, is_io_loop, last_run: AtomicU64::new(0) })
            .spawn_local(move |_| future, move |runnable| {
                inbox.lock().expect("scheduler inbox").push_back(runnable);
                role.wake_by_ref();                            // any wake requests a turn
            });
        runnable.schedule();
        scope.adopt(name, task);                               // dropping the Task cancels the future
    }

    /// Runs this phase's runnable tasks FIFO within the quota; an I/O loop runs at most once per turn.
    pub fn drain(&mut self, phase: Phase, turn: u64, quota: usize) {
        self.sort_inbox();                                     // every runnable goes to its home queue
        let mut budget = quota;
        while budget > 0 {
            let Some(runnable) = self.queues[phase].pop_front() else { break };
            let meta = runnable.metadata();
            if meta.is_io_loop && meta.last_run.swap(turn, Relaxed) == turn {
                self.next_turn.push(runnable);                 // one service per resource per turn, as today
                continue;
            }
            runnable.run();                                    // polls up to its next .await
            self.sort_inbox();                                 // tasks it woke join their home queues
            budget -= 1;
        }
    }
}
```

**条件**：等待者存在调度器里，领域记录只存一个可复制的 `CondRef`，这样 `until` 跨 `.await` 时不会借着领域记录的 `RefCell`。

```rust
pub async fn until(cond: CondRef, mut pred: impl FnMut() -> bool) {
    poll_fn(|cx| {
        if pred() {                                            // level-triggered: check before waiting
            return Ready(());
        }
        conditions().register(cond, cx.waker());
        Pending
    })
    .await
}

pub fn notify(cond: CondRef) {
    conditions().wake_all(cond);                               // wakers push into home queues, nothing runs inline
}
```

**`read`**：所有者登记意图并唤醒读写循环，读写循环完成后把结果放回表项，再唤醒所有者。

```rust
impl<K: ByteStream> Port<K> {
    pub fn read(&self) -> impl Future<Output = io::Result<Read>> + use<K> {
        let port = self.clone();                               // the future owns its port, so it is 'static
        poll_fn(move |cx| port.with_entry_mut(|entry| {
            if let Some(result) = entry.take_read_result() {   // the I/O loop finished one read
                return Ready(result);
            }
            entry.want_read(cx.waker());                       // first poll also wakes the I/O loop
            Pending
        }).unwrap_or(Ready(Err(NotConnected.into()))))         // stale stream
    }
}
```

取消的语义从这段代码就能看出来：future 被丢弃时读意图还挂在表项上，读写循环可能再读一次，读到的字节进入日志，下一次 `read` 立刻返回它们，
不丢数据。

图 5-11：类图：调度侧

```mermaid
classDiagram
    direction TB
    class Scheduler {
        -VecDeque inbox
        -VecDeque queues
        -Vec next_turn
        +spawn(scope, name, home, future)
        +spawn_io_loop(scope, name, home, future)
        +drain(phase, turn, quota)
    }
    class Runnable
    class TaskMeta {
        -str name
        -Phase home
        -bool is_io_loop
        -u64 last_run
    }
    class Phase {
        <<enumeration>>
        Signal
        Peer
        Endpoint
        CommandQueue
        Timer
        Maintenance
    }
    class Scope {
        +adopt(name, task)
        +close()
    }
    class Task
    Scheduler "1" o-- "*" Runnable : 队列
    Runnable --> TaskMeta
    TaskMeta --> Phase : 家阶段
    Scope "1" *-- "*" Task
```

`Runnable` 与 `Task` 来自 `async-task`：`Runnable` 是「可以再 poll 一次」的凭据，排在队列里；`Task` 是任务的所有权，由作用域持有，
丢弃即取消。作用域还可以有子作用域（图 5-7）。`Condition`（5.4）的 `notify` 只通过 waker 把任务放回收件箱。`Phase` 只列出了一部分阶段。

## 6. 反应：三类任务

### 6.1 前端会话

```rust
/// Pane output: upstream's pane read callback plus server_client_check_pane_buffer.
async fn pane_session(cx: PaneCx) -> io::Result<()> {
    loop {
        match cx.io().read(cx.pty).await? {                       // endpoint phase
            Read::Eof => return Ok(()),
            Read::Data(_) => pane_output(cx.server(), cx.pane),     // pipe → control → parser; closes the gate
        }
        cx.read_gate().until(|| cx.gate_open()).await;            // client maintenance trims the log and reopens
    }
}

/// One client connection's reads (soma-tmux-transport `PeerSession`): upstream proc_event_cb (proc.c:87-107).
/// Frame dispatch needs the whole driver (peer table, process, job I/O), so the session only reads and reports;
/// the driver's peer phase decodes and dispatches in the same turn, then lets the session read again.
async fn run(self) {
    while let Some(read) = self.read_unless_bad().await {
        if !matches!(read, Ok(Read::Data(_))) {
            return self.ready.push(self.id, PeerEvent::Ended);    // EOF or failure: a NULL dispatch
        }
        self.ready.push(self.id, PeerEvent::Readable);
        self.gate.until_dispatched().await;                       // upstream re-arms EV_READ after dispatch
    }
    self.socket.withdraw_read();                                  // PEER_BAD: read nothing more
    let _ = self.socket.flushed().await;                          // end once queued frames are written
    self.ready.push(self.id, PeerEvent::Ended);
}

/// The driver's peer phase: socket I/O loops and sessions run, then each report is serviced synchronously.
fn dispatch_peer_turn(&mut self) {
    self.drain_phase(PEER);
    for (id, event) in self.peers.pop_ready().take(PEER_DISPATCH_QUANTUM) {
        service_peer(id, event, self);   // every complete frame, then a bad peer with nothing queued ends now
    }
}
```

图 6-1：peer 的一次服务（读 → 逐帧派发 → 写；本次派发新排的帧下一回合发）

```mermaid
sequenceDiagram
    participant P as socket 读写循环
    participant S as peer 会话
    participant D as driver peer 阶段
    participant X as 发送暂存区
    Note over P: peer 阶段：先写出已并入的帧
    P->>S: read 完成
    S->>D: 上报 Readable
    loop 每一帧
        D->>D: next_frame 加同步派发
        D->>X: 回包 encode 进暂存区
    end
    D->>S: dispatched：再读
    Note over X: 回合边界 drain_outbox：并入写队列，唤醒读写循环
    Note over P: 下一回合 peer 阶段：写出回包与维护阶段排的 MSG_EXIT
```

派发是同步的；`PeerSender` 把回包 encode 进本 peer 的暂存区，回合边界的 `drain_outbox` 再并入 socket 的写队列。派发让 peer
变坏且暂存区与写队列都空时，在同一次服务里结束它（上游 `proc_event_cb` 末尾的 `PEER_BAD && queuelen == 0`）；有待写帧时，
由会话在写完后上报 `Ended`。

control 会话（用 `AnyDelimiterCodec` 按行取命令交给 cmdq）、pipe 转发、attached TTY 的输入都是同样的形状：一个循环，读、调用同步规则、再读。

### 6.2 命令：一条命令一个 future，命令队列就是它的调度器

上游的命令队列本身就是命令的调度器。`cmdq_next`（`cmd-queue.c:704-784`）按顺序执行队首：`cmdq_fire_command`（`cmd-queue.c:570-657`）写
`%begin`、调用 `exec`、写 `%end` 或 `%error`；`exec` 返回 `CMD_RETURN_WAIT` 时也写 `%end`，再给 item 打上 `CMDQ_WAITING`，队列停在它上面。
等待的事情发生时，回调调用 `cmdq_continue`（`cmd-queue.c:420-423`），它只清掉这个标志。`server_loop`（`server.c:275-281`）对全局队列和
每个 client 的队列反复调用 `cmdq_next`，直到一遍里没有 item 再执行。

Soma 用同一个模型，只把「一条命令」写成一个 future：**队列项就是命令的任务，命令队列直接 poll 它**。没有另外的命令阶段，也没有
另一套续接机制；同步命令是第一次 poll 就完成的 future。

| 上游 | Soma |
|---|---|
| `%begin` 后同步调用 `exec` | 队列第一次 poll 命令的 future，在块内 |
| `exec` 返回 NORMAL 或 ERROR | future 在块内返回：after hook 与 `%end`，或 command-error hook 与 `%error`，出错时裁掉同组的后续命令 |
| `exec` 返回 WAIT | 命令执行 `cx.wait(源).await`：源还没就绪，就先结束块（after hook 与 `%end`），然后等待 |
| `CMDQ_WAITING` | 队首 item 的 future 返回 `Pending`，队列停在它上面 |
| 回调里的 `cmdq_continue(item)` | 等待源唤醒 item 的 waker，waker 只把 item 记为「已唤醒」 |
| job、文件、定时器的完成回调（打印输出、报告状态） | `.await` 之后的代码 |
| prompt、事件、pane 输入、pane 退出这类领域对象自己的回调 | 照旧在领域里、在事件当时运行，只把 `cmdq_continue` 换成发送 |
| `server_loop` 反复 `cmdq_next` | 不变：队列走到「已唤醒」的队首 item 时再 poll 它；一遍里有 item 开始或结束，就再走一遍 |
| `cmdq_remove` 释放 item | 丢弃 future，它持有的守卫按 RAII 释放 |

#### 三条规则

1. **块只结束一次。** `%begin` 打开块；命令返回，或命令执行 `cx.wait` 而源还没就绪时，块结束。块结束时写 after hook 与 `%end`，
   命令在块内出错时写 command-error hook 与 `%error` 并裁掉同组的后续命令。块结束之后命令返回的错误只在块外报告：不写 `%error`、
   不裁组（上游 `cmdq_continue` 只清等待位，裁组只发生在 `exec` 返回 ERROR 时，`cmd-queue.c:744-770`）。
2. **普通的 `.await` 不结束块。** `cx.wait` 是命令向上游 `return CMD_RETURN_WAIT` 的唯一写法，读代码就能看到块在哪里结束。
   命令内部的其他等待（pipe-pane 与 respawn 等 pane 的关闭屏障）不结束块：上游的 `exec` 在这里是同步完成的，Soma 只是需要几个回合
   关掉资源，结果出来才按结果写 `%end` 或 `%error`。块打开期间 item 同样停在队首，别的队列照常执行。
3. **等待源只持有唤醒端，不负责让命令继续。** 一个等待源由领域交出一个一次性的接收端，命令 await 它；领域只保存发送端，
   在上游调用 `cmdq_continue` 的地方发送。领域仍可以把 item 当作上下文用（格式展开、打印的目标、插入命令的位置，与上游相同），
   但不再调用队列的续接：「继续」只发生在命令自己的 future 里。

块结束、错误报告、裁组和 item 继续都只写在队列里一处；命令代码里没有续接、没有 `%end`，也没有手写的 release。

#### 执行器

队列每次走到队首 item，做三件事之一：第一次执行、停在等待上、或 poll 一个已唤醒的 item。

```rust
/// cmdq_next's loop body: the front item fires once, waits, or resumes after its waker ran.
fn visit_front(item: &mut QueueItem, task: &mut CommandTask) -> Visit {
    match item.lifecycle() {
        Pending => item.begin_block(),                       // %begin, then the first poll below
        Waiting => return Visit::Stop,                       // CMDQ_WAITING
        Woken => {}                                          // cmdq_continue ran: poll again
    }

    match task.poll_in(command, io, &mut item.waker_context()) {
        Ready(result) if item.has_open_block() => item.end_block(result),  // hooks, %end or %error, group pruning
        Ready(Err(error)) => item.report(error),                           // after the block: no %error, no pruning
        Ready(Ok(())) => {}
        Pending => {
            if task.has_released_block() {
                item.end_block(Ok(()));                      // cx.wait: upstream returned CMD_RETURN_WAIT
            }
            item.set_lifecycle(Waiting);
            return Visit::Stop;
        }
    }

    Visit::Next                                              // remove the item; the queue moves on
}
```

- **任务归 item。** future 存在命令侧按 item 记的任务表里；item 被移除（client 断开、裁组、角色关闭）时同步丢弃 future，
  守卫只提交释放事实，在回合边界应用（图 5-8）。
- **waker 只做 `cmdq_continue`。** item 的 waker 把 item 记进命令侧的唤醒表，并唤醒 driver；它不 poll、不执行任何命令代码。
  队列下一次走到这个 item 时把它从「等待」改成「已唤醒」再 poll。driver 等待时也看这张表，所以回合外的唤醒同样会请求一个回合。
- **同一次排空里继续。** `server_turn` 的排空循环与 `server_loop` 相同：先全局队列，再按次序走每个 client 的队列；
  一遍里有 item 开始或结束，就再走一遍。`wait-for -S` 在 A 的队列里唤醒 B，B 排在 A 后面就在这一遍继续，排在前面就在下一遍继续，
  与上游相同（图 6-2）。定时器派发之后的第二次排空用同一个循环，被定时器唤醒的 item 在这里继续。
- **后台工作（`-b`）没有队列位置。** `run-shell -b`、`if-shell -b` 的工作交给命令侧的后台任务表；每一遍排空开始时，先 poll 被唤醒的
  后台任务，对应上游在事件回调里直接做的后台工作。
- **执行表不变。** 穷举注册仍是 `Sync(fn)` 或 `Async(fn(CmdCx) -> LocalBoxFuture<..>)`；同步命令由执行器当作第一次 poll 就完成的
  future，不分配。队列的回调 item（`Continuation`）同样可以是一个任务（`Continuation::Task`），规则相同，只是没有块。
- **`CmdCx` 不持角色根。** 它持有 item 与参数的拥有型快照；`cx.step(|ctx| …).await` 做一个同步状态步骤，角色状态只在这一次 poll
  里借给命令，不跨 `.await`。

#### 等待源

| 等待源 | 发送端在哪里 | 什么时候就绪 | 用它的命令 |
|---|---|---|---|
| wait channel 的信号与锁 | wait channel 的等待者与上锁者队列 | `-S`、`-U` 轮到它、flush、client 断开 | wait-for |
| prompt 关闭 | 打开的 prompt | 回答、取消、prompt 被替换、client 断开 | confirm-before、command-prompt |
| pane 退出 | pane 等待表 | pane 退出、pane 被销毁 | display-popup、split-window `-W` |
| pane 输入结束 | pane 输入的文件操作 | 输入读完、出错、被取消 | display-message `-I`、split-window 的输入 |
| 配置加载结束 | 配置状态 | `cfg_done`、启动 client 断开 | 启动屏障（回调 item） |
| 命令定时器 | 命令定时器表 | 到期派发 | run-shell |
| job 结束 | job 表 | 输出读完且子进程已回收 | run-shell、if-shell |
| 文件传输结束 | client 文件 | 传输结束或失败 | source-file、load-buffer、save-buffer |
| pane 关闭屏障 | pane 生命周期 | 所选的流已关闭 | pipe-pane、respawn-pane、respawn-window |

client 断开按上游 `server_client_lost`（`server-client.c:374-450`）处理：清 prompt、让文件以 EINTR 结束、清 wait-for。这些都是让对应的源
就绪，命令照常走完 `.await` 之后的代码；已经开始的 run-shell、if-shell 不取消（5.3 节的修正）。

加一条会等待的命令，就是写一个 async fn，在要交还块的地方 `cx.wait` 一个已有的等待源；需要新的等待时，让领域交出一个接收端。
调度器、执行器和执行表都不用改。

#### 例子

wait-for 合成一个函数，四种模式各一行（上游 `cmd-wait-for.c:240-454`）：

```rust
async fn wait_for(cx: CmdCx) -> CommandResult {
    let name = cx.args().channel();

    match cx.args().mode() {
        Mode::Signal => cx.step(|ctx| ctx.wait_channels().signal(name)).await,       // wakes every waiter
        Mode::Unlock => cx.step(|ctx| ctx.wait_channels().unlock(name)).await?,     // hands the lock to the next locker
        Mode::Wait => {
            let signalled = cx.step(|ctx| ctx.wait_channels().wait(name)).await;    // ready at once if already woken
            cx.wait(signalled).await;                                               // upstream: return CMD_RETURN_WAIT
        }
        Mode::Lock => {
            let locked = cx.step(|ctx| ctx.wait_channels().lock(name)).await;
            cx.wait(locked).await;
        }
    }

    Ok(())
}
```

confirm-before：prompt 自己处理按键并在确认时把命令插到这个 item 后面（上游 `cmd_confirm_before_callback`），命令只等它关闭。

```rust
async fn confirm_before(cx: CmdCx) -> CommandResult {
    let closed = cx.step(ConfirmPrompt::open).await?;      // installs the prompt; -b returns None and does not wait
    if let Some(closed) = closed {
        cx.wait(closed).await;
    }

    Ok(())
}
```

respawn-pane：上游在 `exec` 里同步关掉旧 PTY 并启动新程序（`spawn.c:307-349`）。Soma 关闭资源要经过 pane 生命周期，所以命令把请求
交给生命周期，再 await 提交的结果；这是普通的 `.await`，块一直打开到结果出来。

```rust
async fn respawn_pane(cx: CmdCx) -> CommandResult {
    match cx.step(RespawnRequest::start).await? {            // prepare; pins session then window
        Respawn::Done(result) => result,                     // nothing to close: respawned inside exec
        Respawn::AfterClose(committed) => committed.await,   // not cx.wait: upstream has no WAIT here; Err → %error
    }
}
```

生命周期在关闭屏障完成的那一步提交：启动新程序，按次序同步释放 window 与 session（先放 window 可能触发销毁通知，这个次序是
行为），发送结果，然后立刻继续这个 item 所在的队列，再推进同一 window 的下一项。这与上游一致：`exec` 返回，队列接着执行下一条命令。
「立刻继续」走的仍是队列的 poll：生命周期只调用「继续被唤醒的队列」，不自己完成 item。

请求里的 pin 是 RAII 守卫：提交时消费它们并按次序同步释放；命令被取消（item 被移除）时，守卫在析构里只提交释放事实。
同一个值，两条释放路径都不会漏。

run-shell 从上往下读就是上游 `cmd_run_shell_exec`、`cmd_run_shell_timer`、`cmd_run_shell_callback`（`cmd-run-shell.c:110-298`）的次序：

```rust
async fn run_shell(cx: CmdCx) -> CommandResult {
    // exec (110-191): inside %begin … %end
    let Some((request, timer)) = cx.step(RunShellRequest::prepare).await? else {
        return Ok(());                                      // no command and no -d
    };
    if request.is_background() {
        cx.step(|ctx| ctx.tasks().spawn_detached(request.run(timer))).await;   // -b: the work outlives the command
        return Ok(());
    }

    cx.wait(request.run(timer)).await                       // upstream returns CMD_RETURN_WAIT here
}

impl RunShellRequest {
    async fn run(self, timer: TimerWait) -> CommandResult {
        timer.await;                                        // upstream uses event_active even without -d
        let completion = self.start()?;                     // "failed to run command"
        let outcome = completion.await;                     // output drained AND child reaped
        self.complete(outcome);                             // print lines, "returned N", client retval
        Ok(())                                              // returning is cmdq_continue
    }
}
```

图 6-2：顺序图：`wait-for -S` 在同一次排空里唤醒另一个 client

```mermaid
sequenceDiagram
    participant D as 排空循环
    participant A as client A 的队列
    participant W as wait channel
    participant B as client B 的队列
    Note over B: wait-for x 已交还块，item 等待
    D->>A: cmdq_next
    A->>W: wait-for -S x
    W->>B: 唤醒 B 的 item
    A->>A: %end，A 往下执行
    D->>B: cmdq_next
    B->>B: 已唤醒：poll，future 返回
    B->>B: item 结束，B 往下执行
    Note over D: 这一遍有进展，再走一遍
```

图 6-3：状态图：命令队列里的一个 item

```mermaid
stateDiagram-v2
    state "排队" as Queued
    state "块内" as InBlock
    state "等待" as Waiting
    state "已唤醒" as Woken
    state "结束" as Ended
    [*] --> Queued
    Queued --> InBlock: %begin
    InBlock --> Ended: 返回，%end 或 %error
    InBlock --> Waiting: cx.wait，%end
    Waiting --> Woken: waker
    Woken --> Waiting: 仍未就绪
    Woken --> Ended: 返回
    Ended --> [*]
```

「块内」包括块内的普通 `.await`：item 同样停在队首，被唤醒后队列走到它再 poll，块一直开着。「已唤醒」之后返回的错误在块外报告。
任何状态下 item 被移除（client 断开、裁组、角色关闭），future 都随之丢弃。

图 6-4：活动图：队列走到队首 item

```mermaid
flowchart TB
    START((队首 item))
    STATE{"状态？"}
    BEGIN["写 %begin"]
    STOP_WAIT(((停在这里)))
    POLL["poll"]
    R{"返回了？"}
    DONE["块开着就结束块，否则块外报错"]
    REL{"刚交还块？"}
    END_WAIT["结束块，写 %end"]
    PARK["item 等待"]
    NEXT(((移除 item)))
    START --> STATE
    STATE -->|排队| BEGIN
    STATE -->|等待| STOP_WAIT
    STATE -->|已唤醒| POLL
    BEGIN --> POLL
    POLL --> R
    R -->|是| DONE
    DONE --> NEXT
    R -->|否| REL
    REL -->|是| END_WAIT
    REL -->|否| PARK
    END_WAIT --> PARK
    PARK --> STOP_WAIT
```

图 6-5：顺序图：一次前台 run-shell

```mermaid
sequenceDiagram
    participant Q as 命令队列
    participant R as run_shell
    participant T as 定时器
    participant J as job
    Q->>R: %begin，第一次 poll
    R->>T: 登记定时器
    R->>Q: cx.wait 交还块
    Q->>Q: %end，item 等待
    T->>R: 到期，唤醒 item
    Q->>R: 第二次排空走到它，poll
    R->>J: 启动 job，等结束
    J->>R: 输出读完且子进程已回收，唤醒 item
    Q->>R: 命令队列排空走到它，poll
    R->>R: 打印输出、报告状态，返回
    R->>Q: item 结束，队列往下执行
```

图 6-6：定时图：一次前台 run-shell（横向是时间，每行一条生命线；延迟为 0）

| 生命线 | 回合 N：命令队列 | 回合 N：定时器与第二次排空 | 之后：job、信号阶段 | 回合 M：命令队列 |
|---|---|---|---|---|
| 队列 item | 执行 → 交还块，等待 | 已唤醒 → poll → 等待 | 等待 | 已唤醒 → poll → 完成 |
| run_shell 的 future | 准备请求，登记定时器 | 启动 job，等结束 | 等待 | 打印、报告、返回 |
| 定时器项 | 登记 | 到期，派发 | — | — |
| job 的输出 | — | 开始读 | 读到 EOF | — |
| 子进程 | — | 运行 | 退出、被回收 | — |

### 6.3 生命周期流程

```rust
/// Job completion: output drained AND child reaped (upstream JOB_DEAD / JOB_CLOSED, job.c:339-384).
async fn finished(job: &Job) -> JobDone {
    let (output, status) = join(job.drain_output(), job.child.wait()).await;   // child: ChildWait
    JobDone { output, status }
}

/// Pane destruction: today's PaneCloseSet barrier as straight-line code.
async fn destroy_pane(cx: ServerCx, pane: PaneKey) {
    cx.close_scope(pane);                                   // stop its session and pipe tasks
    let streams = take_streams(cx.mux(), pane);             // process record → streams → editor order
    join(streams.pty.close(cx.io(), Discard), streams.pipe.close(cx.io(), Discard)).await;
    reclaim_pane(cx.server(), pane);
}
```

图 6-7：状态图：`finished()` 里的 `join`

```mermaid
stateDiagram-v2
    state "输出与回收都在等" as Both
    state "只等输出读完" as OutputOnly
    state "只等子进程回收" as ReapOnly
    state "都到齐" as Done
    [*] --> Both
    Both --> OutputOnly: 回收完成
    Both --> ReapOnly: 读到 EOF
    OutputOnly --> Done: 读到 EOF
    ReapOnly --> Done: 回收完成
    Done --> [*]
```

这四个状态由 `join` 自己维护，代码里看不到；今天它们是 `JobState` 加两个标志，由两个阶段分别写（图 8-8）。

图 6-8：状态图：一个 peer 连接

```mermaid
stateDiagram-v2
    state "读与派发" as Serving
    state "坏 peer：排空写队列" as Draining
    state "已关闭" as Closed
    [*] --> Serving: accept
    Serving --> Draining: 协议错误
    Serving --> Closed: EOF 或 IO 错误
    Draining --> Closed: 写完
    Closed --> [*]
```

进入「已关闭」时 client 作用域随之关闭，挂在它下面的会话、命令和守卫一起收尾（图 5-8）。

图 6-9：kill-pane

```mermaid
sequenceDiagram
    participant H as kill-pane
    participant F as destroy_pane
    participant S as pane 作用域
    participant P as PTY、pipe 读写循环
    participant M as mux、server
    H->>F: spawn
    F->>S: 关闭作用域
    F->>P: close Discard ×2
    P-->>F: 读写循环结束，fd 关闭
    F->>M: reclaim_pane
```

`destroy_pane` 在 pane 生命周期阶段运行；关闭作用域丢弃 pane 会话与 pipe 转发；`close(Discard)` 丢弃待写字节；回收次序是
程序记录 → 字节流 → 编辑器。

detach 时的 TTY 恢复也是一条流程：写复位序列、`flushed`、还原 termios、`close`，次序以 `soma-tty/src/driver/tty_restore.rs` 为准。

## 7. 再走读三个例子

图 7-1：send-keys

```mermaid
sequenceDiagram
    participant Q as 命令队列
    participant H as send-keys
    participant T as PTY 表项
    participant P as PTY 读写循环
    Q->>H: fire，%begin
    H->>T: write：入队即返回
    T->>P: 唤醒读写循环
    H-->>Q: Ready Ok，%end
    Note over P: 下一回合 endpoint 阶段
    P->>P: 写出；写满就等可写
```

send-keys 是同步命令；背压留在表项的写队列里，不阻塞命令。

图 7-2：control client 太慢

```mermaid
sequenceDiagram
    participant O as pane 会话
    participant C as control 输出
    participant T as stdio 表项
    participant M as client 维护
    O->>C: pane_output，编码 %output
    C->>T: write：入队
    C->>C: 积压超阈值，%pause
    M->>M: 落后，读闸不开
    Note over O: 停止读取，输出留在内核
```

`%output` 按这个 client 的偏移编码；积压按上游规则暂停（`%pause`）；client 落后时 `reads_blocked` 为真，pane 停止读取，不丢数据。

图 7-3：一个新 client attach

```mermaid
sequenceDiagram
    participant L as listener 会话
    participant S as peer 会话
    participant Q as 命令队列
    participant Y as TTY 会话
    L->>L: accept，得到 socket
    L->>S: spawn 到新 client 作用域
    S->>S: identify 帧带 stdin fd
    S->>Q: MSG_COMMAND 入队
    Q->>Q: attach-session 执行
    Q->>Y: 用该 fd 打开 TTY 流
    Y->>Y: 读按键、写重画
```

listener 会话（`ListenerSession`）在 peer 阶段等 `accept`，role 每回合取走一个连接交给 `Peers::add_peer`；每个连接一个 peer 会话，挂在新 client 的作用域下。identify 帧里 stdin 的 fd 经 SCM_RIGHTS 到达，
在解帧时配对（图 4-9）。attach 时用这个 fd 打开 TTY 流，TTY 会话与它的读写循环也挂在 client 作用域下，detach 或断开时一起关闭。

## 8. 从现状到第三版

本节先给一一对应表（8.1），再看结构（8.2）和状态（8.3）怎么变，最后用七个真实例子（8.4–8.10）对照「现在的代码」和「第三版的代码」，
每个例子后面列出为什么这样改。「现在」的代码摘自仓库，省略了与主题无关的行；「第三版」的代码是示意。

### 8.1 一一对应

| 现在 | 第三版 |
|---|---|
| `NativeEndpoint`（状态 + `AsyncFd` + 就绪注册） | 资源表项 + 读写循环 + `PtyStream`/`FdStream` |
| `set_read_enabled` | 有没有挂着的 `read` |
| `ingress: Vec<u8>`、`Outgoing` 写游标 | `BytesMut` 的入口日志与写队列 |
| `EndpointReadyQueue` ×2、4 对专用 channel 与 `pending_*` 槽、`DataEntry` | 各阶段的任务队列 |
| `EndpointOwner`、`JobOwners`、文件 owner 的路由 | 删除：等待操作的任务本身就是路由 |
| `Continuation` 里 owner 类的变体、后续工作表、手写 release | 一条命令一个 async fn；pin 是 RAII 守卫 |
| `PaneCloseSet` 的推进、control 的第二份关闭屏障 | `destroy_pane` 这样的流程 |
| `PeerLink` 的缓冲与就绪队列、自写的帧编解码 | `PeerSocket` + 读写循环 + tokio-util `Decoder`/`Encoder` |
| `PeerSender` 的 std mpsc outbox | 写暂存区，回合边界并入写队列 |
| `ControlEndpoint`（`Rc<RefCell<NativeEndpoint>>`） | 一个 `Handle<Fd>` |
| control 自己切行 | `AnyDelimiterCodec` |
| `flow/` 的序号与终止栅栏、`JoinSet<IoTaskExit>` | 删除 |
| 不可 poll 文件的同步 `fd_write`、control 的 `ImmediateOutput` | `BlockingFdStream` 加通用读写循环 |
| `IoResources`、`ResourceLifecycle` | 并入资源表的生命周期 |
| `soma-timer` 表、`SignalReceivers` | 保留，作为定时器阶段和信号阶段的来源 |
| `DeferredFrees` | 移到 soma-turn，RAII 守卫的释放走它 |
| census、witness、USDT trace | 钩子挂在资源表、读写循环和调度器的固定点，cfg 孪生不变 |
| `buffer::Buffer`（control 退出等待、server 的 `client_print`） | 不属于资源层，随 control、server 断开 runtime 依赖搬到不依赖 runtime 的工具 crate |

### 8.2 结构的变化

**依赖**：今天 17 个 crate 的 `Cargo.toml` 写着 `soma-runtime`，领域、应用服务和 tmux 前端都直接用运行时的类型；第三版只有组装根依赖它。

图 8-1：现在：17 个 crate 依赖 `soma-runtime`

```mermaid
flowchart TB
    N_APP["soma-app"]
    N_FRONT["tmux 前端：5 个"]
    N_SVC["应用服务：4 个"]
    N_MODEL["模型：5 个"]
    N_DIAG["诊断与子进程：2 个"]
    N_RT["soma-runtime"]
    N_APP --> N_RT
    N_FRONT --> N_RT
    N_SVC --> N_RT
    N_MODEL --> N_RT
    N_DIAG --> N_RT
```

tmux 前端是 command、handlers、interaction、control、tmux-transport；应用服务是 server、ui、events、format；模型是 client、tty、mux、
pane-io、job；诊断与子进程是 resource-probe 和 child（可选依赖）。它们用的是 `NativeEndpoint`、`IoResources`、`flow`、`channel`、
`IoContext`、`PendingWork` 等。

图 8-2：第三版：只有组装根依赖 `soma-runtime`

```mermaid
flowchart TB
    V_APP["soma-app"]
    V_UP["tmux 前端、应用服务、模型"]
    V_RT["soma-runtime：流与信号"]
    V_RES["soma-resource"]
    V_TURN["soma-turn"]
    V_APP --> V_UP
    V_APP --> V_RT
    V_UP --> V_RES
    V_UP --> V_TURN
    V_RT --> V_RES
    V_RT --> V_TURN
```

| 今天从 runtime 用的 | 主要用在 | 第三版 |
|---|---|---|
| `NativeEndpoint`、`EndpointReadyQueue` | pane-io、mux、control、server、handlers、command、interaction、format | `Handle<K>`/`Ref<K>` 加 `Io` 的操作（soma-resource） |
| `IoResources`、`IoContext`、`ResourceLifecycle` | 几乎所有上层 crate | `Io`（资源表）；生命周期并入表项 |
| `flow`（写确认、终止栅栏、`DataEntry`） | client、job、tty、tmux-transport、server 等 | 删除：操作完成就是 `.await` 返回 |
| `channel` | client、job、tty、tmux-transport | 删除：读写循环直接写资源表项 |
| `PendingWork`、`TurnClock`、`TurnQueue`、`DeferredFrees` | 大多数上层 crate | soma-turn 的调度器与 `DeferredFrees` |
| `census`、`witness`、`trace` | 诊断 | 钩子挂在资源表、读写循环、调度器的固定点，cfg 孪生不变 |

soma-child 只在 `usdt-probes` 特性下用 runtime 的 `trace`，soma-resource-probe 读 census；这两条诊断依赖在「地基」一步按 trace 与
census 的新位置一起处理。

**谁碰 fd**：今天 fd 上的系统调用散在三层：pane-io 自己做 `TIOCSWINSZ`（`soma-pane-io/src/pane_io.rs:177-186`），tmux-transport 自己
`recvmsg`/`sendmsg`（`soma-tmux-transport/src/peer_link.rs:332-358`），runtime 做其余的读写。第三版里这些都在 runtime 的流适配器上：
`PtyStream::resize`、`PeerSocket` 带 fd 的读写；上层只拿到 `Ref<Pty>`、`Ref<Socket>`，能做什么由能力 trait 决定（4.1）。

图 8-3：类图：现在 pane 与 control 怎样持有 endpoint

```mermaid
classDiagram
    direction TB
    class PaneIo {
        -NativeEndpoint endpoint
        -NativeEndpoint pipe
    }
    class ControlEndpoint {
        -Rc endpoint
    }
    class NativeEndpoint {
        -EndpointState state
        -Outgoing outgoing
        -Vec ingress
        -bool read_enabled
        -bool write_enabled
        +service() EndpointEvent
        +set_read_enabled(on)
    }
    class IoResources {
        +begin_quiesce()
        +finish_quiesce()
    }
    class EndpointReadyQueue
    PaneIo *-- NativeEndpoint
    ControlEndpoint o-- NativeEndpoint : 共享
    NativeEndpoint ..> IoResources : 租约
    NativeEndpoint ..> EndpointReadyQueue : 就绪
```

图 8-4：类图：第三版 pane 与 control 怎样持有流

```mermaid
classDiagram
    direction TB
    class PaneIo {
        -Handle pty
        -Handle pipe
    }
    class ControlIo {
        -Handle stdio
    }
    class Handle~K~ {
        +close(io, mode)
    }
    class Io
    class Entry {
        -Life life
        -BytesMut log
        -BytesMut outbox
    }
    PaneIo *-- Handle
    ControlIo *-- Handle
    Handle ..> Io : 关闭请求
    Io "1" *-- "*" Entry
```

对照两张图（读写循环怎样读写表项见图 4-5）：领域记录里的字段从「传输对象」变成「句柄」；读开关、写开关、就绪队列、租约都不在领域可见的类型上了；
`-CC` 的共享从 `Rc<RefCell<NativeEndpoint>>` 变成同一个 `Handle`；driver 不再需要 `EndpointOwner` 把事件路由回领域。

**唤醒源**：今天 driver 轮询 11 个唤醒源（图 1-1），每加一类资源就要多一个 channel、一行 poll、一个派发函数和一个配额。第三版只等三样：

图 8-5：第三版的唤醒源

```mermaid
flowchart TB
    PUMPS["全部读写循环"]
    CONDS["条件 notify"]
    TIMERQ["任务的定时等待"]
    INBOX["调度器收件箱"]
    SIGNAL["信号"]
    TIMER["领域定时器最早到期"]
    WAITN["role_main 的等待"]
    PUMPS --> INBOX
    CONDS --> INBOX
    TIMERQ --> INBOX
    INBOX --> WAITN
    SIGNAL --> WAITN
    TIMER --> WAITN
```

读写循环包括 `PtyStream`、`FdStream`、`PeerSocket`、`BlockingFdStream` 上的；条件包括读闸与 control 追赶；任务的定时等待
在定时器阶段按次序唤醒。

新加一类资源不改 driver：它的读写循环和会话任务被唤醒时自然进收件箱。

### 8.3 状态的变化

**一个流的状态**。今天一条 endpoint 的状态分在四处，组合起来有 5 × 2⁴ × 5 种可能，哪些组合合法要读散在各处的代码才知道：

| 状态 | 在哪 | 取值 |
|---|---|---|
| `EndpointState` | `native_endpoint.rs:148-166` | `Pending{fd}`、`Open`、`Closing{source}`、`Closed`、`Failed{retained}` |
| 四个开关 | `native_endpoint.rs:213-226` | `write_enabled`、`writable_requested`、`read_enabled`、`terminal` |
| `ResourceLifecycle` | `io_resources/lifecycle.rs:42-53` | `Active`、`Quiescing`、`Suspended`、`Closed`、`Faulted` |
| owner 自己的关闭进度 | control：`ControlLifecycle`；pane：`PaneCloseSet` | `OpenPending`、`Active`、`CloseRequested`、`Closing`、`CloseUnopened`；`started`、`failure_reported` |

图 8-6：状态图：今天的 `EndpointState`，以及只能靠重试推进的关闭

```mermaid
stateDiagram-v2
    [*] --> Pending: create
    Pending --> Open: open
    Pending --> Failed: open 失败
    Open --> Closing: 租约还在
    Open --> Closed: 已退役
    Closing --> Closed: 重试时租约已放
    Failed --> Closed: 显式清理
    Closed --> [*]
```

`begin_close_set` 从 Open 出发：别处的租约还钉着资源根就进 Closing，`poll_close_set` 每回合重试，直到租约释放。这之外还有四个开关、
一条 `ResourceLifecycle`，以及 owner 自己的关闭状态。

第三版里一个流只有一条生命周期（图 4-2），表项里的几个字段表达所有者的意图：

```rust
/// One resource-table entry: everything a stream's owner and its I/O loop share.
struct Entry {
    life: Life,                             // Open | Draining | HalfClosed | Closing | Failed | Closed (figure 4-2)
    log: BytesMut,                          // ingress log; each consumer keeps its own offset
    outbox: BytesMut,                       // write queue
    reader: Option<Waker>,                  // a pending read: the only "read enabled" there is
    read_result: Option<io::Result<Read>>,  // handed to the reader on its next poll
    drain_waiters: Vec<(usize, Waker)>,     // woken once the queue is at or below their mark
    close: Option<CloseMode>,               // the owner asked to close; the I/O loop finishes it
}
```

| 今天的状态 | 第三版 | 为什么 |
|---|---|---|
| `read_enabled` | `reader.is_some()` | 「读」只有一个发起者：会话任务；没有第二个地方能开或关 |
| `write_enabled`、`writable_requested` | `!outbox.is_empty()`；control 的「可写时再编码」改成 `drained(stdout, CONTROL_BUFFER_LOW).await` | 上游这里是写方向的低水位（`control.c:1022` 的 `bufferevent_setwatermark`），用一个操作直接表达 |
| `terminal` | `life` 的 `Failed`/`Closed`，读结果里的 `Eof` | 终止原因只锁存一处 |
| `Pending{fd}` | 不存在 | `open` 同步建表项并 spawn 读写循环，没有「已建未准入」的中间态 |
| `Closing{source}`、租约、`poll_close_set` 的重试 | 不存在 | 流只在表项里，没有租约；删除表项即丢弃流、关闭 fd，关闭不会失败，也就不用重试 |
| `Suspended`（client 挂起时的 TTY，`soma-tty/src/client_tty/tty.rs:569-572`） | `handle.detach()` 取回流与 fd；恢复时用同一个 fd 再 `open` | 新的 `open` 天然是新 epoch，旧 `Ref` 自动失效 |
| `ControlLifecycle`、`PaneCloseSet` 的进度位 | 流程函数里执行到哪一行 | 进度就是 future 的状态，编译器生成，不用手写 |

**pane 的读闸**。今天 `set_read_enabled` 有五个写入点，最后写的那个说了算：

| 写入点 | 写入的值 | 场合 |
|---|---|---|
| `soma-server/src/pane_endpoint.rs:146` | `false` | 消费完一次输出后 |
| `soma-server/src/server_actions.rs:329` | `!reads_blocked` | client 维护检查 pane 缓冲后 |
| `soma-control/src/transport/control_transport.rs:582` | `true` | control client 就绪（`control_ready`） |
| `soma-control/src/transport/control_transport.rs:618` | `false` | control 停止（`control_stop`） |
| `soma-control/src/control_state.rs:893` | `false` | 丢弃 control 输出（`control_discard`） |

第三版里前两处合成「会话处理完一次输出后等读闸条件」（8.4）；后三处是 control 的 stdin，变成 control 会话任务自己的控制流：就绪前不发起
`read`，停止时作用域关闭、任务被丢弃，丢弃输出时不再发起 `read`（8.5）。

**run-shell 的状态**。今天一次前台 run-shell 的状态分在五处，第三版都是一个 async fn 的局部变量（代码见 6.2）：

| 今天的状态 | 在哪 | 第三版 |
|---|---|---|
| `RunShellState`（client、command、prepared、cwd、item、target、pane、flags） | `run_shells` 注册表，`run_shell.rs:148-160` | 局部变量 `req: RunShellRequest` |
| 定时器项 `(key, RunShellTimer::Start)` | `run_shell_timers`，`run_shell.rs:161-162` | `cx.timer(req.start_at(), req.order()).await`：仍是定时器表里的一项，只是到期时唤醒任务，不再按 key 回调 |
| `JobOwner::RunShell(key)` | `JobOwners`，`run_shell.rs:349` | 删除：等 job 的就是这个函数自己 |
| `child_reaped`、`terminal`、`JobState`、`complete_in_flight` | `Job` 与 `JobRegistry`，`job_registry.rs:318-454` | 局部变量 `job`；`finished()` 是两个 future 的 `join` |
| client pin、session pin | 注册表计数加手写 release，`run_shell.rs:125-141` | `req` 里的 RAII 守卫，future 被丢弃或返回时释放 |
| 队列 item 的等待标志 | 队列 | 不变：`fire` 在 `Pending` 时设，future 返回时清 |

### 8.4 例子：pane 输出

现在：driver 服务就绪的 endpoint，按 `EndpointOwner` 路由到 pane 的回调；回调要两次核对 endpoint 的 epoch，因为解析可能把 pane 的
endpoint 换掉；读闸是传输对象上的开关。

```rust
// soma-app driver: the ready queue names an endpoint; service it, then route by owner.
let [write, read] = endpoint.service();                  // native_endpoint.rs:1007, one write then one read
match owner {                                            // endpoint_owner.rs
    EndpointOwner::Pane(key) => window_pane_endpoint_event(server, key, source, &event),
    EndpointOwner::Pipe(key) => /* … */,
    EndpointOwner::Control(client) => /* … */,
}

// soma-server/src/pane_endpoint.rs:24-149 (abridged)
pub fn window_pane_endpoint_event(server: ServerBorrow<'_>, key: PaneKey, source: ResourceEpoch, event: &EndpointEvent) {
    // Step 1: validate the endpoint epoch and commit pipe/exit state under the joint borrow.
    if !record.io().endpoint().is_some_and(|endpoint| endpoint.is_source(source)) {
        return;
    }
    record.io_mut().forward_output_to_pipe(pane_id);
    // Step 2: control output and parsing may re-enter or remove the pane.
    write_control_output(server, key);
    pane_input::parse_input(server, key);
    // Parsing may replace the endpoint, so the epoch is checked again before closing the gate.
    if let Some(endpoint) = record.io_mut().endpoint_mut() && endpoint.is_source(source) {
        endpoint.set_read_enabled(false);
    }
}

// soma-server/src/server_actions.rs:293-330, client maintenance later in the turn
pane.drain_input(minimum);
pane.set_read_enabled(!reads_blocked);
```

第三版：一个会话任务从上往下读；读闸是 pane 记录上的领域状态，传输只看「有没有挂着的 `read`」。

```rust
async fn pane_session(cx: PaneCx) -> io::Result<()> {
    loop {
        match cx.io().read(cx.pty).await? {
            Read::Eof => return Ok(()),
            Read::Data(_) => pane_output(cx.server(), cx.pane),   // pipe → control → parser; closes the gate
        }
        cx.read_gate().until(|| cx.gate_open()).await;          // reopened by client maintenance
    }
}

// client maintenance: publish the decision and wake whoever waits on it
pane.drain_input(minimum);
pane.set_gate_open(!reads_blocked);
read_gate.notify();
```

| 变化 | 为什么 |
|---|---|
| `EndpointOwner` 路由与两次 `is_source` 核对消失 | 会话持有的 `Ref` 带 epoch；pane 的流被换掉或 pane 被销毁时，旧会话随作用域被丢弃，不会再执行到「解析之后」那一行 |
| 「停读」不再写传输的开关 | 一次 `read` 只读一次，不发起下一次 `read` 就是停读，与上游 `bufferevent_disable(EV_READ)` 同义 |
| 读闸成为 pane 的领域状态 | 输出后关、维护后开这两个写入点都在 pane 自己的记录上，与上游 `window_pane_read_callback` 和 `server_client_check_pane_buffer` 一一对应；不再穿过传输对象，也不用核对 epoch |
| `pane_output` 不变 | 规则仍然同步，仍按 pipe → control → parser 的次序；只是调用它的地方从回调变成循环体 |

### 8.5 例子：control 的读入与关闭

现在：`-CC` 的两个方向共用一个 `Rc<RefCell<NativeEndpoint>>`；读的开关在三个地方写；关闭是一道要每回合重入的屏障。

```rust
// soma-control/src/transport/control_endpoint.rs:10-12: -CC shares one endpoint between both directions
pub(crate) struct ControlEndpoint {
    endpoint: Rc<RefCell<NativeEndpoint>>,
}

// control_transport.rs:589-619, first phase of control_stop()
if !state.transport_mut().request_close() {
    return;
}
if let Some(read) = state.read_endpoint() {
    read.borrow_mut().set_read_enabled(false);
}

// control_transport.rs:312-374, entered again every turn until the barrier finishes
fn close_endpoints(&self, io: &mut IoContext<'_>, endpoints: Vec<ControlEndpoint>, lifecycle: ControlLifecycle, /* … */) {
    // Step 1: commit Closing before touching endpoints so later turns poll rather than restart the barrier.
    if lifecycle != ControlLifecycle::Closing {
        state.transport_mut().set_lifecycle(ControlLifecycle::Closing);
    }
    // Step 2: close the selected owner set.
    let result = if lifecycle != ControlLifecycle::Closing {
        NativeEndpoint::begin_close_set(io.resources_mut(), &mut close_endpoints)
    } else {
        NativeEndpoint::poll_close_set(io.resources_mut(), &mut close_endpoints)
    };
    // Step 3: finalize, or retain state, report the failure once and retry next turn.
    match result {
        Ok(()) => self.finalize(endpoints),
        Err(error) => { /* … */ }
    }
}
```

第三版：读入和输出各是 `ControlSession` 上的一个循环，关闭是同步的 `stop`。

```rust
/// One control client as its stdio tasks see it; holds the role root weakly, never across a wait.
struct ControlSession { root: Weak<CoreState>, client: ClientKey, conditions: Rc<Conditions>, cond: CondRef }

impl ControlSession {
    /// upstream control_read_callback()
    async fn run_input(self, input: Port<Fd>) {
        self.conditions.until(self.cond, || self.read_gate() != ReadGate::Waiting).await;  // control_ready()
        let mut lines = AnyDelimiterCodec::new(b"\n".to_vec(), Vec::new());              // no max length, as upstream
        while self.read_gate() == ReadGate::Reading {                // control_discard(): never reads again
            let read = input.read().await;
            self.with(|core, control| {
                while let Some(line) = input.decode(&mut lines)? {   // complete lines only, never decode_eof
                    submit_or_claim_probe(core, control, line);      // probe requests go to the driver
                }
                if read is Eof or Err { control.input_closed(); }    // dispatch requests exit after encoding
            });
        }
    }

    /// upstream control_write_callback() with its EV_WRITE low watermark
    async fn run_output(self, output: Port<Fd>) {
        loop {
            let progressed = select! { () = self.conditions.until(self.cond, || self.encode_requested()) => false,
                                       r = output.written() => { if r.is_err() { return self.failed() } true } };
            let requested = self.take_encode_request();
            // upstream encodes only from its write callback: a request against a nonempty queue waits for the
            // descriptor to take bytes, so blocks behind a stalled reader age toward pause-after
            if !progressed && !(requested && output.pending_write() == 0) { continue; }
            self.with(|_, control| control.encode_at_low_watermark());
        }
    }
}

/// control_stop(): synchronous, as upstream frees both bufferevents in place.
fn stop(&self) {
    let mut state = store.take(client);           // monitors removed with the state
    state.stdio.close();                          // cancel tasks, drop output then input handle (fd closes now), drop wake
}
```

内部资源探针的请求行由输入会话认领，交给 driver 在同一回合 `drain_phase(ENDPOINT)` 之后回答，因为只有 driver 拥有 census 要走的全部状态。

| 变化 | 为什么 |
|---|---|
| `Rc<RefCell<NativeEndpoint>>` 消失 | `-CC` 的两个方向是同一个资源，就是同一个 `Handle`；读的一方只需要 `Ref`，不用共享可变借用 |
| 三处 `set_read_enabled`（就绪、停止、丢弃）消失 | 就绪前不 `read`、丢弃后退出循环、停止时任务被丢弃，都是会话自己的控制流 |
| `ControlLifecycle` 的 `Closing` 与 begin/poll 两个入口消失 | `stop` 当场丢弃句柄，fd 在同一调用里关闭，没有可重入的中间状态 |
| 「失败报一次、下回合重试」消失 | 关闭不再等别处的租约：流只在表项里，删除表项即关 fd |

### 8.6 例子：peer 的一次服务

迁移前：driver 对每个就绪的 peer 按上游 `proc_event_cb` 的次序做一次服务；为了「回包和它引出的 `MSG_EXIT` 一次写出」，要在读的前后各
搬一次 outbox，再比较读之前是否已经在写。

```rust
// soma-app/src/driver.rs before the peer migration (abridged)
pub(crate) fn service_peer(id: PeerId, driver: &mut RoleDriver) {
    // Frames sent before this service are waiting to write, as `proc_send` arms EV_WRITE when it queues them.
    driver.peers_mut().drain_outbox();
    let was_writing = peer.has_pending_output();
    // Step 1: one recvmsg, then dispatch every frame it completed; a bad peer reads nothing more.
    if !peer.is_bad() && !read_peer(id, driver) {
        return end_peer(id, driver);
    }
    driver.peers_mut().drain_outbox();
    // Step 2: frames that only this read's dispatches queued wait for a later service.
    if !was_writing && peer_has_pending_output(driver, id) {
        return;
    }
    // Step 3: one write, then end a bad peer only after its output drains.
    match driver.peers_mut().write_peer(id) {
        Ok(PeerWrite::Continue) => {}
        Ok(PeerWrite::End) | Err(_) => end_peer(id, driver),
    }
}
```

现在（peer 迁移后）：socket 的读写是读写循环，读的节奏是会话任务（6.1）；会话上报后，driver 在同一回合的 peer 阶段解帧并同步派发。回包
先进本 peer 的暂存区，回合边界统一并入写队列。

```rust
// soma-app/src/driver.rs: one session report's share of the peer phase
pub(crate) fn service_peer(id: PeerId, event: PeerEvent, driver: &mut RoleDriver) {
    if event == PeerEvent::Ended || !dispatch_frames(id, driver) {
        return end_peer(id, driver);                         // EOF, failure, malformed frame, or a drained bad peer
    }
    // A dispatch that made the peer bad without queueing a reply ends it now (upstream PEER_BAD && queuelen == 0).
    if peer.is_bad() && !peer.has_pending_output() {
        return end_peer(id, driver);
    }
    driver.peers_mut().dispatched(id);                       // the session may read again
}

// soma-tmux-transport: the turn edge moves every peer's staged frames onto its socket's write queue
pub fn drain_outbox(&mut self) {
    for peer in &self.peers {
        peer.stage.flush(&peer.port());                      // write_with_fds; the I/O loop writes in the next peer phase
    }
}
```

| 变化 | 为什么 |
|---|---|
| 两次 `drain_outbox` 与 `was_writing` 判断消失 | 回包统一在回合边界并入写队列；维护阶段排的 `MSG_EXIT` 也在同一个边界并入，「回包与 `MSG_EXIT` 一次写出」不靠逐个 peer 比较状态 |
| `PeerLink` 的接收缓冲、帧解析、`sendmsg` 聚合、就绪队列消失 | 读写循环调用 `PeerSocket` 的 `recvmsg`/`sendmsg`，`ImsgCodec` 解帧；peer 与 pane、control 用同一个读写循环 |
| `PeerSender` 的 mpsc outbox 换成每个 peer 一个暂存区 | 发送能力只在本线程用，`Rc` 共享即可；暂存区直接 encode，回合边界整块并入写队列 |
| bad peer 的「写完再结束」由会话完成 | 会话撤回读意图后等 `flushed`，再上报 `Ended`；没有待写帧时由服务当场结束，与上游同一回调结束一致 |
| 已在写的 peer，本次派发的回包晚一个回合写出 | 字节次序不变，只是写的批次与时刻变了；列入第 9 节的对照表，用对比测试确认 client 侧看不出差别 |

dispatch 仍需要 driver 独占的 peer 表、进程和 job I/O（`connection::dispatch`、`client_dispatch`、identify 的 TTY 安装），所以帧
派发留在 driver 的 peer 阶段，会话只负责读的节奏；这些所有者在「其余资源」和「收尾」两步离开 driver 后，派发才能移进会话。

图 8-7：定时图：回包与它引出的 `MSG_EXIT` 何时写出（横向是时间，每行一种情形）

| 情形 | 回合 N：peer 阶段 | 回合 N：client 维护 | 回合 N+1：peer 阶段 |
|---|---|---|---|
| 迁移前，peer 原本没在写 | 读 → 派发，回包留着 | 排进 `MSG_EXIT` | 回包和 `MSG_EXIT` 一次写出 |
| 迁移前，peer 原本在写 | 读 → 派发 → 一次写出旧回包与本次回包 | 排进 `MSG_EXIT` | 写出 `MSG_EXIT` |
| 现在 | 写出旧回包 → 读 → 派发，回包进暂存区 | `MSG_EXIT` 进暂存区，回合结束并入写队列 | 本次回包和 `MSG_EXIT` 一次写出 |

### 8.7 例子：前台 run-shell

现在：一次前台 run-shell 分成四段，跨三个阶段，靠 key 和 owner 表把它们接起来（调用链见图 1-2）。

```rust
// 1. exec, command-queue phase: soma-handlers/src/flow/run_shell/run_shell.rs:148-163
let key = run_shells.insert(RunShellState::new(RunShellInit { client, command, prepared, cwd, item, target, pane, flags }));
timers.arm(key, RunShellTimer::Start, deadline_order, timers.now() + start_delay);
Ok(if wait { QueueFlow::Wait } else { QueueFlow::Normal })

// 2. timer phase: run_shell.rs:210-283, look the request up again, then launch with an owner tag
if run_shells.get_mut(due.owner).is_some() {
    cmd_run_shell_start(command, due.owner, io);         // launch_run_shell_job(.., JobOwner::RunShell(key), ..)
}

// 3. signal phase, then job phase: soma-job/src/job_registry.rs:318-454
job.set_child_reaped(true);                              // job_check_died
let ready = job.terminal().is_some() && job.child_reaped();   // drive_job, polled every turn

// 4. dispatch by owner: soma-handlers/src/jobs.rs:66-103, then run_shell.rs:357-437
match owner {
    JobOwner::RunShell(key) => run_shell::complete(command, &output, status, key),   // print, status, continue_item
    JobOwner::IfShell(key) => cmd_if_shell_callback(status, key, command),
    JobOwner::FormatJob(key) => format_jobs::apply_complete(command, key, output),
}
```

第三版：完整代码见 6.2 的 `run_shell` 与 `run_shell_job`，上面四段变成一个函数里的四行：

```rust
cx.timer(req.start_at(), req.order()).await;             // 2. the start timer
let job = jobs::start(&req)?;                            // 2. launch; failure returns the error
let done = job.finished().await;                         // 3. output drained and child reaped
report(&req, &done);                                     // 4. print lines and exit status; returning continues the item
```

| 变化 | 为什么 |
|---|---|
| 注册表 `run_shells` 和它的 key 消失 | 状态在 future 里，future 本身就是「这一次 run-shell」，不用拿 key 找回自己 |
| 定时器到期后「再按 key 查一次还在不在」消失 | future 被丢弃就不会再醒；还能醒来就说明它还活着 |
| `JobOwner` 分派消失 | job 不需要知道谁在等它，等它的 future 会被直接唤醒 |
| 失败路径集中 | 今天启动失败要在 `cmd_run_shell_start` 里手工报告、`continue_item`、release；第三版用 `?` 返回，执行器调用同一个 `item.report` 再让 item 继续，守卫负责释放 |
| 完成时的打印换了阶段 | 从 job 阶段移到命令队列排空时（队列走到这个 item），列在第 9 节的对照表里 |

### 8.8 例子：job 完成

现在：「输出读完」和「子进程已回收」是两个标志，由两个阶段分别写；`drive_job` 每回合对每个 job 检查一遍组合，还要防交付途中被重入。

```rust
// soma-job/src/job_registry.rs:318-346, signal phase
pub fn job_check_died(jobs: &mut JobRegistry, pid: u32, status: WaitStatus) {
    job.set_status(status.raw());
    job.set_child_reaped(true);
    job.set_pid(None);
    if job.terminal().is_some() {
        job.set_state(JobState::Closed);
    } else {
        job.set_state(JobState::Dead);
    }
}

// job_registry.rs:413-454, job phase, for every job every turn (abridged)
pub fn drive_job(jobs: &mut JobRegistry, resources: &mut IoResources, id: JobId) -> Option<JobDrive> {
    if jobs.complete_in_flight.contains(&id) {           // a completion is being delivered right now
        return None;
    }
    if resources.has_task(source) {                       // the transport task has not been joined yet
        return None;
    }
    if !(job.terminal().is_some() && job.child_reaped()) {
        return None;
    }
    jobs.prepare_complete(id).map(JobDrive::Complete)
}
```

图 8-8：状态图：今天的 job（`terminal`、`child_reaped`、`complete_in_flight` 合起来表达，`drive_job` 每回合轮询）

```mermaid
stateDiagram-v2
    state "运行" as Running
    state "输出已终止" as Terminal
    state "已回收" as Reaped
    state "两者都有" as Ready
    state "交付中" as Delivering
    [*] --> Running
    Running --> Terminal: 传输终止
    Running --> Reaped: job_check_died
    Terminal --> Ready: job_check_died
    Reaped --> Ready: 传输终止
    Ready --> Delivering: drive_job 轮询到
    Delivering --> [*]: finish_job_complete
```

与图 6-7 对照：前四个状态是同一件事，今天靠两个标志手写，第三版由 `join` 维护；「交付中」只为防重入存在，第三版没有。

第三版：两件事各是一个 future，「都到齐」就是 `join`。

```rust
/// Job completion: output drained AND child reaped (upstream JOB_DEAD / JOB_CLOSED, job.c:339-384).
async fn finished(job: &Job) -> JobDone {
    let (output, status) = join(job.drain_output(), job.child.wait()).await;   // child: ChildWait
    JobDone { output, status }
}

// signal phase: reap every exited child once, as upstream server_child_signal does
while let Some((pid, status)) = reap_any_child() {        // waitpid(-1, WNOHANG); stopped children get SIGCONT as today
    io.complete_wait(pid, status);                        // wakes whoever awaits child.wait()
}
```

| 变化 | 为什么 |
|---|---|
| `JobState` 与 `child_reaped`、`terminal` 两个标志消失 | 两件事谁先到都一样，`join` 直接表达「都到齐」，不用把四种组合编码成状态 |
| `drive_job` 每回合轮询消失 | 两个 future 都完成时任务才被唤醒；没有事发生就没有代码运行 |
| `complete_in_flight` 消失 | 它防的是交付途中被重入地再次驱动；唤醒只入队，不会重入 |
| 等传输任务 join 消失 | job 的流在资源表项里，由读写循环服务，没有单独的传输任务要 join |

### 8.9 例子：pane 的关闭、respawn 与 pipe-pane

现在：「关完之后做什么」先存成枚举，屏障自己的进度存成标志位，每回合推进一次；屏障完成后再 `match` 一遍枚举。

```rust
// soma-mux/src/window/pane_close_set.rs:20-34: the work to run after the close, stored as data
pub enum PaneCloseAction {
    ServerDestroy { notify: bool },
    Reclaim,
    Respawn(OwnedRespawnRequest),
    PipeClose,
    PipeCommand(PipeCommandRequest),
}

// pane_close_set.rs:64-120: the barrier's own progress, stepped again every turn
pub struct PaneCloseSet { pane: PaneKey, close_pty: bool, close_pipe: bool, started: bool, failure_reported: bool }

// soma-handlers/src/pane_lifecycle.rs:121-170: once the barrier is done, match the action again
match action {
    PaneCloseAction::ServerDestroy { notify } => /* … */,
    PaneCloseAction::Reclaim => destroyed = true,
    PaneCloseAction::Respawn(request) => /* … */,
    PaneCloseAction::PipeClose => /* … */,
    PaneCloseAction::PipeCommand(request) => /* … */,
}
```

图 8-9：活动图：今天的关闭屏障怎样推进

```mermaid
flowchart TB
    START((动作入队))
    TURN{"轮到这个 window？"}
    STEP["PaneCloseSet 开始或推进"]
    DONE{"已退役？"}
    REPORT["失败时只报告一次"]
    RETRY["下一回合再推进"]
    TAKE["取出 endpoint"]
    MATCH["按 PaneCloseAction 分派"]
    STOP(((完成)))
    START --> TURN
    TURN -->|否| RETRY
    TURN -->|是| STEP
    STEP --> DONE
    DONE -->|否| REPORT
    REPORT --> RETRY
    RETRY --> TURN
    DONE -->|是| TAKE
    TAKE --> MATCH
    MATCH --> STOP
```

第三版：每个动作是一个流程函数，「关完之后做什么」就写在 `.await` 的下一行。

| `PaneCloseAction` | 第三版 |
|---|---|
| `ServerDestroy { notify }` | `destroy_pane`（6.3）：关作用域，关 PTY 与 pipe，再做 server 侧销毁与通知 |
| `Reclaim` | `reclaim_pane`：关 PTY 与 pipe，再回收保留的存储 |
| `Respawn(request)` | `respawn_pane`：只关 PTY，pipe 不动，再启动 |
| `PipeClose`、`PipeCommand(request)` | `pipe_pane`：关旧 pipe，有新命令就启动 |

```rust
/// respawn-pane: only the PTY is replaced; pipe-pane keeps running (C spawn_pane()).
async fn respawn_pane(cx: ServerCx, pane: PaneKey, request: RespawnRequest) -> CmdResult {
    let _turn = cx.lifecycle_slot(pane.window()).await;     // actions on one window stay serialized, FIFO
    cx.close_scope(Scope::PaneOutput(pane));
    take_pty(cx.mux(), pane).close(cx.io(), CloseMode::Discard).await;
    spawn_pane(cx, pane, request)
}

/// pipe-pane: close the old pipe, then start the new command if there is one.
async fn pipe_pane(cx: ServerCx, pane: PaneKey, command: Option<PipeCommand>) -> CmdResult {
    let _turn = cx.lifecycle_slot(pane.window()).await;
    if let Some(old) = take_pipe(cx.mux(), pane) {
        old.close(cx.io(), CloseMode::Discard).await;
    }
    match command {
        Some(command) => start_pipe(cx, pane, command),
        None => Ok(()),
    }
}
```

| 变化 | 为什么 |
|---|---|
| 「关完之后做什么」不再存成枚举 | 后续代码就在 `.await` 下一行；不用先存数据、屏障完成后再分派一遍 |
| `started`、`failure_reported` 消失 | 进度是 future 的状态；关闭不会失败，没有「报告一次、下回合重试」 |
| 「PTY 先于 pipe」「respawn 保留 pipe」从开关变成代码 | `close_pty = false`、`keep_pipe()` 这类开关不再需要，关哪个、按什么次序关直接写在流程里 |
| 同一 window 的动作仍然串行 | 今天靠 window 上的生命周期队列；第三版每个流程开头排队（`lifecycle_slot`，先进先出），次序不变 |
| 流程期间的 pin | 由流程持有的守卫表达（`_turn` 与 `take_*` 返回的值），流程结束或被取消时释放 |

### 8.10 例子：driver 的等待

现在：先查五种「已有工作」的旁路，再在一个 `poll_fn` 里轮询 11 个唤醒源；每加一类资源都要改这里。

```rust
// soma-app/src/driver.rs:621-707 (abridged)
pub(crate) async fn wait_for_progress(&mut self) -> io::Result<()> {
    if io.core_turn_requested
        || io.core.deferred_free_turn_cutoff(1) != 0
        || io.core.has_file_done()
        || io.core.has_format_start()
        || io.core.has_job_request()
    {
        io.core_turn_requested = false;
        return Ok(());
    }
    poll_fn(|context| {
        let signal = signals.poll_progress(context);
        let deadline = /* earliest domain timer */;
        let pending_work = io.core.poll_pending_work(context);
        let task = io.poll_task_completion(context);
        let data = io.poll_data(context);
        let accepted = io.poll_accepted(context);
        let tty = io.poll_tty(context);
        let job = io.poll_job(context);
        let file = io.poll_file(context);
        let endpoint = io.endpoint_ready.poll_ready(context);
        let peer = io.peer_ready.poll_ready(context);
        /* ready if any of the eleven is ready */
    })
    .await
}
```

第三版：任何唤醒都进调度器的收件箱，driver 只等三样。

```rust
async fn wait_for_progress(&mut self) -> io::Result<()> {
    poll_fn(|cx| {
        if self.scheduler.has_runnable() {                  // an I/O loop, a condition, a timer or a join woke a task
            return Ready(Ok(()));
        }
        self.scheduler.set_role_waker(cx.waker());          // the next wake requests a turn
        let signal = self.signals.poll_progress(cx);
        let timer = self.poll_earliest_timer(cx);            // domain timer tables, unchanged
        if signal.is_ready() || timer.is_ready() { Ready(Ok(())) } else { Pending }
    })
    .await
}
```

| 变化 | 为什么 |
|---|---|
| 五个旁路检查消失 | 它们都是「同步代码留下了工作」；第三版留下工作的方式是唤醒一个任务，收件箱非空就是同一个意思 |
| 九个 channel 与就绪队列的 poll 消失 | 读写循环、条件、定时器、任务结束都通过 waker 进收件箱；资源种类再多，driver 也只看收件箱 |
| 信号与领域定时器保留 | 它们不是任务：信号要在信号阶段计数派发，领域定时器表有自己的「(到期时刻, 次序)」规则 |

## 9. 必须保持的语义（tmux 前端）

- 读一次 → 消费 → 维护 → 再读（上游 disable/enable）：没有挂着的 `read` 就不读。
- 数据先于 EOF；终止前的字节全部交付才认定来源结束。
- `%begin`/`%end` 块只结束一次：命令返回，或命令 `cx.wait` 一个未就绪的源；之后的错误在块外报告。普通 `.await` 不结束块（6.2）。
- 被唤醒的等待命令在同一次排空里、按全局队列再逐 client 的次序继续（上游 `cmdq_continue` 加 `server_loop`）。
- 阶段次序与配额；定时器派发冻结 revision 截断。
- peer 一次服务的 读 → 逐帧派发 → 退役 → 写；本次派发新排的帧下一轮发（图 6-1）。SCM_RIGHTS 帧与 fd 同生同灭，首次成功发送后不再重复附带。
- pane 入口日志的多消费者取模偏移、`CONTROL_BUFFER_LOW` 背压、pipe-pane 的独立偏移。
- 关闭次序：程序记录 → 字节流 → 编辑器；respawn 保留 pipe；window respawn 第一个 pane 保留 pipe。
- TTY 恢复的写序列与 termios 次序。
- 内存：现有交接字节与条数的上界不变。

迁移时要逐项对照 C tmux 验证的次序变化：

| 变化 | 现在 | 第三版 | 判断 |
|---|---|---|---|
| run-shell 完成时的打印 | job 阶段（`dispatch_jobs` 里的 `run_shell::complete`） | 命令队列排空走到这个 item 时 | 同一回合内，预期不可见；用对比测试确认 |
| run-shell 启动 job | 定时器回调里立即启动 | 定时器派发后的第二次排空走到这个 item 时 | 同上 |
| 不可 poll 文件的写 | client 文件在回合内同步写；control stdout 的普通文件在入队时同步写 | `BlockingFdStream` 由读写循环在阶段内同步写 | 与上游一样排队后由事件循环写出；写错误仍在同一次写里报告。control 对固定 C tmux 的 stdin/stdout 重定向到文件对照一致 |
| 已在写的 peer，本次派发排的回包 | 与这次服务的写一起写出（同一回合） | 回合边界并入写队列，下一回合读写循环写出 | 字节次序不变，写的批次变；peer 迁移时 `tests/diff` 的 smoke 与 cmd 对照对固定 C tmux 输出一致，上游回归 216 项通过 |

## 10. 容错

| 故障 | 处理 | 保证 |
|---|---|---|
| IO 错误（EIO、EPIPE、对端关闭） | 表项锁存终止原因，操作以 `Eof` 或错误结束；先交付数据再报 EOF | 不 panic，不丢数据 |
| 对端违反协议、解码出错 | peer 会话结束 → client 作用域关闭 → RAII 清理 | 只影响这个 client |
| 子进程退出或被信号杀死 | 信号阶段集中回收，完成 `wait` | 不留僵尸 |
| 慢消费者 | 不发起下一次 `read`；control `%pause`、tty 丢弃后重画是领域策略 | 无损背压 |
| 取消（client 断开、kill-server、pane 销毁） | 关闭作用域；「两个 `.await` 之间是原子的」保证每个 `.await` 前状态一致；成对的动作用守卫表达 | 任何 `.await` 处取消都安全 |
| 等不到的操作（任务卡住） | 随作用域关闭取消；census 列出它在等什么 | 可以观察，不会永久泄漏 |
| 饥饿 | 每阶段配额；读写循环每回合最多服务一次 | 不卡住 |
| 重入 | 唤醒只入队 | 不存在 |
| bug（不变量被破坏） | `expect` 后 panic，角色退出 | 不吞错误 |
| 资源泄漏 | witness/census 计数；测试断言作用域关闭后计数归零 | 不泄漏，且可验证 |

图 10-1：故障只在自己的作用域里传播

```mermaid
flowchart TB
    SERVER["server（不受影响）"] --> CA["client A（不受影响）"]
    SERVER --> CB["client B：协议出错"]
    SERVER --> PANE["pane %1（不受影响）"]
    CB --> PS["peer 会话：解码失败，返回错误"]
    CB --> CT["control 会话：随作用域取消"]
    CB --> IT["队列 item：随作用域取消，pin 由守卫释放"]
    style CB fill:#fdd
    style PS fill:#fdd
    style CT fill:#fee
    style IT fill:#fee
```

## 11. 扩展

### 11.1 多线程：单写者核心 + 分片

图 11-1：以后的分片（现在不实现）

```mermaid
flowchart TB
    IP["IO 分片 ×N：读写循环与流"]
    IN["核心：收件阶段定次序"]
    PH["核心：各阶段"]
    PARSE["计算分片：按 pane 解析"]
    RENDER["计算分片：按 client 渲染"]
    IP -->|完成与 Bytes 块| IN
    IN --> PH
    PH -->|写入 Bytes 块| IP
    PH -.->|以后外移| PARSE
    PH -.->|以后外移| RENDER
```

IO 分片负责读写与编解码，完成经 `Send` 的 waker 交给核心；核心是单写者，次序在收件阶段确定；解析与渲染以后可以外移到计算分片。

| 工作 | 能否并行 | 去处 |
|---|---|---|
| IO：读写、编码解码 | 能，按资源拆 | IO 分片 |
| 终端解析 | 能，按 pane 拆 | 计算分片 |
| 渲染 | 能，按 client 拆 | 计算分片 |
| 模型变更与命令 | 不能 | 核心分片，单写者 |

- 次序在事件进入核心时确定，记下进入次序就能重放。参照 Seastar/Glommio 的 shared-nothing 分片与 LMAX 的单写者原则。
- 每个线程一套调度和一张资源表；任务与规则的代码不变。`Bytes` 本来就是 `Send` 的共享块。
- **以后要定的语义问题**：tmux 的命令会在同一轮里同步读屏幕状态（`capture-pane`、`#{cursor_x}`）。解析器要么留在核心，要么移到计算分片、
  tmux 前端在命令阶段前设屏障等它追平。开始做多线程时再决定。

### 11.2 多协议：tmux 是一个前端

图 11-2：多前端与事件

```mermaid
flowchart TB
    TF["tmux 前端"]
    HF["以后：HTTP、SSE 前端"]
    WF["以后：WebSocket 前端"]
    OPS["应用操作"]
    MODEL["核心：模型与规则"]
    EV["领域事件流"]
    TF -->|命令语言| OPS
    HF -->|类型化请求| OPS
    WF -->|类型化请求| OPS
    OPS --> MODEL
    MODEL --> EV
    EV -->|通知与 %pause| TF
    EV -->|SSE 事件| HF
    EV -->|WS 消息| WF
```

tmux 前端包括 cmdq、control、imsg。应用操作以后按需抽取：建 session/pane、发送输入、resize、订阅。领域事件按核心次序发布，
各前端用自己的格式编码、用自己的背压策略（tmux 前端是 `%window-add` 这类通知与 `%pause`）。

- **入站**：每个连接一个会话任务，把报文翻译成操作。`CmdCx`、`%begin`/`%end` 只属于 tmux 前端。
- **出站**：领域通知（现在的 hook 与 notify，在 soma-events）按核心次序发布；各前端订阅后用自己的格式编码、用自己的背压策略。
- **非 tmux 行为**：放进新操作、新前端。tmux 前端始终按基线行为；确实要改 tmux 前端的行为就记进 `DIFF.md`。

### 11.3 现在定死的接缝与推迟的事

| 现在定死（以后改代价很高） | 推迟（只留接缝） |
|---|---|
| 单写者核心，次序在入口确定 | IO 分片、计算分片 |
| 资源层、调度层不含协议与 tmux 语义 | 新前端、应用操作层、事件订阅 API |
| 流走 `AsyncRead`/`AsyncWrite`，编解码走 `Decoder`/`Encoder`，缓冲用 `BytesMut` | TLS、WebSocket、HTTP 的接入 |
| `Ref<K>` 可 `Copy + Send`；waker 是 `Send + Sync`（`async-task` 本来就要求）；不用 `thread_local` 或全局变量访问核心 | io_uring（tokio-uring 的类型不是 `AsyncRead`，要另配适配器） |
| 每个 pane 的屏幕与解析状态、每个 client 的渲染状态是独立持有的记录 | 解析器的位置（11.1） |

产品边界：根 `AGENTS.md` §1 现在写「用户可见语义以固定 tmux 基线为准」。多协议与非 tmux 行为是长期方向，本稿只为它留接缝；真正开工
某一项时再改 `AGENTS.md`。

## 12. 模式、惯用法与 SOLID

### 12.1 设计模式

| 模式 | 用在哪 | 为什么合适 |
|---|---|---|
| Proactor（接口）加 Reactor（实现） | 操作与读写循环 | 写代码的人只见完成，就绪留在读写循环里（同 Boost.Asio） |
| Adapter | `PtyStream`、`FdStream`、`PeerSocket` | 把 fd 适配成标准的 `AsyncRead`/`AsyncWrite` |
| Pipes and Filters | TLS、WebSocket、HTTP 层层套在流上 | 生态库就是这样组合的（图 4-3） |
| Strategy | `Decoder`/`Encoder` | 同一个读写循环和日志，换编解码就换协议 |
| 函数式核心、命令式外壳 | 领域规则与任务 | 规则不碰 IO，可以纯测 |
| 监视器 / 条件变量 | `Condition` | 先查谓词再等，不丢唤醒 |
| 协作式确定性调度、按类分队列 | 阶段 | FoundationDB Flow、Glommio task queue；固定次序满足「次序确定」 |
| 结构化并发 | 作用域 | Trio nursery；取消有明确边界 |
| 观察者 | 领域事件到各前端 | 每个前端自己编码、自己背压 |
| Command（写队列） | `write` 入队 | 发起与执行分离，不阻塞领域代码 |

### 12.2 Rust 惯用法

| 惯用法 | 落点 |
|---|---|
| 所有权与 RAII | `Handle<K>` 唯一所有，丢弃即关闭；pin 守卫；`Drop` 只把释放推进 `DeferredFrees` |
| 消费型 API | `close(self, ..)` 拿走所有者，关闭后无法再写，编译期保证 |
| newtype 加 `PhantomData<fn() -> K>` | 种类标记；`Copy`，不影响 `Send` 与型变 |
| 让非法状态无法表示 | 只有 `Port<Pty>` 能设窗口尺寸、只有 `Port<Tty>` 能改 termios、只有 `Port<Socket>` 能带 fd（4.1「种类与能力」） |
| Parse, don't validate | 命令在边界上把参数解析成 `RunShellRequest` |
| 错误即值 | 操作返回 `io::Result`，用 `?` 传播；不 panic、不 `catch_unwind` |
| 复用标准件 | `AsyncRead`/`AsyncWrite`、`poll_read_buf`/`poll_write_buf`、`Decoder`/`Encoder`、`BytesMut`/`Bytes`、`duplex` 与 `tokio-test` 做测试替身 |
| `#[must_use]` | 句柄、`close` 的 future、`CmdResult` |
| lint 当护栏 | `await_holding_refcell_ref` 设为 deny；`large_futures` 检查任务大小 |

**trait 与 `async fn` 的规则**：

1. 变化点用标准 trait：流用 `AsyncRead`/`AsyncWrite`，协议用 `Decoder`/`Encoder`。
2. `async fn` 写在具体类型和具体函数上：`Io` 的操作、命令、会话、流程。
3. 同一个 async 行为有两个及以上实现、且调用方要以泛型方式 await 时，才用原生 `async fn` in trait（Rust 1.75 起稳定）；默认静态分派，
   需要 `dyn` 的边界用 dynosaur 生成包装，需要 `Send` 变体时用 rust-lang 的 `trait_variant::make`。
4. 不用 `async-trait` crate：它每次调用都装箱。

### 12.3 SOLID

| 原则 | 结论 | 说明 |
|---|---|---|
| S 单一职责 | 满足 | fd 接入 → runtime；IO 语义 → 资源；次序 → 调度；tmux 流程 → 前端与反应；模型 → 领域 |
| O 开闭 | 满足，阶段刻意封闭 | 新流、新协议、新等待命令都不改调度器和读写循环；阶段集合是语义，加阶段必须是有意的决定 |
| L 里氏替换 | 满足 | 任何 `AsyncRead + AsyncWrite` 都能交给读写循环；`duplex` 与真实 fd 对读写循环来说没有区别 |
| I 接口隔离 | 满足 | 字节读写是 `ByteStream`；同步控制按种类出现（`Port<Pty>`、`Port<Tty>`、写半关只在 `Fd`/`Socket`），带 fd 的读写只在 `Port<Socket>` 上 |
| D 依赖倒置 | 满足 | 领域与前端依赖 soma-resource、soma-turn；fd 只在 runtime |

## 13. 不采用的做法

| 做法 | 原因 |
|---|---|
| 每资源一个任务加 channel、逐块拷贝（Zellij、rmux 式） | 每条消息一次拷贝，次序要跨任务另证；Tokio native 计划 §2.7 已实测更慢。本稿的读写循环与所有者同阶段、零拷贝，没有 channel |
| `Arc<Mutex>` 共享状态（WezTerm、rmux、quinn、h2 式） | 有锁，次序不确定，违背「次序确定」「单一所有者」 |
| 有损环、断开慢消费者（rmux `Gap`、Zellij 5000 条后断开） | 违背「无损背压」 |
| tower `Service` 进核心 | 请求/响应模型，不适合完成驱动；以后的请求/响应前端可以在前端内部用 |
| `Framed` 包住 tmux 的流 | `Framed` 自己拥有流与缓冲，只有单消费者；pane 日志是多消费者，imsg 要随帧带 fd。编解码用 `Decoder`/`Encoder` 直接解日志 |
| Tokio `LocalSet` 跑核心任务 | 不能控制阶段次序与配额 |
| 领域规则 async 化 | 规则不需要等待，只会带来借用问题 |
| `async-trait` crate | 每次调用装箱 |
| 第二版：事件推给 owner，经 owner 表路由 | 流程被切碎，需要路由表 |
| 第二版：`set_read` 开关读许可 | Reactor 味道；改为「有没有挂着的 `read`」 |
| 第二版：显式的后续工作加等待登记 | 一条命令散在多处；一个 async fn 从头读到尾 |
| 第二版：自定传输接口与编解码 | 用户在「标准 trait」决策里选了标准 trait，为 TLS、WS、SSE、HTTP 铺路 |

## 14. 同步 IO 的处置

| 类别 | 例子 | 处置 |
|---|---|---|
| 资源 fd 上的 ioctl | `TIOCSWINSZ`、`FIONREAD`、attached TTY 的 termios | 资源操作，fd 不出资源层 |
| 流式 fd 的读写 | client 文件流、client 运行期间写 stdout | 变成资源；不可 poll 的普通文件用 `BlockingFdStream`（阻塞核心线程，与上游相同，见第 18 节） |
| 有界本地普通文件 | 配置、prompt 历史、编辑器临时文件、`/proc`、hostname、glob | 保留同步（上游同样同步，体量有界），登记例外 |
| 诊断输出 | 日志文件、TTY 调试日志、probe 记录 | 保留同步，登记例外 |
| runtime 之外 | 启动、锁、daemon fork、usage/version、退出尾段的 stdout | 保留，登记例外 |
| tmux socket 的接入 | 创建、bind、listen、读凭据 | 保留在 transport：发生在 fd 进入资源表之前；accept 本身是资源操作 |
| 子进程 | fork、exec、子进程侧的 termios | 保留：是新进程上的 fd，不是角色的资源 |

规则：

- 领域、应用服务与前端只经资源层做 IO，不依赖 `soma-runtime`（Cargo 依赖边强制）；资源 fd 上的系统调用只在 runtime 的适配器里。
- 把 fd 登记到 Tokio reactor 是一个 `unsafe` 的 I/O 安全约定，只与「fd 怎么接到 Tokio 上」有关，所以只在 runtime 写一次，
  流与监听都经它，而不是归用到它的协议。
- fd 变成资源只有一个入口：角色装进资源表的打开器（4.2）。新的资源种类在打开器上加一个方法，领域不点名具体适配器。
- 资源 fd 上的同步控制按种类出现在 `Port` 上（4.1「种类与能力」），fd 不借出资源层。
- 新增一类例外，先在上表登记类别与理由。

## 15. 代价与风险

| 项 | 应对 |
|---|---|
| 新依赖 `tokio-util`、`bytes`、`async-task`、`tokio-test`（只作 dev），tokio 加 `io-util`、`fs` 特性 | 都是 Tokio 生态里成熟的标准件；用户已在「标准 trait」决策里选定 |
| 新 crate `soma-resource`、`soma-turn` | 划分见第 3 节 |
| 两条约定要改：`crates/soma-command/AGENTS.md` 的「不存闭包」；任务捕获 `Arc` 根 | 写明理由；根本来就是 `Arc` |
| pane 输出多一次任务调度（读写循环 → 所有者） | 按 Tokio native 计划 §2.7 的方法实测吞吐与延迟，有回退就把读写循环与 pane 会话合成一个任务 |
| 次序等价 | 阶段沿用现有次序；第 9 节列出的变化逐项与 C tmux 对比 |
| 取消安全要靠纪律 | 「两个 `.await` 之间是原子的」写进 `crates/AGENTS.md`；代码审查；测试在每个 `.await` 处注入取消 |
| 迁移期新旧并存 | 每迁完一类就删掉对应的旧机制 |

## 16. 迁移

迁移分八步，每步用一个关键词称呼。每一步结束时全树绿、行为不变、`just verify --full` 通过。

新基础设施随它的第一个生产使用方一起落地：根 `AGENTS.md` §4 要求项只在被别的 crate 使用时才 `pub`，所以不单独做「只建库、只写
测试」的一步。调度器每接管一个阶段，就在现有回合的对应位置加一个排空点；全部阶段接管后，收尾一步再把回合整理成阶段表。

图 16-1：迁移路线

```mermaid
flowchart TB
    BASE["地基：回合工具归入 soma-turn"]
    PANE["pane：调度器、资源层随 pane 落地"]
    CTRL["control：会话任务与关闭流程"]
    PEER["peer：PeerSocket 与 ImsgCodec"]
    REST["其余资源：job、文件、TTY、listener"]
    REAP["子进程等待：finished 是 join"]
    CMDS["会等待的命令：逐个改成 async fn"]
    CLOSE["收尾：阶段表与同步 IO 规则"]
    BASE --> PANE
    PANE --> CTRL
    CTRL --> PEER
    PEER --> REST
    REST --> REAP
    REAP --> CMDS
    CMDS --> CLOSE
```

| 步骤 | 内容 | 删除 |
|---|---|---|
| 地基 | 新建 `soma-turn`，把 runtime 的回合工具 `PendingWork`、`TurnQueue`、`TurnClock`、`DeferredFrees` 整体移入；lint `await_holding_refcell_ref` 设为 deny | runtime 里的这四个文件 |
| pane | `soma-turn` 加调度器、作用域、条件；新建 `soma-resource`（句柄、资源表、操作、读写循环，用 `duplex`/`tokio-test` 做确定性测试）；runtime 提供 `PtyStream`、`FdStream`；pane PTY、pipe 改成读写循环加会话任务，关闭改成 `destroy_pane` 这样的流程；mux、pane-io 不再依赖 runtime | `PaneCloseSet` 的推进、`EndpointOwner` 的 pane 与 pipe 变体 |
| control | control stdio 改成读写循环加会话任务，关闭改成 `stop_control` 流程；control 不再依赖 runtime | control 的关闭屏障、`ControlEndpoint`、control 自己的切行、`EndpointOwner` |
| peer | peer 迁到 `PeerSocket`、读写循环与会话任务，imsg 改成 `ImsgCodec` | `PeerLink` 的缓冲与编解码、peer 就绪队列、`PeerSender` outbox |
| 其余资源 | job 流（`FdStream`/`PtyStream`，读者与写者会话在 job 阶段）、client 文件流（`BlockingFdStream` 或 `FdStream`，文件阶段）、attached TTY 迁到资源表；listener 改成 `ListenerSession`（§4.2，不进资源表） | 4 对专用 channel、`DataEntry`、`flow/`、`EndpointReadyQueue` |
| 子进程等待 | 子进程的 `wait`；`job.finished()` 写成 `join` | `drive_job` 的轮询判断 |
| 会等待的命令 | 会等待的命令逐个改成 async fn，run-shell 先改；pin 改成 RAII 守卫；任务的定时等待走定时器表 | `Continuation` 里 owner 类的变体、后续工作表、`JobOwners`、手写 release |
| 收尾 | 回合整理成阶段表（图 5-3）；同步 IO 规则落地（第 14 节） | `server_loop` 与扫源码文本的次序测试、`Port::with_fd`、`FdControl`、runtime 里的 witness/census/trace/`Buffer` |

涉及热路径的「pane」「peer」两步另测吞吐与延迟，无回退才保留。

「其余资源」一步落地后（2026-11-03），soma-runtime 只剩流适配器、信号、runtime 构建、字节缓冲与诊断（witness、census、trace），
资源表与读写循环全部在 soma-resource，任务全部在 soma-turn 的调度器里。资源 census 随之只报有真实来源的计数：存活任务、
资源表项、描述符、反应堆注册与 payload（`docs/resource-witness-report.md`）。

「子进程等待」一步落地时（2026-11-03）改定：`Port<Child>` 实现为 `soma_resource::child_wait::ChildWait`，由
`Io::expect_child(pid)` 在启动时登记、信号阶段 `Io::complete_wait(pid, status)` 交付。子进程不是字节流，放进流表项会让表项一半
字段无意义，所以它在资源表里有自己的小表。job 的 `finished()` 是 `job-finish` 任务里 `join(reader, reaper)`，到齐后报告
`Finished`，角色的 job pass 按报告派发，不再逐 job 轮询。

## 17. 决策

| 决策 | 状态 |
|---|---|
| 资源层 1/4：job、文件流、TTY 也在回合内融合服务 | 已定：A 默认全部融合 |
| 资源层 2/4：imsg 解码放在协议 crate | 已定：A 协议 crate 解码 |
| 资源层 3/4：传输与编解码用标准 trait | 已定：B，落实在第 4 节 |
| 资源层 4/4：核心反应统一成按阶段调度的完成式任务 | 已定：A 统一成任务（取代原「命令在块外的后续工作要不要改写成 async」） |

agent 自定（2026-11-02，用户可改）：

- crate 划分：`soma-resource`、`soma-turn`、`soma-runtime` 三个概念各一个 crate（第 3 节）。
- `Handle<K>`/`Ref<K>` 加种类标记与能力 trait；所有者唯一，丢弃即关闭。
- 缓冲归资源，用 `BytesMut`；消费接口与缓冲类型无关。
- 读写循环是通用任务，对任意 `AsyncRead + AsyncWrite` 工作；任务只在家阶段运行。
- 不可 poll 的文件流用 `BlockingFdStream`，不用 `tokio::fs::File`（2026-11-02 实施 LIA-604 时改定）：后者把写错误推迟到下一次调用才报告，与上游写回调的时机不同；代价与重评条件见第 18 节。
- 子进程不用 `tokio::process`：Soma 自己 fork（PTY、socket、pipe 三种启动），并用 `waitpid(-1)` 集中回收，与上游一致；Tokio 的子进程回收会和它抢退出状态。
- 诊断沿用 cfg 孪生钩子，不做 `Layer` 栈。
- `DeferredFrees` 移到 `soma-turn`；pin 改成 RAII 守卫。

以后再定：解析器放在核心还是计算分片（11.1）；第一个非 tmux 前端立项时改根 `AGENTS.md` 的产品边界（11.3）。

## 18. 设计取舍

每一行是一次取舍：选了什么、放弃了什么、换来什么、付出什么，以及出现什么信号时应该重新评估。

| 取舍 | 选了 | 放弃 | 得到 | 代价 | 何时重新评估 |
|---|---|---|---|---|---|
| 核心的并发方式 | 单写者核心 + 固定阶段 | 多线程共享状态（`Arc<Mutex>`） | 次序确定、可记录重放、模型不用锁 | 核心只用一个线程，计算要外移才能并行 | 核心线程的 CPU 成为瓶颈时，先把解析和渲染外移到计算分片（11.1），不给模型加锁 |
| 反应的写法 | 完成式 async 任务 | 事件加显式的后续工作 | 一条命令、一个会话、一个流程各是一个函数；没有路由表，没有重入 | 新依赖 `async-task`；取消安全靠纪律；future 的大小要盯 | 「pane」一步做完后，调度开销或取消问题实测难以控制时 |
| 任务在哪个阶段运行 | 家阶段：只看任务是谁 | 按唤醒来源决定阶段 | 次序不取决于谁唤醒了它，读代码就知道它何时运行 | 有的唤醒要等到下一回合 | 对比测试发现用户可见的次序差异时 |
| 流放在哪里 | 资源表项里，读写循环每次 poll 借用 | 由读写循环任务独占 | `Discard` 关闭当场关 fd，与上游 `window_pane_destroy` 同时；同步 ioctl 直接借用；`detach` 同步取回流 | 表项要擦除流的类型（`Box<dyn Stream>`） | — |
| 读写循环与会话 | 分成两个任务 | 每种流写一个合在一起的任务 | 一个通用读写循环服务全部流，会话只写协议逻辑 | pane 输出多一次任务调度 | 吞吐或延迟实测回退时，把读写循环与 pane 会话合成一个任务（第 15 节） |
| 流与编解码的接口 | `AsyncRead`/`AsyncWrite`、`Decoder`/`Encoder` | Soma 自定的传输接口 | TLS、WebSocket、SSE、HTTP 直接套用生态库；测试替身现成 | io_uring 要另配适配器；接口形状随 Tokio | 要接 io_uring，或 Tokio 换大版本时 |
| 缓冲类型 | `BytesMut`/`Bytes` | `Vec<u8>` | 切出 `Bytes` 跨线程共享不拷贝；与 tokio-util 直接配合 | 新依赖 `bytes`；扩容策略与 `Vec` 不同 | 内存实测超出现有上界时 |
| 写队列 | 无界，`write` 只入队 | 有界，写满就等 | `write` 永不等待，与 tmux 的 evbuffer 一致；背压策略在领域（`%pause`、tty 丢弃后重画） | 领域不执行策略，队列就会一直涨 | 出现没有背压策略的新写者（例如新前端）时，由它自己设上限 |
| tmux 流的分帧 | 读进日志，再用 `Decoder` 解 | `Framed` 包住流 | pane 日志多消费者共享；imsg 帧与 fd 配对 | 多一层「先读后解」的薄胶水 | 新协议是单消费者时，直接用 `Framed` 或生态库（图 4-3） |
| 资源的所有权 | `Handle` 唯一所有，丢弃即关闭 | 引用计数或显式 `close` | 不泄漏由类型保证 | `Drop` 不能 await，只能把关闭请求推进 `DeferredFrees` | Rust 有了 async drop 时 |
| 公平 | 读写循环每回合最多服务一次，每阶段配额 64 | 每个任务每回合最多运行一次；或一直跑到没有可运行的任务 | 与现在「一个 endpoint 一回合只服务一次」一致；所有者在同一阶段处理刚读到的数据，不多等一个回合 | 互相唤醒的任务会用掉配额，剩下的留到下一回合 | 回合数增多带来可测的延迟时，调配额，不取消这条规则 |
| 任务的定时等待 | 走领域定时器表（`cx.timer`） | `tokio::time::sleep_until` | 同刻到期按「(到期时刻, 次序)」唤醒；延迟为 0 也要等到定时器阶段，与上游 `event_active` 一致 | 定时器表要能唤醒任务，不只回调 | — |
| 不可 poll 的文件 | `BlockingFdStream`：读写循环在阶段内同步读写 | `tokio::fs::File`（阻塞线程池） | 与上游 `poll(2)` 事件循环同时机：写错误在同一次写里报告，`MSG_WRITE_DONE` 的 errno 与 C 一致；不多一个线程池 | 慢磁盘或网络文件系统会卡住核心线程 | 核心改成多线程时：worker 会 poll 到它，必须改用阻塞线程池（类名里的 Blocking 就是这个提醒） |
| 子进程 | 自己 fork，`waitpid(-1)` 集中回收 | `tokio::process` | 与上游一致；PTY、socket、pipe 三种启动都支持 | SIGCHLD 的处理自己写 | 不再需要 PTY 启动或 `waitpid(-1)` 的语义时 |
| 阶段集合 | 封闭，写在 soma-app 的阶段表里 | 可注册、插件式的阶段 | 次序是可审查的语义，一张表看完 | 加阶段要改 soma-app | 第二个前端需要自己的阶段时，作为有意的决定加 |
| 资源层的边界 | 只到字节与 fd，不懂帧 | 资源层带编解码 | 资源层与协议无关，新协议不改它 | 前端要自己调用 `decode`/`next_frame` | — |
| crate 划分 | 资源、调度、运行时各一个 crate | 一个大的运行时 crate | 依赖方向由编译器强制，领域碰不到 fd | 多两个 crate | 两个 crate 总是一起改时合并 |
| 诊断 | cfg 孪生钩子 | `Layer` 栈 | 普通构建零开销，签名一致 | 每个钩子写两份 | 诊断钩子明显增多时 |
