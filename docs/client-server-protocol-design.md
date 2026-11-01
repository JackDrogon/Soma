# client 连接的协议分发：`connection` 上下文（设计稿，实施中）

本文是 client 进程连接如何收发私有协议消息的设计稿。第 6 节出站方案由用户 2026-10-21 定为
A；其余待评审问题由 lead 按用户授权（“剩下的就不要问我，按照最好的架构
第一性原理出发”“design和plan的事情你自己做”）在 2026-10-21 裁定，见第 11 节；阶段 1 按本文实施。

> 2026-10-21：协议层改为独立 crate `tmux-ipc`，见 [tmux-ipc 设计稿](tmux-ipc-design.md)。本文第 4
> 节的“协议层”一行、第 5.1 节的签名（`PeerMessage` 的帧头类型、`ProcessIo` 在其阶段 4 后不再给出
> peer）、第 5.2 节用到的解码函数名、 第 5.4 节的错误码、第 6 节的出站结论、第 8
> 节最后一条（`process/protocol.rs` 不动）、第 9.2 节的阶段划分以该文为准。 同日更正：第 1.2
> 节原来说 exit 载荷拼了两份、`client_view.rs` 发 `MSG_READY`，两处都是测试代码，已改正。

讨论中已确定的前提（2026-10-20）：

- 起因：“server部分感觉混在一起，没有那种rpc的感觉，不是api分发”。
- 协议没有同步回包没关系，但异步回包也是回包，调用和应答都要能在代码里看出来。
- 不另造一层“全部消息”的枚举；分发逻辑放在上层。
- 分三层：“协议层，server处理各种connection，底层只管自己的接受到命令被调用”。
- 处理连接的那一层叫 `connection`。

其他约束：

- 兼容基线是固定 tmux `95c1c3d7`，下文 C 行号都指 `_ref/progress/upstream-sync/c-ref/95c1c3d7/`。
- 线上字节、帧处理时点、用户可见行为全部不变，继续与固定 C 的 client/server 互操作。
- 沿用 DDD 重组的设计原则（`_ref/progress/ddd-architecture/design/target.md`）：不加
  trait、不做动态派发、每个事实只有一个来源、 结构体字段不跨 crate。

## 1. 现状与问题

### 1.1 一帧入站消息经过四层分发、跨三个上下文

```text
app/driver.rs::dispatch_peer_message
  → server/client_dispatch.rs::server_client_dispatch
    → client/client_messages.rs::dispatch_client_message      按 MessageType 分 21 个分支
  → server/client_dispatch.rs::dispatch_request                按 ClientMessage 再分一次
→ app/driver.rs::dispatch_server_client_frame                  按 CommandHandoff 交给 command
```

- **底层知道协议。** client 上下文按 `MessageType` 分支；identify 每个字段的解析和写入 `Client`
  在同一个函数 `ClientIdentify::dispatch(MessageType, &mut PeerMessage)`
  里；`Client::dispatch_shell` 自己拼 `MSG_SHELL` 并杀 peer； `MSG_COMMAND` 的载荷在 client
  里解码，失败时也在 client 里排队错误。
- **中间值的含义不统一。** `ClientMessage::Resize` 是请求；`ClientMessage::Identified`
  是已经提交完成的结果； `ClientMessage::Handoff` 是要上层继续做的事。
- **调用关系看不出来。** `MSG_UNLOCK` 和 `MSG_WAKEUP` 被合成一个
  `ClientMessage::Wakeup`，看不出它们分别是 server 锁屏调用、 挂起调用的应答。
- **绕的原因是依赖方向。** 收到 `MSG_COMMAND` 要交给 command，但依赖方向是 command → server，server
  不能调 command， 只好把“要交给 command 的工作”装进 `CommandHandoff` 一路返回给 app。

### 1.2 出站发送散在各处

| 消息                                      | 发送位置                                                      |
| ----------------------------------------- | ------------------------------------------------------------- |
| `MSG_READY`                               | `command/session/attach.rs`、`command/session/new.rs`         |
| `MSG_LOCK`、`MSG_SUSPEND`、`MSG_EXITED`   | `server/client_loop.rs`（每轮维护时 TTY 停止或关闭）          |
| `MSG_EXITED`（非 TTY client）             | `server/client_dispatch.rs`                                   |
| `MSG_EXEC`                                | `client/client_view.rs`                                       |
| `MSG_FLAGS`                               | `server/client_flags.rs`                                      |
| `MSG_EXIT`、`MSG_SHUTDOWN`、`MSG_DETACH*` | `server/client_loop.rs:634` 的 `check_exit`（唯一的生产拼装） |
| 文件调用（`MSG_READ_OPEN` 等）            | `client/file/client_files.rs`、`client/file/file_stream.rs`   |

