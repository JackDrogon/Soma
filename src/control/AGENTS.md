# control 公开 control mode

## 概览

tmux control mode（`-C`/`-CC`）的公开文本协议：命令行读入、回复分帧、pane 输出与异步通知。与 `src/ipc/` 的私有 imsg 无关，这里的输出格式本身就是兼容性契约。

## 文件地图

| 关注点 | 位置 |
| --- | --- |
| 每 client control 状态、命令行读入 `control_read_lines`、`%begin`/`%end`/`%error` guard | `mod.rs` |
| pane 输出 `%output`/`%extended-output`、流控 `%pause`、block 队列与 `control_ready` | `mod.rs` |
| 非 pollable 输出的同步写 `ImmediateControlOutput`；`%subscribe` 的 monitor 集 | `mod.rs` |
| 事件到 `%window-add`、`%session-changed` 等通知的映射 | `notify.rs` |

描述符 I/O 经 `src/app/endpoint.rs`；上游对照 `control.c`、`control-notify.c` 与 `regress/control-client-sanity.sh`。

## 局部约束

- guard block 打开期间产生的通知进入 `DeferredLines`，按产生顺序在 `%end`/`%error` 之后输出；不得插进 guard 内部，也不得重排。
- pane 数据是原始字节：`%output` 只对 0x20 以下的控制字节和 `\` 做八进制转义，其余字节（含 0x7f 与非 UTF-8）原样透传；不要改成 UTF-8 校验或替换。
- guard 行字段（时间、命令号、flags）按基线格式逐字输出；改动分帧时补充或更新 `mod.rs` 中的逐字节断言测试。
- 背压以 block 队列与 `pause_age` 计算，`%pause` 的触发与跳过语义跟随固定 C 版；不要用丢弃数据来替代暂停。
