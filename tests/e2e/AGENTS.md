# e2e driver

## 概览

真实 CLI/PTY 驱动：各场景的 shell 入口负责 bwrap 隔离，部分场景由 `check-*.py` 观察与判定。
用法与断言清单见 [`../README.md`](../README.md) 的“e2e 用法”，这里不复制。

## 在哪里找

| 关注点 | 位置 |
| --- | --- |
| 场景入口与对应观察器 | `*.sh`、`check-*.py`（以具体脚本为准） |
| 资源记录与 shutdown 阶段判据 | `resource_contract.py`（`check-resource-probe.py` 使用） |
| driver 自身的确定性单测 | `test_*.py`（直接 `python3`，不起 server） |

## 局部约束

- `tests/verify.sh` 及需要冻结产物的场景先复制只读 binary 并核对哈希；独立场景也可经 `--binary` 指定被测文件。不要在同一次验证中把已冻结的 binary 偷换为重新链接后的 `target/` 文件；要求快照的场景若准备失败，必须在运行时检查前退出。
- harness 的 PASS 只是场景证据，不等于资源验收。
- 每个场景用自己的私有 socket，只清理本次创建的 server；新增入口复用 `../lib/sandbox.sh`。