### 1.3 连接状态分散

一个连接上“欠 client 什么应答、在等 client 什么应答”分在三处：

- `ClientFlags` 的 `IDENTIFIED`、`ATTACHED`、`SUSPENDED`、`EXIT`、`DEAD`；
- `client::Connection` 的 `exit_type`、`retval`、`exit_msgtype`、`exit_session`、`exit_message`；
- TTY 原生状态的 `pending_lock`（`tty/client_tty/tty.rs:407`）。

## 2. 协议里的全部调用

协议是**一条连接上的双向异步调用**：应答不在同一个函数调用里返回，而是稍后作为另一条消息到达，靠“同一连接上同一时刻
只有一个此类调用在途”或“stream id”对应到请求。

### 2.1 建立连接

| 调用     | 请求                                                                                                                                                                 | 应答                               | 说明                                                   | C                                                     |
| -------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------- | ------------------------------------------------------ | ----------------------------------------------------- |
| 版本校验 | 每一帧（版本号在帧头 `peerid` 低 8 位）                                                                                                                              | 版本不符时 server 回 `MSG_VERSION` | 每帧的前置检查，不是独立调用                           | `proc.c:139`、`client.c:659`                          |
| identify | `MSG_IDENTIFY_*` 共 11 种字段（flags、longflags、term、terminfo、ttyname、cwd、features、stdin fd、stdout fd、clientpid、environ）逐帧发送，最后 `MSG_IDENTIFY_DONE` | 无                                 | DONE 后发布 client-created；第一个 client 触发配置加载 | `client.c:443–487`；`server-client.c:2579–2592, 2790` |

### 2.2 client 发起、有应答（靠连接对应）

| 调用         | 请求                                | 应答                                                                                                                                                                          | 说明                                                   | C                                                                                                                   |
| ------------ | ----------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------- |
| 执行命令     | `MSG_COMMAND`（argc 加打包的 argv） | 命令让 client attach 则回 `MSG_READY`，client 进入 attached 并随即发 `MSG_RESIZE`；否则命令批结束后回 `MSG_EXIT`（retval 加 exit message）。执行期间的输出走 2.6 的写文件调用 | 每个连接只发一次                                       | `client.c:390`；`server-client.c:2594`；`cmd-attach-session.c:168`、`cmd-new-session.c:341`；`server-client.c:2312` |
| 要默认 shell | `MSG_SHELL`（空载荷）               | `MSG_SHELL`（shell 路径），随后 server 断开                                                                                                                                   | 当场回                                                 | `client.c:397`；`server-client.c:2645, 2955`                                                                        |
| 退出         | `MSG_EXITING`                       | `MSG_EXITED`；TTY client 等终端关闭后才回                                                                                                                                     | client 自己要走时发，也是 2.4“结束 attach”握手的第二步 | `client.c:540–546, 685, 752–780`；`server-client.c:2614–2620`                                                       |

### 2.3 client 发起、无应答

| 调用         | 请求         | 说明                                       | C                                           |
| ------------ | ------------ | ------------------------------------------ | ------------------------------------------- |
| 终端尺寸变化 | `MSG_RESIZE` | SIGWINCH 时发；收到 `MSG_READY` 后也发一次 | `client.c:549, 657`；`server-client.c:2598` |

### 2.4 server 发起、有应答（靠连接对应）

| 调用        | 请求                                                                                                        | 应答                                              | 说明                                                  | C                                                         |
| ----------- | ----------------------------------------------------------------------------------------------------------- | ------------------------------------------------- | ----------------------------------------------------- | --------------------------------------------------------- |
| 锁屏        | `MSG_LOCK`（lock-command）                                                                                  | client 跑完命令后回 `MSG_UNLOCK`                  | 在途期间 client 带 `SUSPENDED`                        | `server-fn.c:217`；`client.c:797–802`                     |
| 挂起        | `MSG_SUSPEND`                                                                                               | client 被 SIGCONT 恢复后回 `MSG_WAKEUP`           | 同上                                                  | `server-client.c:499`；`client.c:784, 558`                |
| 结束 attach | `MSG_DETACH`（session 名）、`MSG_DETACHKILL`、`MSG_EXEC`（命令加 shell）、`MSG_EXIT`、`MSG_SHUTDOWN` 五选一 | client 回 `MSG_EXITING`，server 再回 `MSG_EXITED` | client 尚未 attach 时，`EXIT`/`SHUTDOWN` 让它直接退出 | `server-client.c:2300–2320, 514, 543`；`client.c:741–782` |

