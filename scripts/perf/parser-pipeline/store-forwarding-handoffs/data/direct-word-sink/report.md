# wordsink 实验报告

## 结论

**KEEP / 通过。保留唯一调整后的版本 V2；未修改、未应用补丁到主源码树，未进行 Git 写操作。**

- `load-real/default-bindings308`：**−3.11%**，95% CI **[−3.99%, −2.22%]**。
- `load-real/synthetic10k`：**−3.04%**，95% CI **[−3.89%, −2.19%]**。
- 三个解析组的 CI 上界全部小于 +2%；最接近上限的 long-args 为 **+0.20%**。
- synthetic 解析的 STLI 计数 **−38.03%**；反汇编确认窗口构造后的调用方 24 B 词复制已消失。
- 最终代码门禁通过；最终差分 **8 seeds、475,320 次比对、0 不一致**。

这是指定 pin、平台和测量协议下的实验就绪判断，不代表主树全量验收或提交授权。

## 范围、身份与环境

工作树：`/data/Work/JackDrogon/Code/Soma/_ref/tmp/pin/stream`。
基线 HEAD：`0d0bd4ea2e28cf163b5fbc3be0a9000d4e7e37a3`。
编辑前四个涉及文件均与该 HEAD 的只读 archive 比较一致。

最终补丁：[wordsink.patch](wordsink.patch)，由四个文件相对 HEAD 的 `diff -ruN` 生成，按 `-p1` 应用。
同时保存为 `_ref/tmp/snapshots/wordsink.patch`；`wordsink-files/` 保持为空。
补丁 SHA-256：`64c230cd946f78f4d67d60f7b4f91d46cc0a15200509fb7b5ff30bc315ef7864`。

| 对象 | SHA-256 |
| --- | --- |
| 同路径冻结基线 `../p16-stream/parser-base` | `f19640097e75ad1f1ec6e7189aa08dca7149d08acbb683fa2672a351c270981a` |
| 最终冻结候选 `parser-wordsink` | `e3c02257754f9b3b5dbd8c29bd5f09f3b50498d5d295ac228cc77e049f19f815` |
| 首版冻结候选 `v1/parser-wordsink` | `04fc88a64195155f9c369dd320fddd3821c372d019d39db7dc6559a63ae4b6d2` |

候选通过 `cp --reflink=auto` 冻结并 `chmod a-w`。最终源码和三个二进制的 SHA 检查均通过，见
[source-sha256.txt](source-sha256.txt)、[sha256.txt](sha256.txt)。首版补丁及测量证据保留在 `v1/`。

环境：Linux x86_64，AMD EPYC 7R13，kernel `7.0.0-30-generic`；固定
`nightly-2026-09-24`，rustc `1.100.0-nightly (6eeff9a52 2026-09-23)`，LLVM 23.1.1。
完整输出见 [environment.txt](environment.txt)。未改变 governor、sccache 或全局编译配置。

## 设计与阅读路径

只改以下四个文件，全部已完成，没有半成品文件：

1. `src/command/arg_string.rs`：增加不内联的 `from_window_into(source, length, &mut word)`；原
   `from_window` 委托给它。固定 23 B 可读窗口、长度标签和通用回退规则仍只有一个窗口构造入口。
   by-value 接口保留供已有测试使用，不再用于 lexer 的词输出。
2. `src/command/parser/lexer.rs`：`Word`、`Assignment`、`Format` 无载荷。`next_token` 接收
   `&mut Vec<ParseArgument>`，成功产词后调用 `append_word`，在最终 pending 槽位构造字符串。
   普通词、拼装词、格式和数字 `%` 词全部走该槽位路径；真正的 `%` 关键字不追加词。
3. `src/command/parser/grammar.rs`：`read_token` 将 sibling 字段 `pending_words` 传给 lexer；
   命令名和参数只 `shift`，名字的 `word_start` 为已经追加的尾槽下标；赋值和条件用 `take_word` 弹出尾词。
4. `src/command/parser/tree.rs`：仅更新已有布局测试，断言 `Token` 和 `Option<Token>` 均为 1 B；
   `ParseArgument`、`ArgValue` 仍为 24 B。

