# lexer → grammar 交接实验（2026-10-06）

## 结果与交付状态

**性能目标未通过，没有保留优化实现。** B1、C1、C2 都完成了独立实验；不以指令或 STLI 的下降抵消 cycles 退化。
最终 `parser-final` 与冻结 p6 **逐字节相同**（`cmp` 退出 0），生产实现回到任务起点；仅保留五个回归测试及 corpus 扩展。
功能门通过：指定测试 1467/1467、全部 Cargo 测试 2449/2449、doctest 0/0；三份 transcript 原断言通过。
未提交，也未操作 index、branch、stash/reset。

尚不能作为性能优化交给 git-ops。调用方需要决定是否保留测试-only diff，以及是否另开一轮 C1 实验。

## 实验设计与最终文件

- `src/command/parser/lexer.rs`：最终只增加 `byte_tokens`、`word_roles`，扩展 `file_input::sources_equal` corpus。
- `src/command/parser/grammar.rs`：最终只增加 `word_roles`、`limit_token`、`word_error`。
- `src/command/arg_string.rs`：实验改动全部撤回，最终没有本任务的净改动。
- 本目录保留所有冻结候选、计数 CSV/预检日志、五组 perf.data、annotate/asm、测试日志。
  `c1d-source.tar`、`c2d-source.tar` 保留各自最后一个失败版本的三个/两个源码文件。
- 没有半成品 API、`AssignmentRule`、`fill_window`、额外 inline 属性或占位槽构造留在生产代码中。
  阅读路径恢复原状；新测试只钉住请求要求保持的契约。

C1 实验 API 为 `next_token_or_word(&mut Vec<ParseArgument>, AssignmentRule) -> Result<Option<Token>, Rejected>`。
`None` 表示恰好追加一个普通词，`AsToken` 保留命令名前的 assignment 动作，`AsWord` 将参数位置 assignment 当词。
两个 lexer 入口共用 `next_token_into` 的行推进、condition、blank/comment、错误与 fallback 流程；grammar 只在空 lookahead 时调用，
追加后调用 `push()`，返回 token 仍交给原 match。错误记录共用 `rejected_token`，保持首个 diagnostic 和 `Token::Error`。
默认字符串槽通过 `fill_window` 原地填写；日志提取到同一 `log_plain_word` 定义，避免两条路径的日志规则分叉。
这些设计均已撤回，不能将下面的数据当成已交付收益。

## 可比条件与计数口径

- Linux x86_64，AMD EPYC 7R13（Zen 3），CPU 7；本次 shell 允许 CPU 0–95，SMT sibling 55，governor `schedutil`。
- rustc `1.100.0-nightly (6eeff9a52 2026-09-23)`，工具链 `nightly-2026-09-24`；perf `7.0.14`。
- bench profile：opt-level 3、thin LTO、1 codegen unit。构建显式清除环境 RUSTFLAGS/CARGO_ENCODED_RUSTFLAGS；
  全局 Cargo 配置仍添加 `target-cpu=native`、frame pointers、lld，与 p6 相同。
- 所有构建/检查使用私有 `_ref/tmp/target/lexgram`，没有使用默认 target 构建。所有 timing 串行，脚本独占 CPU-7 lock。
- 每侧 4 秒 profile；`^nomatch$` 减去启动/预检，剩余计数除以 `Context::parse` uprobe 次数。
  这是整个 profile-loop 的每迭代硬件计数，不等同于 Criterion 排除 setup/drop 的内部 timer。
- 四个事件均为 `:u`。全部原始 CSV 没有 unsupported/not-counted 或低于 100% running 的记录；无 multiplex。
  b1/c1/c1c/c1d 四份平面 profile 的 Total Lost Samples 均为 0。采样包含预检，只用于定位机制。
- 没有筛掉慢的候选。B1b 的第二次反向顺序对照单独保留，不覆盖第一次。
  没有持续监测 sibling 的占用，因此不把未定位的剩余 cycles 差异断言为某个已证实的微架构原因。

构建命令（创建 recipe 仅调用一次；首次 5 秒 seed-copy 超时，已创建的私有目录随后由 Cargo 正常完成构建）：