C 对 `MSG_UNLOCK` 和 `MSG_WAKEUP` 的处理完全相同（`server-client.c:2622–2644`）：只要 client 带
`SUSPENDED` 就清掉， 不检查是否和在途调用配对；client 收到 SIGCONT 时无论是否被 server 挂起都会发
`MSG_WAKEUP`。本设计保留这一点。

### 2.5 server 发起、无应答

| 调用            | 请求                         | 说明                     | C                      |
| --------------- | ---------------------------- | ------------------------ | ---------------------- |
| client 标志变化 | `MSG_FLAGS`（整份 flags 位） | `refresh-client -f` 之后 | `server-client.c:3039` |

### 2.6 server 发起、应答靠 stream id 对应（文件传输）

| 调用   | 请求                                        | 应答                                                     | 说明                       | C                                |
| ------ | ------------------------------------------- | -------------------------------------------------------- | -------------------------- | -------------------------------- |
| 读文件 | `MSG_READ_OPEN`（stream、fd、路径）         | 若干 `MSG_READ`，最后 `MSG_READ_DONE`（stream 加 errno） | 读 client 的 stdin 或文件  | `file.c:367, 431, 759, 884, 911` |
| 取消读 | `MSG_READ_CANCEL`                           | 共用读文件的 `MSG_READ_DONE`                             | 读文件调用的取消           | `file.c:448–459, 823`            |
| 写文件 | `MSG_WRITE_OPEN`（stream、fd、flags、路径） | `MSG_WRITE_READY`                                        | 命令输出、`save-buffer` 等 | `file.c:225–353, 602, 661, 841`  |
| 写数据 | `MSG_WRITE`，可多帧                         | 无                                                       | 写文件调用内的数据流       | `file.c:475–492, 666`            |
| 关闭写 | `MSG_WRITE_CLOSE`                           | `MSG_WRITE_DONE`，client 写空缓冲后才回                  | 写文件调用的结束           | `file.c:504, 686, 533–549, 862`  |

`ClientFiles`（`crates/soma-client/src/file/`）就是这一组调用的在途表，key 是 stream id。

### 2.7 不算调用的

- 保留未用的 `MSG_IDENTIFY_OLDCWD`、`MSG_OLDSTDERR`/`MSG_OLDSTDIN`/`MSG_OLDSTDOUT`。
- 连接断开：没有对应消息，server 按“丢失 client”处理，相当于所有在途调用异常结束。

## 3. 参考：rmux 的做法

`/data/C/Source/GitHub/Projects/ProgrammingLanguage/Rust/rmux` 是用户提供的只读设计参考，不追求 tmux
1:1 兼容；只借结构，不借协议。

- 自定义线上协议：magic、varint 版本、长度加 bincode
  载荷（`crates/rmux-proto/src/{envelope,codec}.rs`），连接先走 `Handshake`
  协商版本和能力，`frame_kind.rs` 给每个变体固定编号。
- 连接分两阶段：detached 阶段是严格的同步
  RPC（`crates/rmux-server/src/listener.rs::serve_connection`）；分发结果
  `HandleOutcome { response, attach, control }` 可以把连接升级成 attach 流或 control
  流，锁屏、挂起、detach 都在 attach 流里。
- 每个 tmux 命令一个类型化请求和响应（`Request` 约 177 个变体），命令行在 CLI 端解析；server
  侧分发是 `handler_dispatch.rs` 的一个大 `match`。
- 没有 server 发起的文件调用：stdin 由 CLI 读，文件由 server 直接打开，输出放在响应里。
- 代价：依赖 server
  状态的展开（别名、`source-file`、`if-shell`）要另外处理，能力和帧编号要永久维护。

Soma 保留 tmux 线上协议，借两点：**每个连接有一个负责它的处理者**（rmux 的
`serve_connection`），**入站只有一个分发 `match`**。

