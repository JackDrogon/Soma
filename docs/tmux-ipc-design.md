# `soma-tmux-ipc`：独立的 tmux 私有协议 crate（设计稿第 4 版，实施中）

本文设计一个新的独立 crate `soma-tmux-ipc`。设计复审在第 3 轮结束（裁定见
`_ref/progress/server-api/README.md`），之后每个阶段实施完先过门禁，再做一次代码级复审。

- 起因（2026-10-21）：“设计一个全新的独立的 ipc 协议相关的 crate，叫做 tmux-ipc，这样除了 server 和
  client 之外其他人都不操作这个底层 ipc。”
- 命名（2026-10-21，阶段 1
  代码复审期间）：用户说明“这里只所用tmux-ipc是表示这是tmux-ipc的支持，之后这个repo需要实现类似rmux那种支持web的，所以会有其他协议”，
  并裁定“名字拉出来叫做soma-tmux-transport吧，现在的外部tmux-ipc也改成soma-tmux-ipc”。据此协议 crate
  为 `crates/soma-tmux-ipc/`（lib `soma_tmux_ipc`），传输上下文由 `src/ipc/`（soma-ipc）改为
  `src/tmux_transport/`（`soma-tmux-transport`，模块
  `crate::tmux_transport`）；下文统一用新名，引用用户原话与 HEAD 事实时保留旧名。以后的其他协议（如
  web）各建自己的协议与传输 crate，边界检查按协议族各列一组。
- 修订：第 2 版按第 1 轮 Oracle、Metis 复审修订（帧解码器留在 soma-tmux-transport，`soma-tmux-ipc`
  只放无状态规则）；第 3 版按第 2 轮复审修订——能力边界改为 “句柄不出所在
  crate”（§1、§5.1、§5.3、§6），消费者表改为可复跑的检索（§5.4），派工按文件所有权排（§10）；第 4
  版按第 3 轮复审修订——§1 给出能力的定义与两层保证，driver 的 peer 级操作只在 app
  内可见，句柄类型表只收 IPC
  自有类型（§5.3、§6），消费者盘点交给包含测试的编译（§5.4、§10），测试夹具的归属定死（§5.1）。类台账和甄别记录在
  `_ref/progress/server-api/`（`README.md`、`exploration.md` 的 2026-10-21 一节）。
- 与 [connection 设计稿](client-server-protocol-design.md) 的关系：那份稿子第 4
  节的“协议层”就是本文的 `soma-tmux-ipc`；它的入站分发和连接状态 不受影响；connection 入口拿 `Peers`
  的签名见 §5.1；两份计划的合并顺序见 §10。
- C 行号都指 `_ref/progress/upstream-sync/c-ref/95c1c3d7/`；Soma 行号指 2026-10-21 的工作区。

## 1. 目标与规则

**协议知识**：消息类型号、帧头布局与长度规则、描述符标记、协议版本规则、每种消息的载荷布局、发送前检查、接收方校验，以及帧和载荷的大小上限。
**传输句柄**：IPC 自有的类型 `Peers`（peer
表）、`PeerSender`（发送能力）、`PeerMessage`（收到的帧，可能带描述符）、`AcceptedConnection`、`AcceptedInput`
及其 channel；以及 IPC 拥有的通用 runtime 实例——监听 socket 资源、peer 就绪队列（类型是通用的
`UnixListener`、`EndpointReadyQueue`，pane 与 control 的 endpoint
也用，所以按实例而不是按类型保护）。两者合起来就是用户说的“底层 ipc”。

**能力**指以下任一效果：决定线上字节（构造、发送帧）、读取帧、取得 peer 的 socket
或描述符、按传输身份对某条连接做 I/O 或结束它。不属于能力的有两类：领域意图（“这个 client
丢失了”“让它 detach”），经 client/server 的语义接口表达；角色的回合步骤（推进
turn、在回合边界退休已丢失 client 的
peer、等待输出排空、角色关闭），只执行领域意图已经决定的效果。`PeerId` 是不带能力的身份。

**两层保证**：

- 生产代码：Cargo 依赖加 `pub` 接口。只有端点 crate 依赖 `soma-tmux-ipc` 和
  `soma-tmux-transport`；端点 crate 的 `pub` 项不交出句柄。各上下文 crate 里的 `pub(crate)` 只在本
  crate 可见，不构成生产出口。
- soma-unit 单 crate 构建里的测试代码：可见性边界仍以 crate 为单位，不另用 `pub(in crate::<ctx>)`
  收窄（用户 2026-10-21：“不要这么改”）；非端点上下文的测试不点名协议和传输项（§6
  的命名规则覆盖测试），需要真实连接的场景经 app 与 client 的测试夹具（§5.1），夹具签名只有领域值。

1. 协议知识只在 `soma-tmux-ipc` 里定义，只有一份。传输句柄的类型只在 `soma-tmux-transport` 里定义。
2. **端点**是能点名并持有这些东西的 crate：传输本身 `soma-tmux-transport`；server 侧的
   `soma-client`（server 侧 client 会话、两端共用的文件传输）、`soma-server`， 以及 connection
   设计稿通过后建立的 `soma-connection`；client 侧和组合根 `soma-app`（client 进程角色、server
   角色、driver）。
3. **句柄不出所在 crate。** 端点 crate 和 soma-runtime 的 `pub`
   接口在签名的任何位置——返回值、回调的参数、字段——都不交出传输句柄， 也不交出 peer 的资源 id 或
   epoch（否则经通用的 `IoResources::descriptor` 就能取到 socket）；句柄只在存放它的 crate 内部流动
   （`pub(crate)` 或更窄），或作为 driver 显式传给端点函数的参数。
4. **会产生传输效果的操作需要只有端点能给出的东西**：发送需要 `Outgoing`（只能由 `soma-tmux-ipc`
   的消息类型构造，只有端点依赖 `soma-tmux-ipc`）；接纳、杀掉、移除 peer 需要 `&mut Peers`（只有
   driver 持有，只作显式参数）。少数由命令间接触发、无法要求这些参数的操作是语义操作（例如 client
   丢失时关闭发送），列在 §5.3， 非端点上下文按名字禁止调用（§6）。
5. 其余上下文（command、ui、format、tty、control、events、mux 等）不能点名协议或传输类型；需要“让
   client 结束 attach”“告诉 client 已经 attach”时， 调用 client/server
   上下文的语义接口，参数是领域值。
6. 第 3–5 条由可见性、Cargo 依赖和两条边界规则保证（§6）。规则以编译器和 Cargo
   的解析结果为准——项由哪个 crate 定义、签名里的类型解析到哪个定义、Cargo
   实际解析出的依赖——不按源码写法判定；能力出口表（§5.3）是签名里看不出能力的语义操作的唯一事实源。

## 2. 现状：协议知识和传输句柄在哪里

| 位置                                                    | 内容                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | 问题                                                                                                                                                  |
| ------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------- |
| `crates/soma-process/src/protocol.rs`                               | `MessageType`、`PROTOCOL_VERSION`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             | soma-process 被 8 个 crate 依赖（format、server、emulator、control、client、command、mux、app），类型号因此对它们全部可见                             |
| `crates/soma-process/src/{process.rs,peer_sender.rs,process_io.rs}` | `Process`（C 的 tmuxproc：peer 表加日志、进程标题、信号、退出标记）、`Peer`、`PeerSender`、`check_version`；`ProcessIo::process()` 交出 `&mut Process`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | peer 是传输，却和进程角色状态、job/PTY 在同一个 crate；command 经 `CmdCtx::io()` → `ServerIo::process_io()` → `ProcessIo::process()` 就能 `kill_peer` |
| `src/tmux_transport/`                                   | 帧编解码 `codec.rs`（带 witness 记账）；`PeerMessage` 和 `identify_{string,i32,u64}`；`CommandMessage`；文件消息 `file_message.rs`；`PeerLink`；监听                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | 协议规则和传输混在一起                                                                                                                                |
| `crates/soma-command/src/`                                          | `attach.rs:14`、`new.rs:15`、`detach.rs:9` 各有 `pub use crate::process::MessageType;`；`attach.rs:124`、`new.rs:592` 调 `ClientView::send(MessageType::MSG_READY, &[])`；`attach.rs:266`、`detach.rs:35`、`interaction/mode/client.rs:169` 自己选 `MSG_DETACH`/`MSG_DETACHKILL`；`queue/queues.rs:56-65` 解构 `IncomingCommand` 并调 `CommandMessage::arguments()`                                                                                                                                                                                                                                                                                                                                                                                                           | command 直接操作协议                                                                                                                                  |
| 端点和 runtime 交出句柄的公开接口                       | `IncomingCommand { pub message: CommandMessage }`（`client_messages.rs:77-81`）；`Client::peer_sender()`（`client.rs:592`，`ClientView::send` 自己就以函数项 `self.read(Client::peer_sender)` 调用，`client_view.rs:458`）；`ClientView::take_loss_peer()`（`client_view.rs:187`）；`pub(crate)` 的 `Connection::take_peer`、`Client::connection_mut`、`ClientFile::peer`（`client.rs:193,426`、`client_file.rs:216`）；`IoContext::resources_and_peer_ready`（`runtime/io_context.rs:56`）；`ServerSocket::create_listener`（`server_socket.rs:40`，返回 `UnixListener`）；`RoleDriver::take_accepted`（`driver.rs:919`，`pub(crate)`）；带 `MessageType` 的 `Client::request_detach`、`detach_message`（`client.rs:1180,1486`）、`ClientView::send`（`client_view.rs:452`） | 任何能拿到 view、client、`IoContext` 的上下文都能用                                                                                                   |
| 其他上下文的测试                                        | `format/jobs/format_job.rs:464`、`format/expander.rs:3338`、`tty/client_tty/tty_driver.rs:533`、`command/session/new.rs:1135`、`ui/mode/client/client_mode_state.rs:618,676` 手拼 identify 帧、`AcceptedConnection`、直接 `Process::start` 或比较 `MessageType`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               | 测试也绕过 client 上下文                                                                                                                              |
| 载荷布局与上限                                          | “帧上限减帧头”在 `server/server_actions.rs:901`、`app/role/client/client_role.rs:1058`、`client/file/file_protocol.rs:8`、`process/peer_sender.rs:60` 各算一次；`MSG_EXIT` 只在 `server/client_loop.rs:688-714` 拼装；文件消息在 `client/file/` 里按整数数组拼；client 进程的 `client_exit_from_wire`、`client_exec_from_wire`、`client_flags_from_wire`（`client_role.rs:799-842`）                                                                                                                                                                                                                                                                                                                                                                                          | 同一事实多处定义                                                                                                                                      |
| `crates/soma-kernel/src/error.rs:2061`                              | `IpcError` 的 6 个变体                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | 协议的编解码错误放在共享内核里；其中 `ClientMessageInvalid` 还兼作“拒绝这个 peer”（重复 identify、TTY 资源登记失败）                                  |

`client/client.rs:3340-3353` 也拼了 `MSG_EXIT`
字节，那是测试里独立写出的期望值，不是第二份实现，保持不动。

基线问题（不属本设计）：`src/ipc/file_message.rs` 没有入库，而 HEAD（`7c1742f2`）的 `src/ipc/mod.rs`
已经声明了这个模块，干净检出编译不过（§11）。

## 3. 定位

### 3.1 只放无状态规则的协议库

`soma-tmux-ipc`
只放协议规定、不依赖任何运行时状态的东西：常量、帧头布局与长度规则、版本规则、每种消息的载荷编解码和发送前检查。
它不碰 socket、不碰事件循环、不打日志、不持有连接状态，也不做跨读的流处理。

