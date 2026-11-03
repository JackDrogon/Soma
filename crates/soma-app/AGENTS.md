# soma-app

组合根：进程入口、client/server 两个角色、驱动角色的单线程 turn 循环，以及持有全部上下文状态的根 `CoreState`。
它只装配和路由，不承载领域规则；server 侧每个连接的入站协议分发也在这里，因为它要同时点名协议与各上下文。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `entry.rs` | 进程入口与角色选择 |
| `core.rs` | `CoreState`：按上下文分段持有状态（含 job registry 与回合请求），向 client/server 共用的资源表注入 runtime 的 `ReactorOpener`，统一打开流与监听；各借用包的唯一装配点 |
| `core_owner.rs` | `CoreOwner`：持有根，在 `Drop` 中按序关闭 |
| `driver.rs`、`driver_turns.rs` | `RoleDriver` 与 `run_role`：每个角色共用的进程回合表 `PROCESS_TURN`（outbox、等待、开回合、信号、peer、退役 peer），其余阶段由角色按自己的表排空，把事件路由给各上下文 |
| `role_timers.rs` | 各领域的定时器表合成一个视图：driver 等最早的到期时刻，按 `(到期时刻, 次序)` 派发 |
| `phases.rs` | app 定义的任务家阶段与阶段数（`ENDPOINT`、`PEER`、`FILE`、`JOB`、`TTY`、`COMMAND`） |
| `command_session.rs` | `CommandSession`：接纳异步命令到 `COMMAND` 阶段，每次 poll 临时升级弱根并借入命令状态与 IO，完成后交回命令仓库 |
| `tty_session.rs` | `TtySession`：attached 终端流的读写循环、读会话（交给 tty 解码）与写会话 |
| `pane_session.rs` | `PaneSession`：pane 流通过 open gate 后启动的读写循环、PTY 会话、pipe reader 与写进展 watcher |
| `control_session.rs` | `ControlSession`：control stdio 的读写循环、命令输入会话与低水位输出编码 |
| `file_session.rs` | `FileSession`：client 进程本地文件流的读写循环与读/写会话，每一步交给 `LocalFiles` |
| `control_probe.rs` | 输入会话认领的资源探针请求，由 driver 在同一回合回答 |
| `resource_census.rs` | 资源 owner 的 family 表与根级 census 汇总 |
| `connection/` | server 侧入站协议分发：一帧一个 `match`，解码后调一个底层操作；identify 的收尾顺序 |
| `role/client/` | client 角色（上游 `client.c`）与 fork 继承的启动锁 |
| `role/server.rs` | server 角色：将非阻塞 std listener 经角色的 `Io::open_listener` 打开，再交给传输层的接受会话；主循环与关闭 |
| `role/server_turn.rs` | server 的回合表 `SERVER_TURN` 与回合对象 `ServerTurn`（上游 `server_loop()`）：冻结的计数、命令队列排空、退出判断 |
| `pane_ui.rs` | 只在测试构建存在：pane UI 伴随表与根的集成测试 |

## 设计约束

- **`CoreState` 字段的声明顺序就是析构顺序**，约束写在 `core.rs` 的字段注释里；新增字段先确定它与相邻 owner 的释放先后。
- 根上不保留下层借用包的方法别名或裸字段出借，测试同样经借用包访问。
- **分阶段迁移 I/O**：pane PTY、pipe 与 control stdio 的流由根共享的资源表持有，读写循环与会话在 `ENDPOINT` 家阶段运行，
  作用域跟随流关闭。会话是持 `Weak<CoreState>` 与键的对象，任务拿 `Port`；强根只在一次同步调用里存在，不跨等待，
  避免与 pane 或 client 的作用域形成环。peer socket 也在根共享的资源表里，读写循环与读会话在 `PEER` 阶段运行，由
  `dispatch_peer_turn` 排空后同步派发会话的上报；client 进程的本地文件流在 `FILE` 阶段，job 流在 `JOB` 阶段，attached
  终端流在 `TTY` 阶段。所有流都在这一张资源表里，所有任务都在调度器里，没有另外的受监管 task 或 channel。
- `RoleDriver` 独占调度器，在回合等待后推进 turn；读写循环每回合最多服务一轮，其余任务在阶段配额内继续运行。
- 回合的次序只写在两张表里（`PROCESS_TURN`、`SERVER_TURN`），改次序就是改表并改钉住它的测试，不在表外插入步骤。
- server 回合先应用命令 guard 的释放事实、再回收延迟销毁；TTY、job、endpoint、format、file pass 后接纳并排空 `COMMAND`，
  然后排空普通命令队列。定时器派发后的第二次队列排空不运行 `COMMAND`：定时器唤醒的命令留到下一回合。
- 命令会话只在一次 `poll` 内升级弱根和装配借用包，等待时不持强根；命令仓库持有其任务作用域，detached 作用域随根释放。
- 每类事件源都有派发配额（`*_DISPATCH_QUANTUM`），新增事件源走同样的有界 turn，不让单一来源饿死其他来源。
- peer 的一次服务按 读 → 逐帧同步派发 → 释放 → 写 的顺序；本次派发新排的帧先进暂存区，回合边界并入写队列、下一回合写出，
  以保持与上游相同的回包合并。派发让 peer 变坏且没有待写帧时，同一次服务里就结束它。
- 永久停读的会话（control discard、bad peer）必须 `withdraw_read`，否则读写循环会替已停读的读者再读一次，抢走别人的输入。
- pane 流读入的是原始字节，原样交给 owner，不在这里解码或裁剪；control 输入按行解码后逐行交给命令队列。
- client、session、winlink 的销毁走 `DeferredFree` 队列，在 turn 边界处理，不在回调中途直接销毁。