```sh
timeout 5 just agent-target lexgram
CARGO_TARGET_DIR=$PWD/_ref/tmp/target/lexgram env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS \
  timeout --signal=TERM --kill-after=2s 230s just bench-parser --no-run 2>&1 | tail -1 > _ref/tmp/lexgram-build.log
```

全部 bench 构建退出 0；输出 executable 均为
`_ref/tmp/target/lexgram/release/build/soma/7aa08e582444b18d/out/parser-7aa08e582444b18d`。
每次复制到本目录唯一的 `parser-<label>` 后 `chmod a-w`，测量不使用可被重建替换的 executable。

测量模板（`label`、`filter`、`out` 对应下面的目录/标签）：

```sh
EVENTS=cycles:u,instructions:u,ls_bad_status2.stli_other:u,branch-misses:u timeout 235 bash \
  _ref/progress/cmd-pipeline-perf/script/perf-stat.sh \
  _ref/progress/cmd-pipeline-perf/evidence/p7/<out> 4 '<filter>' \
  p6=$PWD/_ref/progress/cmd-pipeline-perf/evidence/p6/parser-p6 \
  <label>=$PWD/_ref/progress/cmd-pipeline-perf/evidence/p7/parser-<label>
```

## 最后候选的完整计数

**保留项为空。** 下表为各候选的最终试验，而非优化后的交付成绩。M = 百万；k = 千；箭头左侧是同次采集的 p6。
三个 filter 分别为：

- parse：`^lex-grammar-ast/synthetic10k/descent$`
- args：`^lex-grammar-ast/long-args9996/descent$`
- load：`^load-real/synthetic10k$`

| 候选 / filter | 迭代数 p6 → 候选 | cycles:u M | instructions:u M | ls_bad_status2.stli_other:u M | branch-misses:u k | cycles 差异 |
| --- | --- | --- | --- | --- | --- | --- |
| B1b / parse | 702 → 709 | 19.909 → 19.488 | 65.327 → 64.569 | 1.2355 → 1.2076 | 73.351 → 75.229 | −2.1% |
| B1b / args | 19605 → 18769 | 0.72063 → 0.73447 | 2.8884 → 2.8784 | 0.12506 → 0.11793 | 0.34853 → 0.35375 | +1.9% |
| B1b / load | 353 → 355 | 39.349 → 39.058 | 123.03 → 122.27 | 3.7126 → 3.5668 | 115.25 → 116.13 | −0.7% |
| C1d / parse | 705 → 677 | 19.519 → 20.232 | 65.327 → 63.254 | 1.2315 → 1.1684 | 75.550 → 71.499 | +3.7% |
| C1d / args | 19582 → 24726 | 0.72114 → 0.55447 | 2.8884 → 2.1990 | 0.12385 → 0.066313 | 0.35183 → 0.34857 | −23.1% |
| C1d / load | 352 → 344 | 39.343 → 40.444 | 123.03 → 120.95 | 3.6904 → 3.5870 | 116.23 → 114.29 | +2.8% |
| C2d / parse | 703 → 660 | 19.519 → 20.636 | 65.327 → 65.322 | 1.2234 → 0.94566 | 73.306 → 75.861 | +5.7% |
| C2d / args | 19374 → 18858 | 0.72440 → 0.71008 | 2.8884 → 2.8884 | 0.12085 → 0.10628 | 0.35329 → 0.35096 | −2.0% |
| C2d / load | 349 → 339 | 39.503 → 40.774 | 123.03 → 123.02 | 3.6460 → 3.4492 | 115.28 → 116.34 | +3.2% |

证据目录为 `stat-{b1b,c1d,c2d}-{parse,args,load}`。
B1b 反向顺序复测：`stat-b1b-parse2` 为 19.650 → 19.540 M cycles；`stat-b1b-args2` 为 0.71954 → 0.73219 M（+1.8%）。
两次 args 均退化，未仅据 synthetic 的小幅改善保留。

## 逐步试验与撤回原因

