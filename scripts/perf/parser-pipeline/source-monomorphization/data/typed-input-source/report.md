# B3：字符源单态化（2026-10-06）

## 结论

**保留泛型实现 + File 入口冷分离版**，最终源码在 `_ref/tmp/pin/b3`，最终性能二进制为本目录的
`parser-b3-cold`。首版 `parser-b3` 只保留作实验对照，不是最终候选。

- 最终五事件 ABBA：synthetic10k / default-bindings308 解析 cycles **−10.81% / −10.41%**；
  load-real synthetic10k **−5.76%**；long-args9996 **−1.81%**；example **−9.20%**。
- synthetic/default 两个 B 都分别快于两个 A；load 两个 B 也快于两个 A；有效计数轮无 >2% 回归。
- 最终 Criterion：synthetic/default 解析 **−10.44% / −11.58%**，load synthetic/default **−6.26% / −6.07%**；
  long-args **+0.64%**，仍在 2% 预算内。
- 最终 pin tree 的指定门禁全绿：定向 1471/1471、全 target/all-feature 2453/2453、doctest 0 项；四个黄金哈希不变。
- `.text` 增加 **23,872 B（0.411%）**。STLI 反而增加，不能把本候选解释成搬运优化；净收益来自减少工作及前端断供。

没有改动主工作区产品源码、benches、tests、Cargo 文件，也没有修改 `lineprof` twin、停止/重启 sccache 或运行 Git 操作。
G1 的 `#[inline] peek` / `#[inline(never)] fill_lookahead` 保持原样。

## 假设、设计与修改范围

输入证据是 `p9-grammar/ibs-g1/`：synthetic 每迭代约 54.3M dispatched ops，其中 Source 的
`plain_position/plain_bytes/consume/next_character` 分派约 3M ops。假设：把源类型选择移至 parse 入口，
能消除热查询的标签判断；若两份实例增大热代码窗口，收益可能被布局抵消。

读取路径为：`Context::parse` 选择源类型 → `Parser<S>` 的同一套 grammar → `Lexer<S>` 的同一套规则 →
`CharacterSource` 的具体实现。没有复制任何 token、word、continuation 或 grammar 规则。

| 文件（均在 pin tree） | 改动 |
| --- | --- |
| `src/command/parser/lexer.rs` | 增加 parser 私有的 `CharacterSource`；`FileInput` 原地实现它；把 Buffer 的 bytes/offset 封装成 `BufferInput`；`Lexer` 和块查询泛型化；分类使用 `S::BUFFER` |
| `src/command/parser/grammar.rs` | `Parser<'a, S>` 持有 `Lexer<'a, S>`；frame helper 接受 `Parser<impl CharacterSource>`；通过 `buffer_length()` 保留原来的 arena 预留规则；测试直接构造具体源 |
| `src/command/parser/mod.rs` | `Source` 仍作构造类型；`Context::parse` 仅 match 一次；共享的 `parse_characters` 保留成功/失败时的 line 写回；File 走 `#[cold] #[inline(never)] parse_file` |

`CharacterSource::BUFFER` 同时表达已存在的两项 Buffer 契约：分类时 0xff 是边界、整个 data view 的末尾可结束普通词。
`ByteBlock::classify<S>` 也单态化，避免把布尔值穿过不内联的查询边界。绝对 position 仍是分类缓存的 key。

### 语义不变量及测试

| 不变量 | 保持方式 / 观察点 |
| --- | --- |
| Buffer 0xff 是非粘性 EOF，后面仍能继续读 | `BufferInput::next_character` 与旧 Buffer 分支完全同样递增 offset 再返回；`buffer_markers`、grammar `markers` |
| File 0xff 是字节；EOF 粘住至 push-back；读错误不粘住 | `FileInput` 的 getc/ungetc 方法体未改；`bytes_read_as_unsigned_characters`、`file_markers`、`end_of_file_sticks_until_a_push_back`；新增 `read_errors_do_not_stick` |
| File 回推为 LIFO；Buffer 回退一字节，不回退 EOF/输入起点 | `push_back_is_a_stack_of_bytes`、`file_push`、`buffer_push`；方法体保留原条件 |
| File 回推未清空或已 EOF 时没有 plain view | File 的 plain 方法保留原 guard；`file_push` 和新增读错误测试 |
| Buffer 末尾结束普通词；File reader 末尾可能还需 refill | `read_plain_word` 只把原 `matches!(Source::Buffer)` 换为 `S::BUFFER`；`word_edges`、sources_equal 的 1/2/3/7/default 容量 |
| NUL cut、赋值、line、`%if`/format、错误、栈上限位置不变 | `byte_tokens`、`word_roles`、`nul_equals`、`word_error`、`limit_token`、grammar rules、四个 transcript/golden 测试 |

