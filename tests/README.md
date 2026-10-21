# 运行时测试

这里收纳以固定 tmux `95c1c3d7c50795170fd95ec8614bf45fea09faab`
（`next-3.9`；原迁移基线 `e880cf63` 于 2026-10 同步至此）为对照的可重复测试入口。它们用于当前 Linux x86_64 的对照验证： 代码已由 C2Rust
翻译原地重构为惯用 Rust，事件基础设施则是 `src/runtime/` 这一唯一的 Tokio 后端。
产品测试默认使用当前构建，没有后端选择参数，也不需要 libevent 运行时；固定 C 参考入口另见下文。
通过不表示完整 tmux 兼容性。

## 清单

| 入口                                                                                                                                                                      | 覆盖范围                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `argv_bytes.rs`                                                                                                                                                           | Cargo 集成测试；验证 Unix 非 UTF-8 argv 原始字节。此文件保持原样。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `src/tty/terminfo/mod.rs`、`tparm.rs` 的 `mod tests`                                                                                                                      | Rust terminfo 的搜索、别名、取消/缺失、raw bytes、32-bit numbers、损坏输入与参数展开测试；展开逐字节对照固定 ncurses fixture，正常 Cargo 测试不链接 ncurses。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `terminfo.rs`、`e2e/terminfo.sh`、`e2e/check-terminfo.py`                                                                                                                 | Cargo 自动发现的真实 PTY 回归：私有数据库优先级、双 client 能力快照、features/overrides、实际光标/sync 序列与精确错误；先复制只读 binary，使用预编译 fixture，不需要运行 tic。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `terminfo_linkage.rs`                                                                                                                                                     | 用 binutils `readelf`/`nm` 检查实际 Cargo binary 不含 ncurses/libtinfo 的 NEEDED、专用 RUNPATH 或七个原生 capability 符号。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `process_spawn.rs`、`e2e/process-spawn.sh`、`e2e/check-process-spawn.py`                                                                                                  | Cargo 自动发现的隔离进程回归；编译 test-only C exec probe，核对 pane 的 argc 分支、raw argv/env、cwd/PWD 与真实 PTY，以及 job 环境和异步退出。每次先保存只读 binary 快照和哈希，Rust 外层 45 秒上限，清理失败也令测试失败。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `process_bootstrap.rs`、`e2e/bootstrap.sh`、`e2e/check-bootstrap.py`                                                                                                      | 默认只验证当前 binary 的 self-exec raw bytes、14 项 signal 状态、`-D`/autostart 与 test-only daemon/exec 故障注入；不依赖 `_ref` 旧 binary。显式 `--baseline PATH` 才运行基线到当前的双边对照，指定无效基线直接失败。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `control_disconnect.rs`、`e2e/control-disconnect.sh`、`e2e/check-control-disconnect.py`                                                                                   | 当前 Cargo binary 的隔离 control-client 断连回归；只杀本次 client，核对原 server/session/window/pane/进程身份、后续 pane 命令与精确 control 响应。先冻结只读 binary；另以 chmod 故障验证快照失败必须在运行时检查前退出。未读 startup 输出不等于填满管道，不据此宣称饱和背压。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `control_notify.rs`、`e2e/control-notify-skip.sh`、`e2e/check-control-notify-skip.sh`                                                                                     | 隔离 control 通知回归：两个 session 各挂一个 `-C` client，先连接的 client 所在 session 不含目标 window；对另一 session `split-window` 后，后一个 client 必须收到 `%layout-change`，前一个不得收到（固定 C 对被跳过的 client 用 `continue`）。等待均为带截止时间的轮询；同一脚本可经 `--binary`、`--ld-library-path` 对固定 C 基准运行。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `e2e/wait-for-events.sh`、`e2e/check-wait-for-events.py` | 事件等待（`wait-for -v -E [-F]`）的公开输出面对照：CLI 唤醒、假过滤保持等待与显式 `-w` 唤醒、control client 的 guard 边界（等待命令的 `%begin…%end` 立即关闭、verbose 行在 guard 外按字段名序、先于后续命令；触发方 guard 不受影响）、多 waiter 交错事件、真实 PTY attached client 的 view mode 内容。只归一化 window/session ID、waiter client 名与 guard 时间/命令序号；同一脚本经 `--binary`、`--ld-library-path` 对固定 C 运行，结果须逐字节一致（2026-10-19 C 与 Soma 各两次 5/5 一致）。 |

