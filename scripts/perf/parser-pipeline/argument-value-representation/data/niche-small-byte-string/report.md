# ArgString niche 布局实验（2026-10-06）

## 结论

保留最终 p6d：相对同次采集的 p5，load cycles 降低 4.2%、STLI 降低 6.3%；纯解析 cycles 降低 9.2%、
STLI 降低 26.1%。全部 Cargo 测试 2444/2444、指定定向测试 1462/1462 通过，三份 transcript hash 不变。
没有提交或修改 index；保留原有工作区改动。

## 设计与范围

- `src/command/arg_string.rs`：24 个 `InlineLen` 变体和 const 映射表，短串内联、长串 `Rc<[u8]>`；
  `PartialEq`、`Eq`、`Hash`、`Debug` 只观察 `as_slice()`。
- 私有 `Inline` 用 `repr(C)` 固定数据在前、length 在后的字段顺序，仅控制 Rust 内部布局，不是 C ABI 壳；
  外层 `Repr`、`ArgValue`、`ParseArgument` 仍依赖 Rust niche packing。
- 通用短串构造按 16/8/4/至多 3 字节重叠定宽拷贝。`from_window` 在可读窗口充足时固定复制 23 字节；
  缺少窗口时使用通用构造，超过 23 字节时分配共享存储。
- `from_window` 禁止内联，防止调用方 SROA 将 7 字节尾部拆成重叠的 4+4 字节暂存再读回。
- `arguments.rs` 保留 crate 内 re-export 路径；`lexer.rs` 的 plain word 和 NUL-cut 路径使用窗口构造，
  不改源消费量、NUL 截断、assignment 判定或 Token 语义。
- `parser/tree.rs` 只更新布局测试。`ArgString`、`ArgValue`、`ParseArgument`、`Option<ArgValue>` 均为 24 B，
  Token 为 32 B。既有 `word_storage` 的 inline 断言移入自有模块，直接检查私有表示；
  不增加仅供测试使用的生产 `is_inline` 方法或测试后门。
- `Cargo.toml`、`Cargo.lock` 删除 hipstr；README 更新依赖说明并将旧的“无 repr(C)”概括收窄为“无 C ABI 布局壳”；
  `tests/source/known/typos.txt` 删除 hipstr 类型名的两行例外。未修改 benches、docs、主题 README/exploration。

复用候选：hipstr 的 union-like 表示只有不足嵌套枚举使用的 niche，短串构造有变长 memmove；
compact_str/smol_str/arcstr 只支持 UTF-8 str；smallvec 的 union 表示没有所需 niche，且更大；
bytes::Bytes 没有短串内联。现有标准库数组与 Rc 足以承载这个受限的不可变字节串，不新增依赖。

## 冻结身份与测量

Linux x86_64、AMD EPYC 7R13（Zen 3），CPU 7，SMT sibling 55，允许 CPU 0–95，governor schedutil。
固定工具链 `nightly-2026-09-24`，rustc `1.100.0-nightly (6eeff9a52 2026-09-23)`，perf 7.0.14。
bench profile 为 opt-level 3、thin LTO、1 codegen unit；显式清除环境 RUSTFLAGS/CARGO_ENCODED_RUSTFLAGS，
但全局 Cargo 配置仍添加 target-cpu=native、frame pointers 和 lld，与 p5 的已记录配置相同。

冻结二进制（均 chmod a-w）：

| 标签 | SHA-256 |
| --- | --- |
| p5 | f8ddf65cf2484a685b76d1eb48c3c9e7c3c4d3cf4399889e4f9db6a4d9b26456 |
| p6a | 73414eabe1f3c213a2ffae8ba4a973b087f24debe2f7cf6662605815c06b7cfe |
| p6b | fdc3ee62f0cad8c785722315133564b3395bf7fb43e485fbdb1b2e922ff3fda6 |
| p6c | e491b2cc53589d5ef16f85569cf4a31289c312ba7966ef7ca914623ffa15bf06 |
| p6d（最终） | cc4fafe6c605a421c32aba4b1df5500318c06f2e6eece4f50cf8e617555feaec |

构建命令（创建私有 target 的 recipe 只调用一次）：

```sh
timeout 5 just agent-target argstr
CARGO_TARGET_DIR=$PWD/_ref/tmp/target/argstr env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS \
  timeout --signal=TERM --kill-after=2s 230s just bench-parser --no-run 2>&1 | tail -1 > _ref/tmp/argstr-build.log
```

测量命令：

```sh
EVENTS=cycles:u,instructions:u,ls_bad_status2.stli_other:u timeout 235 bash \
  _ref/progress/cmd-pipeline-perf/script/perf-stat.sh \
  _ref/progress/cmd-pipeline-perf/evidence/p6/stat-load-d 4 '^load-real/synthetic10k$' \
  p5=$PWD/_ref/progress/cmd-pipeline-perf/evidence/p5/parser-p5 \
  p6d=$PWD/_ref/progress/cmd-pipeline-perf/evidence/p6/parser-p6d
EVENTS=cycles:u,instructions:u,ls_bad_status2.stli_other:u timeout 235 bash \
  _ref/progress/cmd-pipeline-perf/script/perf-stat.sh \
  _ref/progress/cmd-pipeline-perf/evidence/p6/stat-parse-d 4 '^lex-grammar-ast/synthetic10k/descent$' \
  p5=$PWD/_ref/progress/cmd-pipeline-perf/evidence/p5/parser-p5 \
  p6d=$PWD/_ref/progress/cmd-pipeline-perf/evidence/p6/parser-p6d
```