实现前跑了 70 项 parser 测试，全部通过，包含新测试。原 lexer `file_input::sources_equal` 为
78 个 corpus × 5 种容量（390 组），grammar `sources_equal` 为 62 × 5（310 组），测试数据与断言没有缩水。
新增测试补的是原来只钉住“读错返回 EOF”、没有直接钉住“plain_position 仍可用”的路径。

## 构建身份及隔离

同路径 baseline 和两个候选都在 `/data/Work/JackDrogon/Code/Soma/_ref/tmp/pin/b3` 编译；
`CARGO_TARGET_DIR=/data/Work/JackDrogon/Code/Soma/_ref/tmp/target/b3`，`RUSTC_WRAPPER=`。
`env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS` 没有清除全局 Cargo 的 native/FP/lld 配置，两侧相同。
工具链实际输出：rustc `1.100.0-nightly (6eeff9a52 2026-09-23)`，LLVM `23.1.1`，
`x86_64-unknown-linux-gnu`；固定 toolchain 为 `nightly-2026-09-24`。

构建命令（cwd 始终为 pin tree）：

```sh
RUSTC_WRAPPER= CARGO_TARGET_DIR=/data/Work/JackDrogon/Code/Soma/_ref/tmp/target/b3 \
  env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS taskset -c 8-47,56-95 \
  timeout --signal=TERM --kill-after=2s 225s just bench-parser --no-run
```

baseline 按指定 `2>&1 | tail -1 > .../_ref/tmp/b3-build.log` 执行；候选完整构建输出在
`build-b3.log`、`build-cold.log`，两次均约 2m21s、成功且未超时。
可执行文件路径均为 `.../target/b3/release/build/soma/7aa08e582444b18d/out/parser-7aa08e582444b18d`。
复制后二进制全部 `chmod a-w`。baseline 在添加测试和修改实现之前冻结。

| 冻结文件 | SHA-256 |
| --- | --- |
| `parser-base`（G1 基线） | `cb9910ddf2f3fa67e7474a5c179e1f89b6cd297538a4fcdaa23ea3881435669c` |
| `parser-b3`（首版） | `55c37b5ba81180ab052b17eb39e390b3e08540fbbbb6dbc188d4d0d2396f6c3c` |
| `parser-b3-cold`（保留版） | `9db71cf5b0d20937fa2746fac184da38091dfb0f96ba5b80381c7b8e925b68a6` |

## 测量方法与质量门

AMD EPYC 7R13 / Zen 3，计时 workload CPU 7、SMT sibling CPU 55，编译和测试避开 CCX0。
`criterion-cold/crit-{base,b3}/preflight.txt` 都实际记录 `Cpus_allowed_list: 7`。
共享 `_ref/tmp/bench-cpu7.lock` 串行化所有 ABBA、Criterion、IBS 作业。遇到一次 busy 时执行了
`timeout 65 flock -w 60 .../bench-cpu7.lock true` 后重试，没有并发计时。

只用五个硬件事件（watchdog 已占用第六个 PMC）：

```text
cycles:u,instructions:u,ls_bad_status2.stli_other:u,branch-misses:u,de_dis_uop_queue_empty_di0:u
```

每 filter 用 `perf-stat.sh <out> 4 <filter> basea=<base> b3a=<candidate> b3b=<candidate> baseb=<base>`。
脚本用 `^nomatch$` 扣掉启动/预检，Context::parse uprobe 计迭代数；表中计数均按迭代归一。
计数覆盖 profile routine 的整次迭代（包括 timer 外的 setup/drop），不等同于 Criterion 只计 parse 的窗口。
所有前台调用显式超时 ≤240s；单项脚本上限 235s，串行组合时用了 44s/55s 的单项上限、235s 总上限，全部正常结束。

有效门：无 `WARN multiplexed`；CPU 55 busy ≤50‰；两个 A 的 cycles 差异 ≤2%。
报告变化为 `(B1+B2)/(A1+A2)-1`；漂移用 `max(A)/min(A)-1`。数值沿用脚本五位有效数字。