| `control_backpressure.rs`、`e2e/control-backpressure.sh`、`e2e/check-control-backpressure.py`                                                                             | 隔离 control 背压回归：慢 reader 触发 pause、恢复后继续推进，且不影响同 server 的其他 client；另有负向控制，验证 harness 会拒绝伪造的通过证据。只操作本次私有 socket。Cargo 用例连续独立运行 3 次，每次都须观察到自动 `%pause`：该时机曾取决于 server 何时补写 control 队列，单次运行可能侥幸通过。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `src/runtime/io_resources/io_resources.rs`、`deadlines.rs`、`channel/sender.rs`、`flow/*.rs` 的 `mod tests`                                                                   | Tokio 资源表与就绪 I/O：租约读取不改字节、挂起描述符拒绝租约、join 即关闭屏障、pollable 只注册一次、immediate FD 不建 `AsyncFd`、关闭失败保留 task 与屏障、slot 回收与过期 task 预留；deadline 的 revision/派发顺序、重置与取消不分配、有界派发与派发中重新 arm；有界 channel 的容量、预留、取消与丢弃归还；写合并、部分写与丢弃截止点的进度计量。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `src/runtime/census/resource_census.rs` 的 `mod tests`                                                                                                                    | 资源 census 与真实 owner 回收：未上报家族使快照不完整、见证不一致报错、task 租约/join 债务/取消/panic 的释放时点、描述符跨 owner 存活与有界 EOF 检查。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `src/runtime/buffer.rs`、`fd.rs`、`src/kernel/slots/{generational_slots,resource_slots}.rs` 的 `mod tests`                                                                | 原始字节缓冲（追加、限长 drain、五种 EOL 取行、二进制后缀、紧缩与释放）与 FD 分类契约：regular 与 Linux 内存设备为 immediate 类走同步真实 I/O，pipe/socketpair/PTY 保持 pollable，调用方所有权不变（FD 场景在私有 sandbox 子进程中执行）。`slots/` 覆盖 slot/generation 复用、过期 ID 拒绝与耗尽代退休。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `src/runtime/signal.rs`、`src/app/driver.rs` 的 `mod tests`                                                                                                               | fresh bwrap 子场景核对已完成交付计数、POSIX pending 合并、残留 wake、SIGCHLD 不计数、溢出饱和、关闭幂等与注销后不再计数，以及 128 轮并发真实信号下“wake 就绪时计数已可见”；driver 场景另核对真实 role signal 的计数、固定顺序、跨 turn 余量和 signal backlog 下 endpoint 继续服务。handler 执行中被注销这一时点无法不加测试钩子制造，未覆盖。同 signum 一次性构造与首次注册顺序是明确前提，不外推为任意 bootstrap 保证。                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `e2e/cli-smoke.sh`                                                                                                                                                        | CLI/server smoke：版本、创建私有 session、列出 session/pane、无效命令和私有 `kill-server`。每条命令分别保存 stdout、stderr、exit status。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `e2e/run-pty.sh`                                                                                                                                                          | bwrap 入口；调用 `e2e/check-pty.py` 完成真实 PTY attach、resize、suspend/resume、detach/reattach、SIGTERM/SIGHUP、termios 恢复和 session/pane 存活检查。当前报告包含 41 个 facts。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `e2e/lifecycle-contracts.sh`、`e2e/check-lifecycle-contracts.py`                                                                                                          | bwrap 私有 socket 下的对象生命周期合约：跨 session 的 window link、group、公开 ID、销毁期间的等待命令、job/pipe、hook、copy-mode、真实 PTY client detach 与 pane SIGHUP，以及 lock-client 停止终端时挂起的 escape timer（锁定中到期丢弃 ESC、解锁后到期照常送出，不与下一键合成 Meta）。可通过 `--binary`、`--ld-library-path` 对同一脚本运行固定 C 基准，逐项结果保存在 `evidence/observations.json`。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `upstream/run-regress.sh`                                                                                                                                                 | 参数化上游回归 driver；按 `tmux.c` SHA-256 选择 manifest（现行 216 项、旧 151 项），保留原始 case identity，支持指定 case 或显式 `--all`，每项独立限制时间并传播失败。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `upstream/adapt_tty_keys.py`、`upstream/test_adapt_tty_keys.py`                                                                                                           | 用户授权的 `tty-keys.sh` disposable-copy 同步适配及单元测试（只改写旧 151 项套件；新版上游已自带等待）；以当前唯一 prompt marker 的可见性替代固定 50ms 等待。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `upstream/adapt_prompt_history.py`、`upstream/test_adapt_prompt_history.py`                                                                                               | 用户授权的 prompt history 同步适配（只改写旧 151 项套件；新版上游已自带等待）：在一次性副本中等待 Escape 清除旧 prompt，再继续 M-r；保存并恢复正常 status format，保留原按键、断言与 case deadline。与 tty-keys 共用 `frozen_adapter.py` 的 source hash/唯一块校验。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `upstream/partition_cases.py`、`upstream/test_partition_cases.py`                                                                                                         | 按表记录的精确形状，仅在 disposable copy 中把 `alerts.sh`、`osc-11colours.sh`、`customize-mode.sh` 拆成完整场景组并发执行；验证逐字节重构、场景完整性、隔离及逐组失败传播。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `upstream/case-durations.tsv`                                                                                                                                             | 各 case 的历史耗时（毫秒），只作为 driver 从长到短启动 case 的顺序提示。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `upstream/tmux-regress-95c1c3d7.sha256`、`upstream/tmux-regress.sha256`                                                                                                   | 冻结 `regress/` 的 canonical tree SHA-256、文件/case 数（现行 361/216；旧 299/151）、`tmux.c` SHA-256 和来源 commit；现行版另 pin `tmux-protocol.h`。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `runtime/check-libevent-contracts.sh`、`fixtures/*_contract.c`                                                                                                            | **固定 C 参考对照工具，不是 Soma 的构建或运行依赖。**用固定 libevent `2.1.13-stable` 采集 native 行为合约，供 Rust 实现逐项对照：默认 109 行 suite，`--reactor-suite` 为 126 行事件 suite，`--buffer-suite` 为纯 byte-buffer suite，`--signal-suite` 为 47 行混合信号 suite。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `e2e/build_manifest.py`、`e2e/freeze-resource-build.py`                                                                                                                   | 构建身份的唯一定义与它的生产者：源码输入清单、`sources_sha256`、冻结产物哈希，以及观测一次有界 Cargo 调用并在调用前后比对源码身份。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `e2e/resource_contract.py`、`e2e/resource_proofs.py`、`e2e/collect-resource-proofs.py`                                                                                    | 原生资源记录/阶段判据、负控 case 清单与 manifest 校验，以及按具名测试逐个执行并写 receipt 的收集器。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `e2e/test_resource_probe.py`、`e2e/test_resource_proofs.py`、`e2e/test_control_backpressure.py`、`e2e/test_perf_tools.py`、`e2e/test_performance_measurement_boundary.py` | 确定性 Python 单元测试，直接 `python3` 运行即可，不需要真实 server、BCC 或 workload。它们只覆盖 driver 的数据处理、参数校验与失败传播；最后一项检查的是延期性能工作所用的测量边界脚本，不产生也不代表性能结论。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `perf/`                                                                                                                                                                   | 性能压测工具包：两个 binary 的交替 A/B 采集（latency/throughput/slow-control 配置集）、短命 CLI 往返的 perf/bpftrace 剖析与 summarizer，以及它们的确定性测试。场景参数与运行规则见 [`perf/README.md`](perf/README.md)，现状与复盘见 [`docs/perf-optimization-review.md`](../docs/perf-optimization-review.md)。不属于 `just verify`，产出不代表功能验收。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `lib/sandbox.sh`                                                                                                                                                          | 运行时入口与 `perf/` 工具共用的最小 Linux bwrap sandbox 构造；`sandbox_bind_binary` 把被测 binary 经同一个已打开描述符记录哈希并只读挂载进 sandbox，不再复制进 run root（debug 构建约 90 MB），源路径中途被重新构建也不会让哈希与实际运行的文件不一致。`identify-lifecycle.sh` 与 `terminfo.sh` 仍复制。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `verify.sh`                                                                                                                                                               | 统一验收入口（quick/full，可分段累积到同一 run root 再 `--report`）；汇总阶段状态、耗时、日志路径与机器可读结果。阶段清单见下文“统一验证入口”。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `source/check.py`、`source/known/*.txt`                                                                                                                                   | 源码规则棘轮（Python stdlib）：`mod tests` 末置、`cfg(test)` 只门控模块、同文件单元测试（`inline-unit-tests`：扫描 `src/` 的外置 `cfg(test)` 模块，唯 `test_support` 例外；以及测试模块内的 `include!`，身份为 `文件<TAB>kind<TAB>detail`，不含行号）、禁止 `_for_test` 标识符、测试后门、跨文件带前缀自由函数、dead-fn 候选、unsafe 分文件计数、`#[path]` 属性、typos，`src/kernel/error.rs`（及 `src/kernel/error/` 下若再出现的 Rust 文件）的同一依赖白名单（`error-deps`，精确允许路径见下文），生产代码中以文本或 `()` 为错误的 `Result`（`stringly-errors`，跳过测试模块），禁裸 std `Result`（`bare-std-result`：含测试代码，禁裸双参、std/core `Result` 导入及 `Result` 重命名；覆盖 `src/`、`tests/*.rs`、`build.rs`、`benches/**/*.rs`，唯冻结 `benches/parser/fixtures/` 例外），禁仅有 `mod.rs`、无其他 Rust 文件及子目录的嵌套目录（`single-mod-dir`：扫描 `src/`，顶层上下文目录例外），以及 DDD 目标上下文的依赖方向（`layer-deps`）、跨上下文 inherent impl（`foreign-impl`）和第三处 impl（`impl-placement`，边界见下文）。名单外的新发现令规则失败，名单内已消失的只报 stale；每个扫描器上限 60 秒，日志与归一化结果写入 `_ref/tmp/soma-source-*`。扫描器本身（`test-mod-placement.py` 等六个）也可单独运行。 |
| `source/test_check.py`                                                                                                                                                    | 确定性 Python 单元测试，不扫描真实仓库：位置归一化、new/stale、注释忽略、unsafe 计数升降、错误/超时传播、退出码与运行目录约束、同文件单元测试的外置模块/include 边界，以及 DDD 两条规则的归属表、use 树展开、边表与测试代码排除。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `source/ipc_boundary.py`、`source/test_ipc_boundary.py` | tmux 协议边界规则（[设计](../docs/tmux-ipc-design.md) §6）：对 soma-unit 的 8 种构建（test/lib × 默认/`usdt-probes` × 有无 probe cfg）打印 typed HIR（`-Zunpretty=hir,typed`），按定义位置识别句柄（`soma-tmux-ipc`、`tmux_transport` 声明的类型）。`handle-flow`：端点以外的模块里，没有表达式的类型含句柄；`protocol-boundary`：非端点源码（含测试）不出现 `tmux_transport`/`soma_tmux_ipc` 路径、传输与协议类型名、端点里交出句柄的 `pub(crate)` 操作与 §5.3 语义操作（任何写法：路径、方法调用、`use` 叶子与重命名、`r#`），也不 glob 导入端点模块。棘轮名单同 `source/known/`；测试用手写 HIR 片段，不调用 cargo。入口 `just ipc-boundary`。它与 Cargo 依赖（`crate-manifest`）、`Outgoing` 只能由协议 crate 构造、`pub(crate)` 可见性一起构成边界保证；`handle-flow` 守的是“端点的 `pub` 接口不交出句柄”这条编译器不管的极性规则，不能删（设计 §6 第 4 条）。 |
| `diff/terminal-diff.py`                                                                                                                                                   | 与冻结 Soma 基线构建（`_ref/baseline/sync-95c1c3d7-sgr58/tmux`，含用户授权的 us 输出修复）的终端差分；默认 400 个确定性 seed，比较终端输入、pane 状态、布局及真实 attach client 的增量/完整重绘；保留 render-flaky 判据与失败最小化。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `diff/format-diff.py`、`diff/format_corpus.py`                                                                                                                            | 格式展开差分；79 个固定例加默认 2400 个生成组合，逐字节比较退出码、stdout、stderr，覆盖嵌套、循环、运算、宽度、畸形表达式及非法 UTF-8。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `diff/screenwriter-golden.py`                                                                                                                                             | 真实 PTY 的 11 项 TTY 字节/pane 应答对照（sync、备用屏、滚动条、颜色/主题查询、OSC 52）；先做三次基线自比，不稳定返回 3。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `diff/smoke-compare.sh`                                                                                                                                                   | 31 条固定 CLI/server 命令序列差分（session/window/pane、layout、hook、copy/choose/customize mode、buffer），保留前台 server panic/stderr 证据。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `diff/cmd-compare.sh`                                                                                                                                                     | targets、float、layout、spawn、session、capture 六组共 57 条命令差分，逐条比较退出码、stdout、stderr，`--group` 选组。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `diff/preview-format.sh`                                                                                                                                                  | 真实 attach client 下 client-info 与 option-value 渲染预览差分；只归一化动态身份、时间与字节计数字段。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `diff/list-order.sh`                                                                                                                                                      | list-keys 与 sessions/windows/panes/buffers/clients 的排序与正反序输出矩阵，共 92 份输出对照（含无效排序的错误输出）。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `verify_snapshot.rs`、`verify_snapshot.py`                                                                                                                                | Cargo 自动发现的 fake-tool runner 回归；确定性模拟 Cargo 测试阶段（`cargo nextest run`）替换 build-path binary，验证统一入口只使用先前的只读哈希快照，并验证快照失败会阻止运行时阶段。Rust 入口和 Python fake process group 均有 wall deadline，stalled mock control 还验证 blocked descendants 会被定向清理；它不运行或替代真实 Soma CLI/PTY QA。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |

## DDD 源码棘轮

两条规则共享 `source/check.py` 的 `CONTEXT_PREFIXES`
归属表（最长前缀，精确文件优先于较短目录/文件名前缀）； 按 [DDD 计划](../plans/ddd-architecture.md)
§3.1、§7 映射到目标上下文，不按当前顶层目录判层。 `ALLOWED_DEPS` 唯一编码 §3.2
的边表；同上下文不计，`app` 可依赖其他上下文，其他上下文不得依赖 `app`。 `text` 只依赖 std/core
和外部 crate，不依赖其他 Soma 上下文（根日志/fatal 宏也按拥有者计边）； 所有其他上下文都可依赖
`text`。`kernel` 的允许出边仅为 `text`，其他上下文仍可依赖 `kernel`， 但 `text` 不获得 `kernel`
边。`src/kernel/error.rs`（及 `src/kernel/error/` 下若再出现的 Rust 文件，含测试模块）使用同一专用
`error-deps` 白名单：仅允许 std/core/alloc、`bstr`、`xerror` 以及 `crate::kernel::error` 子树
（`ByteWriter`/`build_bytes` 已在 `kernel/error/bytes.rs`）；必需根文件缺失是 ERROR。 混合职责文件暂按整文件归属：如
`app/role/server.rs`、`app/driver.rs` 仍为 `app`，`mux/model_registry.rs` 仍为 `mux`。

- `layer-deps` 提取生产代码的 `crate::…` 路径（包括嵌套 brace import、`self`/alias/glob
  与行内路径），按最长存在的 文件/目录模块前缀判目标上下文；`#[macro_export]`
  的根宏按定义文件归属。条目为
  `源文件<TAB>源上下文 -> 目标上下文<TAB>完整 crate 路径`，保留导入项或行内关联项路径，不含行号、alias
  或泛型实参。 同文件同路径去重；移动行不改变身份，但同文件新增指向同一上下文的另一项仍是 new。P0
  基线在 P3 结束清空。
- `foreign-impl` 从生产 `struct`/`enum`/`union`/`type` 定义按名字确定上下文，仅检查 nominal inherent
  impl，忽略 trait impl。
  同名定义出现在多个上下文时跳过，不猜名称解析；同上下文多个定义不影响归属。条目为
  `impl 文件<TAB>源上下文 -> 定义上下文<TAB>impl 类型名`，同文件同类型去重、不含行号。P0 基线在 P1
  结束清空。