## 4. 分层

```text
协议层       ipc + process::protocol    帧、MessageType、各消息载荷的编解码；不含任何行为
connection   crates/soma-connection/src/ 处理每个 client 连接：收帧 → 分发 → 调用底层操作 → 回包；判定协议错误
底层         client、server、command、   只提供被调用的操作，入参是已解码的值，不知道消息类型
             tty、queue……
```

- 依赖方向：`connection` 依赖 command、server、client、process、ipc 等；除 app 外没有上下文依赖
  `connection`。 `tests/source/check.py` 的 `ALLOWED_DEPS`
  加一行：`"connection": APPLICATION_BASE | {"command", "server", "client", "queue", "tty", "control", "language"}`
  （精确集合按实现时的实际边收窄），其余上下文的边不变。
- 这样 1.1 节最后一条的回传就不需要了：`connection` 本来就在 command 之上，可以直接调用。
- 与 C 的对应：`server-client.c`
  里处理连接的部分——`server_client_dispatch`、`server_client_dispatch_identify`、
  `server_client_dispatch_command`、`server_client_dispatch_shell`。

## 5. 入站：一个分发函数

### 5.1 入口与借用包

- 入口：`connection::dispatch(command: CommandBorrow<'_>, key: ClientKey, frame: Option<&mut PeerMessage>, peers: &mut Peers, io: &mut ProcessIo<'_>)`。
  `app/driver.rs::dispatch_peer_message` 的 `PeerTarget::ServerClient`
  分支只调这一个函数；`&mut Peers` 由 driver 经 `io_context_and_peers` 拆借传入（tmux-ipc 设计
  §5.1）。
- 借用包：直接收前驱包 `CommandBorrow`，`server()`、`clients()` 沿主干投影。原稿的
  `ConnectionBorrow { command }` 没有自己的字段，只是给 `CommandBorrow`
  换个名字，多一个装配点而无新事实，裁定不建（2026-10-21）。

### 5.2 分发函数的形状

```rust
/// 对应 C server_client_dispatch：一帧在本帧内同步处理完，不排队。
pub fn dispatch(command: CommandBorrow<'_>, key: ClientKey, frame: Option<&mut PeerMessage>, peers: &mut Peers, io: &mut ProcessIo<'_>) {
    // 前置：死 client 忽略；None 即连接丢失；无法识别的类型号忽略
    let Some(message) = frame else { return server::server_client_lost(command.server(), key) };
    let Ok(kind) = MessageType::try_from(message.header().message_type) else { return };
    if dispatch_message(command, key, kind, message, peers, io).is_err() {
        reject(&client, kind, peers); // 与现在一致：先记录 invalid-frame 诊断，再杀 peer
    }
}

fn dispatch_message(command: CommandBorrow<'_>, key: ClientKey, kind: MessageType, message: &mut PeerMessage, peers: &mut Peers, io: &mut ProcessIo<'_>) -> Result<()> {
    let clients = command.clients();
    match kind {
        // ── 建立连接：identify 字段按到达顺序提交 ──
        MSG_IDENTIFY_FLAGS     => identify::flags(clients, key, message.identify_i32()?),
        MSG_IDENTIFY_LONGFLAGS => identify::long_flags(clients, key, message.identify_u64()?),
        MSG_IDENTIFY_TERM      => identify::term(clients, key, message.identify_string()?),
        // ……其余字段同理，每个分支：解码载荷 → 调一个 client 操作
        MSG_IDENTIFY_DONE      => identify::done(conn, key, io)?,

        // ── client 发起的调用 ──
        MSG_COMMAND => command(conn, key, message)?,        // 应答：之后的 MSG_READY 或 MSG_EXIT
        MSG_SHELL   => { expect_empty(message)?; shell(conn, key, io) }   // 应答：当场 MSG_SHELL
        MSG_EXITING => { expect_empty(message)?; exiting(conn, key) }     // 应答：MSG_EXITED

        // ── client 的通知 ──
        MSG_RESIZE => { expect_empty(message)?; resize(conn, key, io) }

        // ── server 调用的应答 ──
        MSG_UNLOCK => { expect_empty(message)?; resumed(conn, key) }      // 应答 MSG_LOCK
        MSG_WAKEUP => { expect_empty(message)?; resumed(conn, key) }      // 应答 MSG_SUSPEND
        MSG_WRITE_READY => file::write_ready(conn, key, message.payload())?, // 应答 MSG_WRITE_OPEN
        MSG_WRITE_DONE  => file::write_done(conn, key, message.payload())?,  // 应答 MSG_WRITE_CLOSE
        MSG_READ        => file::read(conn, key, message.payload())?,        // 应答 MSG_READ_OPEN（数据）
        MSG_READ_DONE   => file::read_done(conn, key, message.payload())?,   // 应答 MSG_READ_OPEN（结束）

        _ => {} // 协议里有、server 不处理的类型：与 C 一样忽略
    }
    Ok(())
}
```

