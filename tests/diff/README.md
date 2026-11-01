# 冻结 Soma 基线差分工具

这些工具对照显式提供的冻结 baseline 与 candidate，守护重构不改变行为。基线是 **Rust 构建的冻结 Soma**，
不是固定 C tmux；当前使用 `_ref/baseline/sync-95c1c3d7-sgr58-osc8/tmux`，来源、哈希与产品补丁见
[基线记录](../../_ref/baseline/sync-95c1c3d7-sgr58-osc8/README.md)。与固定 C 的兼容性由
[上游回归](../README.md)单独验证；差分通过不表示完整 tmux 兼容性。

## 工具

| 入口 | 用途 |
| --- | --- |
| `terminal-diff.py` | 终端输入、pane 状态、布局与 attach client 渲染差分 |
| `format-diff.py`、`format_corpus.py` | 原始格式展开字节差分及 corpus |
| `screenwriter-golden.py` | 真实 PTY 的原始 TTY 字节与 pane 回复对照 |
| `smoke-compare.sh` | 固定 CLI/server 命令序列对照 |
| `cmd-compare.sh` | 命令目标、布局、spawn、session 与错误输出对照 |
| `preview-format.sh` | client-info 与 option-value 渲染预览对照 |
| `list-order.sh` | list-keys 与对象列表的排序输出矩阵 |
| `diff_common.py`、`diff-common.sh` | 共用 CLI、run root 与 sandbox 支持 |

## 运行

需要 Linux、Python 3、`/usr/bin/bwrap`、`/usr/bin/timeout`、`/usr/bin/prlimit`、基本 shell 工具，
以及 `screen`、`xterm`、`tmux-256color`、`xterm-256color` terminfo。

七个工具都接受：

| 参数 | 规则 |
| --- | --- |
| `--binary PATH` | candidate；默认 `<repo>/target/debug/tmux`，也可指定冻结候选副本 |
| `--baseline PATH` | **必填**，没有默认；必须是可执行普通文件 |
| `--run-root ABS_PATH` | 可选；必须是绝对路径，位于 `<repo>/_ref/tmp/` 下且尚不存在，父目录须已存在 |

未指定 run root 时，新建 `<repo>/_ref/tmp/soma-diff-<tool>-XXXXXXXX`；不复用历史目录。
测试源码留在本目录，运行产物写入 `_ref/tmp/`。从仓库根运行，Python 入口用 `python3`，shell 入口用 `bash`：

```bash
timeout 235 python3 tests/diff/terminal-diff.py \
  --binary "$PWD/target/debug/tmux" --baseline "$PWD/_ref/baseline/sync-95c1c3d7-sgr58-osc8/tmux"
timeout 215 bash tests/diff/cmd-compare.sh \
  --binary "$PWD/target/debug/tmux" --baseline "$PWD/_ref/baseline/sync-95c1c3d7-sgr58-osc8/tmux" --group all

BINARY="$PWD/target/debug/tmux"
BASELINE="$PWD/_ref/baseline/sync-95c1c3d7-sgr58-osc8/tmux"
timeout 125 python3 tests/diff/format-diff.py --binary "$BINARY" --baseline "$BASELINE"
timeout 125 python3 tests/diff/screenwriter-golden.py --binary "$BINARY" --baseline "$BASELINE"
timeout 95 bash tests/diff/smoke-compare.sh --binary "$BINARY" --baseline "$BASELINE"
timeout 105 bash tests/diff/preview-format.sh --binary "$BINARY" --baseline "$BASELINE"
timeout 95 bash tests/diff/list-order.sh --binary "$BINARY" --baseline "$BASELINE"
```

## 详细契约

比较字段与归一化、各工具参数、同步与抖动、失败最小化、退出码及隔离时限见
[差分测试契约](../../docs/diff-testing.md)。