- `impl-placement` 检查每个 impl 块（inherent 与 trait impl）只落在两处之一：目标类型的定义文件，或（trait impl 时）
  trait 的定义文件——表达类型本性的 impl 跟类型，施加给多个类型的能力（mixin、扩展 trait）跟 trait；其余为“第三处”。
  类型按名字解析，同名多处定义或非 crate 类型（含 blanket impl 的类型参数）跳过；外部 trait（如 `From`）的 impl
  只能在类型文件。条目为 `impl 文件<TAB>impl 类型` 或 `impl 文件<TAB>impl Trait for 类型`，同文件去重、不含行号。
  2026-10-16 基线 127 条（`CoreState` 121），P3 期间只降不升。
- `port-shape` 守护组合根不实现 crate trait、端口只在系统边界由自身文件内的专用适配器实现、借用包不新增 `&dyn` 字段。
  四类条目统一为 `kind<TAB>文件<TAB>详情`，按集合去重、不含行号：`root-impl` 是任意文件内为 `CoreState`、
  `RoleDriver`、`IoContext` 实现 crate trait；`forward-impl` 是 `src/app/` 内非根类型的 crate trait impl，
  每个方法体均为单个转发调用表达式（可含闭包，无 `let/if/match/for/while/loop/return`、`?` 或非闭包块，至多一个末尾 `;`）；
  `single-method-port` 是恰有一个 `fn`、无关联类型/常量，且至少一个 impl 位于 `src/app/` 或目标为根类型的 trait；
  `borrow-dyn` 是 `*Borrow` 结构体中类型为 `&'_ dyn …`、`&'a dyn …` 或 `&'a mut dyn …` 的字段，详情为 `结构体::字段`；
  `root-conversion` 是 trait 部分（`for` 之前，含泛型实参）点名 `CoreState`/`RoleDriver`/`IoContext` 的任意 trait impl，**包括 std trait**
  （如 `impl From<&CoreState> for HistoryClock`），详情保留源码写法——这类转换让下层类型从根构造，在每个 `X::from(core)` 调用点藏起根依赖。
  impl 详情为 `impl Trait for Type`（去泛型实参），trait 详情为 `trait Name`；根实现不重复计入转发类。
  trait 按生产 `trait Name` 定义识别，另解析 impl 所在文件显式 `use crate::…::Def as Alias`（含嵌套 brace 与 `self`）；
  身份保留 impl 写出的 trait 名字、别名或限定路径。纯 std/core/alloc/外部 trait 不计，同名 crate trait 存在则计。
  `check.py::BOUNDARY_PORTS` 记录经 lead 审查、在设计边界端口表中有对应行的 trait 名及一句理由（decision 003）；
  当前为 `ScreenOutput`、`PanePresentationQuery`、`PanePresentationAccess`。白名单只豁免 `single-method-port` 与 `borrow-dyn`（字段的显式 crate 导入别名同样解析），
  永远不豁免 `root-impl`、`forward-impl`；条目在 `src/` 中没有 trait 定义则规则 ERROR，不读取工作区 `_ref/` 文档。
  2026-10-16 基线：`root-impl` 121（`CoreState` 119、`RoleDriver` 1、`IoContext` 1）、`forward-impl` 0、
  `single-method-port` 57、`borrow-dyn` 50；名单只降不升，NEW 失败，P3 结束必须清空。
- `doc-gap`（可读性）：生产代码中缺 `///`（或 `/**`、`#[doc`）的项——所有类型与 trait、所有非私有函数与 trait 声明的方法、
  超过 5 个物理行的私有函数；trait impl 内的成员沿用 trait 上的文档，不单独要求。条目为 `文件<TAB>kind Owner::name`。
- `fn-complexity`（可读性）：超过 80 个代码行或函数体内花括号嵌套达 5 层的函数，条目为
  `文件<TAB>fn Owner::name<TAB>代码行数<TAB>深度`；已登记的函数只能变小（变小报 stale，变大或新出现即失败）。
  代码行不含注释与空行，因此补路标注释不会被计入；行数依赖 rustfmt 布局（`chain_width = 0`），检查前必须先 `just fmt`。
  整改方式是按 Step 分阶段并加路标注释、守卫语句扁平化、抽出有名字的阶段，保持算法结果一致。
  两条规则 2026-10-16 基线分别为 1181 与 305 条，由扫描器在已格式化的第 78 波开工快照上生成。
- 上述 DDD 规则忽略注释、普通/原始字面量和 `#[cfg(test)] mod … { … }`，包括附加属性与嵌套块；外置 `cfg(test)`
  模块树、 `tests.rs`、`*_tests.rs`、`test_support.rs`、`tests/`、`test_support/` 也不作为生产输入。
  这是词法守护，除 `port-shape` 上述显式别名外不做 alias/reexport 追踪、宏展开或完整 Rust
  类型解析；无法映射的生产文件/根路径令扫描 ERROR，而非静默放过。

## 前提与隔离

- Linux x86_64，locale `C.UTF-8` 可用。
- `/usr/bin/bwrap`、`/usr/bin/timeout`、`/usr/bin/prlimit`、`/usr/bin/python3`、 `sha256sum`、`rg`
  及上游脚本使用的基本 shell 工具可用。
- bwrap 固定使用 `--unshare-all --die-with-parent --new-session --ro-bind / /`，并为
  `/tmp`、`HOME`、`TMPDIR`、`TMUX_TMPDIR` 建立本次运行私有空间。只有本次位于 `_ref/tmp/soma-*` 的
  work/evidence 是可写的。
- sandbox 不可用时测试直接失败，绝不回退到宿主执行，也不连接或清理默认 tmux
  socket。每次运行使用随机工作目录，不依赖历史 run ID、宿主 PID 或 session ID。
- 所有入口默认测试 `target/debug/tmux`，也可通过 `--binary` 显式指定其他二进制。 `LD_LIBRARY_PATH`
  不从宿主隐式继承；仅 `--ld-library-path` 会把指定值传入 sandbox。

当前 Rust debug/release 二进制不链接 ncurses/libtinfo 或 libevent，也不保留它们的专用 RUNPATH； 外部
terminfo 数据仍需可读。`terminfo_linkage.rs` 另需 PATH 中的 binutils `readelf` 和 `nm`。
下面的库路径只属于**固定 C 基准二进制**，它使用 ncurses `6.6` 与 libevent
`2.1.13`。在已记录的基线主机上，对照 C 基准时的显式参数为：

```bash
--ld-library-path /home/linuxbrew/.linuxbrew/Cellar/ncurses/6.6/lib:/home/linuxbrew/.linuxbrew/Cellar/libevent/2.1.13/lib
```