- 一个 `match`，分支按第 2 节的调用分组排列；每个分支是“解码载荷 →
  调一个操作”，应答关系写在分支旁的注释里。
- 载荷解码用协议层已有的函数：`PeerMessage::identify_{i32,u64,string}`、`CommandMessage::decode`、
  文件消息的 `decode_file_message`/`decode_file_result`（已下沉到
  `src/ipc/file_message.rs`）。`expect_empty` 是 connection 内的小工具。
- 协议错误（载荷畸形、重复 identify）的判定都在 connection；底层操作不再返回“协议错误”。

### 5.3 每个分支调用的操作

| 消息                       | connection 做的事（顺序与现在一致）                                                                                                                                                                               | 调用的底层操作                                                                                                                                                                                                      |
| -------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `MSG_IDENTIFY_*` 字段      | 已 identify 则判为协议错误；解码后调对应操作                                                                                                                                                                      | client：`set_features`、`apply_identify_flags`、`set_term_name`、`push_term_cap`、`set_ttyname`、`set_cwd`（不可进入时退回 HOME）、`put_environ`（只收带 `=` 的条目）、`set_pid`、`replace_identify_stdin`/`stdout` |
| `MSG_IDENTIFY_DONE`        | 提交身份 → 装 transport（control：`ControlClients::start`；TTY：注册 stdin 资源并初始化终端）→ resize → 置 `TERMINAL`、关 identify stdout → 发布 client-created → 过期 paste → 首个 client 且配置未完成时启动配置 | client：`commit_identity`、`take_identify_stdin`；server：`client_terminal::resize`、client-created 通知；command：`configuration::start_cfg`                                                                       |
| `MSG_COMMAND`              | client 正在退出则忽略；`CommandPayloadInvalid` 判为协议错误；argv 无法解包则排队 “command too long” 并要求退出；否则采样 read-only 后入队                                                                         | command：`CommandQueues::submit_incoming`；client：`queue_command_error`                                                                                                                                            |
| `MSG_SHELL`                | 取 default-shell（无效时用 `_PATH_BSHELL`），回 `MSG_SHELL`，杀 peer                                                                                                                                              | client：读选项；process：`kill_peer`                                                                                                                                                                                |
| `MSG_EXITING`              | 清 session → 重算尺寸 → TTY client 关终端，非 TTY client 立即回 `MSG_EXITED`                                                                                                                                      | server：`set_client_session`、`WindowResizes::recalculate_all`、`client_terminal::close`                                                                                                                            |
| `MSG_RESIZE`               | control client 忽略；更新 latest client → TTY resize → 重发终端查询 → 重算尺寸 → 有 session 时重绘并发 client-resized                                                                                             | server：`client_requests::resized`（原 `client_dispatch.rs::dispatch_resize`）                                                                                                                                      |
| `MSG_UNLOCK`、`MSG_WAKEUP` | 不带 `SUSPENDED` 则忽略；清除后若 fd 与 session 仍在：更新 activity → 启动 TTY → 重绘 → 重算尺寸 → 更新 session activity                                                                                          | client：`resume`；server：`WindowResizes`、`Sessions::update_activity`                                                                                                                                              |
| 文件应答                   | 解码 stream 与结果；推进在途调用；`MSG_READ` 推进后若有可交付数据，交给命令续接                                                                                                                                   | client：`client::file::{write_ready, write_done, read_data, read_done}`（已改为接收解码后的值）；command：`file_operations::deliver_data`                                                                           |

`identify` 系列操作现在写在 `ClientIdentify` 里、和解析混在一起，改后只保留“写字段”的部分，解析搬到
connection。

### 5.4 删除的东西

