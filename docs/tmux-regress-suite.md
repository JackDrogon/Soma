# 固定 tmux 上游回归套件

本文说明 `tests/upstream/` 的输入校验、隔离及已授权的一次性副本适配；运行命令见 [tests/README.md](../tests/README.md#上游回归)。

## 输入身份与 manifest

driver 要求显式给出固定 source tree，也接受内容完全匹配 manifest 的其他副本。按 `tmux.c` 的 SHA-256
选择 manifest，准备输入前校验排序后的 `sha256sum regress/...` 清单整体摘要、文件/case 数与 `tmux.c`；
现行版还 pin case 读取的 `tmux-protocol.h`。

| 基线 | 已验证副本（相对仓库根） | manifest（位于 `tests/upstream/`） | 文件 / case 数 |
| --- | --- | --- | --- |
| `95c1c3d7` | `_ref/progress/upstream-sync/tmux-source-95c1c3d7` | `tmux-regress-95c1c3d7.sha256` | 361 / 216 |
| `e880cf63` | `_ref/progress/tmux-rust-port/tmp/20260912T041457Z/tmux-source` | `tmux-regress.sha256` | 299 / 151 |

支持指定一个或多个 case（`.sh` 可省略），完整套件必须显式 `--all`；`--list` 只校验输入并列出 case，
不运行它们。单项 wall 上限最多 180 秒。worker 数与 case 启动顺序见
[验收并发规则](verification.md#并发时限与重跑)。

## 每项隔离与证据

校验后的 disposable 输入每次 invocation 只复制和适配一次。每个 case 用 `cp --reflink=auto` 获得
`regress/` 与 `tmux.c` 的私有可写副本，以及只读 bind 的被测 binary、独立的 `HOME`、`TMPDIR`、
`TMUX_TMPDIR` 与 namespace，不共享可变 case work。

不用 overlay：bwrap 在非特权 user namespace 挂载 overlay 时，内核无法解码 file handle，每个 case
都会向 dmesg 写一条 `falling back to xino=off`。成功 case 的副本清理，失败 case 的工作副本、argv、
shell trace、结果与耗时日志保留在本次 run root；独立调用默认写入 `_ref/tmp/soma-upstream-regress-*`。
case 只运行一次，没有 skip、retry-to-pass、fixture 源文件修改或 golden 更新。

## 环境透传适配

`terminal-feature-utf8.sh` 和 `new-session-environment.sh` 的内层 `env -i` 会丢弃隔离所需环境；
driver 校验输入后，只在 disposable copy 额外透传 `LD_LIBRARY_PATH`、`TMUX_TMPDIR`，其余 fixture
与断言不变。`95c1c3d7` 的 `display-message-client.sh` 在 attach 两个内层 client 的唯一一处 `env -i`
也经用户授权按同一规则透传；旧 151 项套件没有该文件，不受影响。

## 旧套件同步适配

下面两项只改旧 151 项套件。`95c1c3d7` 已自带等价的 marker/prompt 关闭等待，适配器识别新版 SHA 后
不改任何字节。两个适配器共用 `frozen_adapter.py` 的 source hash 与唯一块校验。

### tty-keys

旧 `tty-keys.sh` 不是未经修改直接执行的上游脚本。经用户知情授权，driver 在 manifest 校验并复制出的
disposable copy 中，对原 background `command-prompt -k` 做精确形状适配：每次 `assert_key` 增加
单调递增的短 ASCII prompt marker，替代固定 50ms 等待；outer nested tmux 的 `capture-pane`
明确看到本次唯一 marker 后，才执行原 `$TMUX send-keys`。

每次 capture 上限 1 秒，readiness 轮询窗口 2 秒；窗口内已开始的最后一次 capture 最多另用 1 秒及
0.1 秒终止宽限。capture 错误或 marker 未就绪都令 case nonzero，整个 case 仍受原单项最大 180 秒
wall limit 约束。

适配器只接受固定源 SHA-256 与唯一原同步块；重复、已适配或其他形状在写入前失败，精确移除生成块即可
逐字节恢复冻结原文。完整按键集合、调用行、format string、background/wait、`actual_name` 与
`expected_name` 比较、递归、其他等待和断言不变。这是测试同步纠正，不改产品算法或超时策略，也不把
既有 `tty-keys` TIMEOUT 记录改写为 PASS。

### prompt history

`prompt-words-history.sh` 的独立授权适配处理 Escape 后立即进入下一次 M-r 的同步缺口：相邻字节可能被
终端解为 Meta-Escape 和普通 r，得到 `show-r`。debug、release 与固定 C 在受控合批下都能出现，故不改产品解码。

适配器只在该唯一位置临时设置正常 status marker，发送原 Escape，等 marker 可见且旧 `(word)` prompt
不可见，再恢复原 status format。等待窗口 2 秒，每次 capture 最多 0.5 秒及 0.1 秒终止宽限，status
查询/修改各最多 1 秒。原 case 总超时、按键集合、history/结果断言和其他固定等待不变，工具通过 PATH 调用。

原文件 SHA 与唯一同步块必须匹配；已适配或其他形状在写入前拒绝，反向替换能逐字节恢复原文。每次记录
`prompt-history-adaptation.log`，不改冻结来源，也不覆盖首次失败。

## 场景组拆分

`partition_cases.py` 只按表中精确形状拆分三个最慢 case；它们仍各占一个原始 case identity，但不是
未经修改直接执行的上游脚本。source manifest 校验并复制后，检查行数、每组唯一首行 marker 的行号、
公共前缀与共同 footer，只有公共前缀 + 各组 + footer 能逐字节重构原脚本才接受。

每组脚本 = 原公共 setup/helper + 该组完整场景 + 原 footer，经独立 `/bin/sh` 同时执行；各自 `$$`、
临时目录、`TMUX_TMPDIR`、server 和 socket 隔离。wrapper 等待全部组，将每组 trace 与 `PARTITION_GROUP`
结果写入原 case 的普通 runner 日志；任一组失败即 case nonzero，不缩短等待、不重试、不弱化断言。

| case | 公共前缀 / footer | 场景组 |
| --- | --- | --- |
| `alerts.sh`（新版 350 行；旧版 320 行） | 新版 1–167 行（旧版 1–148 行）/ `exit 0` | 原注释 marker 划分 bell、activity、silence、linked-window；14 个负向断言及 `sleep 0.5`/`sleep 3` 不变；新版另含 11 条 session flag 断言 |
| `osc-11colours.sh`（244 行） | 1–21 行：server 启动、`remain-on-exit`、`do_test` 定义 / `kill-server`、`exit 0` | 216 条独立 `do_test` 分为 named-forms、grey-0-49、grey-50-100、gray-0-49、gray-50-100；每条仍为 split、`sleep 0.25`、读 `#{pane_bg}`、kill-pane |
| `customize-mode.sh`（757 行） | 1–741 行：helper、全部 `test_*` 定义、首个 `cleanup_servers` / `cleanup`、`exit 0` | 14 个 `test_*` 按原顺序分为 options（4）、keys（5）、editor（3）、invalidation（2）；每项以 `start_client` 重启两台 server |

`test_partition_cases.py` 验证逐字节重构、场景完整性、隔离与逐组失败传播。其余长 case，如
`modal-pane`、`set-hook-B`、`lifecycle-deferred`，是状态连续的线性脚本，不能在不改语义的前提下拆分。

## 已知上游时序边界

`cursor-test1`、`cursor-test2` 存在首次输出采样竞态，现行套件的固定 C 也各出现过单次采样失败；旧套件
`screen-redraw-menus` 对 C 共享实现的输出顺序敏感。driver 不因此跳过或重试，失败仍使运行 nonzero；
这些不是 Rust 修复的通过证据。