| 标签 | 改动 | synthetic parse cycles M：p6 → 候选 | 决定 / 证据 |
| --- | --- | --- | --- |
| b1 | escapes=0 时首字节匹配后直接返回 token | 19.549 → 19.979 | +2.2%，撤回；新增第二套字符分派，`prof-b1/peek.annotate.txt` |
| b1b | 仅绕过 read_continued_character，复用既有 token 分派 | 19.909 → 19.488 | synthetic/load 小幅改善，args 两次退化；撤回，`b1b-word-path.asm` |
| c1 | 共用 lexer 流程、直接词槽、fill_window、栈计数 | 19.424 → 21.768 | +12.1%，load +5.7%；交接未内联，optional Token 产生新宽回读 |
| c1b | 在两个交接函数添加普通 inline hint | 19.463 → 21.778 | hint 未消除实际 call；objdump 仍显示 append_plain_word → next_token_into |
| c1c | 强制内联共享词法流程和 grammar 交接 | 19.464 → 22.253 | read_plain_word/next_token_or_word 又成为返回值边界；STLI 2.1877 M |
| c1d | 再消除这两个返回值边界 | 19.519 → 20.232 | 三轮修正后仍不达标；long-args 改善，但 synthetic/load 退化；撤回 |
| c2 | push Empty 后赋 Commands(block) | 19.738 → 20.180 | +2.2%，STLI 1.2086 → 1.3858 M；Empty 占位本身仍由部分写暂存宽读搬走 |
| c2b | push Commands(0..0)，投影后只赋 range | 19.485 → 20.375 | +4.6%；`c2b-block-path.asm` 仍有 movb tag → qword reload |
| c2c | resize_with 构造占位，再赋 range | 19.450 → 20.160 | STLI 降至 1.0205 M，但 cycles +3.7%；还有占位写、投影检查、二次 range 写 |
| c2d | resize_with 在槽中直接构造 Commands(block.clone()) | 19.519 → 20.636 | STLI 降 22.7%，指令持平，cycles/load 仍退化；三轮修正后撤回 |

C1d 的关键反证在 `prof-c1d/window.annotate.txt`：`from_window` 先在栈上初始化默认串，再 call `fill_window`，
随后 `vmovaps -0x20(%rbp),%xmm0; mov -0x10(%rbp),%rax` 回读。约 85% 的该符号样本位于这个回读后的指令。
为复用窗口规则而引入的 helper 未被 LLVM 内联，制造了第二个 STLI 边界。
`prof-c1/{append,fill,token}.annotate.txt`、`prof-c1c/{token,word}.annotate.txt` 保留前两类返回值边界的证据。
没有继续试普通 `push(from_window)` 对照，也没有再改 fill_window 的 codegen；本候选修正预算已用完。

C2d 的目标站点确已改变：`c2d-block-path.asm` 的 `0x50ef02` 是向 Vec 槽写 xmm range，`0x50ef07` 直接向该槽写 niche tag，
不再把临时 enum 的 tag 与其他存储拼成 qword 读回。STLI 指标支持这个局部机制，但不足以证明端到端提速。
其余 cycles 差异未定位完整原因；未把“可能是布局”写成结论，也未为掩盖退化扩大修改范围。

采样模板（实际采集 b1、c1、c1c、c1d、c2，分别落在 `prof-<label>`）：

```sh
timeout 90 flock -w 60 _ref/tmp/bench-cpu7.lock sudo -n perf record -q --no-buildid-cache \
  -e cycles:u -c 100003 -o <prof-dir>/parse.data -- taskset -c 7 \
  env SOMA_CRITERION_OUT=$PWD/<prof-dir>/crit <frozen-bin> --bench --profile-time 4 \
  '^lex-grammar-ast/synthetic10k/descent$'
timeout 5 sudo -n chown -R "$(id -u):$(id -g)" <prof-dir>
timeout 20 perf report -i <prof-dir>/parse.data --stdio --no-children --sort sym
timeout 20 perf annotate -i <prof-dir>/parse.data --stdio -s '<symbol>'
```

## 验证与限制

- TDD：新增六个 pinning 测试后在原生产实现运行，74/74 通过；随后才改 B1。初次调用的 shell 二层引号错误、
  新测试一处 Vec/slice 类型错误均已修正，未改变任何行为期望。它们不是目标行为的失败复现。