- 函数：`server::server_client_dispatch`、`client::dispatch_client_message`、`server/client_dispatch.rs::dispatch_request`、
  `app/driver.rs::dispatch_server_client_frame`、`client::server_client_dispatch_command`、`Client::dispatch_shell`、
  `ClientIdentify::dispatch`。
- 类型：`ClientMessage`、`CommandHandoff`、`FileFrame`、`IncomingCommand`（`CommandQueues::submit_incoming`
  改收 `client, arguments, read_only` 三个值）。`IdentifiedClient`（control 还是带 stdin 的终端）是
  client 提交身份后的 事实而非协议中间值，保留为 `ClientIdentify::finish`
  的返回值；`finish_identified_client` 改为返回 `bool`（本 client 是否启动配置）。
- 错误码：`ClientError::FileMessageInvalid`（文件应答畸形改由 connection 判为
  `ClientError::ConnectionMessageInvalid`，与现在杀 peer 的结果一致；`IpcError` 已在 tmux-ipc 阶段 3
  删除）。
- 未接入编译的草稿 `crates/soma-process/src/client_request.rs`（早期“全部消息枚举”方案，已放弃）。
- `server/client_dispatch.rs` 剩下的 `server_client_command_done`、`client_notification` 留在
  server（它们是命令完成和事件载荷，不是协议分发）：它们与 resize、exiting、wakeup 的 server
  用例一起放进 `server/client_requests.rs`（不含协议类型），`client_dispatch.rs` 删除。

## 6. 出站：待评审的决定

出站消息的触发点都在 connection 之下（1.2 节）：`check_exit`、锁屏/挂起、TTY 关闭后的 `MSG_EXITED`
发生在 `server_client_loop` 的每轮维护里；`MSG_READY`、`MSG_EXEC` 来自命令；文件调用来自
`client/file`。connection 在上层，这些地方不能调用它。三种做法：

| 方案                                     | 做法                                                                                                                                                                                                       | 优点                                            | 缺点                                                                                                                |
| ---------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------- | ------------------------------------------------------------------------------------------------------------------- |
| A：协议层提供编码，发送留在原处          | `process::protocol` 为每种出站消息提供一个编码函数（例如 `exit_payload(status, message)`、`detach_payload(name)`、`exec_payload(cmd, shell)`）；各触发点仍在 C 对应的位置调用 `peer.send(MSG_X, 编码结果)` | 发送时点与 C 逐点一致；载荷格式只有一份；改动小 | 底层仍然“会发协议消息”，只是不再自己拼字节                                                                          |
| B：底层只记意图，connection 统一发       | 底层把“要发什么”记进每个 client 的出站队列，connection 在每轮固定点取出并编码发送                                                                                                                          | 底层完全不知道协议                              | 发送时点变晚；`MSG_WRITE`（命令输出）和 `MSG_EXIT` 之间、`MSG_LOCK` 和 TTY 停止之间的相对顺序要逐个重新论证，风险大 |
| C：把触发出站的维护步骤也搬进 connection | `check_exit`、锁屏/挂起的发送步骤从 `server_client_loop` 拆出，由 connection 在 driver 调完 `server_client_loop` 后执行                                                                                    | 出站集中在 connection                           | `server_client_loop` 的步骤顺序被拆开，`MSG_READY`/`MSG_EXEC`（命令里发）和文件调用仍然在底层，最终还是要配合 A     |

**推荐 A。** 第 2 节的调用表说明，C 里每个出站消息的发送时点都绑定在某个状态变化上（命令批结束、TTY
停止、终端关闭）， 挪动发送点就要重新证明时序；A
只消除“载荷各拼各的”这个真正的重复，入站的“底层不知道协议”在第 5 节已经做到。

已定为 A（2026-10-21），并补一条：发送点只在 client/server 上下文里，command 经语义接口（如
`ClientView::send_ready()`）触发。 编码函数是 `tmux-ipc` 各消息类型的 `encode()`，由 tmux-ipc
设计稿阶段 3 完成。

## 7. 连接状态

### 7.1 状态放在哪

写这些状态的地方都在 connection 之下：命令设置退出码和 detach（`client_view.rs`），server
每轮维护时设置锁屏/挂起。 字段不跨 crate、底层不能依赖 connection，所以**状态仍归 client
上下文**，connection 只读取并据此判断和回包。 `ClientFlags` 的位还要通过 `#{client_flags}`
显示给用户、经 `MSG_FLAGS` 发给 client，不能删。