### 首版 ABBA（`parser-b3`）

| 负载 | A1 cycles | B1 | B2 | A2 | 均值变化 | A 漂移 | CPU55 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| synthetic10k parse | 18,844,000 | 16,993,000 | 16,896,000 | 18,676,000 | −9.68% | 0.90% | 11‰ |
| default-bindings308 parse（有效重跑） | 623,470 | 560,100 | 561,190 | 622,210 | −9.99% | 0.20% | 3‰ |
| long-args9996 parse | 679,930 | 678,060 | 678,450 | 667,950 | +0.64% | 1.79% | 11‰ |
| example_tmux.conf parse | 28,186 | 25,678 | 25,703 | 28,563 | −9.46% | 1.34% | 17‰ |
| load-real synthetic10k | 38,999,000 | 36,903,000 | 36,554,000 | 39,188,000 | −6.05% | 0.48% | 23‰ |

原始四列五事件表、CSV 在 `abba-synthetic`、`abba-default-3`、`abba-long`、`abba-example`、`abba-load` 及同名 `.log`。
首版 ABBA 在预算内，但 Criterion long-args 回归 +5.41%，因此没有作为最终交付。

### 唯一后续调整：冷分离 File 入口（保留版）

| 负载 | A1 cycles | B1 | B2 | A2 | 均值变化 | A 漂移 | CPU55 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| synthetic10k parse | 18,603,000 | 16,679,000 | 16,684,000 | 18,802,000 | **−10.81%** | 1.07% | 1‰ |
| default-bindings308 parse | 622,950 | 559,900 | 556,520 | 623,120 | **−10.41%** | 0.03% | 1‰ |
| long-args9996 parse | 664,050 | 650,460 | 651,480 | 661,900 | −1.81% | 0.32% | 2‰ |
| example_tmux.conf parse | 27,969 | 25,328 | 25,437 | 27,942 | −9.20% | 0.10% | 2‰ |
| load-real synthetic10k | 38,830,000 | 36,467,000 | 36,607,000 | 38,712,000 | **−5.76%** | 0.30% | 0‰ |

原始表、CSV 在 `cold-{synthetic,default,long,example,load}` 与同名 `.log`。无 multiplex 告警。
synthetic/default 的最慢 B 对最快 A 分别仍快 10.32% / 10.12%，不是仅靠均值过门。

保留版其它硬件计数的 ABBA 均值变化（对应原始绝对值全保留在上述日志/CSV）：

| 负载 | instructions | STLI | branch-misses | uop 队列空 |
| --- | ---: | ---: | ---: | ---: |
| synthetic10k parse | −6.37% | +18.94% | −5.66% | **−34.60%** |
| default-bindings308 parse | −6.29% | +26.96% | −5.98% | **−36.31%** |
| long-args9996 parse | −5.32% | +18.72% | −0.95% | −15.24% |
| example parse | −6.31% | +36.27% | −18.83% | −26.81% |
| load synthetic10k | −3.24% | +4.17% | −3.96% | −19.70% |

synthetic 的绝对值示例，顺序 A1/B1/B2/A2：

| 事件 | A1 | B1 | B2 | A2 |
| --- | ---: | ---: | ---: | ---: |
| instructions | 59,584,000 | 55,788,000 | 55,788,000 | 59,584,000 |
| STLI | 973,540 | 1,154,800 | 1,149,300 | 963,620 |
| branch-misses | 76,925 | 72,675 | 72,090 | 76,529 |
| uop 队列空 | 1,110,000 | 736,100 | 762,220 | 1,180,900 |

### 无效 / 未开始的轮次

- `abba-default/` + `abba-default.log`：CPU 7 lock busy，未采任何计数，不是慢样本。
- `abba-default-2/`：无效，CPU55 65‰ >50‰；A1 669,290 / A2 650,760，漂移 2.85% >2%。
  `INVALID.md` 标记，四份原始 CSV 和日志不删除、不覆盖、不用于保留决策。
- 有效默认绑定重跑用新目录 `abba-default-3/`，未修改代码或筛选其中样本。

## Criterion（30 samples、1s warmup、2s measurement）

按脚本 header 的组间 A→B 交错方式运行四项纯解析和两个 `load-real/`，未改 samples 或 fixture。
命令：`timeout 235 bash .../script/compare.sh <out> base=<parser-base> b3=<candidate>`，两个 filter 为：

