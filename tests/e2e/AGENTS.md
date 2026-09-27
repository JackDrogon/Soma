# e2e driver

## 概览

真实 CLI/PTY 驱动：各场景的 shell 入口负责 bwrap 隔离，部分场景由 `check-*.py` 观察与判定。
用法与断言清单见 [`../README.md`](../README.md) 的“e2e 用法”，这里不复制。

## 在哪里找

| 关注点 | 位置 |
| --- | --- |
| 场景入口与对应观察器 | `*.sh`、`check-*.py`（以具体脚本为准） |
| 构建身份唯一定义 | `build_manifest.py` |
| 冻结构建 / 负控 proof | `freeze-resource-build.py`、`collect-resource-proofs.py` |
| 资源判据与 manifest 校验 | `resource_contract.py`、`resource_proofs.py` |
| driver 自身的确定性单测 | `test_*.py`（直接 `python3`，不起 server） |

## 局部约束

- `tests/verify.sh` 及需要冻结产物的场景先复制只读 binary 并核对哈希；独立场景也可经 `--binary` 指定被测文件。不要在同一次验证中把已冻结的 binary 偷换为重新链接后的 `target/` 文件；要求快照的场景若准备失败，必须在运行时检查前退出。
- harness 的 PASS 只是场景证据。资源验收需要 build manifest、proof manifest 与报告身份一并核对；
  独立诊断的 PASS 不能写成验收。
- 负控的“测试 PASS”与“持有态快照 FAIL”是两个结论，不要合并。
- 构建身份只在 `build_manifest.py` 定义；新增输入或字段改这里，不在其他脚本另算哈希。
- 每个场景用自己的私有 socket，只清理本次创建的 server；新增入口复用 `../lib/sandbox.sh`。