V2 的 `append_word` 用标准库 `Vec::push_mut` 直接取得刚追加槽位，不经 `last_mut` 重新查询尾部，且只把这个
小 sink helper 强制内联。已读取固定工具链的 `alloc/src/vec/mod.rs` 确认该方法可用，无需新 feature 或依赖。
`peek` 仍为 `#[inline]`，`fill_lookahead` 和窗口构造仍为 `#[inline(never)]`；没有改语法驱动循环的内联边界。

阅读路径已对齐：词分类 → 追加最终槽位 → 标签 lookahead → grammar 保留或弹出 → 命令结束 drain。
没有新增 unsafe、依赖、公开行为或语法帧字段。

## 不变量检查

“词 lookahead 的载荷属于 pending 尾槽”是阶段性所有权关系：动作弹出该词后，紧接着 `shift` 清空 lookahead，
中间不读取新 token。作为参数的词在 `shift` 后留在当前命令的 suffix 中。

| 路径 | 已检查的保持方式与证据 |
| --- | --- |
| 重复 `peek` | 只在 lookahead 为空时 lex；不会重复追加。新增 `lookahead_tail` 连续 peek 三次检查长度。 |
| 普通命令名 | 名字已追加，因此从 `pending_words.len() - 1` 开始；不再二次 push。 |
| 普通参数、参数位置的 Assignment | 已是命令 suffix 的尾词，只 shift；不施加赋值效果。`word_roles` 保留字节与环境断言。 |
| 前置赋值、`%hidden` | pop 尾词 → shift/栈高检查 → assign；仍在读取下一词前施加效果。已有长度、PARSE_ONLY、隐藏变量和赋值时机测试通过。 |
| `%if` / `%elif` 的 Word、Format | pop 条件 → shift → 格式展开；条件不进入命令 arena。Assignment 仍不被当作合法条件。 |
| 单行与多行分支 | 条件词已弹出；单行分支初次 peek 的命令名可跨帧创建保留在尾部；多行先消费 newline。`branches`、`empty_branch` 和深栈形状测试通过。 |
| `{ }` 边界 | 进入块前的 OpenBrace 无载荷；孩子 drain 自己的 suffix；CloseBrace 被消费后父帧追加 Commands 参数，不覆盖词 lookahead。`mixed`、`ranges`、`sources_equal` 通过。 |
| 命令结束 drain | Word/Assignment 已在词循环中消费；正常 delimiter 无词载荷；命令自己的 suffix 才被 drain。合法 Format 只由条件动作消费；非法 Format 路径终止解析。 |
| `CommandScope::discard` | 仍只回收 pending commands 和已完成 arena，不截断 pending words；因此也不误删尚未消费的尾词。新增测试直接检查 discard 保留尾槽，既有 arena discard 测试检查真实分支回收。 |
| 未消费词和语法错误 | 不重试、不继续 parse；Parser drop 释放残留 suffix。新增 `rejected_tail` 检查 `%hidden word`、`%if A=1`、`A=1 B=2`、`%else #{1}` 的尾词和原诊断。 |
| lexer 拒绝 | 先完成读取、转义和展开，成功后才 append；第一诊断优先规则不变。`word_error`、snapshot 及差分通过。 |
| 栈高耗尽 | push/shift 与赋值先后不变；最终行号和下一未读 token 不变。失败时 pending 的内部内容可不同，但解析已经中止，不返回 AST、不产生后续效果。`limit_token`、`limit_counts_every_step` 及差分深例通过。 |
| NUL、0xff、分块 File 输入 | 仍按源类型区分 EOF marker，按 NUL 截断后分类；sink 取得相同词字节。原 lexer 字节断言改为读 sink，File/Buffer 等价测试还检查非词不追加载荷。 |

已对 parser 范围做有界 Token/调用点检索；没有残余 `Token::Word(...)` / `Assignment(...)` / `Format(...)`
或无 sink 的 `next_token()` 调用。

## 最终机器码证据

原始反汇编：[fill-base.asm](fill-base.asm)、[fill-wordsink.asm](fill-wordsink.asm)、
[from-window-into.asm](from-window-into.asm)、[parse-base.asm](parse-base.asm)、[parse-wordsink.asm](parse-wordsink.asm)。