```text
^lex-grammar-ast/(default-bindings308|synthetic10k|long-args9996|example_tmux.conf)/descent
^load-real/
```

| 负载 | 首版 baseline | 首版 B3 | 首版变化 | 最终 baseline | 最终 B3-cold | 最终变化 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| default parse | 175.14 µs | 157.84 µs | −9.88% | 173.88 µs | 153.75 µs | **−11.58%** |
| synthetic parse | 5.2679 ms | 4.6561 ms | −11.61% | 5.1580 ms | 4.6197 ms | **−10.44%** |
| long-args parse | 180.45 µs | 190.21 µs | **+5.41%** | 182.81 µs | 183.98 µs | +0.64% |
| example parse | 7.6598 µs | 7.0389 µs | −8.11% | 7.6932 µs | 6.8735 µs | −10.66% |
| load default | 375.88 µs | 349.17 µs | −7.11% | 371.44 µs | 348.88 µs | −6.07% |
| load synthetic | 10.166 ms | 9.4538 ms | −7.01% | 10.077 ms | 9.4458 ms | −6.26% |

首版目录 `criterion/`（CPU55 6‰）；最终 `criterion-cold/`（0‰），含 estimates/sample JSON、preflight、stdout、summary.tsv。
首版的 long-args 失败保持原样，唯一源码后续调整是 File 入口冷分离；没有重跑首版来覆盖这个失败。
ABBA cycles 与 Criterion 对 long-args 的幅度不同，不把两种计时窗口混算；没有实测频率证据，不归因于频率。

## 代码尺寸、热函数布局、汇编与 annotate

`sections.txt` / `sections-cold.txt` 来自 `size -A`；`symbols-{base,b3,cold}.txt` 来自 `nm -n -S -C`。
地址是 ELF 虚拟地址，不是进程 ASLR 地址。

| 项目 | baseline | 首版 | 最终 cold |
| --- | ---: | ---: | ---: |
| `.text` 字节 | 5,807,488 | 5,831,248 | 5,831,360 |
| 相对 baseline | — | +23,760 B | +23,872 B（+0.411%） |
| `Context::parse` 地址 / 大小 | `0x50eb20` / 7,991 B | `0x513450` / 14,917 B | `0x515140` / **7,655 B** |
| File parse 入口 | 与 Buffer 共用 | 内联进 Context::parse | `0x512f70` / 7,368 B，独立 cold entry |
| `fill_lookahead`（Buffer） | `0x461d70` / 4,093 B，共用 | `0x463410` / 4,993 B | `0x463430` / 4,993 B |
| `fill_lookahead`（File） | 同上 | `0x464b80` / 3,763 B | `0x464ba0` / 3,763 B |
| `run_length_across`（Buffer） | `0x4cb900` / 1,024 B，共用 | `0x34f1f0` / 947 B | `0x34f210` / 947 B |
| `run_length_across`（File） | 同上 | `0x34f5b0` / 913 B | `0x34f5d0` / 913 B |
| `read_word`（Buffer） | `0x4d8660` / 4,872 B，共用 | `0x4f42a0` / 8,459 B | `0x4f42c0` / 8,459 B |
| `read_continued_character`（Buffer） | `0x4d8330` / 802 B，共用 | LLVM 自行内联 | LLVM 自行内联 |

首版的 File grammar 被 LLVM 内联进 `Context::parse`，使该函数接近翻倍。冷入口让 File grammar 留在独立符号中；
最终入口 `0x515154` 的唯一 Source 标签比较在 `0x515166` 转向 File 冷分支，`0x516cd1` 尾跳到 `parse_file`。
Buffer token 循环没有 File 代码调用。冷调整使 `.text` 仅再增加 112 B，但热 parse 大小减少 7,262 B；
其它热函数也平移了 32 B，所以不能把后续收益全部解释成少一个调用或少一条指令。

定向 `objdump -d --no-show-raw-insn -C --start-address=... --stop-address=...` 产物：
`fill-{base,b3,cold}.asm`、`parse-{base,b3,cold}.asm`、`parse-file-cold.asm`、`cache-b3.asm`。

关键观察：

1. baseline fill 的 `0x461f10..0x461f35` 为 Source niche 标签比较、跳转、选择 position 字段偏移；
   `0x461f73` 又为 consume 重新判断源类型；`0x462019` 又为 plain_bytes 判断源类型。
