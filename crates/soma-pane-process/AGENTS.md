# soma-pane-process

pane 背后的程序（上游 `struct window_pane` 里进程相关的字段）：程序的身份与退出状态。记录按 `PaneKey` 存放；
pane 的字节流在 `soma-pane-io`，模型、布局与屏幕在别处。纯数据，不依赖 runtime。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `pane_process.rs` | `PaneProcess`：argv、shell、cwd、pid、tty 名、原始退出状态、死亡时刻、pipe 子进程 pid |
| `pane_processes.rs` | 按 `PaneKey` 的伴随表 `PaneProcesses` 与角色持有它的借用单元 `PaneProcessState` |

## 设计约束

- 这里只有记录，不放规则：什么时候能销毁 pane、谁在等它退出、退出码怎么换算，都由调用方（mux 的规则、server 的编排）
  用这里的事实来判断。
- 等待 pane 退出的命令（server 的 `PaneWaits`）、编辑器临时文件（server 的 `PaneEditors`）、resize 定时器的次序（mux 的
  `Pane`）都不放进记录；新增的「与 pane 相关」的状态先问它属于哪个领域，不要因为键是 `PaneKey` 就塞进来。
- pid 是 `u32`，退出状态是原始 `waitpid` 值；解码用 `soma-child` 的 `WaitStatus`。
- 记录与模型、字节流、屏幕记录同点注册、同点取出（编排在 mux 与 server）；回收时程序记录先于字节流释放。