### 7.2 待发的退出应答：`ExitReply`

把 `client::Connection` 里的 `exit_type`、`retval`、`exit_msgtype`、`exit_session`、`exit_message`
合成一个值：

```rust
/// 执行命令或结束 attach 尚未发出的应答；在 check_exit 的完成点编码发出。
pub enum ExitReply {
    Exit { status: i32, message: Option<BString> },   // 默认 Exit { status: 0, message: None }
    Shutdown,
    Detach { kill: bool, session: BString },
}
```

`MSG_EXEC` 在 C 里直接发送（`server_client_exec`），不经过退出完成点，不进 `ExitReply`。

### 7.3 等待 client 应答的锁屏/挂起

现在由 `SUSPENDED` flag（10 个文件、20 处读写）加 TTY 的 `pending_lock`
表示。两者是同一件事的两半，只能留一个来源：

- **方案 1**：保留 flag 作为唯一来源，`pending_lock` 只在发 `MSG_LOCK`
  前暂存命令。改动最小，但“在等哪个应答”看不出来。
- **方案 2**：client 上存 `awaiting: Option<ClientCall>`（`Lock` 或 `Suspend`），`SUSPENDED` 位在读
  flag、发 `MSG_FLAGS`、展开 `#{client_flags}` 时由它现算。调用关系清楚，但要改全部 20 处。

倾向方案 2。由于 C 不检查配对（2.4 节），收到 `MSG_UNLOCK`/`MSG_WAKEUP` 都只是把 `awaiting`
清空，不比较种类。

**2026-10-21 实施前重新裁定（lead，读代码与 C 后）：方案 2 撤回，`SUSPENDED`
位保持为唯一事实来源，本节不改代码。**

- 前提不成立：`pending_lock` 与 `SUSPENDED` 不是同一事实的两半，而是先后两个事实。`pending_lock`
  是“终端停下前暂存的 lock-command”（`ServerActions::lock_clients`
  存入）；终端停下的同一点（`server/client_loop.rs::drive_client_terminal`） 置 `SUSPENDED`
  并取走它，有则发 `MSG_LOCK`、无则发 `MSG_SUSPEND`。两者从不同时表示“在等应答”。
- 方案 2 会改行为：C 的 `IDENTIFY_FLAGS`/`IDENTIFY_LONGFLAGS` 把 client 发来的位直接 `|=` 进
  `c->flags` （`server-client.c:2817,2824`），client 自己就能置 `SUSPENDED`；由 `awaiting`
  现算该位会丢掉这一点。
- “在等哪个应答”没有读者：C 不检查配对，Soma 的 `resumed`
  也不区分；为它加状态是没有消费者的投机字段。
- 因此阶段 3 只剩第 7.4 节的改名；`SUSPENDED` 的唯一来源条件已满足：所有读写都落在同一份
  `Client.flags` 上——server 经 `Client::{suspend, resume}` 置位与清除，identify 经
  `ClientIdentify::{flags, long_flags}` 把 client 发来的位并入（与 C 的 `|=` 一致）。

### 7.4 `client::Connection` 改名

新上下文叫 connection 以后，client 里的同名结构体容易混淆。它剩下的字段是名字、peer
sender、凭证、pid、终端 fd 别名、 identify 描述符和拆除标记，建议改名为
`PeerIdentity`（名字可在评审时再定）；`ExitReply` 作为 `Client` 的直接字段。

实施（2026-10-21）：已改名 `PeerIdentity`。`ExitReply` 放在 `PeerIdentity` 里（字段
`exit_reply`，取代原来的 `retval` 等四个字段）， 不作 `Client` 的直接字段：它与 exit deadline
序号、拆除标记同属“这条对端连接的退出”，经 `Client::exit_reply()` 读取。

## 8. 必须保持的不变量

- 每条入站消息都在本帧内同步处理完，中间不插入事件循环轮次，也不新增队列。
- identify done 的顺序：resize 先于 `TERMINAL`，`TERMINAL` 先于 client-created，client-created 先于
  paste 过期，paste 过期先于配置启动。
