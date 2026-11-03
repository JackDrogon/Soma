# soma-test-harness

测试进程工具；使用入口见 [README](README.md)。本文件只讲内部布局与局部约束。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `src/child_test.rs` | 单测试子进程与私有 bwrap 沙箱重跑、仓库根查找 |
| `src/child_run.rs` | 子进程运行目录、locale 与日志 |
| `src/local_runtime.rs` | 测试用 current-thread 运行时 |
| `src/local_task.rs` | 测试用本地任务的完成句柄 |
| `src/fork.rs` | fork 子进程所有权、回收与信号屏蔽 |
| `src/allocator.rs` | 分配计数与 fork 后分配陷阱 |

## 局部约束

- 只能作为 `dev-dependencies` 使用，不进产品二进制；工具不认识领域概念，也不依赖 Soma 的事件运行时。
- 库不能替进程选分配器，不在本 crate 声明 `#[global_allocator]`；声明由使用陷阱或分配计数的测试二进制负责，见 README 示例。
- `ChildTest` 的单元测试在本 crate；分配器与 fork 工具的组合用例在使用方，现有对照用例位于
  `crates/soma-child/src/pipe_spawn.rs` 与 `crates/soma-child/src/pty_spawn.rs`（仓库根相对路径）。