切分的判据：**依赖 runtime 记账或连接状态的属于传输。** 按这条：

- 跨读拼帧头和帧体、按 `recvmsg` 批次绑定描述符、写队列、帧体和描述符的 witness，都依赖 soma-runtime
  的记账，留在 `soma-tmux-transport` （`src/tmux_transport/codec.rs` 的
  `PeerMessageCodec`、`PeerMessage`、`EncodedPeerFrame`、`ReceivedDescriptors`）；
- 分发和状态机属于两端（上一轮评审：“这些逻辑都在上层”）。

### 3.2 独立

- 不依赖任何 `soma-*` crate，只用 `std`，不依赖 tokio、rustix、bstr。
- 包名 `soma-tmux-ipc`、lib 名 `soma_tmux_ipc`（`soma-` 前缀按用户命名裁定；它仍不是上下文，不在
  `src/` 下）；`publish = false`；版本 `0.1.0`，不跟 workspace 版本走；`[lints] workspace = true`。
- `lib.rs` 写 `#![forbid(unsafe_code)]`、`#![warn(missing_docs)]`，由 `just lint` 的 `-D warnings`
  强制。
- 代码风格照 `crates/AGENTS.md` 的通用约束（`// Step N:`、链式不超过 3 段等）。`frame.rs` 是 imsg
  帧头规则的移植，带上 `src/tmux_transport/codec.rs` 头部的 OpenBSD imsg ISC
  声明；其余文件按所移植的 tmux 源文件带 tmux 的声明。
- 不提供测试构造器、`#[doc(hidden)]` 后门或测试用 feature（`cfg(test)` 不跨 crate；feature 在
  workspace 构建里会被合并打开，等于对所有 crate 公开）。

### 3.3 位置：`crates/soma-tmux-ipc/`

Soma 有三种编译根：各上下文 crate、把整棵 `src/` 编成一个 crate 的
soma-unit（`src/unit.rs`）、同样用 `#[path]` 编入全部上下文的 parser
bench（`benches/parser.rs`）。三者都按外部 crate 名 `soma_tmux_ipc::…` 引用它。`src/<dir>/`
是上下文，会被单 crate 形式编入、被 check.py 当上下文检查；`soma-tmux-ipc`
不是上下文，单元测试在它自己的 crate 里跑，所以放在新的顶层目录 `crates/`，作为 workspace 成员。

### 3.4 考虑过、不采用的形状

| 形状                                                                        | 不采用的原因                                                                                                                                                                                                                                                                                   |
| --------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 把 `soma-tmux-transport` 改名为 `soma-tmux-ipc`，并入 `process/protocol.rs` | 传输和 runtime 依赖一起进来，不独立                                                                                                                                                                                                                                                            |
| 只搬 `MessageType` 和几个常量                                               | 载荷布局和检查仍散在 client、server、app，边界只是名义上的                                                                                                                                                                                                                                     |
| 把帧解码器也搬进协议库（第 1 版）                                           | 描述符要跨读留在解码器里，只能把载体做成泛型 `D`，而生产上只有 `Descriptor<OwnedFd>` 一个实例，违反设计原则“单一实现绝不泛型化”（`design-principles.md:38`）；帧体 witness 要改成镜像；三个钉在 `src/tmux_transport/codec.rs` 的资源验收用例（`tests/e2e/resource_proofs.py:368-376`）要改登记 |
| 用一张“禁止调用的方法名”表守边界（第 2 版）                                 | 追不上调用语法：`ClientView::send` 自己就以函数项 `self.read(Client::peer_sender)` 取 sender。改为第 1 节第 3、4 条，由能力的提供方控制出口                                                                                                                                                    |
| 在 `soma-tmux-ipc` 里定义“全部消息”枚举                                     | 上一轮评审已否决：解码 match 一次、路由再 match 一次，加一种消息要改两处                                                                                                                                                                                                                       |
| 用 `trait Message` 统一各消息                                               | DDD 设计原则不加 trait；§4.4 用私有字段的 `Outgoing` 同样做到“类型号和载荷格式只写一处”                                                                                                                                                                                                        |

## 4. crate 结构与 API

### 4.1 文件

```text
crates/soma-tmux-ipc/
  Cargo.toml                package soma-tmux-ipc；无依赖；单元测试在本 crate 内
  src/lib.rs                crate 文档、两条 crate 属性、模块声明、公开导出
  src/message_type.rs       MessageType、PROTOCOL_VERSION、version_accepted        ← identify harness 的 PROTOCOL_SOURCE
  src/frame.rs              WIRE_HEADER_LEN、MAX_IMSGSIZE、IMSG_FD_MARK、MAX_PAYLOAD_LEN、FrameHeader、MalformedLength
                                                                                      ← identify harness 的 CODEC_SOURCE
  src/outgoing.rs           Outgoing
  src/payload.rs            PayloadError；C 字符串、本机字节序整数、文件结构头的读写（私有）
  src/message.rs            消息目录入口，导出下面四组
  src/message/identify.rs   建立连接：identify 消息
  src/message/command.rs    MSG_COMMAND，两个方向的 MSG_SHELL
  src/message/lifecycle.rs  其余调用：VERSION、READY、RESIZE、EXIT、EXITING、EXITED、SHUTDOWN、DETACH*、EXEC、LOCK、UNLOCK、SUSPEND、WAKEUP、FLAGS
  src/message/file.rs       9 种文件消息（tmux-protocol.h 的 msg_read_*、msg_write_*）
```

harness 匹配的四行声明（§8）在各自文件里恰好出现一次，不在注释、文档或测试里重复。

### 4.2 消息类型与版本

写法与现在相同：

```rust
/// upstream `enum msgtype` 的数值；从线上整数构造时只接受协议里有的号。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MessageType(u32);
impl MessageType {
    pub const MSG_VERSION: Self = Self(12);
    pub const MSG_IDENTIFY_FLAGS: Self = Self(100);
    // ……与现在 crates/soma-process/src/protocol.rs 相同的 41 个常量；C 已废弃的 103 照旧不收
}
impl From<MessageType> for u32 { … }
impl TryFrom<u32> for MessageType { type Error = u32; … }   // 未知的号原样返回给调用方

// 保留现有的 #[allow(clippy::unnecessary_cast, reason = …)]
pub const PROTOCOL_VERSION: u32 = 8 as u32;

/// upstream `peer_check_version()` 的判定：MSG_VERSION 本身，或帧头 peer_id 低 8 位等于协议版本。
pub fn version_accepted(header: FrameHeader) -> bool;
```

版本不符以后的动作（回 `MSG_VERSION`、杀 peer、本批剩余的帧不再派发，C
`proc.c:100-103`）属于传输，留在 soma-tmux-transport。

### 4.3 帧头

```rust
pub const WIRE_HEADER_LEN: usize = 4 * size_of::<u32>();
pub const MAX_IMSGSIZE: i32 = 16_384;
pub const IMSG_FD_MARK: u32 = 0x80000000;
/// 一帧载荷的上限：upstream imsg_compose 拒绝更大的载荷。
pub const MAX_PAYLOAD_LEN: usize = MAX_IMSGSIZE as usize - WIRE_HEADER_LEN;

/// struct imsg_hdr（POD）。阶段 2 起取代原传输里的 `PeerMessageHeader`，字段相同。
pub struct FrameHeader { pub message_type: u32, pub encoded_len: u32, pub peer_id: u32, pub process_id: u32 }
impl FrameHeader {
    /// 要发出的帧：peer_id 是 PROTOCOL_VERSION；encoded_len 在编码时由载荷长度得出。
    pub fn outgoing(message_type: MessageType, process_id: u32) -> Self;
    /// peer_id 的低 8 位：对端声明的协议版本（upstream `peer_check_version()` 只比这 8 位）。
    pub fn version(self) -> u32;
    /// 16 字节帧头：长度含帧头；带描述符时置 IMSG_FD_MARK。是否超限由调用方先判断。
    pub fn encode(self, payload_len: usize, descriptor: bool) -> [u8; WIRE_HEADER_LEN];
    /// 解析 16 字节：清掉标记后的长度必须在 [WIRE_HEADER_LEN, max_frame_len] 内；返回帧头和是否带描述符。
    pub fn decode(bytes: [u8; WIRE_HEADER_LEN], max_frame_len: u32) -> Result<(Self, bool), MalformedLength>;
}
```

- `PeerMessageCodec` 留在 `src/tmux_transport/codec.rs`，跨读拼装、可配置上限
  `with_max_frame_len`、描述符绑定、`encode` 生成 `EncodedPeerFrame`、 所有 witness
  都不动，只把读写帧头的几行换成调用上面两个函数。资源记账的来源和数值因此不变。只有一个变体、与
  `MalformedLength` 重复的 `DecodeErrorKind` 删除，`DecodeError` 只留 `consumed`。
- `PeerMessage` 留在 soma-tmux-transport，名字不变，帧头字段的类型换成
  `soma_tmux_ipc::FrameHeader`。它的 `identify_*` 在阶段 3 被类型化解码取代。
  `take_descriptor`（`peer_message.rs:63`，现为 `pub(crate)`）改为 `pub`，作为跨 crate
  取走随帧描述符的唯一出口（保留 witness）；`receive_descriptor` 搬进 soma-client 的 identify
  写入，改用这个出口。

### 4.4 消息类型的写法

- **每种消息一个类型**，名字取 C 的消息名（`MSG_LOCK` →
  `Lock`）。同一个号两个方向的载荷不同时分成两个类型：client 发的空载荷 `MSG_SHELL` 是
  `ShellRequest`，server 回的 shell 路径是 `Shell`。`MSG_DETACH`、`MSG_DETACHKILL` 载荷相同，合成
  `Detach { kill, session }`。
- **只写生产上确实存在的方向。** 有发送方才有 `encode`，有接收方校验才有 `decode`；不为对称补齐。
- **字段是线上的值**（POD，字段全 `pub`），借用调用方或帧的字节。**C
  字符串字段在两个方向都是不含结尾 NUL 的 `&[u8]`**：
  - 编码时补一个 NUL，字节与现在相同；“截到第一个 NUL”之类的语义留在调用点，保持现状（2026-10-22
    起统一用 `text::c_string_bytes`，原 `build_c_string` 已随 C 字符串清理删除）。
  - 解码时按 §4.5 那一行的前置条件校验（例如“非空且末字节为 NUL”），返回到第一个 NUL 为止的字节。
  - 需要以 NUL 结尾的指针时由 OS 边界现建：client 进程的 `dispatch_lock` 把解码出的字节交给
    `platform::system`（`crates/soma-platform/src/system.rs`），C 字符串只在那里当场构造。
- **发**：`fn encode(&self) -> Outgoing`，类型号写在这个函数里。`Outgoing` 的字段私有，crate
  外无法单独构造。
  发送前要检查长度、且检查发生在副作用之前的消息（`Lock`、`IdentifyEnviron`），载荷类型给
  `fn fits(&self) -> bool`，按布局计算，不分配； 其余发送点用 `Outgoing::fits()`。两者用同一个上限
  `MAX_PAYLOAD_LEN`。
- **收**：`fn decode(payload: &[u8]) -> Result<Self, PayloadError>`；`Detach` 是
  `decode(kind: MessageType, payload)`，`kill` 来自类型号； `Exit` 的解码结果是单独的
  `ExitUpdate`（§4.5）。
- **没有通用模板。** 每种消息的发送前检查、各接收状态的校验在 §4.5 逐行给出；C
  在某个状态不校验载荷的，端在那个状态就不调用 `decode`； C 从不校验的（`MSG_IDENTIFY_DONE`）没有
  `decode`。
