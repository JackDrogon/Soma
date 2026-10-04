# control 公开 control mode

## 概览

tmux control mode（`-C`/`-CC`）的公开文本协议：命令行读入、回复分帧、pane 输出与异步通知。与 `src/ipc/` 的私有 imsg 无关，这里的输出格式本身就是兼容性契约。

## 文件地图

| 关注点 | 位置 |
| --- | --- |
| 模块声明、对外门面导出、跨文件测试 fixture | `mod.rs` |
| `ControlCtx` 定义、完整实现与私有领域操作组合 | `context.rs` |
| `ControlClients` 领域视图、通知资格与扇出、deferred output/EOF dispatch、保留 client payload census | `clients.rs` |
| 每 client 状态、pane/window/block 注册与所有权、回复写入/输出刷新与 age 流控规则 | `state.rs` |
| `ControlReplies`、`ControlLine`、`ControlReplyBuffer`（回复预算、guard 与延迟通知） | `reply.rs` |
| `ControlOutputQueue`、`%output`/`%extended-output` 编码与 pending 调度 | `output.rs` |
| `ControlPaneOutput`：pane cursor、off/pause/continue 与背压读取判断 | `pane_output.rs` |
| `ControlTransport`、`ControlTransportState`（生命周期标志）、`ImmediateControlOutput`、endpoint 所有权、事件、打开/关闭、退出等待 | `transport.rs` |
| LF 分行、命令提交与 parse-error framing | `input.rs` |
| `ControlSubscriptions`、`%subscribe` 增删与 monitor change 映射 | `subscription.rs` |
| 事件路由与 pinned payload 的 ID/名称读取规则 | `notify.rs` |
| 通知字节编码及 golden tests | `notification.rs` |

描述符 I/O 经 `src/app/endpoint.rs`；上游对照 `control.c`、`control-notify.c` 与 `regress/control-client-sanity.sh`。

## 局部约束

- guard block 打开期间产生的通知进入 `DeferredLines`，按产生顺序在 `%end`/`%error` 之后输出；不得插进 guard 内部，也不得重排。
- pane 数据是原始字节：`%output` 只对 0x20 以下的控制字节和 `\` 做八进制转义，其余字节（含 0x7f 与非 UTF-8）原样透传；不要改成 UTF-8 校验或替换。
- guard 行字段（时间、命令号、flags）按基线格式逐字输出；改动分帧时补充或更新 `reply.rs` 中的逐字节与顺序断言测试。
- 背压以 block 队列与 `pause_age` 计算，`%pause` 的触发与跳过语义跟随固定 C 版；不要用丢弃数据来替代暂停。
