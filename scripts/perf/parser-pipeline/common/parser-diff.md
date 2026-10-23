# Parser 差分门禁：快照重跑工具

此工具已作为门禁证据归档。脚本与说明位于
`scripts/perf/parser-pipeline/common/`，测试接线仅发生在 `_ref/tmp/pin/<slice>/`。
不修改主树的 `src/`、`benches/`、`tests/`，不运行命令、server、PTY 或 socket，
不改变 Git 状态，不访问网络。

## 运行方式

从 Soma 根目录运行；需要本机已有的固定 Rust 工具链和已缓存的 locked 依赖。
`<snapshot>` 指 `_ref/tmp/snapshots/<snapshot>.patch` 与 `<snapshot>-files/`。
`<slice>` 只能含字母、数字、`_`、`-`，必须是本次运行独占的名称。
输出目录传 `-` 时默认位于 `_ref/tmp/parser-perf/diff-<slice>/`（可用 `PARSER_PERF_OUT` 改根目录），
不能放在归档证据或待清理的 pin/target 内。以下历史快照需要与其记录的基线匹配；归档不提供二进制或完整历史源码树。

```bash
SCRIPT="$PWD/scripts/perf/parser-pipeline/common/parser-diff.sh"
OUT="${PARSER_PERF_OUT:-$PWD/_ref/tmp/parser-perf}/diff-new-run"

# 冷构建单独运行，避免编译与 seed 共用一个前台时间预算。
SOMA_PARSER_DIFF_BUILD_ONLY=1 timeout --signal=TERM --kill-after=2s 237s \
  "$SCRIPT" pipeline-p2c pipe-diff-new "$OUT"

# 每次前台只跑一个 seed；脚本内部也给每个 seed 设置 230 秒上限与 2 秒终止宽限。
timeout --signal=TERM --kill-after=2s 237s \
  "$SCRIPT" pipeline-p2c pipe-diff-new "$OUT" 1
# 按相同方式运行 2、3、4、5、6、7、8。

# 已知编译与运行能在总预算内完成时，可把多个 seed 放在同一次调用。
timeout --signal=TERM --kill-after=2s 237s \
  "$SCRIPT" pipeline-p2c pipe-diff-new "$OUT" 2 3 4 5 6 7 8

# 最后清理；保留 OUT 中的证据与 script 中的三个交付文件。
timeout --signal=TERM --kill-after=2s 20s just pin-tree-clean pipe-diff-new
timeout --signal=TERM --kill-after=2s 20s just agent-target-clean pipe-diff-new
```

不传 seed 时默认运行 `1..8`。每次调用都会刷新 pin tree，而私有 target 在任务结束前复用。
如果冷构建超时，保留首次 `build.*` 日志并再次运行 build-only，让 Cargo 复用已经完成的产物；
不要扩大单次前台预算。既有 pin/target 没有 `.parser-diff-owner` 标记时，脚本拒绝替换或复用。

输出目录可按不同 seed 逐次累积；已有 `seed-N/` 绝不覆盖。发生超时或不一致后，换一个新输出目录
复现，保留首次证据。已有 seed 证据时，配置或记录的源码身份改变也会令脚本失败。
最后的 `TOTAL seeds=… compared=… mismatches=…` 汇总输出目录内所有完成的 seed；
少跑 seed 时会如实显示其数量，不能把部分运行称为八 seed 基线。

每个 seed 保存 `summary.txt`、`run.log` 与 `exit-status.txt`；不一致时沿用旧 harness 的规则，
保存前 20 个 `mismatch-N.txt`，计数覆盖全部不一致。未生成 summary、计数不完整、测试失败或超时
均返回非零。`build.*` 保存 Cargo JSON 诊断、stderr、输入哈希、二进制哈希与工具链身份。

### 接线与构建

1. 调用主树已有的 `just pin-tree <slice> <snapshot>`，只使用 HEAD + patch + snapshot files，
   不叠加并发 agent 正在修改的主树路径。
2. 将 `parser_diff.rs` 安装到 pin tree 的 `src/command/parser_diff.rs`，只在该树的
   `src/command/mod.rs` 注册 `#[cfg(test)] mod parser_diff;`。
