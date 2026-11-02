# soma-app

组合根：进程入口、client/server 两个角色、驱动角色的单线程 turn 循环，以及持有全部上下文状态的根 `CoreState`。
它只装配和路由，不承载领域规则；server 侧每个连接的入站协议分发也在这里，因为它要同时点名协议与各上下文。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `entry.rs` | 进程入口与角色选择 |
| `core.rs` | `CoreState`：按上下文分段持有状态，并是各借用包（`mux_borrow`、`server_borrow`、`command_borrow` 等）的唯一装配点 |
| `core_owner.rs` | `CoreOwner`：持有根，在 `Drop` 中按序关闭 |
| `driver.rs`、`driver_turns.rs` | `RoleDriver` 与 `run_role`：一个 turn 内依次服务 outbox、等待、信号、peer、I/O 与延迟释放，把事件路由给各上下文 |
| `role_timers.rs` | 各领域的定时器表合成一个视图：driver 等最早的到期时刻，按 `(到期时刻, 次序)` 派发 |
| `phases.rs` | app 定义的任务家阶段与阶段数 |
| `pane_session.rs` | `PaneSession`：pane 流通过 open gate 后启动的泵、PTY 会话、pipe reader 与写进展 watcher |
| `control_session.rs` | `ControlSession`：control stdio 的泵、命令输入会话与低水位输出编码 |
| `control_probe.rs` | 输入会话认领的资源探针请求，由 driver 在同一回合回答 |
| `resource_census.rs` | 根对各资源 owner 的 census 汇总 |
| `connection/` | server 侧入站协议分发：一帧一个 `match`，解码后调一个底层操作；identify 的收尾顺序 |
| `role/client/` | client 角色（上游 `client.c`）与 fork 继承的启动锁 |
| `role/server.rs` | server 角色：监听、主循环与关闭 |
| `pane_ui.rs` | 只在测试构建存在：pane UI 伴随表与根的集成测试 |

## 设计约束

- **`CoreState` 字段的声明顺序就是析构顺序**，约束写在 `core.rs` 的字段注释里；新增字段先确定它与相邻 owner 的释放先后。
- 根上不保留下层借用包的方法别名或裸字段出借，测试同样经借用包访问。
- **分阶段迁移 I/O**：pane PTY、pipe 与 control stdio 的流由根共享的资源表持有，泵与会话在 `ENDPOINT` 家阶段运行，
  作用域跟随流关闭。会话是持 `Weak<CoreState>` 与键的对象，任务拿 `Port`；强根只在一次同步调用里存在，不跨等待，
  避免与 pane 或 client 的作用域形成环。peer socket 暂时仍由 core 服务就绪身份，其他 transport 仍经受监管的 task 和
  channel 回到 core；只按已批准的迁移改变各自机制。
- `RoleDriver` 独占调度器，在回合等待后推进 turn；泵每回合最多服务一次，其余任务在阶段配额内继续运行。
- 每类事件源都有派发配额（`*_DISPATCH_QUANTUM`），新增事件源走同样的有界 turn，不让单一来源饿死其他来源。
- peer 的一次服务按 读 → 逐帧同步派发 → 释放 → 写 的顺序；本次派发新排的帧留到下一轮发，以保持与上游相同的回包合并。
- pane 流读入的是原始字节，原样交给 owner，不在这里解码或裁剪；control 输入按行解码后逐行交给命令队列。
- client、session、winlink 的销毁走 `DeferredFree` 队列，在 turn 边界处理，不在回调中途直接销毁。
