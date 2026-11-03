# soma-interaction

客户端输入的控制器：按键与鼠标路由、窗口模式的初始化与输入、状态栏 prompt、pane 的 spawn 与 respawn，以及它们经命令队列
交回 owner 的续接（上游 `server-client.c` 的按键部分、`window-*.c` 的命令侧、`status.c` 的 prompt 回调、`spawn.c`）。
它在 `soma-command` 之上、`soma-handlers` 之下：handler 调用这里的控制器，控制器不认识具体 handler。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `key_dispatch.rs` | 按键与鼠标事件经 overlay、mode、按键表的分派 |
| `drag.rs` | 鼠标拖动动作的安装、更新与释放 |
| `pane_input.rs` | 一个按键或鼠标事件交给 pane 的 mode 或应用（`window_pane_key`） |
| `mode/` | 各窗口模式的 init、命令与按键效果（copy、tree、buffer、client、customize、clock、panes、switch） |
| `prompt/` | prompt 输入的交付策略、确认、command-prompt 的接受 |
| `spawn/` | window/pane 的 spawn 与 respawn 请求、editor 的打开与完成；pane PTY 经角色资源表 `open_descriptor` 以 `Pty` 类打开 |
| `spawn/respawn_request.rs` | 关闭后的提交或取消按 window、session 次序释放请求 pin，发送结果，再立即续跑被唤醒的命令队列；失效 item 只归还 pin |
| `continuations.rs` | 按键分派与状态栏 prompt 自动接受，组合根把它装进 `Executor` 的 continuation 绑定 |

## 设计约束

- 控制器只经 `CommandBorrow` 与各领域的公开 API 工作，不依赖 `soma-handlers`；需要执行命令时排进队列，由 `Executor` 分派。
- 续接只记 owner key，不存闭包；交付前先把 owner 从存储里取出，允许重入。
- copy-pipe 启动、tree 刷新与 tree prompt 自动接受由队列任务持有输入与原模式 share，按队列位置执行，移除 item 即取消。
- 本 crate 的测试夹具 `test_fixtures::mock` 绑定本层的续接与 prompt 交付，命令行为只用替身；断言真实命令效果的测试放在
  `soma-handlers`。