基线普通词构造点：

```text
464a5a  call from_window             # 返回位置是局部词槽 r13
464a66  vmovups 0x0(r13), xmm0      # 构造后重新宽读 16 B
464a6c  mov 0x10(r13), rax          # 再读 8 B
...     保存到栈，再写 lookahead
464aa6  vmovups xmm0, 0x8(rbx)
```

最终同类词路径：

```text
464567  lea (rax,rdx,8), rcx         # pending Vec 的 24 B 槽地址
46456b  vmovups xmm0, (rax,rdx,8)    # 初始化默认槽
464570  movq 0, 0x10(rax,rdx,8)
464586  call from_window_into       # rcx 就是最终槽
46458b  add r14, 0x28(rbx)          # 继续源消费；没有从最终词槽宽读复制
```

数字 `%` 词路径也直接传 pending 槽，`464ce6` 调用构造后只处理 token 标签，最终 `464cf0` 写
lookahead 的一个字节。`from_window_into` 的固定窗口分支从源读取 16 B 与重叠 8 B，直接写目的槽的
23 B payload 和长度字节；调用方不再搬运完成的 24 B `ArgString`。通用短源/共享字符串的构造和旧目的值释放
仍封闭在该非内联边界内，不能把这一结论扩展为“整个 parser 已无宽复制”。

`nm -C --size-sort` 的字节数见 [nm-base.txt](nm-base.txt)、[nm-wordsink.txt](nm-wordsink.txt)：

| 函数 | 基线 | V1 | V2 |
| --- | ---: | ---: | ---: |
| Buffer `fill_lookahead` | 4,993 | 4,026 | 4,409 |
| File `fill_lookahead` | 3,763 | 2,548 | 2,963 |
| `Context::parse` | 7,655 | 7,728 | 7,728 |
| `from_window` / `from_window_into` 构造主体 | 474 | 533 | 533 |
| 独立 `append_word` | — | 208 | 无符号，已内联 |

驱动仍内联在 `Context::parse`，未出现独立 `Commands::step` / `read_input` 热调用。
两份 parse 反汇编的帧索引均 `shl $0x6`，即 **Frame 仍 64 B**；`Context::parse` 的栈上额外预留空间
由 `0x498` 降为 `0x458`，不是语法帧变宽。Buffer `fill_lookahead` 的对应栈空间由 168 B 降为 152 B。

## 门禁与差分

所有最终命令均在 pin 的正确 cwd 执行。编译/测试 CPU affinity 为 `8-47,56-95`，
环境为 `RUSTC_WRAPPER=`、`CARGO_TARGET_DIR=/data/Work/JackDrogon/Code/Soma/_ref/tmp/target/stream`。
前台命令均有显式不超过 240 s 的超时；bench 构建调用 timeout 为 230 s，并清除了两种 RUSTFLAGS 环境变量。

| 最终检查 | 结果 | 证据 |
| --- | --- | --- |
| 四文件 `just --command rustfmt --edition 2024 --config skip_children=true <files>`，然后 `--check` | 退出 0 | 最终源码已格式化，未运行全仓 formatter |
| `just check-lib` | 退出 0 | [check-lib-v2.txt](check-lib-v2.txt) |
| `just check-parser-bench` | 退出 0 | [check-parser-bench-v2.txt](check-parser-bench-v2.txt) |
| `just test-lib -E "'test(/command::/) \| test(/config::/) \| test(/deep_stack/)'"` | **454/454 PASS**，1953 skipped | [test-lib-v2.txt](test-lib-v2.txt) |
| `just lint-files` 四个改动文件 | clean，退出 0 | [lint-files-v2.txt](lint-files-v2.txt) |
| 改动文件 LSP error diagnostics | 无错误 | 初始四文件及最终 lexer 状态实际检查 |
| `env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS ... just bench-parser --no-run` | 退出 0，最终增量构建 2m20s | [bench-build-v2.txt](bench-build-v2.txt) |
| 最终 patch dry-run、snapshot patch cmp、源码/二进制 SHA 校验 | 全部通过 | 最终 diff 已实际应用同一 patch；交付前再次检查 |

