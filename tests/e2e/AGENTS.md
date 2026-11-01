# tests/e2e

真实 CLI/PTY 场景：每个场景一个 shell 入口负责 bwrap 隔离，多数配一个 `check-*.py` 观察器做判定。用法见
[../README.md](../README.md)，断言与证据边界见[验收设计](../../docs/verification.md#场景证据与边界)，
资源报告见[资源 witness 契约](../../docs/resource-witness-report.md)。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `<scene>.sh` | 场景入口：建立隔离、冻结被测 binary、调用观察器 |
| `check-<scene>.py` | 场景观察器与判定 |
| `resource_contract.py` | 资源记录与 shutdown 阶段判据，供 `check-resource-probe.py` 使用 |
| `test_*.py` | driver 自身的确定性单测，直接 `python3` 运行，不起 server |

## 约束

- 需要冻结产物的场景先复制只读 binary 并核对哈希，快照准备失败就在运行时检查前退出；同一次验证中不把冻结的 binary
  换成重新链接的 `target/` 文件。
- 每个场景用私有 socket，只清理本次创建的 server。
- 场景 PASS 只是场景证据，不等于资源验收。
- 内部资源诊断必须单独构建并立即冻结被测 binary；不得把插桩结果写回无插桩性能记录。