- 不加 trait，不加“全部消息”的枚举。

锁屏的写法（检查和发送在两个地方，各自保持现在的位置）：

```rust
// soma-server ServerActions::lock_clients：检查 → 停 TTY → 暂存，顺序和位置不变（server_actions.rs:901-914）
if command.is_empty() || !message::Lock { command }.fits() {
    continue;
}
client_terminal::stop(server, key);
// ……暂存 command.to_vec()：从此不带 NUL，原来 909-910 行的 push(0) 删除

// soma-server maintain_client：TTY 挂起完成后发送，位置不变（client_loop.rs:416-428）
if let Some(command) = lock {
    let _ = client.send(message::Lock { command: &command }.encode());
}

// client 进程 dispatch_attached
MessageType::MSG_LOCK => {
    let Ok(lock) = message::Lock::decode(frame.payload()) else { fatalx!("bad MSG_LOCK string") };
    let command = CString::new(lock.command).expect("decoded C string has no NUL");
    // system(command.as_ptr())：SAFETY 注释随之更新，unsafe 计数不变
}
```

### 4.5 消息目录

- “接收”一列按接收方和状态写：server 侧“协议错误”指按 `server_client_dispatch` 的 `bad` 处理（现行
  Soma：记诊断后杀 peer）；client 进程分 **等待态**（`client_dispatch_wait`）和 **attached
  态**（`client_dispatch_attached`），“fatalx”的文案逐字照抄，attached 态没有 case 的消息落入
  `unknown message type` 日志后忽略（`client.c:805`）。
- “编码与发送前检查”一列写发送方的规则；C 位置写在格内。“C 字符串”指 §4.4 的约定。

**建立连接**（`identify.rs`；全部 client → server。发送：C `client_send_identify`；接收：C
`server_client_dispatch_identify`，`server-client.c:2790`。 identify 完成后再收到 identify
是协议错误，那是连接状态，由 server 端判）

| 号  | 消息                     | 类型                                 | 编码与发送前检查                                          | 接收（server）                                                       |
| --- | ------------------------ | ------------------------------------ | --------------------------------------------------------- | -------------------------------------------------------------------- |
| 100 | `MSG_IDENTIFY_FLAGS`     | `IdentifyFlags { flags: i32 }`       | 不编码：Soma 与 C 的 client 都不发它                      | 恰为 4 字节，否则协议错误                                            |
| 101 | `MSG_IDENTIFY_TERM`      | `IdentifyTerm { term }`              | C 字符串                                                  | 非空且末字节为 NUL，取到第一个 NUL；否则协议错误                     |
| 102 | `MSG_IDENTIFY_TTYNAME`   | `IdentifyTtyName { name }`           | 同 101                                                    | 同 101                                                               |
| 104 | `MSG_IDENTIFY_STDIN`     | `IdentifyStdin`                      | 空载荷，经 `send_with_descriptor` 带描述符                | 载荷为空，否则协议错误；描述符经 `PeerMessage::take_descriptor` 取走 |
| 105 | `MSG_IDENTIFY_ENVIRON`   | `IdentifyEnviron { entry }`          | C 字符串；`fits()` 不过就跳过这一条（C `client.c:482`）   | 同 101；“只收含 `=` 的条目”是 server 的语义                          |
| 106 | `MSG_IDENTIFY_DONE`      | `IdentifyDone`                       | 空载荷                                                    | 不校验载荷（C `server-client.c:2884-2890`），没有 `decode`           |
| 107 | `MSG_IDENTIFY_CLIENTPID` | `IdentifyClientPid { pid: i32 }`     | 4 字节                                                    | 恰为 4 字节，否则协议错误                                            |
| 108 | `MSG_IDENTIFY_CWD`       | `IdentifyCwd { cwd }`                | 同 101                                                    | 同 101                                                               |
| 109 | `MSG_IDENTIFY_FEATURES`  | `IdentifyFeatures { features: i32 }` | 4 字节                                                    | 恰为 4 字节，否则协议错误                                            |
| 110 | `MSG_IDENTIFY_STDOUT`    | `IdentifyStdout`                     | 同 104                                                    | 同 104                                                               |
| 111 | `MSG_IDENTIFY_LONGFLAGS` | `IdentifyLongFlags { flags: u64 }`   | 8 字节；client 连发两次（C `client.c:453-455`，端上照旧） | 恰为 8 字节，否则协议错误                                            |
| 112 | `MSG_IDENTIFY_TERMINFO`  | `IdentifyTermInfo { capability }`    | 同 101                                                    | 同 101                                                               |

**命令与 shell**（`command.rs`）

| 号  | 消息          | 方向 | 类型              | 编码与发送前检查                                                                                                                                                                                                                                                                                                | 接收                                                                                                                                                                                                                                                                                                                     |
| --- | ------------- | ---- | ----------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| 200 | `MSG_COMMAND` | c→s  | `Command`         | `Command::encode(&[&CStr]) -> Result<Outgoing, CommandTooLong>`：打包的 argv 超过 `MAX_IMSGSIZE - 4`（C `client.c:374`）或 argc 放不下时失败，client 报 “command too long”；编码成功但超过 `MAX_PAYLOAD_LEN` 的由发送受理拒绝，client 报 “failed to send command”（C `client.c:390`）。两段上限、两条文案都保持 | server：先查 client 是否正在退出（端上，先于解码）；不足 4 字节、或 argv 部分非空且末字节不是 NUL → `CommandDecodeError::Payload`（协议错误）；argv 解包失败 → `CommandDecodeError::Arguments`（排队 “command too long” 并让 client 退出）。零长度 argv 先查剩余切片再取下标（DIFF.md “空参数与零长度 argv 的边界处理”） |
| 209 | `MSG_SHELL`   | c→s  | `ShellRequest`    | 空载荷                                                                                                                                                                                                                                                                                                          | server：非空 → 协议错误                                                                                                                                                                                                                                                                                                  |
| 209 | `MSG_SHELL`   | s→c  | `Shell { shell }` | C 字符串                                                                                                                                                                                                                                                                                                        | 等待态：非空且 NUL 结尾，否则 fatalx “bad MSG_SHELL string”                                                                                                                                                                                                                                                              |

`Command::decode` 借用载荷，按顺序给出每个参数的字节串。打包规则与现在的
`src/tmux_transport/command_message.rs` 相同；argc 不超过 1000 的限制只在接收方。 参数来自
`&CStr`（`client_role.rs:578-583`），不可能含 NUL，所以没有“参数含 NUL”的编码错误。

**其余调用**（`lifecycle.rs`）

| 号      | 消息                                           | 方向 | 类型                                           | 编码与发送前检查                                                           | 接收                                                                                                                                                                                                                                                                              |
| ------- | ---------------------------------------------- | ---- | ---------------------------------------------- | -------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 12      | `MSG_VERSION`                                  | 双向 | `Version`                                      | 空载荷；由传输在版本不符时发                                               | client 等待态：非空 fatalx “bad MSG_VERSION size”；attached 态：unknown；server：不处理                                                                                                                                                                                           |
| 201/202 | `MSG_DETACH`/`MSG_DETACHKILL`                  | s→c  | `Detach { kill, session }`                     | 按 `kill` 选号；session 名为 C 字符串                                      | attached 态：`Detach::decode(kind, payload)`，非空且 NUL 结尾，否则 fatalx “bad MSG_DETACH string”；等待态：不解载荷，直接回 `MSG_EXITING`                                                                                                                                        |
| 203     | `MSG_EXIT`                                     | s→c  | `Exit { status: i32, message: Option<&[u8]> }` | `[int retval]`，有消息时再接消息加 NUL（C `server-client.c:2300-2312`）    | 两态都用 `Exit::decode`，结果是 `ExitUpdate { status: Option<i32>, message: Option<&[u8]> }`：长度 1–3 → fatalx “bad MSG_EXIT size”；不少于 4 字节取 retval；超过 4 字节时消息是第 5 字节到倒数第 2 字节、取到第一个 NUL，所以 5 字节载荷得到 `Some(b"")`（C `client.c:596-617`） |
| 204     | `MSG_EXITED`                                   | s→c  | `Exited`                                       | 空载荷                                                                     | attached 态：非空 fatalx “bad MSG_EXITED size”；等待态：不校验                                                                                                                                                                                                                    |
| 205     | `MSG_EXITING`                                  | c→s  | `Exiting`                                      | 空载荷                                                                     | server：非空 → 协议错误                                                                                                                                                                                                                                                           |
| 206     | `MSG_LOCK`                                     | s→c  | `Lock { command }`                             | C 字符串；`fits()` 在停 TTY 之前检查，发送在 TTY 挂起完成之后（§4.4 示例） | attached 态：非空且 NUL 结尾，否则 fatalx “bad MSG_LOCK string”                                                                                                                                                                                                                   |
| 207     | `MSG_READY`                                    | s→c  | `Ready`                                        | 空载荷                                                                     | 等待态：非空 fatalx “bad MSG_READY size”；attached 态：unknown                                                                                                                                                                                                                    |
| 208     | `MSG_RESIZE`                                   | c→s  | `Resize`                                       | 空载荷                                                                     | server：非空 → 协议错误                                                                                                                                                                                                                                                           |
| 210     | `MSG_SHUTDOWN`                                 | s→c  | `Shutdown`                                     | 空载荷                                                                     | attached 态：非空 fatalx “bad MSG_SHUTDOWN size”；**等待态用 `Exit::decode` 解**（C 与 `MSG_EXIT` 同一分支），1–3 字节报的是 “bad MSG_EXIT size”                                                                                                                                  |
| 211–213 | `MSG_OLDSTDERR`/`MSG_OLDSTDIN`/`MSG_OLDSTDOUT` | s→c  | 无，只有号                                     | —                                                                          | 等待态：报 “server version is too old for client”；attached 态：unknown                                                                                                                                                                                                           |
| 214     | `MSG_SUSPEND`                                  | s→c  | `Suspend`                                      | 空载荷                                                                     | attached 态：非空 fatalx “bad MSG_SUSPEND size”                                                                                                                                                                                                                                   |
| 215     | `MSG_UNLOCK`                                   | c→s  | `Unlock`                                       | 空载荷                                                                     | server：非空 → 协议错误                                                                                                                                                                                                                                                           |
| 216     | `MSG_WAKEUP`                                   | c→s  | `Wakeup`                                       | 空载荷                                                                     | server：非空 → 协议错误                                                                                                                                                                                                                                                           |
| 217     | `MSG_EXEC`                                     | s→c  | `Exec { command, shell }`                      | 两个 C 字符串相接：`command\0shell\0`                                      | attached 态：非空、NUL 结尾、第一个 NUL 之后还有内容，否则 fatalx “bad MSG_EXEC string”                                                                                                                                                                                           |
| 218     | `MSG_FLAGS`                                    | s→c  | `Flags { flags: u64 }`                         | 8 字节                                                                     | 两态：恰为 8 字节，否则 fatalx “bad MSG_FLAGS string”（C 文案如此）                                                                                                                                                                                                               |

**文件调用**（`file.rs`；s→c 的消息只在 client 进程等待态处理，attached 态是 unknown；c→s 的消息由
server 处理）

