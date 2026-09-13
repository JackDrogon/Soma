# 运行时测试

这里收纳从固定 tmux `e880cf63e0a9fe095d7c5d313761520fb1a8653c`
（`next-3.9`）迁移出的可重复测试入口。它们用于当前 Linux x86_64、1:1 C2Rust
对照阶段，不表示完整 tmux 兼容性。

## 清单

| 入口 | 覆盖范围 |
| --- | --- |
| `argv_bytes.rs` | Cargo 集成测试；验证 Unix 非 UTF-8 argv 原始字节。此文件保持原样。 |
| `libc_abi.rs`、`fixtures/libc_abi.c` | Cargo 集成测试；在固定 Linux x86_64 GNU 基线上核对 38 项类型的大小、对齐及适用的关键字段偏移，涵盖新增的 `pollfd`、`ucred`、`tm`、socket 地址族、`regmatch_t`，以及 `option`、`intptr_t` 和冻结 `compat/bitstring.h` 的 `bitstr_t`；另核对 option argument 常量、`intptr_t` signedness 与 `SIG_IGN` 表示。 |
| `libc_bindings_source.rs` | Cargo source audit；阻止 `src` 直接引用第三方 `libc` crate，并按独立 provider 分类阻止 canonical 文件外重复声明 libc-family 接口。 |
| `e2e/cli-smoke.sh` | CLI/server smoke：版本、创建私有 session、列出 session/pane、无效命令和私有 `kill-server`。每条命令分别保存 stdout、stderr、exit status。 |
| `e2e/run-pty.sh` | bwrap 入口；调用 `e2e/check-pty.py` 完成真实 PTY attach、resize、detach/reattach、SIGTERM/SIGHUP、termios 恢复和 session/pane 存活检查。报告保留历史验证过的 32 个 facts。 |
| `upstream/run-regress.sh` | 参数化上游回归 driver；支持列举 151 项、指定 case 或显式 `--all`，每项独立限制时间并原样返回失败。 |
| `upstream/tmux-regress.sha256` | 冻结 `regress/` 的 299 文件 canonical tree SHA-256、151 case 数、`tmux.c` SHA-256 和来源 commit。 |
| `lib/sandbox.sh` | 三个运行时入口共用的最小 Linux bwrap sandbox 构造。 |

## 前提与隔离

- Linux x86_64，locale `C.UTF-8` 可用。
- `libc_abi.rs` 需要 PATH 中可执行的系统 `cc` 和对应 glibc 开发头文件；缺失时明确失败，不跳过。
- `/usr/bin/bwrap`、`/usr/bin/timeout`、`/usr/bin/prlimit`、`/usr/bin/python3`、
  `sha256sum`、`rg` 及上游脚本使用的基本 shell 工具可用。
- bwrap 固定使用 `--unshare-all --die-with-parent --new-session --ro-bind / /`，并为
  `/tmp`、`HOME`、`TMPDIR`、`TMUX_TMPDIR` 建立本次运行私有空间。只有本次位于
  `_ref/tmp/soma-*` 的 work/evidence 是可写的。
- sandbox 不可用时测试直接失败，绝不回退到宿主执行，也不连接或清理默认 tmux
  socket。每次运行使用随机工作目录，不依赖历史 run ID、宿主 PID 或 session ID。
- 所有入口默认测试 `target/debug/tmux`，也可通过 `--binary` 显式指定其他二进制。
  `LD_LIBRARY_PATH` 不从宿主隐式继承；仅 `--ld-library-path` 会把指定值传入 sandbox。

当前 Rust debug/release 二进制已有 RUNPATH，通常不需要 loader 参数。固定 C 基准使用
ncurses `6.6` 与 libevent `2.1.13`；在已记录的基线主机上显式参数为：

```bash
--ld-library-path /home/linuxbrew/.linuxbrew/Cellar/ncurses/6.6/lib:/home/linuxbrew/.linuxbrew/Cellar/libevent/2.1.13/lib
```

该路径是已验证基线的运行库身份，不是脚本中的跨主机默认值。

## e2e 用法

使用默认 debug binary：

```bash
just runtime-smoke
```

或分别运行并显式指定二进制：

```bash
bash tests/e2e/cli-smoke.sh --binary "$PWD/target/release/tmux"
bash tests/e2e/run-pty.sh --binary "$PWD/target/release/tmux"
```

CLI smoke 精确断言：`tmux next-3.9\n`、`$0 port-smoke 1 0\n`、
`%0 0 80x24\n`，以及无效命令 exit `1` 和 stderr
`unknown command: no-such-port-command\n`。正常和清理路径只操作该次私有 socket。

## 上游回归用法

必须显式给出固定 source tree。已验证冻结副本位于
`_ref/progress/tmux-rust-port/tmp/20260912T041457Z/tmux-source`；也可使用其他内容完全
匹配 manifest 的副本：

```bash
TMUX_SOURCE="$PWD/_ref/progress/tmux-rust-port/tmp/20260912T041457Z/tmux-source"

# 先校验输入并列出完整 151 项，不运行 case。
bash tests/upstream/run-regress.sh --source "$TMUX_SOURCE" --list

# 指定一个或多个 case；`.sh` 可省略。
just upstream-regress "$TMUX_SOURCE" pane-ops command-alias

# 显式选择其他 binary 和单项 wall 上限（最大 180 秒）。
bash tests/upstream/run-regress.sh \
  --source "$TMUX_SOURCE" \
  --binary "$PWD/target/release/tmux" \
  --case-timeout 120 \
  control-client-sanity screen-redraw-status

# 完整 151 项耗时较长，只在有足够外部总时限时显式请求。
bash tests/upstream/run-regress.sh --source "$TMUX_SOURCE" --all
```

driver 在复制前校验排序后的 `sha256sum regress/...` 清单整体摘要、文件/case 数及
`tmux.c`。每个 case 获得新的 owned runtime，tested binary 同时放在 `../tmux` 并通过
`TEST_TMUX` 指定；结束后 runtime 被清理，验证、argv、shell trace、结果与耗时日志保留
在 `_ref/tmp/soma-upstream-regress-*`。case 只运行一次；没有 skip、retry-to-pass、
fixture 修改或 golden 更新。

原测试中只有 `terminal-feature-utf8.sh` 和 `new-session-environment.sh` 的内层
`env -i` 会丢弃隔离所需环境。driver 校验原输入后，只在 disposable copy 中沿用历史
适配：额外透传 `LD_LIBRARY_PATH`、`TMUX_TMPDIR`；其余 fixture 与断言不变。

已知的上游时序边界保持可见：`cursor-test2` 存在首次输出采样竞态；
`screen-redraw-menus` 对 C 共享实现的输出顺序敏感。driver 不因此跳过或重试，失败仍使
本次运行 nonzero。这两项不是本次 Rust 修复。

## 保留的历史诊断

这些是针对已发生问题的调查工具，含专用实验结构，不迁入通用入口：

- `_ref/progress/tmux-rust-port/script/check-menu-output-order.sh`：验证
  `screen-redraw-menus` 的 OUTPUT/MENU 顺序敏感性。
- `_ref/progress/tmux-rust-port/script/cursor-test2-diagnostic.sh`：
  `cursor-test2` 的实验 fixture。
- `_ref/progress/tmux-rust-port/script/run-cursor-test2-diagnostic.sh`：上述 fixture 的
  隔离运行与证据采集 driver。

历史转换工具 `prepare-tasks-1-2.sh`、`run-task-3.sh`、
`check-task-3-definitions.mjs` 也继续留在原位置，不属于运行时测试。