该路径是已验证基线的运行库身份，不是脚本中的跨主机默认值。

## terminfo 合约与真实 PTY

terminfo 的独立参考入口为 `bash tests/runtime/check-terminfo-contracts.sh`。它只在 bwrap 内 用固定
ncurses `6.6` 编译 `fixtures/terminfo_expansion.c`，两次输出必须一致并匹配
`terminfo-expansion.expected`；46 个刺激覆盖五种签名、类型/数量错误、状态、条件、 格式化、原始字节及
native 容错规则。`--observe` 只采集，不更新 golden。 这些 ncurses headers/runtime
仅是参考工具的前提，不是产品构建或普通 Cargo 测试的前提。

`bash tests/e2e/terminfo.sh --binary "$PWD/target/debug/tmux"` 可单独运行产品 PTY 回归， 运行时最多
90 秒，产物写入 `_ref/tmp/soma-terminfo-*`。预编译 `.hex` fixture 的原始来源为
`fixtures/terminfo-lookup.ti`，以固定 `tic -x` 生成；其中的 zlib/hex 是 fixture 封装，不是
产品数据库格式。固定 Linux ncurses 不搜索 hex-only 目录，测试不把其他平台的路径策略混入基线。

默认还运行 `inline`、`nonutf8`、`secure-env` 三个case，可重复指定 `--case` 单独复现。
`terminfo-quickdump.txt` 是固定 `infocmp -Q2` 产生的 URL-safe Base64；非 UTF-8 case
只等长修改名称区，并检查原始 TERM/alias 字节与能力区未变；同一 case 还把未使用的扩展 capability
名改成非 UTF-8，确认其余能力仍可加载。`secure-env` 另用 system `cc` 在私有目录编译 test-only preload
shim（编译上限10秒），只覆盖受控 client 的 getauxval 返回值。 不设置
setuid、不提权，也不把注入实验称为真实 secure-execution 验证；产品和普通数据加载不依赖该 shim。

## libevent native 合约（固定 C 参考）

Soma 产品已不链接 libevent，也不在运行时需要它。这里的 suite 只用来采集固定 C 基线的 native
行为，作为 Rust 实现的对照依据；运行它们需要本机存在固定 Cellar 的 libevent
headers/runtime，那是这套参考工具的前提，不是构建或使用 Soma 的前提。

四个互斥 suite 复用同一 runner、固定 Cellar `2.1.13` headers/runtime 和版本断言：

```bash
bash tests/runtime/check-libevent-contracts.sh
bash tests/runtime/check-libevent-contracts.sh --reactor-suite
bash tests/runtime/check-libevent-contracts.sh --buffer-suite
bash tests/runtime/check-libevent-contracts.sh --signal-suite
```

runner 在 bwrap 私有环境中以 `-Werror` 编译，每个 case 最多运行 5 秒，整体最多 90 秒； 两次独立
trace 必须相同，normal mode 还必须逐字节匹配对应 golden。`--observe` 只用于首次 采集新的 native
baseline，不会写 golden；应通过唯一的 `--run-root` 保存实际
`evidence/observed.trace`，人工核对后再创建 fixture，随后使用 normal mode 验证。

`--buffer-suite` 的 11 个逐进程 case 覆盖 empty/zero/binary append 与长度、pullup、clamped/full
drain、五种 EOL 的原分块 stimuli、连续 CR/LF、嵌入 NUL/非法 UTF-8、空行 C malloc/free
所有权、无行与非法 EOL、readln/append allocation failure 后的数据保留和后续成功，以及 fresh empty
buffer 的 zero-length append allocation failure。allocation hooks 仅存在于对应的私有 probe 进程。该
suite 不覆盖 fd read/write、bufferevent、buffer move、printf、registry/handle 或 readiness；它是
native 对照，不构成对 Rust 实现的验收。

`--signal-suite` 的 5 个逐进程 case 覆盖角色信号集合的混合派发顺序、已完成的 handler 交付计数与
POSIX 屏蔽期间的合并区别，以及 callback 内 del/rearm/free 对旧批次剩余回调的取消。每个 probe
只向自身发送已安装 handler 的信号，固定使用 `poll` 后端；`SIGCHLD` 只参与一次相对排序观察，
不据此改为计数处理。该 suite 不覆盖同 signum 多 watcher、计数竞争/溢出、在途 handler teardown 或完整
bootstrap；Rust 侧的对应行为由 `src/runtime/signal.rs` 的 `mod tests` 验证，不由这份 native
对照代表。

## 统一验证入口

`just verify` 是唯一的验收入口：退出 0 表示所选阶段全部通过，否则 stdout 的
`FAILED <阶段> log=<路径>` 直接指向失败日志。日常使用默认 quick scope：

```bash
just verify
```

quick scope 的阶段：

| 阶段                                               | 内容                                                                                              |
| -------------------------------------------------- | ------------------------------------------------------------------------------------------------- |
| `fmt-check`                                        | `just fmt-check`                                                                                  |
| `source-rules`                                     | `tests/source/check.py`：源码规则对照 `source/known/*.txt` 棘轮名单                               |
| `upstream-runner-tests`、`tool-tests`              | `tests/upstream`、`tests/source` 的确定性 Python 单元测试                                         |
| `typecheck`                                        | `just typecheck`，有任何 warning 即失败                                                           |
| `lint`                                             | `just lint`（全 feature Clippy `-D warnings`）                                                    |
| `ipc-boundary`                                     | `just ipc-boundary`：typed HIR 上的 IPC 边界规则，对照 `source/known/*.txt` 棘轮名单              |
| `cargo-build`                                      | 构建并冻结只读快照                                                                                |
| `cargo-test`                                       | 全部 Cargo targets（默认 features）                                                               |
| `cli-smoke`、`pty-32-facts`、`lifecycle-contracts` | CLI/server smoke、真实 PTY 生命周期检查（阶段名沿用历史标识，当前 41 个 facts）、对象生命周期合约 |
| `upstream-regress`                                 | 四项代表性上游回归                                                                                |

它先跑格式、源码规则与编译检查（编译检查共用一个 build 目录锁，依次执行），再构建
`target/debug/tmux`，把成功产物复制到本次 `verify-*` 目录中的独立 只读 executable 并记录
SHA-256；构建或快照准备任一失败都会令 `cargo-build` 阶段失败， 且运行时阶段只会 `SKIP`，不会回退到
target 或旧 binary。`config.txt` 分别记录原 build path、 快照路径和哈希。准备通过后，Cargo
测试与运行时阶段并行；四项代表性上游回归是
`control-client-sanity`、`pane-ops`、`format-modifiers`、`new-session-environment`，分别覆盖 control
mode、pane/session 操作、格式展开和受控环境传递；**quick scope 不是完整 216 项回归**。 Cargo
测试即使并行重新链接 `target/debug/tmux`，CLI、PTY 和 upstream `--binary` 也始终指向
准备阶段冻结的同一快照；每个阶段仍全部执行并单独汇报。