| 号  | 消息              | 方向 | 类型                                                   | 编码与发送前检查                                                                                                                                                                                                                                                                                                                             | 接收                                                                                                                                                                                    |
| --- | ----------------- | ---- | ------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 300 | `MSG_READ_OPEN`   | s→c  | `ReadOpen { stream, fd, path }`                        | `{ int stream; int fd; }` 加路径加 NUL；`Outgoing::fits()` 不过时本地以 `E2BIG` 完成（`client_files.rs:837`）                                                                                                                                                                                                                                | 不足 8 字节 fatalx “bad MSG_READ_OPEN size”（`file.c:759`）；路径：结构后没有字节时是 `-`，否则取到第一个 NUL，没有 NUL 就取全部，只有一个 NUL 时是空串（`file_operations.rs:706-710`） |
| 301 | `MSG_READ`        | c→s  | `ReadData { stream, data }`                            | `{ int stream; }` 加数据；按 `MAX_DATA_LEN = MAX_PAYLOAD_LEN - 4` 分块                                                                                                                                                                                                                                                                       | server：不足 4 字节 → 协议错误（`file.c:884`）                                                                                                                                          |
| 302 | `MSG_READ_DONE`   | c→s  | `ReadDone { stream, error }`                           | `{ int stream; int error; }`                                                                                                                                                                                                                                                                                                                 | server：恰为 8 字节，否则协议错误（`file.c:911`）                                                                                                                                       |
| 303 | `MSG_WRITE_OPEN`  | s→c  | `WriteOpen { stream, fd, flags, path: Option<&[u8]> }` | 三个 int；`Some(path)` 时接路径加 NUL。`None`（不带尾部）**只用于** `ClientFiles::print_file_bytes`（`client_files.rs:881-908`）的固定标准流；`ClientFiles::write` 对路径 `-` 照旧发 `"-\0"`（`client_files.rs:759-764`，C `file.c:304-315,343-353`），不由 fd 值推导。`Outgoing::fits()` 不过时本地以 `E2BIG` 完成（`client_files.rs:761`） | 不足 12 字节 fatalx “bad MSG_WRITE_OPEN size”（`file.c:602`）；路径规则同 300                                                                                                           |
| 304 | `MSG_WRITE`       | s→c  | `WriteData { stream, data }`                           | `{ int stream; }` 加数据；按 `MAX_DATA_LEN` 分块                                                                                                                                                                                                                                                                                             | 不足 4 字节 fatalx “bad MSG_WRITE size”（`file.c:666`）                                                                                                                                 |
| 305 | `MSG_WRITE_READY` | c→s  | `WriteReady { stream, error }`                         | `{ int stream; int error; }`                                                                                                                                                                                                                                                                                                                 | server：恰为 8 字节，否则协议错误（`file.c:841`）                                                                                                                                       |
| 306 | `MSG_WRITE_CLOSE` | s→c  | `WriteClose { stream }`                                | `{ int stream; }`                                                                                                                                                                                                                                                                                                                            | 恰为 4 字节，否则 fatalx “bad MSG_WRITE_CLOSE size”（`file.c:686`）                                                                                                                     |
| 307 | `MSG_READ_CANCEL` | s→c  | `ReadCancel { stream }`                                | `{ int stream; }`                                                                                                                                                                                                                                                                                                                            | 恰为 4 字节，否则 fatalx “bad MSG_READ_CANCEL size”（`file.c:823`）                                                                                                                     |
| 308 | `MSG_WRITE_DONE`  | c→s  | `WriteDone { stream, error }`                          | `{ int stream; int error; }`                                                                                                                                                                                                                                                                                                                 | server：恰为 8 字节，否则协议错误（`file.c:862`）                                                                                                                                       |

- `ReadOpen`、`WriteOpen` 的 `path` 都是 `Option<&[u8]>`：`None`
  即线上结构后没有字节，解码时尾部为空得 `None`， 否则取到第一个 NUL（没有 NUL
  取全部）；`fn path(&self) -> &[u8]` 给出要打开的路径，`None` 为 `-`。
- `error` 保留线上的 errno 整数，另给 `fn result(&self) -> io::Result<()>`（0 为成功）。“unknown
  stream number” 的 fatalx 是 client 的语义，留在端上。
- 这些字段在 C 里都是 int，按本机字节序传输；`soma-tmux-ipc` 统一用
  `to_ne_bytes`/`from_ne_bytes`。协议只用在同一台机器的进程之间，与 C 一致。

### 4.6 错误

```rust
/// 帧头长度不合法：小于帧头或大于上限。
pub struct MalformedLength;
/// 载荷与布局不符：Size 是长度不对，String 是 C 字符串为空或没有 NUL 结尾。
pub enum PayloadError { Size, String }
pub enum CommandDecodeError { Payload, Arguments }
pub struct CommandTooLong;
```

- 都实现 `std::error::Error` 和 `Display`，不进 Soma 的 `xerror` 错误码体系。
- Soma 侧新增 `ClientError::ConnectionMessageInvalid`（文本沿用 “invalid client
  message”，这段文本不打印给用户），替换 `IpcError::ClientMessageInvalid`
  的全部用途：载荷解码失败、重复 identify（`client_messages.rs:113`）、TTY
  资源登记失败（`:320-328`）、文件应答解码失败 （`server/client_dispatch.rs:88-95`）。解码边界上显式
  `.map_err(|_| …)`；孤儿规则不允许写 `From<PayloadError> for kernel::Error`。
- 阶段 3 末尾 `IpcError` 已无用户，连同 `Code::Ipc`、`Category::Ipc` 和 `error.rs:3657-3672`
  的测试一起删除。connection 设计稿 §5.4 改用新错误。

### 4.7 不放进 `soma-tmux-ipc` 的东西

- **路由和状态机**：哪种状态下解哪种消息、收到以后做什么；分发分支保持现状，迁移时只把分支里的载荷解析换成
  `X::decode`。
- **收到以后的语义**：environ 只收含 `=` 的条目、cwd 进不去时退回 HOME、重复 identify
  判错、`MSG_COMMAND` 先查 EXIT 再解码、 `MSG_UNLOCK`/`MSG_WAKEUP`
  不检查配对、版本不符的帧之后本批不再派发。
- **client 进程 fatalx 的文案**，逐字照 C（包括 `MSG_FLAGS` 写的 “string”、等待态 `MSG_SHUTDOWN`
  报的 “bad MSG_EXIT size”）。
- **日志**：`soma-tmux-ipc` 不打日志。现在 `CommandMessage` 里打的 argv 日志移到调用方，并保持 Soma
  现在的先后：编码侧在长度检查之前打
  （`command_message.rs:53-63`），解码侧在解包成功之后打。`PeerSender::send`
  的日志仍在受理检查之后。这两处与 C 的先后不同，属于现状，不顺手对齐。
- **调用点的截断语义**（当时的 `build_c_string`，现为
  `text::c_string_bytes`）和**传输**（codec、witness、peer 表、发送能力、监听、凭证）。

## 5. Soma 侧的改动

### 5.1 传输归一到 `soma-tmux-transport`（阶段 4）

`Process` 现在对应 C 的 tmuxproc，既管进程角色又管 peer。拆成两个：

| 之后      | 内容                                                                                                                                                                                                      | 位置                     |
| --------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------ |
| `Process` | 角色名、日志、进程标题、信号处置、原始信号掩码、退出标记、初始化标记（C `proc_start`、`proc_set_signals` 那部分）                                                                                         | 留在 soma-process        |
| `Peers`   | peer 表、已移除的 peer、待退休资源、outbox、peer 就绪队列；`add_peer`、`add_peer_fd`、`remove_peer`、`kill_peer`、`shutdown_peer`、`drain_outbox`、`retire_peers`、`check_version`、读写服务；peer census | 搬到 soma-tmux-transport |

接线（每一项都遵守第 1 节第 3、4 条）：

- **类型**：`Peer`、`PeerId`、`PeerTarget`、`PeerWrite`、`PeerSender` 一起搬到
  soma-tmux-transport。`PeerSender::send(outgoing)` 和只给 `IdentifyStdin`/`IdentifyStdout` 用的
  `send_with_descriptor(outgoing, fd)`：已关闭、超限、outbox
  断开时拒绝并把描述符还给调用方（`client_role.rs:1040-1047` 依赖这一点），规则与现在相同。
  `PeerSender` 的值只存在 soma-client（client 会话、文件记录）、soma-tmux-transport 和 app 的 client
  角色里，不经任何公开接口交出（§5.3）。
- **`Peers` 只作显式参数**：`IoState`（`app/driver.rs:88-90`）新增字段 `peers`，声明在 `resources`
  之前，保持“peer 先于资源表释放 socket”。`Peers` 不放进
  `ServerIo`、`ProcessIo`、`IoContext`、`CmdCtx` 或任何借用包；需要它的端点函数把 `&mut Peers`
  写在参数里，由 driver 传入：
  - 接纳：soma-server `client_lifecycle::create(server, connection, peers, io)` 与 soma-client
    `create_client`、`create_client_from_fd`（`client/lifecycle.rs:13,28-37`， 调用方
    `app/role/server.rs:155,413`）；client 进程角色在 app 里直接对 driver 的 `Peers` 调
    `add_peer_fd`（`client_role.rs:452-455`）。
  - 杀 peer：`Client::dispatch_shell`（`client.rs:1550`）与 `server/client_dispatch.rs:61-62` 改收
    `&mut Peers`；server 侧入站分发的入口随之加上这个参数。
  - connection 建立后入口为
    `connection::dispatch(conn: ConnectionBorrow<'_>, key: ClientKey, frame: Option<&mut PeerMessage>, peers: &mut Peers, io: &mut ProcessIo<'_>)`，
    上面两处杀 peer 都搬进 connection。
- **就绪队列归 `Peers`**：driver 构造 `Peers` 时交给它
  `Arc<EndpointReadyQueue>`；`ProcessIo::process_resources_and_peer_ready`（`process_io.rs:61-69`）和
  `IoContext::resources_and_peer_ready`（`runtime/io_context.rs:56`）删除，接纳时只从 `IoContext`
  取资源表。
- **关闭发送**：client 丢失时关闭 sender 的步骤（现在是 `server/client_loss.rs:52-54` 的
  `take_loss_peer()` 加 `peer.close()`）改为 soma-client 的语义操作
  `ClientView::close_loss_peer()`：清空 environ、取出并关闭
  sender，什么都不返回。`server_client_lost` 也会经
  `ServerActions`（`server_actions.rs:100`）由命令触发， 所以这里不要求
  `&mut Peers`；非端点上下文按名字禁止调用它（§6）。
- **监听
  socket**：`ServerSocket::create_listener`（`server_socket.rs:40-80`，umask、bind、listen）搬到
  soma-tmux-transport 的 `listener.rs`，成为自由函数 `create_listener(path: &[u8], flags)`（路径上限
  `SOCKET_PATH_CAPACITY` 随之搬过去，client 角色的连接检查也用它），与监听任务 `run_listener`（资源层迁移后改为 `listener_session.rs` 的
  `ListenerSession`）放在一起；app 的两处调用 （`app/role/server.rs:207,404`）改调它；soma-server 的 `ServerSocket`
  只保留 socket 路径、权限与 `update`。
- **启动日志**：`Process::start` 增加参数 `protocol_version: u32`，由
  `app/role/server.rs:308`、`app/role/client/client_role.rs:329` 传入
  `soma_tmux_ipc::PROTOCOL_VERSION`；日志文本和它在 `log_open` 与 `set_signals` 之间的位置不变。其余
  4 个调用点都是测试，处置见 §5.4。
- **census**：只在 `process.is_initialized()` 时调用 `peers.census(…)`，“是否初始化”仍只有 `Process`
  一个来源。这一步写在 driver 的 `resource_snapshot` 里，作为闭包交给
  `app/resource_census.rs::collect` 在原来的位置调用：`resource_census.rs` 不是端点文件，不点名
  `Peers`。
