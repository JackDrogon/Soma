# 上游回归 driver

## 概览

在冻结的 tmux `regress/` 副本上逐 case 运行固定回归：现行基线 `95c1c3d7` 为 216 项，旧基线 `e880cf63`
的 151 项仍可按其 manifest 运行。命令与适配细节见 [`../README.md`](../README.md) 的“上游回归用法”。

## 在哪里找

| 关注点 | 位置 |
| --- | --- |
| driver、case 选择与失败传播 | `run-regress.sh` |
| 冻结来源身份（按 `tmux.c` SHA-256 选择） | `tmux-regress-95c1c3d7.sha256`（216 项，另 pin `tmux-protocol.h`）、`tmux-regress.sha256`（旧 151 项） |
| 授权适配的共用校验 | `frozen_adapter.py` |
| 单项适配 | `adapt_tty_keys.py`、`adapt_prompt_history.py` |
| 慢 case 场景组拆分 | `partition_cases.py` |
| 启动顺序提示 | `case-durations.tsv` |

## 局部约束

- 先按 manifest 校验 source tree，不符即失败；不更新 manifest 去迁就输入。
- 适配只作用于校验后复制的 disposable copy，且仅限 README 列出的已授权 case。
  适配器必须核对源 SHA 与唯一原块，已适配或形状不符在写入前拒绝，并可逐字节恢复原文。
- 现有同步适配复用 `frozen_adapter.py` 的校验；不得以新增适配绕过已授权范围。
- case identity 不变：拆分后的场景组仍记为原 case，任一组失败即该 case 失败。
  case 只跑一次，不 skip、不 retry、不改写首次失败。
- `case-durations.tsv` 只决定启动先后；证据编号、输出与结果仍按冻结字母序。
