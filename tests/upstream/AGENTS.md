# tests/upstream

在冻结的 tmux `regress/` 副本上逐 case 运行上游回归；按 manifest 识别基线（现行 `95c1c3d7`，旧基线 `e880cf63` 仍可运行）。
命令见 [../README.md](../README.md#上游回归)，已授权适配的精确范围见[上游套件契约](../../docs/tmux-regress-suite.md)。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `run-regress.sh` | driver：校验来源、选择 case、隔离运行与失败传播 |
| `tmux-regress-*.sha256` | 冻结来源的身份 manifest，按 `tmux.c` 的 SHA-256 选择 |
| `frozen_adapter.py` | 授权适配共用的来源校验 |
| `adapt_*.py` | 单项授权适配 |
| `partition_cases.py` | 慢 case 按场景组拆分并发执行 |
| `case-durations.tsv` | 历史耗时，只作启动顺序提示 |
| `test_*.py` | 适配与拆分的确定性单测 |

## 约束

- 先按 manifest 校验来源，不符即失败；不改 manifest 迁就输入。
- 适配只作用于校验后复制的一次性副本，且仅限已授权的 case；适配器核对源 SHA 与唯一原块，形状不符在写入前拒绝，
  并能逐字节恢复原文。不以新增适配绕过授权范围。
- case 身份不变：拆分后的场景组仍记为原 case，任一组失败即该 case 失败。case 只跑一次，不 skip、不 retry、不改写首次失败。
- `case-durations.tsv` 只决定启动先后；证据编号、输出与结果仍按冻结的字母序。