新增 3 项测试：`replace`、`lookahead_tail`、`rejected_tail`；扩展窗口等价测试，适配现有 lexer 与布局断言。
首次测试 453/454，仅旧 `Token=32 B` 断言失败；更新为 1 B 后通过。首次 lint 的 8 条诊断是四处新借用值的
`LogBytes(&value)` 多余引用，在 lib/bench 各报一次；改成直接借用后复验 clean。没有范围外失败或未完成修正。

差分按指定 runner 先 BUILD_ONLY，再一次调用 seeds 1–8；V1 和 V2 都完整执行且均零不一致。
最终证据：[diff-build-v2.txt](diff-build-v2.txt)、[diff-seeds-v2.txt](diff-seeds-v2.txt)、`diff-v2/seed-*/summary.txt`。

```text
每 seed：cases=25000 deep=40 compared=59415 mismatches=0
TOTAL seeds=8 compared=475320 mismatches=0
```

runner 对照冻结 OLD 表驱动 fixture，覆盖接受/拒绝、结构与词字节、打印、诊断位置及环境/条件等效果。
最终 `pipe-diff-wordsink` pin/target 已按指定 recipes 清理；`stream` pin 与 target 均保留。
本实验没有跑主树 `just verify --full`、完整 e2e/PTY 或全部 1953 项被过滤测试；没有把定向 parser 验证扩大表述为这些检查通过。

## 测量协议与结果

Criterion 0.8.2，bench profile `opt-level=3 lto=thin codegen-units=1`；同一 pin 路径构建的冻结基线。
CPU 7、SMT sibling 55；每组 12 轮，奇数 A→B、偶数 B→A。
每轮通过 `timeout 30 bash blocks.sh crit ...` 执行，参数固定为：

```text
--sample-size 10 --warm-up-time 0.5 --measurement-time 1
```

分析入口均为 `python3 script/blocks.py <dir> --max-sibling 50`，即 sibling 忙碌上限 50‰。
以下 change 是每轮 candidate/base log ratio 的均值再转为百分比；95% CI 来自轮间 Student-t，不是单进程内样本。
两个版本的主测量和解析测量均 **12/12 轮接受、0 排除**，原始 estimates/sample JSON、运行日志和 sibling ticks 均保留。

### 最终 V2：主判据

| `load-real` 负载 | n | change | 95% CI |
| --- | ---: | ---: | --- |
| default-bindings308 | 12 | **−3.11%** | **[−3.99%, −2.22%]** |
| synthetic10k | 12 | **−3.04%** | **[−3.89%, −2.19%]** |

证据：[crit-summary.txt](crit-summary.txt)、`crit/block-*`。两组均值为负，且两组 CI 都完全小于 0。

### 最终 V2：解析不退化门

| `lex-grammar-ast/.../descent` | n | change | 95% CI | 上界 ≤ +2% |
| --- | ---: | ---: | --- | --- |
| default-bindings308 | 12 | **−7.95%** | [−8.55%, −7.34%] | 是 |
| synthetic10k | 12 | **−6.55%** | [−6.88%, −6.21%] | 是 |
| long-args9996 | 12 | **−0.26%** | [−0.71%, +0.20%] | 是 |

证据：[crit-parse-summary.txt](crit-parse-summary.txt)、`crit-parse/block-*`。
long-args 是统计上持平，不能声称该负载已显著加速。

### 最终 V2：机制计数

各一个 2 s ABBA block，CPU 7；synthetic parse 用 `Context::parse` uprobe，load 用指定
`<parser::command::cmd::CmdList>::parse_config` uprobe；每项计数先减 `^nomatch$`，再除调用次数。
原始 CSV 和每侧结果见 `stat-{parse,load,long}/block-1/stat/` 与对应 `summary.txt`。
所有 block 均未因 multiplex 或 sibling 被排除；**只有一个 block，没有统计 CI**。
这是整个 profile 进程按迭代归一的机制证据，包括计时外 setup/drop，不与 Criterion 的 timer 区域完全相同。

| 事件 | synthetic parse | synthetic load | long-args parse（解释调整的补充） |
| --- | ---: | ---: | ---: |
| instructions:u | −4.90% | −2.57% | −3.61% |
| cycles:u | −6.64% | −4.12% | −2.98% |
| ls_bad_status2.stli_other:u | **−38.03%** | **−14.50%** | **−53.06%** |
| branch-misses:u | −6.52% | −3.89% | −0.12% |
| de_dis_uop_queue_empty_di0:u | −3.61% | −8.94% | +22.54% |

