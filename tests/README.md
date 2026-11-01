# 运行时测试

`tests/` 收纳 Cargo 集成测试、隔离的 CLI/PTY 场景、上游回归、差分与验收入口；当前以固定 tmux
`95c1c3d7c50795170fd95ec8614bf45fea09faab`（`next-3.9`）在 Linux x86_64 上对照，测试通过不表示完整 tmux 兼容性。

## 清单

| 入口 | 用途 |
| --- | --- |
| `argv_bytes.rs` | Unix 非 UTF-8 argv 原始字节回归 |
| `terminfo.rs`、`e2e/terminfo.sh`、`e2e/check-terminfo.py` | 真实 PTY 下的 terminfo 查找、能力与错误回归 |
| `terminfo_linkage.rs` | 检查 binary 无 ncurses/libtinfo 链接与原生 capability 符号 |
| `process_spawn.rs`、`e2e/process-spawn.sh`、`e2e/check-process-spawn.py` | pane/job 的 argv、环境、cwd、PTY 与退出回归 |
| `process_bootstrap.rs`、`e2e/bootstrap.sh`、`e2e/check-bootstrap.py` | self-exec、signal 状态、autostart 与故障注入 |
| `control_disconnect.rs`、`e2e/control-disconnect.sh`、`e2e/check-control-disconnect.py` | control client 断连与 server 存活回归 |
| `control_notify.rs`、`e2e/control-notify-skip.sh`、`e2e/check-control-notify-skip.sh` | 多 session 的 control 通知选择 |
| `control_backpressure.rs`、`e2e/control-backpressure.sh`、`e2e/check-control-backpressure.py` | control 背压、恢复与负控 |
| `e2e/wait-for-events.sh`、`e2e/check-wait-for-events.py` | 事件等待的公开输出与 PTY 对照 |
| `e2e/cli-smoke.sh` | 私有 session 的 CLI/server smoke |
| `e2e/run-pty.sh`、`e2e/check-pty.py` | 真实 attach、resize、信号、detach/reattach 与终端恢复 |
| `e2e/lifecycle-contracts.sh`、`e2e/check-lifecycle-contracts.py` | 对象与真实 client 生命周期合约 |
| `e2e/resource-probe.sh`、`e2e/check-resource-probe.py`、`e2e/resource_contract.py` | 插桩资源场景、报告与 shutdown 判据 |
| `e2e/test_resource_probe.py`、`e2e/test_control_backpressure.py`、`e2e/test_perf_tools.py`、`e2e/test_performance_measurement_boundary.py` | 无真实 server/BCC/workload 的确定性工具单测 |
| `upstream/run-regress.sh` | 按冻结 manifest 运行指定 case 或完整上游套件 |
| `upstream/adapt_tty_keys.py`、`upstream/test_adapt_tty_keys.py` | 旧套件 tty-keys 的授权同步适配及单测 |
| `upstream/adapt_prompt_history.py`、`upstream/test_adapt_prompt_history.py`、`upstream/frozen_adapter.py` | 旧套件 prompt history 适配及共享来源校验 |
| `upstream/partition_cases.py`、`upstream/test_partition_cases.py` | 授权场景组拆分及单测 |
| `upstream/case-durations.tsv` | 上游 case 启动顺序的耗时提示 |
| `upstream/tmux-regress-95c1c3d7.sha256`、`upstream/tmux-regress.sha256` | 当前 216 项与旧 151 项套件的冻结 manifest |
| `runtime/check-terminfo-contracts.sh`、`fixtures/terminfo*` | 固定 ncurses 的参考契约与 terminfo fixture |
| `runtime/check-libevent-contracts.sh`、`fixtures/*_contract.c` | 固定 libevent 的 native 参考契约，不是产品依赖 |
| `lib/sandbox.sh` | 共享 bwrap sandbox 与只读 binary 挂载 |
| `lib/check-writeback.py` | 验收末尾的文件系统回写检查 |
| `lib/prune-target.py`、`lib/test_prune_target.py` | Cargo target 容量回收及单测 |
| `verify.sh` | quick/full 统一验收与分段汇总 |
| `verify_snapshot.rs`、`verify_snapshot.py` | 快照、失败传播与 fake-tool 清理回归 |
| `diff/terminal-diff.py` | 终端输入、状态、布局及真实 client 绘制差分 |
| `diff/format-diff.py`、`diff/format_corpus.py` | 格式展开固定例与生成组合差分 |
| `diff/screenwriter-golden.py` | 真实 PTY 的 TTY 字节与 pane 应答对照 |
| `diff/smoke-compare.sh` | 固定 CLI/server 命令序列差分 |
| `diff/cmd-compare.sh` | targets、float、layout、spawn、session、capture 命令差分 |
| `diff/preview-format.sh` | 真实 client 下的 client-info 与 option-value 预览差分 |
| `diff/list-order.sh` | 列表排序、正反序与错误输出对照 |
| `perf/` | 性能 A/B 采集与 CLI profiling，不属于功能验收 |