- **建 client 的测试夹具归 app**（阶段
  1）：`client::test_support::create_client_from_fd`（`test_support.rs:120`，收
  `&mut ServerIo`）到阶段 4 拿不到 `Peers`。阶段 1 把它换成
  `app::test_support::connect_client(core: &CoreState, driver: &mut RoleDriver, fd: OwnedFd) -> ClientKey`，删除旧
  helper；现有 19 个调用点（client 9、app 2、ui 2、command 5、control 1）照
  `create_client_from_fd(&core, socket.into(), &mut driver.io_context())` →
  `connect_client(&core, &mut driver, socket.into())` 机械改写。阶段 4 只改它的函数体：经 app
  内可见的 driver 访问器把 `Peers` 交给
  `create_client_from_fd`。签名里没有传输类型，非端点测试调用它不违反第 1 节。
- `process/test_support.rs:504-511` 的 `closed_sender` 搬到
  `src/tmux_transport/test_support.rs`（阶段 4）。
- **测试取 sender**（阶段 1；`Client::peer_sender` 从 `pub` 改为 `pub(crate)`，测试夹具顺带不再借
  client 的 sender）：
  - `process.rs:924` 的 fused 测试夹具改为先 `view.read(Client::peer_id)`，再取 `Peer` 的私有字段
    `sender`（测试模块在 `process.rs` 内，是 `Peer` 定义模块的子模块，可见；阶段 4 随 `Peer`
    一起搬，关系不变）。
  - `driver.rs:2066` 的 `ConnectedClient`：构造时存 `view.read(Client::peer_id)`，25 处
    `.sender.id()` 改用它；8 处 `.sender.send(t, p, None)` 改为 `ClientView::send(t, p)`（阶段 3 随
    `ClientView::send` 改收 `Outgoing`）；“结束后不能再发” 的断言改为 `ClientView::send` 返回
    `ClientSendFailed`。
- **`PeerId` 的测试取值**（阶段 1）：item 级
  `#[cfg(test)] pub fn into_inner`（`process.rs:44-48`，登记在
  `known/cfg-test-on-mod-only.txt:18`）把 peer 的 epoch 交给任何测试，删掉它和那条登记。它在 driver
  的三个测试 （`driver.rs:2252,2628,3013`）里用来查 peer 资源的生命周期，改在 socket
  上观察：对已不再读帧的 peer，对端以 `MSG_NOSIGNAL` 写 1 字节，成功表示 server 端仍开着、`EPIPE`
  表示已关闭（对端读方向被 shutdown 的用例也适用）；回调里移除 owner
  的用例沿用它已有的观察——对端非阻塞 `read` 返回 `WouldBlock` 表示仍开着，读到 EOF
  表示已关闭。不新增登记，不加测试后门。
- **子测试**（阶段 4）：按 owner 分开。`process.rs` 里 `fused_peer_tests` 和 `tests::outbox` 测的是
  peer 读写与 outbox，随 `Peers` 搬到 `src/tmux_transport/peers.rs` 的测试，selector
  改成新路径；`tests::initialized_role_uses_the_driver_signal_callback` 与
  `tests::process_title_thread_name` 测的是角色信号与进程标题，留在 `process.rs`，selector
  不变。两边都要用的 `run_isolated_child`（`process.rs:818-854`）只留一份，放进根
  `src/test_support.rs`；它改为捕获输出，同时断言 子进程退出成功且恰好执行了 1
  个测试（`running 1 test`），selector 失效时测试失败，而不是跑 0 个用例照样通过。
  其他文件里同形的私有 runner 不在本设计范围内，不动。
- **规则与测试**：`ALLOWED_DEPS` 收紧（§6）；`tests/source/test_check.py` 对
  `("process","tmux_transport")` 的断言改为“不允许”。
- 结果：soma-process 不再依赖 soma-tmux-transport 和
  `soma-tmux-ipc`，回到“进程、PTY、job、exec、信号”。

### 5.2 两端

**原则：只替换载荷的生成和解析表达式。**
每个检查、发送、日志、副作用语句保持现在的位置和先后；分发分支不增不删。

server 侧发送：

| 消息                         | 检查点（不动）                                           | 发送点（不动）                                                            | 之后的写法                                                                                             |
| ---------------------------- | -------------------------------------------------------- | ------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------ |
| `Ready`                      | —                                                        | command 的 attach-session（`attach.rs:124`）、new-session（`new.rs:592`） | 新增 `ClientView::send_ready()`，command 调它                                                          |
| `Exit`、`Shutdown`、`Detach` | —                                                        | soma-server `check_exit`（`client_loop.rs:688-714`，唯一的生产拼装）      | `client.send(message::Exit { status, message }.encode())` 等；不再经 `Client::peer_sender()` 取 sender |
| `Exec`                       | —                                                        | soma-client `ClientView::exec`（`client_view.rs:213-248`）                | `message::Exec { command, shell }.encode()`                                                            |
| `Lock`                       | `ServerActions::lock_clients`（`server_actions.rs:901`） | `maintain_client`（`client_loop.rs:425`）                                 | §4.4 示例；暂存的命令不再带 NUL                                                                        |
| `Suspend`、`Exited`          | —                                                        | `maintain_client`（`client_loop.rs:427,434`）                             | `message::Suspend.encode()` 等                                                                         |
| `Exited`（非 TTY client）    | —                                                        | `server/client_dispatch.rs:223`                                           | 同上                                                                                                   |
| `Flags`                      | —                                                        | `server/client_flags.rs:20`                                               | `message::Flags { flags }.encode()`                                                                    |
| `Shell`                      | —                                                        | `Client::dispatch_shell`（`client.rs:1568`）                              | `message::Shell { shell }.encode()`                                                                    |
| 文件调用                     | `client_files.rs:761,837` 的长度检查                     | `client/file/` 各处                                                       | 对应文件消息的 `encode()`；检查改用 `Outgoing::fits()`                                                 |
| `Version`                    | —                                                        | 传输 `check_version`                                                      | `message::Version.encode()`                                                                            |

- **server 侧入站**：阶段 3 在现有分支里把载荷解析换成 §4.5 的类型；`MSG_COMMAND` 先查
  EXIT、再解码。connection 建立以后，这些分支整体搬进 `connection::dispatch`（connection 设计稿第 5
  节）。
- **client 进程**（`app/role/client/client_role.rs`）：identify 照旧发两次 LONGFLAGS、超长的 environ
  用 `fits()` 跳过；命令按两段上限编码和发送； `dispatch_wait`、`dispatch_attached`
  的分支里换成对应类型的解码，fatalx 文案不变；删掉
  `client_exit_from_wire`、`client_exec_from_wire`、 `client_flags_from_wire`；`dispatch_lock` 按
  §4.4 现建 `CString`。这两个分发函数已接近 `fn-complexity`
  上限，改写后超了就拆成有名字的私有阶段，不登记名单。
- **文件传输**（soma-client `client/file/`，两端共用，对应 C `file.c`）：handler 签名不变（仍收
  `&PeerMessage`），在原处用对应消息类型解码，fatalx 的位置与文案不动；删除 `file_protocol.rs`
  的尺寸常量。

### 5.3 能力出口表

非端点上下文可能拿到协议知识或传输句柄的全部出口，以及各自的处置。这张表是第 1 节第 3–5
条的唯一事实源；新增出口要先改这张表，再改代码。

| 出口                                                                                                                                                                                                                                                                                                     | 现状                                                                   | 处置                                                                                                                                                    | 阶段 |
| -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------- | ---- |
| `IncomingCommand.message: CommandMessage`（`client_messages.rs:79`）                                                                                                                                                                                                                                     | 公开字段，command 生产代码调 `.arguments()`                            | 改为 `IncomingCommand { client, arguments: Vec<BString>, read_only }`，server 侧解码后填入                                                              | 1    |
| `Client::request_detach(MessageType, …)`、`detach_message() -> (MessageType, &[u8])`、字段 `exit_msgtype`（`client.rs:124,1180,1486`）                                                                                                                                                                   | ui 测试比较 `MessageType`                                              | 改用 `DetachMode { Detach, KillParent }`（定义在 soma-client；含义是 client 退出时是否给父进程发 SIGHUP，C `client.c:415`）                             | 1    |
| `ServerActions::detach_client(key, MessageType)`（`server_actions.rs:981`）                                                                                                                                                                                                                              | command 三处、ui 一处自己选号                                          | 改收 `DetachMode`                                                                                                                                       | 1    |
| `ClientView::send(MessageType, &[u8])`（`client_view.rs:452`）                                                                                                                                                                                                                                           | 持有 view 的任何上下文都能发任意消息                                   | 阶段 1：command 的两处改调 `send_ready()`；阶段 3：改收 `Outgoing`，非端点构造不出 `Outgoing`，这个接口对它们无用                                       | 1、3 |
| `Client::peer_sender()`（`client.rs:592`）                                                                                                                                                                                                                                                               | 公开返回 `PeerSender`；包括函数项写法 `view.read(Client::peer_sender)` | 改为 `pub(crate)`；server 的 `check_exit` 改走 `ClientView::send`；生产代码里 client 以外的 crate 再写它就编译不过                                      | 1    |
| `ClientView::take_loss_peer()`（`client_view.rs:187`）                                                                                                                                                                                                                                                   | 公开返回 `PeerSender`                                                  | 换成什么都不返回的语义操作 `ClientView::close_loss_peer()`（§5.1）；非端点上下文按名字禁止调用                                                          | 1    |
| `Connection::take_peer`、`Client::connection_mut`、`ClientFile::peer`（`client.rs:193,426`、`client_file.rs:216`）；`RoleDriver` 的 `take_accepted`、`dispatch_peer_turn`、`flush_peer`、`shutdown_peers`、`retire_peers` 与 `service_peer`、`read_peer`（`driver.rs:919,625,1555,1587,1626,1793,1827`） | `pub(crate)`                                                           | 保留：生产构建里只在本 crate 可见，不构成出口；不为 soma-unit 的测试构建另用 `pub(in crate::<ctx>)` 收窄（用户 2026-10-21 裁定）                        | —    |
| `PeerId::into_inner`（`process.rs:44-48`，`#[cfg(test)] pub`）                                                                                                                                                                                                                                           | 任何测试都能把身份换成 peer 的 epoch                                   | 删除，三个 driver 测试改在 socket 上观察（§5.1）                                                                                                        | 1    |
| `Client::peer_id()`（`client.rs:586`）                                                                                                                                                                                                                                                                   | 公开返回 `PeerId`                                                      | 保留：`PeerId` 是不带能力的身份，没有 `&mut Peers` 什么也做不了                                                                                         | —    |
| `ServerIo::process_io()` → `ProcessIo::process()` → `&mut Process`（`server_io.rs:61`、`process_io.rs:38`）                                                                                                                                                                                              | command 能 `kill_peer`                                                 | 阶段 4 后 `Process` 不再有 peer 操作；`Peers` 只作显式参数（§5.1）。阶段 1–3 期间这个出口仍在，阶段 4 的退出条件关闭它                                  | 4    |
| `ProcessIo::process_resources_and_peer_ready`、`IoContext::resources_and_peer_ready`（`process_io.rs:61-69`、`runtime/io_context.rs:56`）                                                                                                                                                                | 交出 peer 就绪队列和资源表，可拿到 peer socket 的 FD                   | 删除；就绪队列归 `Peers`（§5.1）                                                                                                                        | 4    |
| `ServerSocket::create_listener`（`server_socket.rs:40`）                                                                                                                                                                                                                                                 | 公开返回 `UnixListener`，即 IPC 的监听实例                             | 搬到 soma-tmux-transport（§5.1）；`TransportTaskResource::listener`（`io_resources.rs:243`）是通用 runtime 接口，资源 id 只在 app 与 ipc 之间流动，保留 | 4    |
| `IoContext::resources_and_endpoint_ready`（`runtime/io_context.rs:51`）                                                                                                                                                                                                                                  | 交出通用 endpoint 就绪队列，pane、pipe、control 在用                   | 保留：不是 peer 队列；peer 队列的实例阶段 4 起归 `Peers`                                                                                                | —    |
| command 的三处 `pub use crate::process::MessageType;`                                                                                                                                                                                                                                                    | 再导出协议类型                                                         | 删除                                                                                                                                                    | 1    |
| `app` 的其余文件                                                                                                                                                                                                                                                                                         | 整个 crate 都能点名协议                                                | §6 规则只允许 §1 第 2 条列出的 app 文件点名协议和传输类型                                                                                               | 1    |

