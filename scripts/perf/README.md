# Soma 性能观测工具

本目录提供显式限定目标进程的性能观测工具，用于归因和诊断，不产生性能验收结论。
工具不会启动或发现 Soma/tmux；构建和 workload 由调用者在隔离环境中完成。

## 工具

| 入口 | 用途 | 输出模型 |
| --- | --- | --- |
| `collect-soma-usdt-bcc.py` | 校验 `soma` provider 的 location/ABI，按组采集 | BPF map 内聚合，结束时写 JSON；无事件流 |
| `trace-pty-syscalls-bcc.py` | 限定一个 PID、一个 TID 和一个 PTY fd 的 `read`/`readv`、调度与 off-CPU 归因 | BPF map 内聚合，JSONL summary；无事件流 |

子目录 [`parser-pipeline/`](parser-pipeline/README.md) 是命令解析器性能工作的证据归档，不是观测入口。

## 运行

需要 Linux、tracefs、支持 BPF/USDT 的内核与 BCC Python binding。先阅读[安全边界](../../docs/perf-observability.md#共同安全边界)，
显式选择能 import `bcc` 的解释器；工具不自动安装依赖或提权。

```bash
cd /path/to/Soma
BCC_PYTHON=/usr/bin/python3
"$BCC_PYTHON" -c 'from bcc import BPF, USDT; print("BCC Python OK")'
"$BCC_PYTHON" scripts/perf/collect-soma-usdt-bcc.py --help
"$BCC_PYTHON" scripts/perf/trace-pty-syscalls-bcc.py --help
```

### USDT

按[性能手册](../../docs/perf.md#构建-profile-与-fp--dwarf)构建启用 `usdt-probes` 的 binary，
将 `SOMA_PID` 设为已核对的自有目标 PID，再运行：

```bash
: "${SOMA_PID:?set SOMA_PID to the checked owned PID}"
"$BCC_PYTHON" scripts/perf/collect-soma-usdt-bcc.py \
  --pid "$SOMA_PID" --duration 30 \
  --output "$PWD/_ref/tmp/soma-usdt-${SOMA_PID}-30s"
```

只调查进程创建时加 `--group spawn`。输出目录必须是新的；workload 在 stdout 的 `ready` 回执后启动。
provider、退出码与输出字段见 [USDT 契约](../../docs/perf-observability.md#soma-usdt-contract-与-collector)。

### PTY syscall/scheduler

先核对 `SERVER_PID`、`SERVER_TID`、`PTY_FD`，并按[PTY 协议示例](../../docs/perf-observability.md#pty-syscallscheduler-map-only-tracer)
创建本次 `RUN_ROOT` 与 control/ACK FIFO，打开控制 fd 9，再启动：

```bash
"$BCC_PYTHON" scripts/perf/trace-pty-syscalls-bcc.py \
  --pid "$SERVER_PID" --tid "$SERVER_TID" --fd "$PTY_FD" \
  --ack "$RUN_ROOT/ack.fifo" \
  <&9 >"$RUN_ROOT/trace.jsonl" 2>"$RUN_ROOT/tracer.stderr" &
```

后续控制与 JSON 字段按上述协议处理；不要把这条启动命令当作完整采集过程。

## 轻量验证

不需要 BCC 或真实 workload 的 CLI/data tests：

```bash
python3 tests/e2e/test_perf_tools.py
```

覆盖范围与未验证项见[轻量验证的边界](../../docs/perf-observability.md#轻量验证的边界)。

## 延伸阅读

- [观测契约](../../docs/perf-observability.md)：安全边界、provider、collector 协议、Rust 埋点与成本。
- [性能手册](../../docs/perf.md)：构建、门控、on/off-CPU 与 FlameGraph 工作流及报告要求。
