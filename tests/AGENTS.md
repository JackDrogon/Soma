# 测试套件

## 概览

`tests/` 包含 Cargo 测试、隔离的 CLI/PTY driver、固定上游回归工具和参考契约
probe。权威的用例清单、前提、隔离模型与命令见 [`README.md`](README.md)。

## 定位

| 关注点                                      | 位置                                                                                          |
| ------------------------------------------- | --------------------------------------------------------------------------------------------- |
| Cargo 集成测试（每个文件一个 test crate）   | 顶层 `*.rs`                                                                                   |
| 单元与模块测试                              | 与实现相邻的 `src/**` 内 `mod tests`                                                          |
| 统一的 quick/full 验收入口                  | `verify.sh`                                                                                   |
| 源码规则检查与棘轮名单                      | `source/`（`check.py`、`known/*.txt`）                                                        |
| 与冻结 Soma 构建的差分对照                  | `diff/`（基线 `_ref/baseline/sync-95c1c3d7-sgr58-osc8/tmux`，见 [`diff/README.md`](diff/README.md)）     |
| CLI 与真实 PTY 检查                         | `e2e/`                                                                                        |
| 固定 tmux 回归用例与适配                    | `upstream/`                                                                                   |
| 对固定 C 参考运行的原生契约 probe 脚本      | `runtime/`                                                                                    |
| probe 使用的 C 源、期望输出与 terminfo 数据 | `fixtures/`                                                                                   |
| 性能测量工具                                | [`perf/README.md`](perf/README.md)（主要入口）；局部约束见 [`perf/AGENTS.md`](perf/AGENTS.md) |
| 共享 bwrap 设置                             | `lib/sandbox.sh`                                                                              |

## 局部约束

- 使用文档列出的 bwrap 隔离入口，配私有 socket，每次运行的输出放在 `_ref/tmp` 下。sandbox
  失败不得回退到宿主或开发者默认的 tmux server。
- 固定 C 参考 probe 与 Soma 产品测试保持区分。原生契约 trace 是关于参考实现的证据，本身不构成对 Rust
  实现的验收。
- 上游适配只作用于一次性副本，并限于明确记录、已授权的用例。不要改动冻结的源
  fixture，不要悄悄扩大适配，不要重试直到通过，也不要改写已记录的失败。
- [`perf/README.md`](perf/README.md)
  负责性能工具的用法与测量条件；修改这些工具或解读其输出前先查阅。
- 先跑受影响行为的定向测试，在完整前提与运行时间预算具备时再跑统一入口
  `just verify`。如实汇报实际跑了哪些检查。
- 验收检查（含源码规则与差分对照）属于仓库，放在 `tests/`；`_ref/` 只放每次运行的产物与本地冻结基线。
  `source/known/*.txt` 是棘轮名单：只能为已审查的例外增加条目并写 `#` 理由，不得为让检查通过而放宽。