2. cold fill 对应查询 `0x463540..0x46355a` 直接读 Buffer offset/cache start/cache length，再做 `shrx`/`tzcnt`。
   consume 为直接更新 offset，不再有 File/Buffer 标签判断；分类 Buffer 实例的 0xff 比较恒在、File 实例没有该 marker 规则。
3. 没有手工内联 continuation fast path，也没有修改它的代码；Buffer 源变小后 LLVM 自行内联，
   fill/read_word 反而变大。这是单态化的 codegen 后果，不是同时实施 B1/C1。
4. uop 队列空最终 synthetic −34.6%，说明本布局下没有重演“代码平移导致前端断供抵消收益”；
   未采 op-cache miss 事件，不声称其 miss 数下降。STLI synthetic +18.9% 的代价没有被隐藏。

另采了 base/cold 的 IBS dispatched-op 样本，零 skid，仅用来验证局部汇编站点，不用来替代无插桩 ABBA：
`--no-buildid-cache -e ibs_op/cnt_ctl=1,swfilt=1/u -c 500000`，synthetic `--profile-time 6`；
collector CPU30，正常用户的 workload CPU7，共用同一 timing lock，外层 80s / 每个 record 25s 超时。
这次诊断采样包含启动、预检和析构，**不是 gated 的纯 parse 每迭代 op 数**；没有从其总量推导加速比。
由 record 命令直接启动冻结路径的自有进程，没有按 PID 附着；未另外留存 PID/starttime/NSpid 或 gate ACK，
所以这份材料仅作局部指令旁证，不视为完整规范的 gated profile。

`perf report --stdio --no-children --sort dso,symbol --percent-limit=0.1` 的 Self：baseline fill 29.14%、
Context::parse 25.38%、read_word 8.09%、read_continued 8.07%；cold Buffer fill 30.84%、Context::parse 23.59%、
Buffer read_word 9.68%（continuation 已内联）。File 专用符号不在 ≥0.1% 表中，不把这个阈值当作零执行的证明。
约 118K / 121K 样本，两份 `Total Lost Samples: 0`；未采调用栈，不能据此声称完整 caller 或 inclusive 归因。

`perf annotate --stdio -s '<...>::fill_lookahead'` 输出保留为 `base.fill.annotate`、`cold.fill.annotate`：
baseline 标签 cmp `0x461f13`、`0x461f73`、`0x462019` 分别占该函数样本 0.75%、0.91%、0.48%；
cold 对应直接 position load `0x463540` 为 0.81%，`shrx` `0x46355a` 为 1.69%。
这些百分比是各函数内部的 dispatched-op 样本分布，不能相减当 cycles；它们与 asm 一起确认分派被消掉而数据读取仍在。

| 诊断产物 | SHA-256 |
| --- | --- |
| `base.ibs.data` | `452f3cd3e496267b2bc9dc44c7646aded80047e24e1cafcd360cc8991b70a8f2` |
| `cold.ibs.data` | `5076b5c72dc9a64ad120120331275428850d8fd60611222f0f0f180d35689d80` |

## 验证命令与实际结果

以下均在 pin tree，使用 `RUSTC_WRAPPER= CARGO_TARGET_DIR=.../_ref/tmp/target/b3 taskset -c 8-47,56-95 timeout ...`。
Rust compiler / Clippy 诊断用于本次门禁；没有启动可能检查主工作区的 LSP 会话。

| 命令 | 实现前 | 首版 | 最终 cold |
| --- | --- | --- | --- |
| `just test-lib -E "'test(/command::parser::/)'"` | **70/70**，2318 skipped | 包含在定向 suite | 包含在定向 suite |
| `just check-lib` | — | PASS | PASS |
| `just test-lib -E "'test(/command::/) \| test(/config::/) \| test(/ui::/) \| test(/mux::/) \| test(/app::/) \| test(/format::/) \| test(/deep_stack/)'"` | — | **1471/1471**，917 skipped | **1471/1471**，917 skipped |
| `just test` | — | **2453/2453**，0 skipped；doctest 0 | **2453/2453**，0 skipped；doctest 0 |
| `just check-parser-bench` | — | PASS | PASS |
| `just typecheck` | — | PASS | PASS |
| `just lint-files src/command/parser/{lexer.rs,grammar.rs,mod.rs}`（实际三个独立路径参数） | — | clean | clean |
| `just --command rustfmt --edition 2024 --config skip_children=true <上述三文件>` | — | PASS | PASS，随后 `--check` 也 PASS |
| `just bench-parser --no-run` | PASS | PASS | PASS |