- 协议错误：先记录 invalid-frame 诊断，再杀 peer；能识别但不处理的消息类型忽略。
- `MSG_EXIT` 载荷字节、`MSG_DETACH`/`MSG_DETACHKILL` 的选择、各出站消息的发送时点不变。
- `MSG_UNLOCK` 与 `MSG_WAKEUP` 都结束挂起，不检查配对。
- `process/protocol.rs` 不变，锁定的 identify harness 不需要再改。

## 9. 测试与分阶段

### 9.1 测试

- 载荷解码与编码函数：往返测试、畸形载荷，期望值取现有测试（`client_dispatch.rs`
  的空载荷拒绝、截断文件帧、identify 宽度）。
- 分发：每个被处理的消息类型至少一条用例，验证调到正确的操作、时序不变；现有行为测试只换入口，期望值不改。
- 门禁：identify lifecycle、`control_*`、`lifecycle-contracts`（含 lock-client 的 escape timer
  用例）、上游回归全量、`just verify --full`。

### 9.2 分阶段

| 阶段 | 内容                                                                                                                                                                      | 退出条件                                                                     |
| ---- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------- |
| 1    | 建 `crates/soma-connection/src/`（入口直接收 `CommandBorrow` 与 `&mut Peers`）；入站分发搬入 connection；client 的 identify/shell/command 去掉协议解析；删除第 5.4 节列出的函数和类型 | `MessageType` 在入站方向只出现在 `connection::dispatch_message` 一处；全量门 |
| 2    | `ExitReply`（出站编码已由 tmux-ipc 阶段 3 统一）                                                                                                                          | 待发的退出应答只有一个事实来源；全量门                                       |
| 3    | 锁屏/挂起状态按第 7.3 节选定的方案收口；`client::Connection` 改名                                                                                                         | `SUSPENDED` 只有一个事实来源；全量门                                         |

client 角色（`app/role/client/client_role.rs`）也按 `MessageType` 分支，可以在阶段 2
之后按同样形状整理，是否一起做待评审。

## 10. 不在本文范围

- server 内部服务接口：command/app/ui 直接调用 server 下 42 个模块的自由函数，`ServerActions`（1781
  行、157 个调用点）、 `crates/soma-server/src/` 55 个文件平铺。另起设计。
- control mode（`-C`）：它也是一种连接，以后若要整理入站，自然放进 `connection`，但本文不动。
- 不改线上协议，不引入握手、能力协商或每命令一个类型化请求（rmux 的做法）。

## 11. 待评审的问题

1. ~~出站方案：第 6 节的 A、B、C 选哪个？~~ 已定为 A（2026-10-21）。
2. ~~锁屏/挂起的事实来源~~：先裁定方案 2，实施前读代码后撤回、保留 `SUSPENDED`
   位为唯一来源（lead，2026-10-21，理由见第 7.3 节末）。原裁定：方案
   2。“在等哪个应答”是一个事实，`SUSPENDED` 位由它现算；阶段 3 实施。
3. ~~`client::Connection` 改名~~：`PeerIdentity`（lead 裁定，2026-10-21）；阶段 3 已实施。
4. ~~client 角色那一侧是否一起整理~~：不在本轮（lead 裁定）。client 角色本来就在端点 app
   里，分支直接调本进程的 终端操作，没有 server
   侧“底层知道协议”的分层问题；整理它不改变任何依赖边，留作单独的可读性工作。
5. ~~`connection` 的依赖集合~~：认可并按实际边收窄为
   `APPLICATION_BASE | {"command", "server", "client", "control",
   "events", "tmux_transport"}`（lead
   裁定）；connection 是端点，同时加入 `TMUX_IPC_USERS`。

## 附：工作区里与本设计相关的改动

- `client/file/file_operations.rs` 的
  `file_write_ready`、`file_write_done`、`file_read_data`、`file_read_done` 改为接收已解码的值，
  `server/client_dispatch.rs` 的文件分支在调用前解码：这两处已随提交 `7c1742f2` 入库。
- `src/ipc/file_message.rs`（文件消息载荷编解码）**没有入库**，而 HEAD 的 `src/ipc/mod.rs`
  已声明这个模块，干净检出编译不过，见 tmux-ipc 设计稿 §11； 它的内容将在 tmux-ipc 阶段 3 搬进
  `tmux-ipc`。
- 未接入编译、将删除：`crates/soma-process/src/client_request.rs`（未入库）。
- 早期草稿 `_ref/progress/server-api/design.md`、`plans/server-api.md` 已被本文取代。