3. harness 的局部 `table` 模块通过 `include!` 原样加载 pin tree 的
   `benches/parser/fixtures/cmd_parse_table.rs`。它的 `#[path = "../table.rs"]` 因此仍能定位 bench
   adapter；同模块内的 `table_parse` 只桥接私有 `TableCmdList::parse`，不改变 fixture。
4. pin tree 没有满足 lib-only、no-run、JSON executable discovery 的现成 recipe，因此按本次授权直接使用：

   ```bash
   RUSTC_WRAPPER= CARGO_NET_OFFLINE=true CARGO_TARGET_DIR="<main-root>/_ref/tmp/target/<slice>" \
   CARGO_PROFILE_TEST_OPT_LEVEL=2 CARGO_PROFILE_TEST_DEBUG=0 \
   cargo test --locked --offline --lib --no-run --message-format=json
   ```

   编译进程有 `timeout 230s`，不继承 `RUSTFLAGS` / `CARGO_ENCODED_RUSTFLAGS`。构建**不设** TMPDIR、沿用调用方环境，
   并以 `RUSTC_WRAPPER=` 绕开本用户共享的 sccache 服务：从 pin tree 发起的编译若恰好拉起该服务，服务会终生沿用启动时的
   环境变量。TMPDIR 指向 pin tree 时，清理 pin 后所有编译都报 “Failed to create temp dir”（2026-10-06 实际发生，已修正）。
   服务后台化时会 chdir 到 `/`，继承来的只有过期的 `PWD` 变量，实际 cwd 不受 pin 清理影响（同日 p9 差分核对
   `/proc/<pid>/cwd`）。`TMPDIR="<pin-tree>/_ref/tmp"` 只用于下面第 5 步的测试进程，它随运行结束退出。绕开 sccache 后
   rustc 直接继承调用方 `taskset` 的 CPU 亲和性（经服务编译时继承的是服务进程的亲和性），与其他 pin 构建的约定一致。
   这是优化的 `test` profile，不是正式 Criterion 性能测量。
5. 从 Cargo 的 `compiler-artifact` 消息中严格选出唯一 libtest executable，直接运行：
   `--exact command::parser_diff::parsers_agree --nocapture`。
   运行环境固定 `LC_ALL=C.UTF-8`、`TERM=xterm-256color`，深树线程保持旧 harness 的 256 MiB 栈。

## 比较契约与移植变更

生成器、随机数消费顺序、变异、字节汤、argv、七种栈上限附近的深嵌套、flags 分布与别名集合均保留。
每边调用前重置同一全局环境：`HOME=/home/tester`、`FOO=bar`、`EMPTY=`。

- 每个普通 source 比较 text 与 config-buffer 两个入口；每第 8 个 case 再比较 config-file。
- 每第 4 个 case 比较 `from_arguments`，包含原始字节词、`;` / `\;` 与已经解析的命令块。
- 普通成功结果逐字节比较各列表的 plain / escaped 打印，以及所有命令的 file、line、group 和 parse flags，
  包括嵌套列表；失败结果比较完整诊断原始字节。
- group 的数值及发放顺序不比较。沿用旧实现：在记录的前序遍历中第一次遇到一个 group 时，赋予
  `0, 1, 2, …`；后续相同 group 复用同一个编号。两边独立映射，嵌套共享本次结果的映射，
  因而只比较同组/异组结构，绝不按数值大小排序。
- source 入口还比较写回的 line / flags 与全局环境。argv 沿用历史比较语义：记录列表和写回 line / flags，
  **不额外记录 argv 调用后的环境**；本次没有悄悄扩张或缩减该比较面。
- 深嵌套沿用历史限制：只经过 config-buffer，只记录顶层 plain 打印及顶层命令元数据，
  不逐层输出 nested / escaped；发生差异时旧诊断仅保留 source 前 200 字节，可由 seed、cases、deep 与 index 重现。

API 移植仅把两个字符串构造点换为 `ArgString`、两个命令块匹配点换为 `ArgValue::Commands(list)`，
并增加 fixture-local 文本入口桥接及 fixture 加载接线；其余差异是注释与 `rustfmt` 格式。
OLD lexer、九张表、归约、parse skeleton 以及 fixture 本身均未改。
没有刻意的生成/比较语义变更。