脚本独占 CPU-7 lock，以 `^nomatch$` 的启动/预检计数作差，通过 Context::parse uprobe 计迭代归一化。
所有最终 PMU CSV 的 running 比例为 100%，没有 multiplex；各侧为 4 秒 profile 窗口，不是统计置信区间。
原始 CSV 与预检日志在 `stat-load-{a,b,c,d}`、`stat-parse-{a,b,c,d}`，没有筛除失败或慢的候选。

最终每迭代计数，M 表示百万，数值按脚本输出取五位有效数字：

| filter | 标签 | 迭代数 | cycles:u M | instructions:u M | ls_bad_status2.stli_other:u M |
| --- | --- | --- | --- | --- | --- |
| `^load-real/synthetic10k$` | p5 | 329 | 41.562 | 123.65 | 3.9417 |
| 同上 | p6d | 346 | 39.835 | 123.08 | 3.6930 |
| `^lex-grammar-ast/synthetic10k/descent$` | p5 | 630 | 21.489 | 66.245 | 1.6583 |
| 同上 | p6d | 704 | 19.512 | 65.327 | 1.2258 |

## 首次失败与修正证据

| 候选 | load p5 → 候选 cycles M / STLI M | parse p5 → 候选 cycles M / STLI M | 判定 |
| --- | --- | --- | --- |
| p6a：默认字段布局，内联 window 构造 | 41.539 → 42.256 / 3.9606 → 4.8965 | 21.402 → 22.154 / 1.6551 → 2.4218 | 失败 |
| p6b：私有 Inline 固定字段顺序 | 44.087 → 41.512 / 3.9086 → 4.7966 | 21.568 → 20.810 / 1.6528 → 2.3270 | STLI 仍失败 |
| p6c：window 构造禁止内联 | 41.666 → 39.892 / 3.9058 → 3.7546 | 21.902 → 19.535 / 1.6426 → 1.2170 | 通过 |
| p6d：移除无生产调用的测试查询 API，最终复验 | 41.562 → 39.835 / 3.9417 → 3.6930 | 21.489 → 19.512 / 1.6583 → 1.2258 | 通过 |

`prof-a/peek.annotate.txt`、`prof-a/parse.annotate.txt`：默认布局将 length 放在首字节；多次 4+4 字节重叠存储之后，
宽读回处出现大额 STLI（parse 中一个站点占本符号样本的 34.78%）。固定字段顺序只改变了碎片所在位置，
`prof-b/peek.annotate.txt` 仍在 7 字节尾部临时值的读回处看到约 26.68% 的样本。

`prof-d/window.annotate.txt`：足够窗口路径是 source+0 的 xmm load 与 source+15 的 qword load，
inline 分支没有 libc 调用；通用 inline 分支也只剩定宽 chunk load/store。只有长串 Rc 分配路径调用 memcpy。
`prof-d/peek.annotate.txt` 的 Token 交付载荷使用 xmm + qword 的 24 字节搬运。
final STLI record 为 45K samples、Total Lost Samples 0；采集包含预检，因此按符号占比只作为局部机制证据，
不与归一化 stat 的绝对量混算。未统计总 memmove 调用次数，不声称流水线完全没有 memmove 或 STLI。

## 验证与锁维护

- TDD：先增加新模块的六个测试、将既有 `value_layout` 的期望改成 24，旧 alias 下运行该测试，
  观察到 ParseArgument=32、ArgValue=32，按预期失败；随后才接入新模块与 re-export。
- 新测试：`round_trip`、`clones`、`byte_identity`、`windows`、`empty`、`layout`；另有既有 `value_layout`。
  长度 0..=64、22/23/24、NUL/0xff、clone Rc 指针共享、独立 inline、slack、默认空串和布局均覆盖。
- 所有 Cargo 命令均使用 `CARGO_TARGET_DIR=$PWD/_ref/tmp/target/argstr`，前台 timeout 不超过 230 秒。
- `just check-lib`、`just check-parser-bench`、`just typecheck`：最终状态无 warning，通过。
- 用户指定的 `just test-lib -E` 七类 filter：1462/1462 通过（旧 1456 + 新 6），见 `test-lib.log`。
- `just test`：all-targets/all-features nextest 2444/2444 通过，doctest 0/0，通过，见 `test-all.log`。
- `just lint-files src/command/arg_string.rs src/command/mod.rs src/command/arguments.rs src/command/parser/lexer.rs src/command/parser/tree.rs`：clean。
- 仅 touched Rust 文件的 `just --command rustfmt --edition 2024 --config skip_children=true ...` 与最终 `--check`：通过。
- `just verify --only source-rules --run-root $PWD/_ref/tmp/verify-argstr-source`：PASS、partial=true。
- parser hash `8_597_205_528_742_223_290`、command hash `7_502_695_116_266_572_114`、
  argument hash `15_248_573_545_854_796_605` 的原断言均通过，没有更新期望。
- 只运行一次 `timeout 120 cargo update --workspace --offline`：Locking 0 packages，删除 hipstr 和 16 个孤立传递依赖，
  没有版本更新。维护前 `git diff --stat Cargo.lock` 为 `1 file changed, 164 insertions(+)`，
  维护后该命令无输出：删除的恰是先前未 staged 的 164 行 hipstr 依赖图，其他已 staged 锁内容不变。
- 未运行完整 `just verify --full`：该入口固定 build path 为默认 `target/debug/tmux`，与本任务禁止使用默认 target 的约束不符。
  不声称本轮覆盖 151 项上游回归或完整 runtime/diff 门；已完成全部 Cargo 集成测试与 benchmark 七负载的 OLD 逐字节/拓扑预检。

任务结束时仅清理本次私有 target 与 `argstr-build.log`；冻结二进制、失败候选、CSV、perf.data、annotate 和测试日志保留。
