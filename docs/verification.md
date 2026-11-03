# 验收入口与隔离模型

本文说明 `tests/verify.sh` 的阶段、证据与失败判据；运行命令见 [tests/README.md](../tests/README.md)。

## 隔离与被测产物

运行时入口通过 `tests/lib/sandbox.sh` 建立 Linux bwrap sandbox，固定使用
`--unshare-all --die-with-parent --new-session --ro-bind / /`，为 `/tmp`、`HOME`、`TMPDIR`、
`TMUX_TMPDIR` 建立本次运行的私有空间；只有本次 `_ref/tmp/soma-*` 下的 work/evidence 可写。
sandbox 不可用直接失败，绝不回退到宿主执行，也不连接或清理默认 tmux socket。随机工作目录不依赖历史
run ID、宿主 PID 或 session ID。`LD_LIBRARY_PATH` 不从宿主隐式继承，只接受显式 `--ld-library-path`。

产品测试默认使用当前构建，事件后端只有 `soma-runtime` 的 Tokio 实现，没有后端选择参数，也不需要
libevent 运行时。固定 C 参考工具与产品测试分开，见 [参考契约](reference-contracts.md)。

共享的 `sandbox_bind_binary` 经同一个已打开描述符记录 binary 哈希并只读挂载到 sandbox，不再复制到 run root；
这避免为每次运行复制约 90 MB 的 debug binary，也保证源路径被重新构建时，哈希与实际执行文件仍一致。
需要独立快照的入口则先复制只读 binary，准备失败必须在运行时检查前退出。

## quick 与 full

`just verify` 是统一验收入口。退出 0 表示所选阶段全部通过；失败时 stdout 的
`FAILED <阶段> log=<路径>` 指向日志。默认 quick scope 包含：

