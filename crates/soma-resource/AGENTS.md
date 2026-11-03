# soma-resource

无领域语义的 IO 资源表；使用入口见 [README](README.md)。本文件说明内部布局与局部约束。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `src/lib.rs` | crate 文档与模块声明 |
| `src/kind.rs` | `Pty`、`Tty`、`Fd`、`Socket` 与按操作划分的能力 trait |
| `src/stream.rs` | 表项拥有、读写循环借用的 `Stream` 契约；同步控制默认返回 `Unsupported`，带描述符的读写默认退化为普通读写 |
| `src/handle.rs` | 单一所有者、可复制引用、代际身份与关闭 future |
| `src/io.rs` | 资源表：经注入的 `DescriptorOpener` 打开流与监听，`open` 接收已建好的流；按引用取 `Port`、载荷汇总；子进程的登记与回收 |
| `src/listener.rs` | `Accept` 契约与 `Listener`（不进流表，析构即关闭） |
| `src/child_wait.rs` | `ChildWait`：等一个子进程被角色的信号阶段回收；析构即注销 |
| `src/port.rs` | `Port`：一条流的读写、等待、偏移与解码；`Pty` 的尺寸与进程查询、`Tty` 的终端控制、`Fd`/`Socket` 的写半关、仅诊断用的描述符编号；`Socket` 的取帧配描述符与带描述符写 |
| `src/entry.rs` | 私有表项状态（含收发两个描述符队列）、读写循环的一轮服务 `service`、完成结果与等待者唤醒 |
| `src/io_loop.rs` | `Port::io_loop`（一轮服务、等待唤醒，循环到流结束）及使用内存流和脚本流的契约测试 |

## 设计约束

- 不出现领域词；资源种类按 OS 性质命名，使用者决定归属。
- 流只能通过 `Stream` trait 进入资源表。流由表项持有，不能移入读写循环任务；删除表项必须同步释放描述符。
- 描述符由角色装入的唯一 `DescriptorOpener` 打开，资源层不选具体适配器；新的资源种类在 trait 上加方法，不另加参数。
- 单条流的操作只挂在 `Port` 上，`Io` 不再提供按 `Ref` 的同名操作，避免两套入口。`Port` 持有表不持有流，领域记录存
  `Handle` 或 `Ref`，不存 `Port`，以免记录经表成环。
- 每次操作或 poll 内结束表借用，绝不跨 `.await`；访问回调中不重入资源表，也不丢弃句柄。
- 同步控制只委托流适配器，不在资源表里做 syscall；控制返回 `None` 表示流已不存在，`Some(Err(Unsupported))` 表示流没有该能力。
- 读写循环每轮最多一次写、一次读，每轮之后等待唤醒，所以一次 poll 只服务一轮；读取需要意图，只有关闭写方向后的排空读取例外。
- 取消读取不撤销读取意图，不丢弃已读数据；永久停读的读者用 `withdraw_read` 撤回意图（上游关 `EV_READ`），让未读字节留在
  描述符里。取消平滑关闭不撤销关闭，读写循环负责最终删除表项。
- 描述符不带位置：收到的描述符记下它那次读的字节范围，由帧的认领点决定归属；发送的描述符记下绝对写出位置，一次写只到下一个
  描述符之前，写出后关闭。资源层不懂帧格式，认领点由 `DescriptorFrame` 给出。
- 不提供调度器；调用方负责在流所属阶段运行读写循环，并约束每回合的轮数（`Spawner::spawn_io_loop`）。
- 测试用 current-thread Tokio 与 `LocalSet`，直接实现本地 `Stream` trait，不给生产代码增加测试入口。