两个解析器共享快照中的生产 Command / Args / CmdList 类型、命令表与打印实现；这是 OLD parser 对当前
parser 的差分，不是独立固定 C binary 对整套流水线的验证，也不构成完整 tmux 兼容性声明。

### 基线尺寸

旧 harness 的内部 fallback 是 `CASES=20000`、`DEEP=200`；但旧八 seed 证据
`_ref/progress/cmd-parse-rd/evidence/diff/seed-{1..8}.txt` 实际用的是 **25000 / 40**。
新 runner 默认使用这组已记录的基线尺寸，harness 自身 fallback 保持不变。
可显式设置 `SOMA_PARSER_DIFF_CASES` / `SOMA_PARSER_DIFF_DEEP`；runner 会记录实际配置。

每 seed 比较数为 `2×cases + ceil(cases/8) + ceil(cases/4) + deep`：
`50000 + 3125 + 6250 + 40 = 59415`。
本次所有 seed 都在 230 秒内完成，**无需降低尺寸、拆 seed 或改变映射**。

## pipeline-p2c 实测（2026-10-05）

证据目录：`_ref/progress/cmd-pipeline-perf/evidence/diff-p2c/`。
平台为 Linux x86_64 GNU，工具链 `nightly-2026-09-24`，实际编译器
`rustc 1.100.0-nightly (6eeff9a52 2026-09-23)`。
OLD fixture SHA-256：`39ec9093339186879294f0651455e0cb56198c3202d43f1f81422196eb7b29c4`。
生产 parser 与 harness 的输入哈希保存在 `inputs.sha256`。

| seed | cases | deep | compared | mismatches | harness 耗时（秒） |
|---|---:|---:|---:|---:|---:|
| 1 | 25000 | 40 | 59415 | 0 | 6.2 |
| 2 | 25000 | 40 | 59415 | 0 | 11.4 |
| 3 | 25000 | 40 | 59415 | 0 | 10.7 |
| 4 | 25000 | 40 | 59415 | 0 | 7.0 |
| 5 | 25000 | 40 | 59415 | 0 | 8.2 |
| 6 | 25000 | 40 | 59415 | 0 | 7.7 |
| 7 | 25000 | 40 | 59415 | 0 | 6.2 |
| 8 | 25000 | 40 | 59415 | 0 | 8.4 |
| **合计** | **200000** | **320** | **475320** | **0** | **65.8** |

耗时取各 `summary.txt` 中的 harness 内部计时，已经按 0.1 秒四舍五入；不包含 pin refresh、编译或线程准备，
不是可据以比较旧历史运行的性能结果。八项 libtest 均实际执行一项指定测试，退出状态均为 0。
没有发现真实行为差异，也没有需要分类的 parser mismatch 或最小 repro。

实际分三次有界调用完成：build-only；seed 1；seeds 2..8。
最后一次构建耗时 8.78 秒（`build.TPDVBt/cargo.log`），无编译 warning。
移植期间先遇到过 pin registry patch 的上下文不足，后遇到 `ArgString::from(&str)` 的类型错误；
分别修正为完整 patch 上下文与 byte-string 构造，首次失败保留，均不是 parser 行为差异。
`build.uaqtGX/cargo.jsonl` 保留类型错误原始诊断，失败目录不当作通过证据。

已执行定向 `rustfmt --check`、`bash -n`、pin harness LSP error 诊断，以及完整八 seed 差分。
另外逐 seed 核对了一项指定 libtest 的实际执行、退出状态、完整计数和零 mismatch 文件，
并确认八项 outcome 分布与旧证据逐行一致；输入清单的 12 项 SHA-256 全部通过复核，
pin fixture 与主树 bench fixture 逐字节相同。非法 slice 的负向调用在创建输出前按预期返回 1。
没有在主树运行 `just verify --full`：本任务不改产品源码，且主树有并发编辑；该差分也不替代产品全门禁。

任务结束已执行 `just pin-tree-clean pipe-diff-p2c` 与 `just agent-target-clean pipe-diff-p2c`；
只清理本次 pin tree 和私有 target，保留脚本、文档、所有首次失败日志与最终 evidence。