完整验收必须显式请求：

```bash
just verify --full
```

full scope 在 quick 之上增加：`typecheck-probe`（resource-probe cfg，0 warning）、`resource-probe`
（`just resource-probe`）、`layout-contracts`，以及 [`diff/`](diff/README.md) 的 7 项差分对照
（`diff-terminal`、`diff-format`、`diff-screenwriter`、`diff-smoke`、`diff-cmd`、`diff-preview`、
`diff-list-order`，基线默认 `_ref/baseline/sync-95c1c3d7-sgr58/tmux`，可用 `--baseline` 指定）；`cargo-test`
改为 `just test`（all-features 加 doctest），上游回归改为全部 216 项。

差分对照在基线自身不一致（工具退出 3）或时序敏感的 `diff-list-order` 出现差异时单独重跑一次，
重跑通过记为 `FLAKY`（计为通过，汇总中单独列出，首次日志保留）；上游 case 从不重跑。

完整验收超过单次命令预算时可分段执行，同一 `--run-root` 内的各段累积结果，最后用 `--report`
判定（缺任何阶段即失败）。同一 run root 只冻结一次快照，之后若构建产物哈希变化，`cargo-build`
直接失败：

```bash
R=$PWD/_ref/tmp/verify-accept
just verify --full --run-root "$R" --only static,check
just verify --full --run-root "$R" --only test
just verify --full --run-root "$R" --only runtime   # 约 3 分钟；单次命令预算更紧时把 diff-terminal 单列一段
just verify --full --run-root "$R" --report
```

`--only` 接受阶段名或组：`static`（格式、源码规则、Python 工具测试）、`check`（typecheck、lint、
ipc-boundary、typecheck-probe）、`test`（构建、Cargo 测试、resource-probe）、`runtime`（全部运行时阶段，自动带上
`cargo-build`）。分段调用只判定已运行的阶段，未运行的列为 `NOT_RUN`。

统一验证默认使用 64 个 worker，也可用 `--jobs 1` 到 `--jobs 64` 调整；独立 upstream
回归入口默认仍使用 1 个 worker。资源受限的 主机可用 `--jobs` 降低并发数。driver 按
`upstream/case-durations.tsv` 记录的历史耗时 从长到短启动 case，使总 wall 时间由最慢的单个 case
决定，而不是由它何时轮到 worker 决定；该文件只是启动顺序提示，evidence
编号、输出顺序和结果仍按冻结的字母序，缺少 提示的 case 最后启动。慢 case
的耗时几乎全部来自脚本自身的固定 `sleep` 与轮询窗口， C 基准与 Rust debug
二进制耗时一致，因此完整回归的下限是最慢的线性脚本 `modal-pane`（约 47 秒），并不能通过增加 worker
进一步缩短。 每个阶段都有 wall 上限；单个 upstream case 仍保留原 180 秒上限，因此 `copy-mode-redraw`
的约 31 秒固定等待不会被错误截断。每次运行只创建一个 `_ref/tmp/verify-*`
根目录，内含普通文本日志、失败 case 的工作副本和 `summary.json`/`summary.tsv`；不创建 tar/gzip
或源码仓库副本。stdout 会逐阶段打印 `PASS`、`FAIL`、`TIMEOUT` 或有明确原因的
`SKIP`，任一必需检查未完成或失败均返回非零。

## e2e 用法

使用默认 debug binary：

```bash
just runtime-smoke
```

或分别运行并显式指定二进制：

```bash
bash tests/e2e/cli-smoke.sh --binary "$PWD/target/release/tmux"
bash tests/e2e/run-pty.sh --binary "$PWD/target/release/tmux"
bash tests/e2e/control-disconnect.sh --binary "$PWD/target/release/tmux"
```

内部资源诊断必须单独构建并立即冻结被测 binary；不得把插桩结果写回无插桩性能记录。 后端只有 Tokio
一种，因此没有后端参数，也不再有第二次构建：

```bash
RUSTFLAGS="--cfg soma_internal_resource_probe" cargo build --locked
bash tests/e2e/resource-probe.sh --binary "$PWD/target/debug/tmux"
```

`just resource-probe` 做同样两步，但把 probe 二进制构建到 `target/probe/`，不覆盖常规
`target/debug/tmux`； 它还会用 probe cfg 跑全部 lib 测试。依赖 ledger 计数的测试在 `mod tests` 内以
`#[cfg(soma_internal_resource_probe)]` 门控，只在这一步运行，普通 `just test-lib` 不含它们。

这样运行得到的是**独立诊断**：报告不含身份，`identity`、`source_manifest`、`proofs` 均为 null。 WP9
资源验收要求三步都做完，缺一不可：

```bash
# 1. 观测一次有界构建，冻结产物与日志，得到 build manifest。
python3 tests/e2e/freeze-resource-build.py \
  --source-root "$PWD" --output-root "$PWD/_ref/tmp/native-resource-build-$RUN_ID" \
  --source-identity "$CANDIDATE_SOURCE_IDENTITY" \
  --toolchain nightly-2026-09-24 --profile debug \
  --cfg soma_internal_resource_probe \
  --artifact probe=target/debug/tmux \
  --artifact lib=target/debug/deps/soma_unit-<hash> \
  --artifact identify_lifecycle=target/debug/deps/identify_lifecycle-<hash> \
  --timeout 180 -- cargo test --workspace --locked --tests --benches --no-run

# 2. 按具名测试逐个执行负控，得到 proof manifest。
python3 tests/e2e/collect-resource-proofs.py \
  --build-manifest "$PWD/_ref/tmp/native-resource-build-$RUN_ID/build-manifest.json" \
  --source-root "$PWD" --production \
  --output-root "$PWD/_ref/tmp/native-resource-proofs-$RUN_ID"

# 3. 带上两份 manifest 运行 probe，得到可验收的 schema 6 报告。
bash tests/e2e/resource-probe.sh --binary "$PWD/target/debug/tmux" \
  --build-manifest "$PWD/_ref/tmp/native-resource-build-$RUN_ID/build-manifest.json" \
  --proof-manifest "$PWD/_ref/tmp/native-resource-proofs-$RUN_ID/manifest.json"
```

`freeze-resource-build.py` 在真实 Cargo 调用**前后各采一次源码身份**，两次不一致直接拒绝，
不会事后为已有二进制补写构建身份；argv、toolchain、RUSTFLAGS、cfg 和 profile 按实际调用记录，
可执行产物复制成 0555、build 日志复制成 0444 的冻结副本。source manifest 覆盖
`src/**`、`tests/**`、`.cargo/**` 与
`Cargo.toml`/`Cargo.lock`/`build.rs`/`rust-toolchain.toml`，逐文件 SHA-256 加一个整体
`sources_sha256`；`build_manifest.py` 是这份定义的唯一出处，collector、probe checker 与 comparator
都重新哈希核对，不接受"built from HEAD"这类标签。probe、libtest 与普通 release
产物哈希不同是预期的，必须相同的是它们的源码身份。