| 阶段 | 保证或检查内容 |
| --- | --- |
| `fmt-check` | `just fmt-check` |
| `typos` | `just spellcheck`，使用 [typos](https://github.com/crate-ci/typos) 与 `typos.toml` |
| `upstream-runner-tests`、`tool-tests` | `tests/upstream` 与 `tests/lib` 的确定性 Python 工具单测 |
| `typecheck` | `just typecheck`，任何 warning 都失败 |
| `lint` | `just lint`，全 feature Clippy，`-D warnings` |
| `doc-check` | 独立 crate 的全 feature rustdoc，`-D warnings`；doctest 在 `cargo-test` 中运行 |
| `cargo-build` | 构建并冻结只读快照 |
| `cargo-test` | 全部 Cargo targets，默认 features |
| `cli-smoke`、`pty-32-facts`、`lifecycle-contracts` | CLI/server、真实 PTY 与对象生命周期合约；`pty-32-facts` 沿用阶段标识，当前检查 41 个 facts |
| `upstream-regress` | 四项代表性上游回归 |
| `writeback` | 每次运行阶段的调用最后都执行，不受 `--only` 限制；检查 target 与 run root 所在文件系统的本次回写错误 |

编译检查共用 build 目录锁，依次执行。之后构建 `target/debug/tmux`，把成功产物复制到本次 `verify-*`
目录的独立只读 executable，并记录 SHA-256。构建或快照准备失败都令 `cargo-build` 失败；运行时阶段只会
`SKIP`，不会回退到 target 或旧 binary。`config.txt` 分别记录原 build path、快照路径和哈希。

准备通过后，Cargo 测试与运行时阶段并行；即使测试重新链接 `target/debug/tmux`，CLI、PTY 和 upstream 的
`--binary` 仍指向同一冻结快照。每个阶段仍执行并单独汇报。四项代表性上游回归为
`control-client-sanity`、`pane-ops`、`format-modifiers`、`new-session-environment`，分别覆盖 control mode、
pane/session 操作、格式展开与受控环境传递；**quick 不是完整 216 项回归，也不表示完整 tmux 兼容性**。

显式 `--full` 在 quick 之上增加 `typecheck-probe`（resource-probe cfg，0 warning）、`resource-probe`
（`just resource-probe`）、`layout-contracts` 及 [diff 工具](../tests/diff/README.md) 的七项对照：
`diff-terminal`、`diff-format`、`diff-screenwriter`、`diff-smoke`、`diff-cmd`、`diff-preview`、
`diff-list-order`。差分基线默认 `_ref/baseline/sync-95c1c3d7-sgr58-osc8/tmux`，可用 `--baseline` 指定。
`cargo-test` 改为 `just test`（all-features 加 doctest），上游回归改为全部 216 项。

## 并发、时限与重跑

统一验收默认 64 个 worker，`--jobs` 接受 1–64；独立 upstream 入口默认 1 个 worker。资源受限时可降低并发。
driver 按 `tests/upstream/case-durations.tsv` 中的历史毫秒耗时从长到短启动 case，缺少提示的最后启动；
该文件只影响启动顺序，evidence 编号、输出顺序和结果仍按冻结字母序。

长 case 的耗时主要来自脚本自己的固定 `sleep` 与轮询窗口，C 基准和 Rust debug 的耗时一致；
最慢的线性脚本 `modal-pane` 约 47 秒，增加 worker 不能进一步缩短它。每个阶段都有 wall 上限，单个 upstream
case 仍保留 180 秒上限，不会截断 `copy-mode-redraw` 约 31 秒的固定等待。

差分工具退出 3（基线自身不一致），或时序敏感的 `diff-list-order` 出现差异时，只单独重跑一次；
重跑通过记为 `FLAKY`，计为通过但在汇总单列，并保留首次日志。**上游 case 从不重跑**。

每次验收只建一个 `_ref/tmp/verify-*` 根目录，保存普通文本日志、失败 case 工作副本、`summary.json`
与 `summary.tsv`，不建 tar/gzip 或源码仓库副本。stdout 逐阶段打印 `PASS`、`FAIL`、`TIMEOUT`
或带明确原因的 `SKIP`；任何必需检查未完成或失败均返回非零。

## 分段运行与汇总

单次命令预算不足时，用同一 `--run-root` 分段累积，最后 `--report` 判定；缺任何阶段即失败。
同一 run root 只冻结一次快照，后续构建产物哈希变化会直接令 `cargo-build` 失败。
分段必须一段一段地跑：同一 run root 同时只允许一个调用（`verify.lock`，记录持有者 PID）。第二个调用直接以退出码 2 拒绝，
否则它会在第一个调用读快照时重建快照，或者在阶段结果还没写完时就去判定（`--report` 会把在途阶段当成缺失）。
持有者已经退出的锁视为过期，下一个调用接管它。

`--only` 接受阶段名或以下组：

| 组 | 内容 |
| --- | --- |
| `static` | 格式、拼写、Python 工具测试 |
| `check` | typecheck、lint、doc-check、typecheck-probe |
| `test` | 构建、Cargo 测试、resource-probe |
| `runtime` | 全部运行时阶段，自动带上 `cargo-build` |

分段调用只判定已运行的阶段，未运行阶段列为 `NOT_RUN`。

## 回写检查

`write()` 成功只表示数据进入页缓存，之后的设备故障或 zram 容量耗尽仍可导致回写失败，换出缓存后读回全零。
Linux 5.8 起，`syncfs(2)` 向描述符报告文件系统自该描述符打开以来的回写错误。因此在第一个阶段之前，
`verify.sh` 对 Cargo target（`CARGO_TARGET_DIR` 或 `target/`，跟随符号链接）和 run root 各打开一个描述符，
只交给最后的 `tests/lib/check-writeback.py`，其他阶段不继承。该工具逐个调用 `syncfs(2)`，任一错误（如 `EIO`）退出 1。

回写失败表示本次调用写下或读到的产物都不可信。按日志从 `journalctl -k` 查设备原因、腾出设备，
`just clean` 后用新的 run root 重跑；同一 run root 已记录的回写失败不会被后续分段覆盖。
`just clean` 清空 target 链接指向的目录但保留链接，`cargo clean` 只会删掉链接本身。
`tests/verify_snapshot.py` 覆盖通过、失败与分段保留失败；故障调查证据见
[`_ref/progress/rustc-ice/`](../_ref/progress/rustc-ice/README.md)。

## target 容量回收

每次运行阶段的调用在首阶段之前先用 `tests/lib/prune-target.py` 将 target 压回默认 40G 上限；也可独立
`just prune-target`。日志为 `logs/prune-target.log`，stdout 打印一行 `PRUNE`。它不是阶段：退出 2 时验收
以 `ERROR` 退出，处理后仍超限只记 `WARN`，不改变阶段结论。

Cargo 不主动缩小 target，工具链升级、依赖更新及 feature/cfg 组合会留下旧构建单元。fresh 构建不写文件，
参考主机构建盘又挂载为 `noatime`，所以不能直接用访问时间判断使用情况。回收仅处理同时取得 `.cargo-lock`
和 `.cargo-build-lock` 排他锁的 profile，将 `build/<pkg>/<hash>` 与 `incremental/<crate>-<id>` 按最后使用
从旧到新整单元删除，直至回到上限。

最后使用取本单元或任何依赖它的单元的最近构建时间，依赖边来自 fingerprint；并列时先删依赖方，避免 Cargo
级联重编。释放量只计所有硬链接都在本单元内的 inode，估计值不高于实际。只支持新 build-dir 布局；旧布局、
无法读取的 fingerprint，或超限时发现目录不是 Cargo target，都报错退出 2。单测用小型假 target 与 `du -sB1`
验证未超限、排序、依赖传递、并列、硬链接、两把锁、拒绝及 dry-run。

`CI` 环境变量会令 Cargo 默认关闭 incremental、改变 profile，同一命令会构建整套独立单元。回收调查见
[`_ref/progress/target-prune/`](../_ref/progress/target-prune/README.md)。

## 场景证据与边界

Cargo 集成测试 `argv_bytes.rs` 验证 Unix 非 UTF-8 argv 原始字节。`terminfo_linkage.rs` 用 `readelf`/`nm`
检查实际 Cargo binary 不含 ncurses/libtinfo 的 NEEDED、专用 RUNPATH 或七个原生 capability 符号；
terminfo 的真实 PTY 与 fixture 见 [参考契约](reference-contracts.md#terminfo-与真实-pty)。

`process_spawn.rs` 及其 driver 在私有环境编译 test-only C exec probe，核对 pane 的 argc 分支、raw argv/env、
cwd/PWD、真实 PTY、job 环境与异步退出。每次先保存只读 binary 快照与哈希，Rust 外层 45 秒上限，清理失败也失败。
`process_bootstrap.rs` 默认只验证当前 binary 的 self-exec raw bytes、14 项 signal 状态、`-D`/autostart 与
test-only daemon/exec 故障注入，不依赖 `_ref` 旧 binary；显式 `--baseline PATH` 才做双边对照，无效基线直接失败。

`control_disconnect.rs` 只杀本次 client，核对原 server/session/window/pane/进程身份、后续 pane 命令及精确
control 响应。它先冻结只读 binary，并以 chmod 故障验证准备失败会在运行时检查前退出；未读 startup 输出
不等于填满管道，不能据此宣称饱和背压。

`control_notify.rs` 对两个 session 各挂一个 `-C` client：先连接 client 的 session 不含目标 window；
对另一 session `split-window` 后，后者必须收到 `%layout-change`，前者不得收到。固定 C 用 `continue`
跳过不相关 client；等待均为带截止时间的轮询，同一脚本可通过 `--binary`、`--ld-library-path` 对固定 C 运行。

`control_backpressure.rs` 观察慢 reader 触发 pause、恢复后继续推进且不影响同 server 其他 client，另以负向
控制拒绝伪造的通过证据。只操作本次私有 socket；Cargo 用例独立连续运行三次，每次都须观察自动 `%pause`，
避免 server 补写 control 队列的时机让单次运行侥幸通过。

`wait-for-events.sh` 对照 `wait-for -v -E [-F]` 的公开输出：CLI 唤醒、假过滤保持等待与显式 `-w` 唤醒、
多 waiter 交错事件，以及真实 PTY attached client 的 view mode。control waiter 的 `%begin…%end` 立即关闭，
verbose 行在 guard 外按字段名序且先于后续命令，触发方 guard 不受影响。只归一化 window/session ID、
waiter client 名、guard 时间与命令序号；同一脚本对固定 C 运行时，结果须逐字节一致。

CLI smoke 保存每条命令的 stdout、stderr 与退出码，精确断言 `tmux next-3.9\n`、`$0 port-smoke 1 0\n`、
`%0 0 80x24\n`，以及无效命令 exit 1 和 `unknown command: no-such-port-command\n`；正常与清理路径只碰私有 socket。
`run-pty.sh` 经 `check-pty.py` 验证真实 attach、resize、suspend/resume、detach/reattach、SIGTERM/SIGHUP、
termios 恢复及 session/pane 存活，报告包含 41 个 facts。

`lifecycle-contracts.sh` 覆盖跨 session window link、group、公开 ID、销毁期间的等待命令、job/pipe、hook、
copy-mode、真实 PTY client detach 与 pane SIGHUP。lock-client 停止终端时，锁定中到期的 escape timer 丢弃 ESC，
解锁后到期照常送出且不与下一键合成 Meta；choose-tree 删除自身 window 后 server 仍存活（与固定 C 退出的差异见
[DIFF.md](../DIFF.md)）。同一脚本可对固定 C 运行，逐项结果保存于 `evidence/observations.json`。

`verify_snapshot.rs`/`.py` 的 fake-tool runner 模拟 `cargo nextest run` 替换 build-path binary，验证统一入口只用
先前只读哈希快照，且快照失败阻止运行时阶段。Rust 入口与 Python fake process group 均有 wall deadline；
stalled mock control 验证 blocked descendants 被定向清理，不运行或替代真实 Soma CLI/PTY QA。

`e2e/test_resource_probe.py`、`test_control_backpressure.py`、`test_perf_tools.py`、
`test_performance_measurement_boundary.py` 是无需真实 server、BCC 或 workload 的确定性工具单测，只验证数据处理、
参数校验与失败传播；最后一项检查延期性能工作的测量边界，不产生性能结论。
