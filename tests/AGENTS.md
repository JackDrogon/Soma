# tests/AGENTS.md

`tests/` 装仓库级的测试与验收：Cargo 集成测试、隔离的 CLI/PTY driver、上游回归、差分对照与参考契约 probe。用例清单、
前提与命令见 [README.md](README.md)，隔离模型与验收设计见 [verification.md](../docs/verification.md)；
单元测试不在这里，在各 crate 的源码文件里。

## 目录布局

| 位置 | 内容 | 指南 |
| ---- | ---- | ---- |
| `*.rs` | Cargo 集成测试，每个文件一个 test crate | — |
| `verify.sh`、`verify_snapshot.*` | 统一验收入口 `just verify` 及其自测 | [验收设计](../docs/verification.md) |
| `e2e/` | 真实 CLI/PTY 场景 driver | [e2e/AGENTS.md](e2e/AGENTS.md) |
| `upstream/` | 冻结 tmux `regress/` 的回归 driver 与授权适配 | [upstream/AGENTS.md](upstream/AGENTS.md) |
| `diff/` | 与冻结 Soma 基线构建的差分对照 | [diff/README.md](diff/README.md) |
| `runtime/`、`fixtures/` | 对固定 C 参考采集 native 契约的 probe 脚本；probe 的 C 源、期望输出与 terminfo 数据 | [参考契约](../docs/reference-contracts.md) |
| `perf/` | 性能测量与诊断工具，不属于验收 | [perf/AGENTS.md](perf/AGENTS.md) |
| `lib/` | 共享 bwrap sandbox、target 容量回收与回写检查 | — |

## 约束

- 所有入口都在 bwrap 私有环境中运行，用私有 socket，产物写入 `_ref/tmp`；sandbox 失败直接失败，不回退到宿主或默认
  tmux server。新增入口复用 `lib/sandbox.sh`。
- 固定 C 参考 probe 与 Soma 产品测试分开：native 契约 trace 是参考实现的证据，不是对 Rust 实现的验收。
- 上游适配只作用于一次性副本，且限于[上游套件契约](../docs/tmux-regress-suite.md)记录的已授权用例；不改冻结 fixture，
  不重试到通过，不改写已记录的失败。
- 验收检查（含差分对照）属于仓库，放在这里；`_ref/` 只放每次运行的产物与本地冻结基线。
- 源码形状与依赖方向的约束只用 Rust 工具链表达（依赖边、可见性、rustc/Clippy lint、`typos`），不写正则扫描 Rust 源码的脚本。