`collect-resource-proofs.py` 用冻结 libtest executable 按 `--exact` 逐个执行具名测试；每个 case 的
wall 预算取该测试自身声明的 deadline，不设统一放宽值：普通单测 15 秒，`run_isolated_child` 类 30
秒，`tests/identify_lifecycle.rs` 的两项外层 runner 因其自带 `timeout … 70s` 而为 75 秒。 零测试、只
filtered/ignored、guarded child 空跑、超时或非预期失败都不通过。六类负控的 **测试结果为
PASS，而其持有态快照的验收结果必须为 FAIL**，两者不合并为一个 verdict。

runner 只接受 cfg build；每次只读挂载 binary 后，在 owned bwrap server 中执行 20 次 pane、job、
transient peer 和 delayed timer 生命周期，8 MiB control 水位场景，以及 1 MiB detached `pipe-pane -O`
慢消费者场景。机器报告为 `evidence/report.json`（`schema` 6），逐观察点原始记录为
`evidence/internal-resource-probe.log`：资源与 shutdown 记录为 `schema` 4，control 场景 summary
仍是原来的 `schema` 2。schema 6 报告在原有 snapshots/summaries 之外保存
`identity`（source、profile=probe、cargo profile、cfg、toolchain、artifact SHA-256）、
`source_manifest`、`artifacts`（冻结 binary、binary receipt、原始 trace、runner actions 的
路径与哈希）、按 `before`/`joined`/`after` 有序保存的 `shutdown` 完整计数与诊断，以及指向 proof
manifest 的 `{path, sha256}`。报告的 `status` 只表示 **probe 场景本身**是否通过；最终的
`resource_acceptance_verdict` 由 comparator 在身份、原始 trace 与 proofs 全部核对之后单独给出， 没有
proofs 的独立诊断可以照常 PASS，但不构成 WP9 资源验收。资源记录不再报告 legacy backend 对象，而是 15
项原生计数
（tasks_live、join_debt、roots、owned_fds、registrations、leases、消息槽与字节额度的分列、
payload/storage）加上 `coverage` 与 `faults`。

`tasks_live`、`owned_fds`、`registrations` 与 flow payload 由值自身携带的 lifetime witness
（`src/runtime/witness/`）计数，不再由 owner 表遍历推断：被租约延寿、随 handoff 转移或在 owner
析构后仍存在的资源保持可见，已完成但未 reap 的任务则计入 `join_debt` 而不是 `tasks_live`。 11 个
owner family 必须全部自报，`coverage` 非 `complete`、`faults` 非 0 一律失败；
未接线的域不会显示成干净的零。`scm-rights` 已接线：经 `SCM_RIGHTS` 传递的描述符从取得所有权
（`proc_send` 收到的裸 fd、`recvmsg` 产生的描述符）起各自携带 witness，计入 `owned_fds`； dispatch
只把描述符借给 imsg buffer，consumer 取走后由持有它的 client 继续计数， 直到该描述符移交给 TTY
resource root 或 control endpoint（由这些 owner 自己的 witness 计数），
或被真正关闭为止。`transport-locals` 与 `owner-channels` 两个 transport carrier 域此后也已接线：
运行中 transport task 自持的 payload 与各 owner 通道的 capacity/queued 都带 witness， 因此 11 个
family 可以同时 `cover`，`coverage` 能取到 `complete`。**取到 `complete` 只表示覆盖契约
成立，不是通过判据；`coverage` 非 `complete`、`faults` 非 0 一律仍然失败，未接线的域仍会 fail
closed。**

pane、job、peer、timer 各阶段复用原有最多120次、间隔50ms的 quiescence 检查，必须连续3次完整
分类精确回到 baseline 且在途量（reserved/queued/held/faults）为0，全部原始样本保留。
命令client退出不代表server已处理EOF和deferred free；阶段到达观察上限仍不等、trace丢弃或必需
队列转换缺失均失败。shutdown 现在有三条记录：`before` 与 `joined` 在 driver 仍持有资源表时
拍摄，必须是完整 census，`joined` 另需 join 能结清的量归零并全额归还消息槽与字节额度； `after` 由
role 在 RoleDriver 与 role 进程析构之后写入，此时没有 owner 可问，因此只断言全部 witness
计数归零。pre-shutdown完整相等与原有总deadline保持不变。

CLI smoke 精确断言：`tmux next-3.9\n`、`$0 port-smoke 1 0\n`、 `%0 0 80x24\n`，以及无效命令 exit `1`
和 stderr `unknown command: no-such-port-command\n`。正常和清理路径只操作该次私有 socket。

## 上游回归用法

必须显式给出固定 source tree。现行基线 `95c1c3d7` 的已验证冻结副本位于
`_ref/progress/upstream-sync/tmux-source-95c1c3d7`（216 项，manifest `tmux-regress-95c1c3d7.sha256`，
另 pin case 读取的 `tmux-protocol.h`）；旧基线 `e880cf63` 的副本
`_ref/progress/tmux-rust-port/tmp/20260912T041457Z/tmux-source`（151 项，`tmux-regress.sha256`）仍可运行。
driver 按 `tmux.c` 的 SHA-256 选择 manifest；也可使用其他内容完全匹配 manifest 的副本：

```bash
TMUX_SOURCE="$PWD/_ref/progress/upstream-sync/tmux-source-95c1c3d7"

# 先校验输入并列出完整 216 项，不运行 case。
bash tests/upstream/run-regress.sh --source "$TMUX_SOURCE" --list

# 指定一个或多个 case；`.sh` 可省略。
just upstream-regress "$TMUX_SOURCE" pane-ops command-alias

# 显式选择其他 binary、worker 数和单项 wall 上限（最大 180 秒）。
bash tests/upstream/run-regress.sh \
  --source "$TMUX_SOURCE" \
  --binary "$PWD/target/release/tmux" \
  --jobs 4 \
  --case-timeout 120 \
  control-client-sanity screen-redraw-status

# 完整 216 项耗时较长，只在有足够外部总时限时显式请求。
bash tests/upstream/run-regress.sh --source "$TMUX_SOURCE" --all
```

driver 在准备输入前校验排序后的 `sha256sum regress/...` 清单整体摘要、文件/case 数及
`tmux.c`。校验后的 disposable 输入每次 invocation 只复制和适配一次；每个 case 获得 `regress/` 与
`tmux.c` 的私有可写副本（`cp --reflink=auto`）、只读 bind 的被测 binary，以及独立的
`HOME`、`TMPDIR`、`TMUX_TMPDIR` 和 namespace，不共享可变 case work。不用 overlay：bwrap 在非特权
user namespace 中挂载 overlay 时内核无法解码 file handle，每个 case 都会向 dmesg 写一条
`falling back to xino=off`。成功 case 的副本被清理，失败 case 的工作副本与 argv、shell
trace、结果及耗时日志保留在本次 run root。独立调用默认仍写入
`_ref/tmp/soma-upstream-regress-*`。case 只运行一次；没有 skip、retry-to-pass、fixture 源文件修改或
golden 更新。