## 前提

- Linux x86_64，locale `C.UTF-8`；`/usr/bin/bwrap`、`/usr/bin/timeout`、`/usr/bin/prlimit`、
  `/usr/bin/python3`、`sha256sum`、`rg` 与基本 shell 工具可用；sandbox 不可用即失败，不回退宿主。
- 产品入口默认使用 `target/debug/tmux`，也可显式 `--binary`；需可读的系统 terminfo 数据，
  `terminfo_linkage.rs` 另需 PATH 中的 binutils `readelf` 与 `nm`。
- 固定 C 参考另需 ncurses `6.6`、libevent `2.1.13` headers/runtime；它们不是 Soma 构建或运行依赖。
  已验证基线主机使用下列显式参数，不作为跨主机默认值，也不隐式继承宿主 `LD_LIBRARY_PATH`：

```bash
--ld-library-path /home/linuxbrew/.linuxbrew/Cellar/ncurses/6.6/lib:/home/linuxbrew/.linuxbrew/Cellar/libevent/2.1.13/lib
```

## 统一验收

在仓库根运行；完整验收可分段累积到同一 run root，再汇总：

```bash
just verify
just verify --full
R=$PWD/_ref/tmp/verify-accept
just verify --full --run-root "$R" --only static,check
just verify --full --run-root "$R" --only test
just verify --full --run-root "$R" --only runtime   # 约 3 分钟；单次命令预算更紧时把 diff-terminal 单列一段
just verify --full --run-root "$R" --report
```

## e2e 用法

```bash
just runtime-smoke
bash tests/e2e/cli-smoke.sh --binary "$PWD/target/release/tmux"
bash tests/e2e/run-pty.sh --binary "$PWD/target/release/tmux"
bash tests/e2e/control-disconnect.sh --binary "$PWD/target/release/tmux"
bash tests/e2e/terminfo.sh --binary "$PWD/target/debug/tmux"
```

## 资源诊断

通常使用 `just resource-probe`；原有的单独构建与运行命令如下：

```bash
RUSTFLAGS="--cfg soma_internal_resource_probe" cargo build --locked
bash tests/e2e/resource-probe.sh --binary "$PWD/target/debug/tmux"
```

## 固定 C 参考

```bash
bash tests/runtime/check-terminfo-contracts.sh
bash tests/runtime/check-libevent-contracts.sh
bash tests/runtime/check-libevent-contracts.sh --reactor-suite
bash tests/runtime/check-libevent-contracts.sh --buffer-suite
bash tests/runtime/check-libevent-contracts.sh --signal-suite
```

## 上游回归

必须显式给出固定 source tree；下面的 `--list` 只校验并列出完整 216 项，`--all` 才请求全套：

```bash
TMUX_SOURCE="$PWD/_ref/progress/upstream-sync/tmux-source-95c1c3d7"
bash tests/upstream/run-regress.sh --source "$TMUX_SOURCE" --list
just upstream-regress "$TMUX_SOURCE" pane-ops command-alias
bash tests/upstream/run-regress.sh \
  --source "$TMUX_SOURCE" \
  --binary "$PWD/target/release/tmux" \
  --jobs 4 \
  --case-timeout 120 \
  control-client-sanity screen-redraw-status
bash tests/upstream/run-regress.sh --source "$TMUX_SOURCE" --all
```

## 进一步阅读

- [验收阶段、隔离、快照、并发及失败处理](../docs/verification.md)
- [上游套件输入与授权适配契约](../docs/tmux-regress-suite.md)
- [资源 witness 报告与 shutdown 判据](../docs/resource-witness-report.md)
- [固定 C 参考契约与 fixture](../docs/reference-contracts.md)
- [差分工具](diff/README.md)、[性能工具](perf/README.md)