### 5.4 消费者表

**消费者是否列全由编译器判定**：签名、路径、可见性的改动，其全部消费者（生产、测试、bench）以
`just typecheck` （全部 target）和 `just typecheck-probe` 的诊断为准；派工前 lead
在试改上跑一次，用诊断清单分卡。本表只列编译器看不到的消费者—— 字符串 selector、check.py 与 known
名单、文档、e2e 脚本——以及收尾时确认旧形态已不存在的检索（在仓库根运行；“为空”指没有输出）。
检索只针对被搬、被删的身份，不针对留下的同名空间。

| 项 → 目标                                                                                                                              | 检索（阶段结束时为空）                                                                                                                                                                                      | 已知消费者                                                                                                                                                                                                                                                                                                                                                                                                                                                                       | 阶段       |
| -------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------- |
| `MessageType`、`PROTOCOL_VERSION`：`process/protocol.rs` → `message_type.rs`                                                           | `rg -n 'process::(protocol\|MessageType\|PROTOCOL_VERSION)\|raw_message_type' src`                                                                                                                          | client、server、app、process（`PeerSender`、`check_version`、`Process::start` 日志）；command 与 ui 测试（改用 `DetachMode`、`send_ready`）；`process/test_support.rs:23` 的 `raw_message_type` 重导出及 `process.rs` 测试里 7 处用法（`MessageType` 的字段在 `soma-tmux-ipc` 里私有：改用真实类型号；要测未知类型号的写原始帧，用 `PeerMessage::from_parts` 或直接写帧头字节）；harness 的 `PROTOCOL_SOURCE`；根 `[dev-dependencies]`（parser bench）与 `tests/unit/Cargo.toml` | 1          |
| 帧常量 `WIRE_HEADER_LEN`、`MAX_IMSGSIZE`、`IMSG_FD_MARK`：`ipc/codec.rs`（旧名）→ `frame.rs`                                           | `rg -n 'const (IMSG_FD_MARK\|WIRE_HEADER_LEN\|MAX_IMSGSIZE)\|ipc::codec::(WIRE_HEADER_LEN\|MAX_IMSGSIZE\|IMSG_FD_MARK)\|\bipc::(WIRE_HEADER_LEN\|MAX_IMSGSIZE)' src`                                        | codec、`peer_link.rs`、`peer_sender.rs`、`server_actions.rs:901`（阶段 3 改 `Lock::fits`）、`client_role.rs:1058`（阶段 3 改 `fits`）及其测试、`file_protocol.rs:8`（阶段 3 改 `MAX_DATA_LEN`）、driver 与 process 的测试；harness 的 `CODEC_SOURCE`                                                                                                                                                                                                                             | 1          |
| 能力出口（§5.3 阶段 1 的各行）                                                                                                         | `rg -n 'pub use crate::process::MessageType\|take_loss_peer\|pub message: CommandMessage' src`；`handle-flow` 规则 0 条                                                                                     | 见 §5.3                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | 1          |
| 跨上下文测试改用 helper                                                                                                                | `protocol-boundary` 规则 0 条                                                                                                                                                                               | `format_job.rs:464`、`expander.rs:3338`、`tty_driver.rs:533`、`command/session/new.rs:1135`、`client_mode_state.rs:676`                                                                                                                                                                                                                                                                                                                                                          | 1          |
| `PeerMessageHeader` → `soma_tmux_ipc::FrameHeader`                                                                                     | `rg -n PeerMessageHeader src tests/source/pod-structs.txt`                                                                                                                                                  | 16 个已编译的文件（多数是测试里构造帧）；`pod-structs.txt:45` 的登记同批删除                                                                                                                                                                                                                                                                                                                                                                                                     | 2          |
| `PeerMessage::identify_{string,i32,u64}`、`receive_descriptor` → 类型化解码与 soma-client 的 identify 写入；`take_descriptor` 改 `pub` | `rg -n 'identify_(string\|i32\|u64)\|receive_descriptor' src`                                                                                                                                               | `client_messages.rs:132-255` 及其测试；`peer_message.rs`、`command_message.rs` 的测试                                                                                                                                                                                                                                                                                                                                                                                            | 3          |
| `CommandMessage` → `message::Command`                                                                                                  | `rg -n CommandMessage src`                                                                                                                                                                                  | `client_messages.rs`（解码）、`client_role.rs`（编码）、测试；DIFF.md 第 424 行一节的文件指针                                                                                                                                                                                                                                                                                                                                                                                    | 3          |
| `tmux_transport/file_message.rs`（未入库，§11）与 `file_protocol.rs` 的布局部分 → `message/file.rs`                                    | `rg -n 'encode_file_message\|decode_(exact_)?file_message\|decode_file_result\|WIRE_INT_SIZE\|MAX_FILE_PAYLOAD\|STREAM_MESSAGE_SIZE' src`                                                                   | `client/file/*`、`server/client_dispatch.rs`、测试                                                                                                                                                                                                                                                                                                                                                                                                                               | 3          |
| client 进程的 `*_from_wire` → 解码                                                                                                     | `rg -n 'client_(exit\|exec\|flags)_from_wire' src`                                                                                                                                                          | `client_role.rs` 两个分发函数                                                                                                                                                                                                                                                                                                                                                                                                                                                    | 3          |
| `IpcError` → `ClientError::ConnectionMessageInvalid` 与 `soma-tmux-ipc` 错误                                                           | `rg -n 'IpcError\|Code::Ipc\|Category::Ipc' src`                                                                                                                                                            | 见 §4.6                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | 3          |
| 手拼载荷                                                                                                                               | `crates/soma-{client,server}/src` 与 `crates/soma-app/src/role/client` 的生产代码里 `rg -n 'to_ne_bytes\|from_ne_bytes'` 为 0                                                                                                       | 现有 8 处全是协议载荷                                                                                                                                                                                                                                                                                                                                                                                                                                                            | 3          |
| 测试夹具 `create_client_from_fd` → `app::test_support::connect_client`；`PeerId::into_inner` 删除                                      | `rg -n 'test_support::create_client_from_fd\|fn create_client_from_fd\(core\|into_inner' src`（`into_inner` 只查 `crates/soma-process/src`、`crates/soma-app/src/driver.rs`）；`known/cfg-test-on-mod-only.txt` 不再含 `into_inner` | 19 个调用点（§5.1，编译器列全）；那条 known 登记                                                                                                                                                                                                                                                                                                                                                                                                                                 | 1          |
| `Process` 的 peer 部分、`PeerSender`、`PeerId`、`PeerTarget`、`PeerWrite`、peer census → soma-tmux-transport                           | `rg -n 'crate::tmux_transport\|soma_tmux_ipc\|PeerSender\|PeerTarget\|PeerWrite' crates/soma-process/src`；`rg -n 'process::process::(fused_peer_tests\|tests::outbox)' src tests`                                      | 编译器看不到的：`process.rs:816,1750` 的 selector（随测试搬到 `src/tmux_transport/peers.rs`）；留下的 selector `process.rs:1472,1539` 不动；`known/cfg-test-on-mod-only.txt`；`test_check.py:224`；`ALLOWED_DEPS`；`tests/e2e/resource_proofs.py` 里点名的测试路径                                                                                                                                                                                                               | 4          |
| `run_isolated_child` → 根 `src/test_support.rs`                                                                                        | `rg -n 'fn run_isolated_child' crates/soma-process/src src/tmux_transport` 为空                                                                                                                                         | `process.rs` 的信号测试、搬走的 peer 与 outbox 测试                                                                                                                                                                                                                                                                                                                                                                                                                              | 4          |
| `closed_sender` → `src/tmux_transport/test_support.rs`                                                                                 | `rg -n 'process::test_support::closed_sender' src`                                                                                                                                                          | 编译器列全                                                                                                                                                                                                                                                                                                                                                                                                                                                                       | 4          |
| `Process::start` 增加 `protocol_version`                                                                                               | 不设检索：参数个数变化，旧调用全部编译失败                                                                                                                                                                  | 生产 2 处传 `soma_tmux_ipc::PROTOCOL_VERSION`；driver 的 2 个测试同样传它；`client_mode_state.rs:618`（ui）与 `process.rs:1486`（process）不能点名协议，改用根 `src/test_support.rs` 新增的 `started_process(name, mask)`                                                                                                                                                                                                                                                        | 4          |
| 就绪队列出口、监听 socket 出口                                                                                                         | `rg -n 'resources_and_peer_ready\|fn create_listener' src` 只剩 soma-tmux-transport                                                                                                                         | §5.1                                                                                                                                                                                                                                                                                                                                                                                                                                                                             | 4          |
| `crates/soma-process/src/client_request.rs`（未入库、未编译的草稿）                                                                                | 文件不存在                                                                                                                                                                                                  | 无                                                                                                                                                                                                                                                                                                                                                                                                                                                                               | 1（删除）  |
| 文档                                                                                                                                   | 人工通读                                                                                                                                                                                                    | 根 `AGENTS.md` 代码定位表；`src/tmux_transport/AGENTS.md`、`crates/soma-{process,client,server,app}/AGENTS.md` 里点名 `command_message.rs`、`file_protocol.rs`、`client_messages.rs`、wire/IO 归属的行；`README.md` 工程布局；`tests/README.md`（harness 路径）；`_ref/progress/ddd-architecture/design/p4-crates.md`（crate 清单）；DIFF.md 两节的文件指针                                                                                                                                               | 随对应阶段 |

## 6. 依赖规则与机械检查

最终的依赖：

| crate                                    | 依赖 `soma-tmux-ipc` | 依赖 `soma-tmux-transport` |
| ---------------------------------------- | -------------------- | -------------------------- |
| `soma-tmux-transport`                    | 是                   | —                          |
| `soma-client`、`soma-server`、`soma-app` | 是                   | 是                         |
| `soma-connection`（建立后）              | 是                   | 是                         |
| `soma-process` 和其余全部上下文          | 否                   | 否                         |

边界检查只由 lead 改（派工书的模板块之外不能出现 check.py 或 e2e 脚本，`brief-check.py:11,13`）。
阶段 1 代码复审发现词法扫描按写法判定身份、换一种合法写法就逃出规则（类 1 第 4
次），因此改为以编译器和 Cargo 的事实为准：

1. **`ALLOWED_DEPS`**（阶段 1 起）：`INFRASTRUCTURE` 不含 `tmux_transport`；client、server 显式有
   `tmux_transport`，app 可依赖全部；`process` 的这条边阶段 4 已删；connection 建立时再加它的一行。
   `crate-manifest` 的 import 核对把“只在 crate 根经 `use soma_<dep>::{宏};` 用宏”的依赖也算作已用。