原测试中只有 `terminal-feature-utf8.sh` 和 `new-session-environment.sh` 的内层 `env -i`
会丢弃隔离所需环境。driver 校验原输入后，只在 disposable copy 中沿用历史 适配：额外透传
`LD_LIBRARY_PATH`、`TMUX_TMPDIR`；其余 fixture 与断言不变。`95c1c3d7` 套件新增的
`display-message-client.sh`（attach 两个内层 client 的唯一一处 `env -i`）经用户 2026-10-12 授权按同一规则
透传这两个变量；旧 151 项套件没有该文件，不受影响。

下面两项 `tty-keys.sh`、`prompt-words-history.sh` 的同步适配只作用于旧 151 项套件：`95c1c3d7` 的上游脚本已自带
等价的 marker/prompt 关闭等待，新版按原文执行，适配器识别新版 SHA 后不改写任何字节。

旧套件的 `tty-keys.sh` 不是未经修改直接执行的上游脚本。经用户知情授权，driver 只在 manifest 校验并复制出的
disposable copy 中运行精确形状适配：原 background `command-prompt -k` 为 每次 `assert_key`
调用增加单调递增的短 ASCII prompt marker，并在 outer nested tmux 的 `capture-pane` 明确看到本次
marker 后才执行原 `$TMUX send-keys`。每次 capture 命令有 1 秒 上限，readiness 轮询窗口为 2
秒；窗口内已开始的最后一次 capture 最多另用 1 秒及 0.1 秒 终止宽限。capture 错误或 marker 未就绪都令
case nonzero，整个 case 仍受原单项最大 180 秒 wall limit 约束。适配器只接受固定源 SHA-256
及唯一原同步块，重复、已适配
或其他形状在写入前失败；精确移除生成块即可逐字节恢复冻结原文。完整按键集合、调用行、 format
string、background/wait、`actual_name` 与 `expected_name` 比较、递归、其他等待和断言
均保持不变。这是测试同步纠正，不是产品算法或超时策略变更，也不把既有 `tty-keys` TIMEOUT 记录改写为
PASS。

`prompt-words-history.sh` 也有单独授权的 disposable-copy 适配：原先发送 Escape 后立即进入下一次
M-r，终端可把相邻字节解为 Meta-Escape 和普通 r，得到 `show-r`。debug/release/固定 C 在受控
合批下都能出现这一结果，因此不改产品解码。适配器只在该唯一位置临时设置正常 status marker， 发送原
Escape，并等待 marker 可见且旧 `(word)` prompt 不可见，再恢复原 status format。 等待窗口为2秒，每次
capture 最多0.5秒（另有0.1秒终止宽限），status 查询/修改各最多1秒； 原 case
的总超时、按键集合、history/结果断言及其他固定等待均不变。工具通过 PATH 调用。 原文件 SHA
与唯一同步块必须匹配，已适配或其他形状在写入前拒绝；反向替换可逐字节恢复原文。 每次记录
`prompt-history-adaptation.log`，不修改冻结来源或覆盖首次失败。

`upstream/partition_cases.py` 表中的三个最慢 case 仍各占一个原始 case
identity，但它们不是未经修改直接执行的上游脚本。source manifest 校验和复制完成后， driver
按表中记录的精确形状（行数、每个场景组唯一的首行 marker 所在行号、公共前缀与 共同 footer）拆分，只有
公共前缀 + 各组 + footer 逐字节重构出原脚本时才接受；每个组 脚本 = 原公共 setup/helper +
该组完整场景 + 原 footer，由独立 `/bin/sh` 同时执行， 因此各自的
`$$`、临时目录、`TMUX_TMPDIR`、server 和 socket 隔离。生成的 wrapper 等待 全部组、把每组 trace 和
`PARTITION_GROUP` 结果写入该 case 的普通 runner 日志，任一组 失败即令该 case
nonzero；没有缩短等待、重试或弱化断言。

| case                          | 公共前缀 / footer                                                                   | 场景组                                                                                                                                                  |
| ----------------------------- | ----------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `alerts.sh`（新版 350 行；旧版 320 行） | 新版 1–167 行（旧版 1–148 行）/ `exit 0`                                  | 原注释 marker 划分的 bell、activity、silence、linked-window；14 个负向断言及 `sleep 0.5`/`sleep 3` 观察窗口不变；新版另含上游新增的 11 条 session flag 断言 |
| `osc-11colours.sh`（244 行）  | 1–21 行（server 启动、`remain-on-exit`、`do_test` 定义）/ `kill-server`、`exit 0`   | 216 条互相独立的 `do_test` 行分为 named-forms、grey-0-49、grey-50-100、gray-0-49、gray-50-100，每条仍是 split、`sleep 0.25`、读 `#{pane_bg}`、kill-pane |
| `customize-mode.sh`（757 行） | 1–741 行（helper、全部 `test_*` 定义、首个 `cleanup_servers`）/ `cleanup`、`exit 0` | 14 个 `test_*` 调用按原顺序分为 options（4）、keys（5）、editor（3）、invalidation（2）；每个 `test_*` 都以 `start_client` 重启两台 server 开始         |

这三项在 Rust debug 与固定 C 基准上均全部组 PASS（`alerts` 约 36 秒、`osc-11colours` 约 14
秒、`customize-mode` 约 15 秒，原分别约 82、60、51 秒）。其余长 case
（`modal-pane`、`set-hook-B`、`lifecycle-deferred` 等）是状态连续的线性脚本，不能在
不改变语义的前提下拆分。

已知的上游时序边界保持可见：`cursor-test1`、`cursor-test2` 存在首次输出采样竞态（新套件上固定 C 也各出现过
单次采样失败）；旧套件的 `screen-redraw-menus` 对 C 共享实现的输出顺序敏感。
driver 不因此跳过或重试，失败仍使本次运行 nonzero。这些不是本次 Rust 修复。

## 保留的历史诊断

这些是针对已发生问题的调查工具，含专用实验结构，不迁入通用入口：

- `_ref/progress/tmux-rust-port/script/check-menu-output-order.sh`：验证 `screen-redraw-menus` 的
  OUTPUT/MENU 顺序敏感性。
- `_ref/progress/tmux-rust-port/script/cursor-test2-diagnostic.sh`： `cursor-test2` 的实验 fixture。
- `_ref/progress/tmux-rust-port/script/run-cursor-test2-diagnostic.sh`：上述 fixture 的
  隔离运行与证据采集 driver。

历史转换工具 `prepare-tasks-1-2.sh`、`run-task-3.sh`、 `check-task-3-definitions.mjs`
也继续留在原位置，不属于运行时测试。
