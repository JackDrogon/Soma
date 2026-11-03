# soma-client

server 侧的 client 会话实体：连接身份、identify、输入状态、命令队列准入与文件传输。client **进程角色**在
`soma-app/src/role/client/`，与这里的会话实体是两回事。生命周期编排（loss、每 turn 维护、通知）在 `soma-server`。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `client.rs` | `Client` 聚合根：peer 身份、终端、输入与 session 等根字段，以及单 client 的输出借用束 `ClientOutput` |
| `client_borrow.rs` | client 生产代码的唯一借用包 `ClientBorrow` |
| `client_flags.rs` | `ClientFlags`：tmux `CLIENT_*` 的 wire 与生命周期位（下层只收 `utf8`、`focused` 这类单个事实，不收整组 flags） |
| `client_registry.rs`、`client_state.rs` | client 存储与 accept 顺序；models + clients 联合借用的唯一规则（先 models 后 clients） |
| `client_view.rs` | `ClientView`：持借用包的 client 操作视图 |
| `client_pins.rs` | keep-alive pin 的签发与释放规则；最后一个 pin 才入延迟释放队列 |
| `queue_admission.rs` | 命令队列准入：为每个 item 取 client pin 再交队列 |
| `client_messages.rs` | identify 各字段的提交与终端安装（终端 fd 经资源表以 `Terminal` 类打开为 `Handle<Tty>`）；协议解码在 `soma-app/src/connection/` |
| `client_targets.rs` | 不持 pin 的 client 目标查询 |
| `input.rs`、`client_keys.rs`、`key_event.rs` | 输入状态、按键表引用、终端输入到 `KeyEvent` 的转换 |
| `client_appearance.rs` | 标题与 theme 的纯状态步骤 |
| `lifecycle.rs` | client 存储创建与 peer 注册顺序；继承 socket 的准备交给传输层，失败保留原 fatal 文案 |
| `exit_reply.rs` | 待发的退出应答 |
| `client_timer.rs` | client 的定时器（repeat、click、flush/exit、状态栏、消息与格式轮换重画），在 client 自己的表里 |
| `sort.rs` | 已 attach client 的排序快照 |
| `file/` | 文件传输：`ClientFile` 记录、registry 与 scope、`ClientFiles` 视图、I/O 状态与传输流程；本地文件经资源表以 `File` 类打开 |

## 设计约束

- client 不依赖 control、events 与 ui；表现状态在 ui 的伴随仓库里，需要它们的编排都在 server。
- 按键交互的控制器在 `soma-command`，由 app 在原输入点转交；client 不向上调用它。
- 文件协议保留 stream scope、errno、原始路径与完成顺序；续接与 I/O 在文件和 registry 借用结束后执行。