2. **`crate-manifest`**（`tests/source/check.py`）：读 `cargo metadata --no-deps`，对每个 workspace
   成员的全部依赖（normal、dev、build，任意 target；重命名的依赖按包名；`soma-<ctx>` 包名里的 `-`
   对应上下文名的 `_`）判定： soma-* 边在 `ALLOWED_DEPS` 内；`soma-tmux-ipc` 只能由
   `TMUX_IPC_USERS = {"tmux_transport", "client", "server", "app"}` 声明（阶段 1–3 临时含
   `"process"`，阶段 4 已删；connection 在 `crates/soma-connection/src/` 建立时再加）；`soma-tmux-ipc`
   自身没有任何依赖；不在策略里的 workspace 成员、策略里没有成员的上下文都 ERROR。报告里写
   `soma_tmux_ipc`。
3. **事实来源**（`tests/source/ipc_boundary.py`）：编译器把 soma-unit（整棵源码一个 crate）打印成
   typed HIR（`cargo rustc -p soma-unit --lib -- -Zunpretty=hir,typed`），每个表达式带 rustc
   推断出的类型。 仓库检查的每种构建各打印一次：test 与非 test × 默认与 `usdt-probes` × 有无
   resource-probe cfg， 共 8 种，用 `target/ipc-boundary/` 下 4 个目录并行；另打印协议 crate 一次。
   句柄按**定义位置**判定：`tmux_transport` 模块与 `soma-tmux-ipc` 声明的全部类型（阶段 1–3 另加的
   process 小表在阶段 4 删除）。命名规则只禁止仓库里别处没有声明的名字；别处的 enum 变体（如 runtime
   的 `OwnerFamily::Peer`）也算别处的声明。 `UnixListener`、`EndpointReadyQueue`、`ResourceEpoch`
   是通用 runtime 类型，不算；它们的 IPC 实例靠“资源 id、epoch 不出端点”保护（第 1 节第 3 条）。
4. **规则 `handle-flow`**（第 1 节第 3 条，全部 8 种构建）：端点以外的模块里，没有表达式的类型是或
   包含传输/协议类型。端点 API 不论怎样交出句柄（返回值、回调、别名、trait、泛型、默认实参、 feature
   门控的项），非端点用到它时，句柄都会成为某个表达式的类型。这条规则替代了按签名极性遍历
   导出项的旧规则（它在复审里接连被新的签名写法绕过，类 1）。编译器已保证的部分不靠它：Cargo
   依赖（非端点不依赖两个 crate）、`Outgoing` 只能由协议 crate 构造、`pub(crate)` 不出 crate；它只守
   “端点的 `pub` 接口不交出句柄”这条极性规则。考虑过、不采用：操作 trait 封口（发送已被 `Outgoing`
   封住，对单 crate 测试构建无效）；Cargo `public-dependency` 加 `exported_private_dependencies`
   （实测能拦 10 种出口写法，但不分极性，端点之间以参数传 `&mut Peers` 也会报错）。
5. **规则 `protocol-boundary`**（第 1 节第 4、5 条，源码文本）：
   - 范围：`TMUX_IPC_USERS` 以外的每个 `crates/soma-<ctx>/src/`，加上 `crates/soma-app/src/` 里 §1 第 2
     条列出的文件以外的文件；**生产代码和测试代码都扫**。 `crates/soma-<ctx>/src/lib.rs` 只做 Cargo 接线，归
     `crate-manifest`。
   - 源码先归一：去掉 `r#`；`use` 树展开到每一条路径，叶子（含 `as` 重命名的源名）按成员计；glob
     按文件的模块路径与内联 `mod` 解析成绝对模块。
   - 禁止出现：`tmux_transport`、`soma_tmux_transport`、`soma_tmux_ipc`
     这几个路径名；传输与协议定义的、`pub(crate)` 或 `pub` 的任一类型、trait、常量名；端点里
     `pub(crate)` 或 `pub`、签名“交出”句柄的固有方法、函数、字段（**含只在测试构建存在的**，如
     `closed_sender`）与别名；签名里看不出能力的 §5.3 语义操作
     `close_loss_peer`、`dispatch_peer_turn`、`service_peer`、`read_peer`；以及 glob
     导入端点模块（app 只算 driver 与 role）。
   - 推导出的名字与非端点的同名方法冲突时，给端点的能力操作改一个专有的名字（例：`Process::begin_dispatch`
     → `begin_peer_dispatch`），不登记例外。
6. 两条规则的 known 文件（`known/handle-flow.txt`、`known/protocol-boundary.txt`）只有注释头；入口
   `just ipc-boundary`，`just verify` 的 `ipc-boundary` 阶段（`check` 组，quick 与 full 都跑）。
7. **`soma-tmux-ipc` 不进 check.py 的 `src` 规则**：那些扫描器的根目录写死 `src`，`c-scalars`
   也会和必须保留的原始 `u32` 类型号冲突。它由 §3.2 的 crate 属性、 workspace 的 clippy
   `-D warnings`、`just fmt-check` 和 typos（扫整个仓库）约束；它的结构体不登记
   `pod-structs.txt`（field-privacy 只扫 `src/`，登记了扫不到会 ERROR）。

构建与入口（lead 做）：

- 根 `Cargo.toml`：workspace 成员、`[workspace.dependencies]` 加
  `soma-tmux-ipc = { path = "crates/soma-tmux-ipc" }`、`[dev-dependencies]` 加
  `soma-tmux-ipc.workspace = true` （parser bench 需要源码用到的每个外部
  crate）；`tests/unit/Cargo.toml` 加依赖。
- `Cargo.lock`：跑一次不带 `--locked` 的 `just b` 让 Cargo 补上新成员，`git diff Cargo.lock`
  应只多出 `soma-tmux-ipc` 一个包；不跑 `just update`。
- `just test-lib` 改为 `-p soma-unit -p soma-tmux-ipc`，派工模板里的定向测试因此也覆盖
  `soma-tmux-ipc`。
- `tests/e2e/build_manifest.py` 的 `SOURCE_TREES` 加
  `"crates"`，否则冻结构建的身份哈希看不到协议代码的改动。

## 7. 必须保持的不变量

- **线上字节**：类型号、帧头、`IMSG_FD_MARK`、协议版本 8、本机字节序、每种载荷的布局不变；继续与固定
  C 的 client/server 互操作。
- **接收方校验与处理**：每个接收状态的校验严格程度按 §4.5；server 记诊断后杀 peer；client
  fatalx，文案逐字不变：
  `bad MSG_{EXIT,READY,VERSION,EXITED,SHUTDOWN,SUSPEND} size`、`bad MSG_{FLAGS,SHELL,DETACH,EXEC,LOCK} string`、
  `bad MSG_{WRITE_OPEN,WRITE,WRITE_CLOSE,READ_OPEN,READ_CANCEL} size`、`unknown stream number`。
- **位置与先后**：只换表达式。锁屏的检查与发送继续分在两处；`MSG_COMMAND` 先查
  EXIT；命令过长的两段上限与两条 stderr 文案； argv 日志、`PeerSender` 日志、`Process::start`
  日志的位置；client 丢失时关闭 sender 的时点（`close_loss_peer` 在原来 `take_loss_peer`
  的位置调用）。
- **C 的特殊行为**：等待态 `MSG_SHUTDOWN` 按退出消息解；client 发两次 LONGFLAGS、从不发
  IDENTIFY_FLAGS；超长 environ 静默跳过；`IDENTIFY_DONE` 不校验载荷； 等待态
  `MSG_DETACH*`、`MSG_EXITED` 不校验载荷；版本不符的帧之后本批不再派发；`MSG_UNLOCK`/`MSG_WAKEUP`
  不检查配对。
- **DIFF.md 已登记的差异**：“畸形私有 identify 的描述符替换与缺失方向”（`DIFF.md:250`
  起）和“空参数与零长度 argv 的边界处理”（`DIFF.md:424` 起）的行为不变，
  代码搬家后同步更新这两节的文件指针。
- **资源记账**：codec 与 witness 不动；描述符从 `recvmsg` 到关闭一直计数；resource probe 的 census
  数值不变；三个 `tmux_transport::codec::tests::*` 验收用例的名字不变（模块路径随改名由 `ipc::` 改为
  `tmux_transport::`，`resource_proofs.py` 登记同步）。
- **日志**：文本和相对顺序按 Soma 现状。

## 8. 锁定的 identify harness（已授权）

`tests/e2e/check-identify-lifecycle.py`（mode 555）用正则从源码读协议：第 28–29 行
`PROTOCOL_SOURCE = Path("crates/soma-process/src/protocol.rs")`、
`CODEC_SOURCE = Path("src/ipc/codec.rs")`（HEAD），匹配
`pub const PROTOCOL_VERSION: … = 8 as`、`pub const MSG_IDENTIFY_*: Self = Self(N);`、
`pub(crate)? const IMSG_FD_MARK`、`pub(crate)? const WIRE_HEADER_LEN: usize = 4 * size_of::<u32>();`，每条要求恰好一处。

- `soma-tmux-ipc` 保留这四种写法：`MessageType` 仍是带常量的 newtype，`PROTOCOL_VERSION` 仍写成
  `8 as u32` 并保留那条 clippy allow。
- 阶段 1 把两个路径改成
  `crates/soma-tmux-ipc/src/message_type.rs`、`crates/soma-tmux-ipc/src/frame.rs`，第 74
  行报错文本里的 `src/ipc/codec.rs` 一起改。 只改这 3 行，改完恢复 555。你已在 2026-10-21
  授权。改名（2026-10-21，用户裁定）后同样 3 行改成 `crates/soma-tmux-ipc/…`。

## 9. 测试

- **`soma-tmux-ipc` 自己的测试**（期望值都是独立 oracle，不用编码器生成）：
  - 每个有 `encode` 的消息：期望字节按 C 的结构布局直接写出，例如 `WriteOpen` 是三个
    `i32::to_ne_bytes`，接路径和 NUL。
  - 每个有 `decode` 的消息：按 §4.5 那一行的拒绝表。定长消息测少 1 字节、多 1
    字节、空载荷；字符串测空、没有 NUL 结尾、中间带 NUL（取到第一个 NUL）； `Exit` 测 1–3 字节、恰好
    4 字节、5 字节（`Some(b"")`）；`Exec` 测只有一个字符串；`Command` 测不足 4 字节、argc=1 且 argv
    为空（`Arguments`，不 panic）、 argc=1001；路径测“无尾部 → `-`”“只有 NUL → 空串”“无 NUL →
    全部”。
  - 帧头：编码、解码、标记位、长度上下界。
  - **结构性测试**：遍历 0..=309 的线上号（沿用现 `protocol.rs` 测试的做法），每个被 `TryFrom`
    接受的号都必须在测试里的目录表中有一行（类型或“只有号”）； 新增常量而目录没跟上时这条测试失败。
- **soma-tmux-transport**：codec 的测试原地保留（名字不变，资源验收登记不动）；帧头相关的断言改用
  `soma_tmux_ipc::FrameHeader`。
- **两端**：
  - 现有行为测试只换帧的构造方式，期望值不改；`client.rs:3340-3353` 这类手写的期望字节原样保留。
  - 每个发送点一条逐字节帧测试：`MSG_LOCK` 是 `b"vlock\0"`、`MSG_EXEC` 是
    `b"cmd\0/bin/sh\0"`、`MSG_DETACHKILL` 是 `b"session-\xfe\0"`、 `MSG_EXIT` 是 `7i32`
    的本机字节序加 `b"reason-\xff\0"`；`save-buffer -` 的 `MSG_WRITE_OPEN` 带
    `"-\0"`，`print_file_bytes` 的不带尾部。
  - 行为用例：正在退出的 client 发来 2 字节的 `MSG_COMMAND` 不被杀；带 3 字节载荷的 `IDENTIFY_DONE`
    照常完成 identify；等待态 4 字节的 `MSG_SHUTDOWN` 设置退出码；attached 态收到非空 `MSG_READY`
    被忽略；16,369–16,384 字节的命令载荷报 “failed to send command”，更长的报 “command too long”。