全部日志保留，最终状态文件名带 `-cold.log`。库测试总体 2388 项（原有 2387 + 新增 1），全 target 的 2453 包含 benchmark smoke 等。
所有性能执行都先做固定七负载 OLD/当前 AST 字节与拓扑预检，均未报不一致。

最终日志中对应四项测试均 PASS，常量没有修改：

- parser `8_597_205_528_742_223_290`：`parses_match_the_recorded_transcript`；
- command `7_502_695_116_266_572_114`：`parse_print_copy_and_list_operations_match_the_recorded_transcript`；
- argument `15_248_573_545_854_796_605`：`recorded_transcript_unchanged`；
- printer `3_293_910_840_007_864_197`：`golden_printer_corpus`。

保留的命令调用失误（不是代码/测试失败）：第一次 baseline 的 `-E` 没带 just 需要保留给 shell 的内层引号，
`tests-base.log` 报 shell 语法错；修正后 `tests-base-2.log` 70/70。第一次把多个 variadic recipe 连在同次 just 调用中，
`checks.log` 报 Cargo unexpected argument；改为独立 recipe 后通过。首次生成 patch 的 diff 已完成，但随后给 zsh 的只读
`status` 变量赋值报错；最终用 `rc` 重新生成并哈希核对。没有因这些调用错误修改产品代码。

没有另外跑 `just verify --full` 或完整固定 C 差分，因为本任务指定的是上述 pin tree 门禁；不把主线程之后的合并验收说成已通过。
File 路径跑了语义测试但没有额外 File 性能基准；不声称它的速度提升。

## 尝试 / 撤回边界及交付

- 首版完整泛型化：机制有效，真实负载明显获益；因 Criterion long-args +5.41% 不交付首版布局。
- 唯一后续：File 入口 `#[cold] #[inline(never)]`。相同二进制构建条件下重新做五 filter ABBA、六项 Criterion 和全部指定门禁；
  它通过保留规则，最终 pin 源码保留此版。
- 没有尝试 memchr 扫描、continuation 快路径、grammar 帧改造、PGO、布局 padding、依赖或 unsafe。
  这些不是此次 Source 分派优化的隐含范围。
- `b3-first.patch` 留存首版；**[b3.patch](b3.patch)** 是最终 `src/` 对 untouched G1 twin 的完整 unified diff，
  仅包含上述三个 parser 文件，不包含 G1 自身的差分。主线程应用前应已具备 G1。

最终 diff 按用户指定命令生成（退出 1 代表存在预期差分，不是失败）：

```sh
diff -ruN /data/Work/JackDrogon/Code/Soma/_ref/tmp/pin/lineprof/src \
  /data/Work/JackDrogon/Code/Soma/_ref/tmp/pin/b3/src \
  > /data/Work/JackDrogon/Code/Soma/_ref/progress/cmd-pipeline-perf/evidence/p10-source/b3.patch
```

| 最终产物 | SHA-256 |
| --- | --- |
| `b3.patch` | `b0398cb5131fa39d93788475e22f29dbfa0001a75760b25342c9aad34adb2234` |
| pin `lexer.rs` | `ced5bc004a01e6135a195b65787b26814928f166a2b4e7b5259c5c8cff3644f9` |
| pin `grammar.rs` | `c21a8ecdf6f6fcdf301975fcbdbda950d0243691d2dbfbe10f94aefdadbd5705` |
| pin `mod.rs` | `6fd515a4ff1005c7923ba5f68101e807e960847095e458c46e6b9c1115767c70` |

保留 pin tree、三份不可写二进制、原始计数/样本/汇编/测试日志及报告。已删除私有 `_ref/tmp/target/b3` 与
`_ref/tmp/b3-build.log`，并断言两条路径均不存在；冻结二进制与最终 patch 的 SHA-256 收尾复核一致。
未删除 `lineprof` 或其它 agent 的产物。没有半完成源码、没有需要调用方补齐的设计决定。
技术状态：此隔离候选可交给主线程应用、合并后复验，再交 git-ops；本报告不构成提交授权。