synthetic parse 的 STLI：基线两侧约 1.135M/1.129M，候选约 0.692M/0.711M 每迭代。
这不是把历史 p9 的 1.07M 直接复用为本次基线；本次均来自固定同路径 HEAD 二进制的实际计数。
long-args 的前端事件 A1/A2 漂移为 23.69%，不能把该单 block 的前端增量视为稳定效应；保留决定仍用上述 12 轮时间 CI。

## 首版失败与唯一调整

V1 数据完整保留，没有用 V2 覆盖失败记录：

| 负载 | V1 change | V1 95% CI |
| --- | ---: | --- |
| load default-bindings308 | −1.27% | [−1.61%, −0.92%] |
| load synthetic10k | −2.36% | [−2.59%, −2.12%] |
| parse default-bindings308 | −2.54% | [−3.07%, −2.01%] |
| parse synthetic10k | −4.75% | [−5.81%, −3.67%] |
| parse long-args9996 | **+8.82%** | **[+8.48%, +9.16%]** |

V1 虽然主组更快，但 long-args 上界超过 +2%，因此不能保留。其 long-args ABBA：instructions **+7.56%**、
cycles +4.63%、STLI **−55.06%**。即目标宽搬运确实减少，却被新 sink 的开销抵消。

按要求在 **CPU 24** 做两边 `perf record -e cycles:u -F 4000`，profile-time 3 s，并对 `append_word`
做 `perf annotate --stdio`。证据：[profile-v1/wordsink-long-report.txt](profile-v1/wordsink-long-report.txt)、
[profile-v1/base-long-report.txt](profile-v1/base-long-report.txt)、
[profile-v1/append-word-annotate.txt](profile-v1/append-word-annotate.txt)，原始 `.data` 保留，lost samples=0。

- V1 新独立 `append_word` 占整个 long-args cycles 样本 **19.92%**。
- 它保存 5 个 callee-saved 寄存器，并有独立 24 B 栈空间。
- `last_mut` 后槽位标签回读/判定点 `64f45a`–`64f462` 是明显热点：仅紧随读的 `cmp` 占函数内样本 **52.74%**。
  cycles 采样存在 skid，不能把这一个百分比等同于精确 STLI 归因；结合指令和反汇编，它足以定位新 sink 回读路径。

唯一调整只针对该 helper：强制内联槽位准备，`push + last_mut` 改为标准库 `push_mut`，不移动窗口构造的
非内联边界，不改 grammar driver。最终机器码中独立 helper 消失，已初始化槽位的长度/类型回查分支也消失。
long-args 的 instructions 从 V1 +7.56% 改为 V2 −3.61%，12 轮时间结果回到持平，真实配置的收益扩大。
没有尝试第二个调整版本。

## 原因、边界与交付

收益符合动机：普通词不再经历 `ArgString → Result<Token> → Option<Token> → mem::take → pending push`
的完成值宽读/宽写链；原地词构造和移除第二次 push 同时减少 STLI 与单位 token 指令成本。
但并非完全消除 parser STLI：错误 Result、动作 pop、pending→arena drain、构造回退与其他内部搬运仍存在，
本实验没有将它们归为已经优化，也没有扩大改动范围。

**预登记保留规则全部满足**：两组 load 均值负且至少一个 CI 完全负（实际两个都负）；三个解析组 CI 上界都 ≤ +2%。
因此保留 V2；没有环境阻塞、需要另行决定的设计事项或代码残余半成品。

交付：`report.md`、`wordsink.patch`、不可写 `parser-wordsink`、两版本的原始测量与差分证据。
保留 `stream` pin/target；清理了仅本次差分使用的 `pipe-diff-wordsink` pin/target 和指定脚本 `__pycache__`。
没有改主树的源码、配置、justfile、依赖或主题进度入口，也没有提交。

技术上可将该实验补丁交给 git-ops/调用方进入后续集成；主树集成与全量验收仍需调用方授权和执行。