- 最终保留测试：lexer `byte_tokens`、`word_roles`；grammar `word_roles`、`limit_token`、`word_error`。
  均有 Given/When/Then 文档。覆盖 `A=1 cmd B=2`、NUL-cut、引号 fallback、相邻 `;`/`}`、
  blanks、`a\\\n;`、CRLF/裸 CR、错误行、长参数与嵌套块在 overflow token 耗尽、下一 token 未提前读取。
- 实验期间 `handoff` 直接检查两种 assignment rule 的追加/返回行为；扩展的 `sources_equal` 对正常 token 入口、Buffer 词入口、
  File 词入口比对，容量 1/2/3/7/默认。C1 首版 75/75 定向测试通过；该专用 API 测试随后随 API 撤回。
- 最终 `just check-lib`、`just check-parser-bench`、`just typecheck` 均退出 0。
- 最终指定七类 `just test-lib -E`：1467/1467 通过，见 `test-lib.log`。日志显示参数还添加了
  `--status-level fail --final-status-level fail`，仅降低状态输出，不改变测试选择。
- 最终 `just test`：all-targets/all-features 2449/2449，通过；doctest 0/0，通过，见 `test-all.log`。
- 最终 `just lint-files src/command/parser/lexer.rs src/command/parser/grammar.rs`：clean。
- 仅 touched 文件 rustfmt；最终 `just --command rustfmt --edition 2024 --config skip_children=true --check`
  lexer.rs、grammar.rs、arg_string.rs 通过；没有全仓 fmt。
- parser、command、argument transcript 的原哈希断言没有修改，全部通过：
  `8_597_205_528_742_223_290`、`7_502_695_116_266_572_114`、`15_248_573_545_854_796_605`。
- 每个测量 binary 的预检对七个 parser workload 与 OLD 比词字节/拓扑，并做生命周期预检，全部通过。
- 最终重新构建 bench，`cmp evidence/p6/parser-p6 evidence/p7/parser-final` 退出 0；无需将同一二进制再测一遍冒充新收益。
- 未跑完整 `just verify --full` / runtime / 上游 151 项：入口固定默认 target，与本任务禁止默认 target 冲突；
  本轮没有保留生产行为修改，不声称执行了这些门。
- 任务结束只调用一次 `just agent-target-clean lexgram`，删除 `lexgram-build.log`；证据和冻结 binary 保留。

## 冻结身份

| 标签 | SHA-256 |
| --- | --- |
| p6 / final | cc4fafe6c605a421c32aba4b1df5500318c06f2e6eece4f50cf8e617555feaec |
| b1 | cd37d9da3f109ca03d4e9ef879750a0db1b34b4bab230016a568dfbb65e9aa78 |
| b1b | 9eeae355ef99ed396c66cfc3a10380db2eb67736296e7447b38ccf75e550317e |
| c1 | 9e5865c0cff4c6992d4a905d1150c2582fa0e11adfe90533c25e6f65a9964202 |
| c1b | 8b357b3b4867bc95d125f63ed76520563f84fb90dd9a834066f65f22a56d6a8c |
| c1c | 3d5b80fd14c1353ee49c7c5f566fe20e2aaf6fdac0c98fd0e2e4652f1ab30caf |
| c1d | 89451e55b3ede12aec349fbbd1a659ffa95fdcb6c6225c51ed01b7ecd958c036 |
| c2 | c9c671dcff82d3319abb35c5e83bb0cda603c106abb2c8689d746bb0022eae9b |
| c2b | feebbcb9b7a93830146956696c6f5cf66315060855925d8fcaa8717ba43eb6fd |
| c2c | e392489a7de4adcf321a7006acce4260d0447aa0e8703c2d0f70e3a47207f6c1 |
| c2d | b66473d5740117a143072748b9332daf0afc0c29fc6315833aeaf1b7d9ee1f3d |

最终源码 SHA-256：lexer.rs `86c4021c6b2059b8e85e5c90faf998d7432cea43e6d0154cd09f5989a56ce573`；
grammar.rs `37a6c847b95880296b1e56deadc30dfe81ba706d6a321c59f49e56a7a1fb934b`；
arg_string.rs `17e16318e7569f75b84040962b470aa45e65d602dc2f8fa471b49e5a1605677b`。