- **边界的结构性测试**：
  - `tests/source/test_ipc_boundary.py` 用手写的 typed HIR 片段覆盖：模块路径按缩进、传输与协议声明
    的清单（与别处同名的不进命名表）、非端点表达式里含传输类型即报、限定名只按路径归属、8 种构建
    全部打印且只有 `--cfg test` 不同的共享目录；命名规则覆盖花括号导入与 `as`、glob（含内联 `mod`
    里的 `super`）、`r#`、端点接线与被遮蔽的文本不报；编译失败令每条规则 ERROR。`test_check.py` 覆盖
    `cargo metadata` 的 dev、build、target 表、重命名依赖与带 `-` 的包名。
  - 在 `_ref/tmp` 的树副本里对真实编译器与 Cargo 注入，每次只注入一处，未注入的副本四个检查都通过：
    soma-client 里的函数指针回调、`pub` trait 方法、`pub` enum 变体载荷、`-> &mut PeerLink`、泛型
    tuple struct 的 `pub` 字段、返回 `PeerSender`、收
    `impl FnMut(PeerSender)`、`pub type`、`pub use`、`impl From<Local> for PeerSender`、收
    `type V = fn(PeerSender)` 别名、 收 `impl` supertrait 为 `FnMut(PeerSender)` 的 trait、收
    `&mut dyn` 方法参数为 `PeerSender` 的 trait，在 command 等非端点模块里一经调用，`handle-flow`
    都必须 FAIL 并点名该项；format 测试里的 `use super::super::tmux_transport::PeerMessage`、
    `use crate::{tmux_transport::PeerMessage}`、`use soma_tmux_ipc::MessageType`、函数项写法的
    `ClientView::close_loss_peer`、
    `view.read(Client::peer_sender)`、`use crate::app::driver::{service_peer}`、
    `use crate::app::driver::*`、`Client::r#peer_sender`、测试构建专有的
    `process::test_support::closed_sender`， `protocol-boundary` 都必须 FAIL；mux 的
    `target.'cfg(unix)'` 表声明 `soma-tmux-ipc`、 format 的 dev 表声明 `soma-tmux-transport`、mux 的
    build 表以 `package =` 重命名声明 `soma-tmux-transport`，`crate-manifest` 都必须 FAIL； 往
    command 的**生产代码**加 `view.read(Client::peer_sender)`，`just check-lib` 必须以
    E0624（private method）失败。脚本 `_ref/progress/server-api/script/inject-boundary.py`。
- **子测试身份**：把搬家后 `run_isolated_child` 的 selector 改成不存在的名字，测试必须失败。
- **线上兼容的独立 oracle**：identify lifecycle harness（Python 按 C
  布局发原始帧）、`control_*`、`lifecycle-contracts`（含 lock-client 的 escape-timer 用例）、
  上游回归全量、`just verify --full`、resource probe。

## 10. 分阶段

每个阶段都跑：`just fmt-check`；`python3 -B tests/source/check.py --run-root "$PWD/_ref/tmp/tmux-ipc-p<N>-rules"`；
`python3 -B -m unittest discover -s tests/source -p 'test_*.py'`；`just typecheck`、`just typecheck-probe`、`just lint`、`just test`；
`just verify --full --run-root "$PWD/_ref/tmp/verify-tmux-ipc-p<N>"`（按 `tests/README.md`
分段执行），全部退出 0；外加 §5.4 该阶段各行的检索为空。

**派工规则**：同一时刻并行的卡，文件集合两两不相交；有接口接缝的卡按依赖串行。下表的文件集合由
§5.2–§5.4 的消费者推出；派工前用
`just typecheck`（含测试）的错误清单核对每张卡实际触及的文件和改动点（每张 ≤150 点、≤20
分钟），超了按文件再切，触及表外文件就停线报 lead。派工书写死：只替换载荷的生成和解析表达式，
不增删分支，不调整其他语句的先后；fatalx 文案一字不改；不跑 `just update`；不扩充 known 名单。

| 阶段       | 顺序                                                       | 卡与文件                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | 另外的退出条件                                                                                                                                                                                              |
| ---------- | ---------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1 边界     | lead → 1B-a → 1B-b → 1C → 1A → lead                        | **1C**（测试夹具归 app、删 `PeerId::into_inner`，§5.1、§5.3）：`app/{driver.rs,test_support.rs}`、`client/test_support.rs`、`process/process.rs`，以及 `connect_client` 的 19 个调用点所在文件的测试段；lead 删 `known/cfg-test-on-mod-only.txt` 那条登记。**lead**：根与 `tests/unit` 的 `Cargo.toml`、`Cargo.lock`、`justfile`（`test-lib`）、`build_manifest.py`、空的 `crates/soma-tmux-ipc` 骨架、删除 `client_request.rs`。**1B-a**（`DetachMode` 与 `send_ready`）：`command/{session/attach.rs,session/new.rs,client/detach.rs,interaction/mode/client.rs}`、`ui/mode/client/client_mode_state.rs`、`client/{client.rs,client_view.rs}`、`server/{server_actions.rs,client_loop.rs}`。**1B-b**（能力出口与测试 helper）：`client/{client_messages.rs,client.rs,client_view.rs,file/client_file.rs,test_support.rs}`、`command/queue/queues.rs`、`server/client_loss.rs`、`app/driver.rs`、`format/{jobs/format_job.rs,expander.rs}`、`tty/client_tty/tty_driver.rs`、`command/session/new.rs` 的测试段。**1A**（搬类型号与常量）：`crates/soma-tmux-ipc/src/{lib.rs,message_type.rs,frame.rs}`、`crates/soma-process/src/*`、`src/tmux_transport/*`，以及 client、server、app 里点名这些项的文件（只改引用路径）。**lead**：harness 3 行与 555、check.py 的两条新规则与 known 文件、`test_check.py` | harness `stat -c %a` 为 555、`git diff --numstat` 为 `3 3`；`just test-quick -E 'binary(identify_lifecycle)'` 2 个用例通过；§9 边界结构性测试全部按预期失败                                                 |
| 2 帧头     | lead → 2A                                                  | **2A**：`crates/soma-tmux-ipc/src/frame.rs`、`src/tmux_transport/{codec.rs,peer_message.rs,peer_link.rs,mod.rs}`、`crates/soma-process/src/{peer_sender.rs,process.rs}`，以及 §5.4 那一行检索出的 `PeerMessageHeader` 用户。**lead**：`pod-structs.txt`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     | 改动前后各跑一次 `just resource-probe`，两份 `evidence/report.json` 的 `snapshots[*]` 计数、`coverage`、`faults` 逐项相同；`python3 -B -m unittest discover -s tests/e2e -p 'test_resource_proof*.py'` 通过 |
| 3 载荷     | lead → 3A → {3B, 3C, 3G} → 3D → {3H, 3E, 3Fin, 3Fout} → 3I | **lead**：`message` 模块骨架（空文件与声明）、`ClientError::ConnectionMessageInvalid`、DIFF.md 指针。**3A**：`crates/soma-tmux-ipc/src/{payload.rs,outgoing.rs,message/identify.rs}`（定死三组共用的接缝）。**3B**：`message/lifecycle.rs`。**3C**：`message/file.rs`。**3G**：`message/command.rs`。**3D**（过渡发送接口 `send_outgoing`）：`crates/soma-process/src/peer_sender.rs`、`crates/soma-client/src/client_view.rs`。**3H**（文件传输原地换解析与生成，handler 签名不变）：`crates/soma-client/src/file/*`。**3E**：`crates/soma-app/src/role/client/client_role.rs`。**3Fin**（server 入站）：`crates/soma-client/src/client_messages.rs`、`crates/soma-server/src/client_dispatch.rs`。**3Fout**（server 出站）：`crates/soma-server/src/{client_loop.rs,client_flags.rs,server_actions.rs}`、`crates/soma-client/src/{client.rs,client_view.rs}`。3H、3E、3Fin、3Fout 文件不相交，并行。**3I**（删过渡接口、旧形式、旧类型和 `IpcError`）：上述 provider 文件、`src/tmux_transport/{command_message.rs,file_message.rs,peer_message.rs,mod.rs}`、`crates/soma-kernel/src/error.rs`                                                                                                                                                                                                                                                                                                            | §9 的逐字节帧测试与行为用例通过                                                                                                                                                                             |
| 4 传输归一 | lead → 4A → 4B → lead                                      | **lead**：派工前定死 driver 三个测试的观察方式。**4A**（建 `Peers`，过渡期由 `Process` 持有并转发）：`src/tmux_transport/{peers.rs,peer_sender.rs,listener 创建,mod.rs,test_support.rs}`、`crates/soma-process/src/{process.rs,peer_sender.rs,mod.rs,test_support.rs}`。**4B**（driver 接管、删转发）：`crates/soma-app/src/{driver.rs,resource_census.rs,role/server.rs,role/client/client_role.rs}`、`crates/soma-process/src/{process.rs,process_io.rs}`、`src/runtime/io_context.rs`、`crates/soma-server/src/{client_lifecycle.rs,client_dispatch.rs,server_socket.rs}`、`crates/soma-client/src/{lifecycle.rs,client.rs,test_support.rs,file/file_operations.rs 的测试段}`、`src/test_support.rs`、`ui/mode/client/client_mode_state.rs` 的测试段；超过 150 点时按文件串行再切。**lead**：`ALLOWED_DEPS`、`test_check.py`、`TMUX_IPC_USERS` 去掉 process、`handle-flow`/`protocol-boundary` 的句柄表改指 `tmux_transport` 里的新位置（删 `PROCESS_TRANSPORT` 小表）、文档                                                                                                                                                                                                                                                                                                                                                                             | `crates/soma-process/Cargo.toml` 不含 `soma-tmux-transport`、`soma-tmux-ipc`；resource probe 前后对比（含 shutdown 的 before、joined、after 三条记录）逐项相同；子测试 selector 的结构性测试按预期失败              |

- 阶段 3 的新旧接口只在阶段 3 内部并存（3D、3H 加，3I 删），不跨阶段。所有接缝（错误变体、`Detach`
  签名、字符串约定、`Peers` 参数位置）在派工前由 lead 定死，派工书的未决接缝为 0。
- 与 connection 设计稿合并后的顺序：本文 1 → 2 → 3 → 4 全部完成，再做 connection 的阶段
  1–3，connection 因此只按最终类型写一遍；代价是 server 入站的分支 在阶段 3 先原地改一次。connection
  阶段 2 里“统一出站载荷编码”已由本文阶段 3 完成，只剩 `ExitReply`。

## 11. 需要你决定的

1. **基线**：`src/ipc/file_message.rs`（现 `src/tmux_transport/file_message.rs`）没有入库，而
   HEAD（`7c1742f2`）的 `src/ipc/mod.rs` 第 6 行已经声明 `mod file_message;`，干净检出和
   `just pin-tree`（`git archive HEAD`）都编译不过。是否补一个提交由你决定（未经你要求我不提交）。在你决定之前，本计划按工作区现状实施；
   阶段 3 会把这个文件的内容搬进 `soma-tmux-ipc` 并删除它。

其余问题已按“自行裁定”的授权定下，裁定记录在 `_ref/progress/server-api/exploration.md` 的 G4 两节。
