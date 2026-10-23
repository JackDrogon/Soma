# Grammar / lexer 三候选实验（2026-10-06）

## 结论与交付状态

**G3、W1、L1 均未通过 keep rule，所有生产改动已撤回。** 每步只试了首版和一个调整版，没有将未通过的候选叠到下一步。
最终 pin 保持 p9 的生产实现，只保留 4 项新增语义测试；最终 frozen binary 与同路径 baseline 的 SHA-256 **完全相同**。
因此本轮不交付性能提升，也不把局部指标下降解释为整体加速。

- 最终门禁：定向 **1478/1478**，全 target / all-feature **2460/2460**，doctest 0 项；类型、Clippy、格式检查通过。
- 最终差分：[gram.patch](gram.patch)，仅有 `grammar.rs` / `lexer.rs` 的 `#[cfg(test)]` 新测试，没有候选残留。
- 保留 pin：`/data/Work/JackDrogon/Code/Soma/_ref/tmp/pin/gram`；没有修改主工作区产品源码或 `lines9` twin。
- 技术上可将**测试补丁**交主线程合并后复验，再交 git-ops；本报告不是提交授权。
- 一项测量限制：W1 调整版的 multiline ABBA 七轮均 INVALID，未取得严格有效轮；它的 synthetic/default、blocks、long 等有效轮已足以否决该版，没有用无效数据替它过门。

### 有效 ABBA 的 cycles 均值变化

变化为 `(B1+B2)/(A1+A2)-1`，不是 Criterion 计时变化。所有基线均为本目录 `parser-base`。

| 版本 | synthetic parse | default parse | long parse | blocks parse | multiline parse | synthetic load | 决策 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| G3 | +17.091% | +20.724% | −8.580% | +55.736% | +1.125% | +9.420% | 撤回 |
| G3 调整 | +11.998% | +14.545% | −1.277% | +37.634% | −0.034% | +7.507% | 撤回 |
| W1 | +0.632% | +0.466% | −13.058% | +4.585% | −0.444% | +0.114% | 撤回 |
| W1 调整 | +3.965% | +4.350% | +5.136% | +12.170% | **INVALID** | −0.547% | 撤回 |
| L1 | +0.874% | +0.814% | +26.337% | +5.762% | −0.519% | +2.056% | 撤回 |
| L1 调整 | −0.445% | −1.294% | +11.170% | +3.762% | +0.260% | +1.766% | 撤回 |

G3/W1 两版和 L1 首版在两个核心 parse 负载上都不满足“两个 B 均快于两个 A”。L1 调整版仅 default 满足；
synthetic 的 B1=17,275,050，比 A1=17,001,415 慢。它还违反 load 不慢及无 >2% 回归的条件。

## 隔离、构建身份与执行顺序

从主仓库执行了指定入口：

```sh
timeout 120 just pin-tree gram pipeline-p9
taskset -c 8-47,56-95 timeout 120 just agent-target gram
```

所有编译、类型检查、Clippy、测试、rustfmt 都在 `_ref/tmp/pin/gram`，使用：

```sh
RUSTC_WRAPPER= CARGO_TARGET_DIR=/data/Work/JackDrogon/Code/Soma/_ref/tmp/target/gram \
  taskset -c 8-47,56-95 timeout --signal=TERM --kill-after=2s 235s just <recipe>
```

工具链由 pin 的 `rust-toolchain.toml` 固定为 `nightly-2026-09-24`。平台为用户指定的 Linux x86_64 / EPYC 7R13。
bench 每次另加 `env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS`；没有移除全局 Cargo 的 FP/lld/native 层，没有增加新的 target-cpu 参数。
可执行路径均为 `.../_ref/tmp/target/gram/release/build/soma/7aa08e582444b18d/out/parser-7aa08e582444b18d`。

**首先**编译未改动的 pin，按指定 `2>&1 | tail -1 > .../_ref/tmp/gram-build.log` 取 executable 路径，冻结为 `parser-base`；
没有拿主树 p9 二进制作 baseline。然后先加测试、在原实现上跑绿，再依次实现、冻结和判断 G3 → W1 → L1。
对受干扰的轮次补采时始终使用对应的 frozen binary；没有混合源码状态，也没有两个计时作业并行。
所有 frozen binary 都执行了 `chmod a-w`；构建日志为 `build-*.log`，baseline executable 行曾保存在指定临时日志。

这里的“增量对比”与“相对初始 baseline 对比”使用**同一组 ABBA**：没有任何前一步获准保留，故每步的 previous kept state 都是同路径 p9。
另跑一遍同一对二进制不会提供不同的增量契约。调整版也相对 p9，而不是相对已否决的首版。

## 设计、语义不变量及测试

### G3：仅在语句挂起时入 Commands 帧

首版在 `Statements::step` 中直接构造局部 `Commands` 并调用其 `step`，普通 `;` 列表在本次调用完成；遇到块或 inline `%if` 时，
以 `Step::Suspend(Commands, Frame)` 同时交给 driver，两帧按父→子顺序入栈。inline opening 也走此规则，multiline condition 保持旧路径。
`finish_statement` 是唯一 statement-end 动作，统一处理未取分支 discard、`end_statement` 和 block `leave`，用于本地完成与旧路径恢复。
没有递归进入子块，也没有改 tmux 的 `stack_height` 推入/规约规则。

首版 STLI 大增后，唯一调整改为显式续挂输出参数 `&mut Option<Commands>`：`Step` 恢复旧变体，driver 在收到 Enter 时先入悬挂 Commands，
再入 child。这减少了首版的返回值搬运，但没有消除新产生的出线 `Commands::step` / `finish_statement` 调用边界。
两版均过了语义测试，均被性能门否决；最终这些接口、变体和 helper 全部删除。

### W1：无块命令直接写 arena

首版在 `Commands` 中以 `word_start` + `words_pending` 区分 arena 尾与 pending 尾。命令名及后续词直接写 `tree.arguments`；
首次 `{` 时把已写的 arena 尾 drain 到 pending，并记录 pending 起点；父命令余词及后续块边仍在 pending，命令完成后一次恢复旧的子先父后顺序。
无块命令完成时直接使用其 arena range，不再做 pending→arena drain。

没有改 `CommandScope` checkpoint 的含义。停放仅搬本命令的尾部，已完成兄弟及父级 pending 尾不受影响；
空 assignment 清除 `;` 列表、未取分支回收已完成子树的规则仍由旧 `add_command` / `discard` 执行。
唯一调整将首次停放抽成 `#[cold] #[inline(never)] park_words`，检验减少热函数膨胀能否抵消新增迁移成本。
该版仍失败，所有 flag、helper、额外 import 和直接入 arena 路径已撤回。

### L1：去掉两次独立字节扫描

本地有界复用检索检查了现有 `ByteBlock` masks、标准库 SIMD 和已有依赖 bstr 1.13.1。
bstr 的 `find_byte` / `find_byteset` 委托 memchr / memchr2；本机 memchr 实现经全局 AtomicPtr 缓存运行时 CPU 分派，
故没有引入它的新调用路径。采用现成 `std::simd`，没有新依赖、unsafe 或运行时 CPU 分派。

首版：已缓存的短 plain word 仍使用 block masks；跨块 plain word 和 scratch 词使用单个 `word_marks`，每 16 B 同时比较 NUL 与 `=`，
尾部单遍记录 first equals，遇 NUL 即停。scratch 词直接产出 Token，不再先做 `truncated_at_nul` 再让 `Token::word` 从头找 `=`。
name 校验始终限于 `equals < cut` 的前缀。

唯一调整：找到首个 NUL/`=` 边界即停；NUL 先到时不再找 equals，equals 先到时只对其 suffix 找 NUL。
同时对小型 Token 构造添加 `#[inline]` 提示，避免 plain 路径无意新增的独立返回边界。实测它降低了首版的额外指令，但仍违反多个门限。
最终恢复原 `Token::word`、`read_word` 返回类型、plain find 闭包、`is_assignment` 及旧测试断言；没有残余 SIMD helper/import。

### 测试闭环

4 项新测试均是文件尾原有 `mod tests` 内的短名测试，使用 Given/When/Then doc comment：

| 测试 / 原有闭环 | 钉住的不变量 |
| --- | --- |
| 新 `grammar::mixed` | plain / `;` / blocks / nested blocks 混合；块位于参数起/中/尾；child arena 先于 parent；精确 root、command word ranges、block edges 和词序；empty、hidden、assignment 不添节点；pending 尾清空 |
| 新 `grammar::branches` | inline / multiline 的 if、elif、else 三种选择；taken 与 not-taken 的嵌套块；精确保留的 arena ranges；未取 hidden/assignment 不产生环境副作用 |
| 新 `grammar::delimiters` | plain 与 suspended statement 后的错误；continuation 行位移；错误文本、line 与 offending lookahead；命令名位置的裸 `{` 仍拒绝 |
| 新 `lexer::assembled` | 引号、octal/Unicode escapes、变量展开产生的 NUL/equals；非法名字；0/62/63/64/65/127 偏移；Buffer 与 File 1/3/7/64/128 容量；delimiter 后的 tail 不丢 |
| `grammar::word_roles`、`word_error`、`markers` | leading assignment 生效时机、NUL cut、lexer 首错优先、Buffer EOF marker 非粘性 |
| `grammar::limit_token`、`rules::stack_limit_per_shape`、`limit_counts_every_step` | `PARSER_STACK_LIMIT` 达到时的错误、行与未读取下一个 token；空规则及 assignment 的栈步与效果时机 |
| `grammar::sources_equal` | 原 62 corpus × 5 File capacities，逐项对 tree、ranges、words、diagnostics、line、stack height；未改数据/覆盖 |
| `lexer::byte_tokens`、`word_roles`、`nul_equals`、`word_edges`、`file_input::sources_equal` | 原 78 × 5 来源对比，NUL/equals 跨 64 B 边界、短/长词、quotes、EOF/refill 边界；覆盖未缩水 |
| tree / `deep_stack` / 四个 golden tests | 2499 层块及 9996 层条件保持迭代；alias、group、build/drop、安全清理与录制输出不变 |

实现前首轮 `tests-original.log`：新测试全绿，但 6 个既有 built-list deep-stack 子进程因 pin 的 `_ref/tmp` 尚未创建而报 ENOENT。
直接读取 shared deep-process helper 确认该路径是 child cwd；同轮 parser tests 创建目录后，**不改源码**重跑 `tests-original-2.log`，83/83。
这不是新实现失败，不隐去首轮日志。G3、G3-adjust、W1、W1-adjust、L1 及第一次 L1-adjust 的 targeted parser/deep suite 均 83/83。
L1-adjust 冻结前又加了 inline 提示，其语义相同；该最后性能版实际执行了所有 benchmark preflight，但没有为该提示单独再跑 lib suite。
最终撤回后的完整源码状态另跑了全部最终门禁。

四个现有黄金常量没有修改，`final-test.log` 都 PASS：

- parser：`8_597_205_528_742_223_290`；
- command：`7_502_695_116_266_572_114`；
- argument：`15_248_573_545_854_796_605`；
- printer：`3_293_910_840_007_864_197`。

## 测量方法、完整表与无效轮

**附录 A：[abba-tables.txt](abba-tables.txt) 是本报告的完整数值附录**：每一轮 ABBA 的五事件 A1/B1/B2/A2 绝对值、均值变化、
CPU55 每次 workload 与启动 preflight 的 busy、A 漂移、multiplex 标记均在其中；也含每次 Criterion 的 A/B point estimates。
这里不删除失败/无效表，正文仅把用于判定的有效轮单独列出。原始 `<轮次>/{basea,ga,gb,baseb}.{base,run}.csv`、
`<轮次>.log` 和 `<轮次>.cpu55` 均原样保留。生成入口是本目录 `analyze.py`，可独立重算，而非手填或筛选单个 B。

计时 CPU7，SMT sibling CPU55；所有 timing scripts 使用共享 `_ref/tmp/bench-cpu7.lock` 的非阻塞锁。
每次开始前执行 `timeout 65 flock -w 60 .../bench-cpu7.lock true`；释放等待锁与 collector 获锁之间仍有竞争，7 次 collector 拒绝开始，保留为 INCOMPLETE。
`measure.sh` 仅包装既有 collector；`tick-env.sh` 用 shell DEBUG hook 在每次 perf stat / Criterion workload 前后读取 `/proc/stat`，
没有修改共享 scripts、benchmark 或 workload。compile/test affinity 避开 CPU7 与 CPU55。

硬件事件精确为：

```text
cycles:u,instructions:u,ls_bad_status2.stli_other:u,branch-misses:u,de_dis_uop_queue_empty_di0:u
```

每轮为 `perf-stat.sh <new-dir> 4 <filter> basea=<base> ga=<candidate> gb=<candidate> baseb=<base>`，默认 probe `Context::parse`。
所有六个指定 filter 均运行：synthetic10k、default-bindings308、long-args9996、blocks2499、multiline-if4998 的 descent，以及 load-real/synthetic10k。
profile routine 的整迭代包含计时窗口外的 setup/drop；`^nomatch$` 扣启动预检，uprobes 用于每迭代归一。因此不能把 ABBA cycles 和 Criterion 的纯 parse 时间混作同一量。

有效门比仅看整个 ABBA 平均更严格：**每个 timed workload、短 `^nomatch$` preflight 及整个作业的 CPU55 busy 均 ≤50‰**，
两个 A cycles 的 `max/min-1` ≤2%，无 multiplex。短 preflight 只有几十 ticks，少量 busy ticks 也会让该轮 INVALID；
没有为了减少无效轮而临时放宽规则。计数表无任何 multiplex 警告。

### 用于判定的四列 cycles（全部有效轮）

列序为 A1/B1/B2/A2。filter 缩写与前表一致；目录名给出对应全部原始五事件数据。

| 版本 / filter | 目录 | A1 | B1 | B2 | A2 |
| --- | --- | ---: | ---: | ---: | ---: |
| G3 synthetic | g3-abba-synthetic | 17106977 | 19877697 | 20054002 | 16996290 |
| G3 default | g3-abba8-default | 564592 | 690932 | 682866 | 573371 |
| G3 long | g3-abba8-long | 672526 | 614155 | 614286 | 671212 |
| G3 blocks | g3-abba6-blocks | 928751 | 1442932 | 1443360 | 924578 |
| G3 multi | g3-abba5-multi | 5969982 | 6073464 | 6034061 | 6002862 |
| G3 load | g3-abba6-load | 34340528 | 37732063 | 36860664 | 33830347 |
| G3-adjust synthetic | g3-adjust-abba4-synthetic | 17109959 | 19231774 | 19212623 | 17216036 |
| G3-adjust default | g3-adjust-abba2-default | 564179 | 644821 | 646737 | 563379 |
| G3-adjust long | g3-adjust-abba3-long | 672091 | 661702 | 664934 | 671713 |
| G3-adjust blocks | g3-adjust-abba6-blocks | 923042 | 1275121 | 1257606 | 917148 |
| G3-adjust multi | g3-adjust-abba3-multi | 5992249 | 5995204 | 5977129 | 5984159 |
| G3-adjust load | g3-adjust-abba4-load | 34145044 | 36464506 | 37060692 | 34245772 |
| W1 synthetic | w1-abba2-synthetic | 16909328 | 17015106 | 16958254 | 16850792 |
| W1 default | w1-abba2-default | 571005 | 568268 | 573673 | 565639 |
| W1 long | w1-abba2-long | 677146 | 590433 | 588606 | 678972 |
| W1 blocks | w1-abba2-blocks | 927501 | 976934 | 973677 | 937594 |
| W1 multi | w1-abba-multi | 5959709 | 5997937 | 5976176 | 6067776 |
| W1 load | w1-abba3-load | 33574690 | 33650387 | 33580327 | 33579276 |
| W1-adjust synthetic | w1-adjust-abba-synthetic | 16907569 | 17626400 | 17726755 | 17097320 |
| W1-adjust default | w1-adjust-abba-default | 566343 | 589637 | 591169 | 565240 |
| W1-adjust long | w1-adjust-abba3-long | 667163 | 707101 | 707152 | 678003 |
| W1-adjust blocks | w1-adjust-abba2-blocks | 915692 | 1033471 | 1024210 | 918743 |
| W1-adjust load | w1-adjust-abba4-load | 33737252 | 33741513 | 33610817 | 33985696 |
| L1 synthetic | l1-abba2-synthetic | 16950100 | 17029295 | 17096535 | 16880102 |
| L1 default | l1-abba-default | 564896 | 570115 | 571428 | 567433 |
| L1 long | l1-abba-long | 673853 | 744309 | 954548 | 670848 |
| L1 blocks | l1-abba-blocks | 921762 | 977005 | 974228 | 923167 |
| L1 multi | l1-abba-multi | 5928787 | 5924434 | 5947008 | 6004575 |
| L1 load | l1-abba2-load | 33352454 | 34062514 | 34113084 | 33449962 |
| L1-adjust synthetic | l1-adjust-abba-synthetic | 17001415 | 17275050 | 16877903 | 17304371 |
| L1-adjust default | l1-adjust-abba-default | 567875 | 562157 | 557304 | 566260 |
| L1-adjust long | l1-adjust-abba-long | 669877 | 744559 | 743368 | 668551 |
| L1-adjust blocks | l1-adjust-abba-blocks | 913442 | 951609 | 948678 | 917953 |
| L1-adjust multi | l1-adjust-abba-multi | 5924522 | 5932947 | 5930798 | 5908499 |
| L1-adjust load | l1-adjust-abba-load | 33518604 | 34078621 | 34108269 | 33484795 |

### INVALID / 未开始记录索引

共 75 次 ABBA collector 调用：68 次有完整四列计数（35 VALID、33 INVALID），另 7 次锁竞争未开始。
以下不是代码版本变更，均在新目录补采；无效四列五事件原值全部见附录 A，不参与 keep 判定。

| INVALID 目录 | A 漂移 % | CPU55 最大 ‰ |
| --- | ---: | ---: |
| g3-abba2-default | 11.281 | 785.71 |
| g3-abba3-long | 3.783 | 143.92 |
| g3-abba4-blocks | 2.515 | 142.86 |
| g3-abba5-load | 12.422 | 934.78 |
| g3-abba6-default | 3.458 | 953.49 |
| g3-abba6-long | 0.256 | 58.82 |
| g3-abba7-default | 0.450 | 501.13 |
| g3-adjust-abba-synthetic | 0.644 | 90.91 |
| g3-adjust-abba3-blocks | 0.663 | 55.56 |
| g3-adjust-abba3-load | 2.289 | 28.64 |
| g3-adjust-abba4-blocks | 0.524 | 117.65 |
| g3-adjust-abba5-blocks | 1.969 | 428.57 |
| l1-abba-load | 2.074 | 28.57 |
| l1-abba-synthetic | 0.056 | 54.05 |
| w1-abba-blocks | 1.357 | 57.14 |
| w1-abba-default | 5.122 | 97.39 |
| w1-abba-load | 1.219 | 51.57 |
| w1-abba-long | 5.001 | 216.22 |
| w1-abba-synthetic | 0.214 | 194.44 |
| w1-abba2-load | 3.105 | 85.71 |
| w1-adjust-abba-blocks | 9.161 | 17.54 |
| w1-adjust-abba-load | 0.833 | 62.50 |
| w1-adjust-abba-long | 1.234 | 117.65 |
| w1-adjust-abba-multi | 4.944 | 116.59 |
| w1-adjust-abba2-load | 1.624 | 117.65 |
| w1-adjust-abba2-long | 0.705 | 540.54 |
| w1-adjust-abba2-multi | 3.894 | 567.57 |
| w1-adjust-abba3-load | 0.145 | 88.24 |
| w1-adjust-abba3-multi | 0.105 | 57.14 |
| w1-adjust-abba4-multi | 0.352 | 117.65 |
| w1-adjust-abba5-multi | 0.232 | 76.92 |
| w1-adjust-abba6-multi | 6.294 | 264.71 |
| w1-adjust-abba7-multi | 0.225 | 526.32 |

7 次未开始：`g3-abba-default`、`g3-abba2-long`、`g3-abba3-blocks`、`g3-abba4-multi`、`g3-abba7-long`、
`g3-adjust-abba-default`、`g3-adjust-abba2-long`。原始 `.log` 保留，不将缺数据当作慢样本。

## 机制：计数、汇编及 annotate

### 核心负载五计数变化

同上有效轮的均值变化；STLI 不等于 cycles，队列空不等于 op-cache miss。

| 版本 / filter | cycles | instructions | STLI | branch-misses | op-queue-empty |
| --- | ---: | ---: | ---: | ---: | ---: |
| G3 synthetic | +17.091% | +3.394% | +72.342% | −2.554% | +7.459% |
| G3 default | +20.724% | +3.694% | +72.455% | −10.127% | +31.660% |
| G3-adjust synthetic | +11.998% | +3.005% | +44.516% | −6.570% | +1.100% |
| G3-adjust default | +14.545% | +3.344% | +45.787% | −4.521% | +7.029% |
| W1 synthetic | +0.632% | +0.699% | −2.200% | +4.265% | +11.657% |
| W1 default | +0.466% | +0.817% | −5.377% | −2.006% | +13.247% |
| W1-adjust synthetic | +3.965% | +0.973% | −3.847% | +3.606% | +8.792% |
| W1-adjust default | +4.350% | +1.139% | +2.638% | −0.516% | +2.769% |
| L1 synthetic | +0.874% | +1.757% | −2.139% | −9.570% | −0.503% |
| L1 default | +0.814% | +1.735% | +1.451% | −16.645% | −4.392% |
| L1-adjust synthetic | −0.445% | +0.548% | −4.902% | −1.298% | −5.083% |
| L1-adjust default | −1.294% | +0.547% | −8.439% | −17.235% | −8.397% |

**G3 成本转移**：原来的 Commands/Statements 主流程内联于 `Context::parse`。两版新结构都让 `Commands::step` 成为独立的大函数，
且 `finish_statement` 出线。`commands-g3*.asm` 显示每次进入 Commands 又付 5 个 callee-saved push 和 `sub $0xd8,%rsp`，
并有语义值暂存、宽读、写回。减少 frame driver 往返没有减少总工作：指令与 STLI 都增大；调整后 STLI 增幅变小，却仍为 +44.5%。
所以不是单纯用队列空/布局解释 +12~20% 回归，也不是“栈帧少了就快”。反向调整已测，不再追加第三种结构。

**W1 成本转移**：无块长参数确实少搬一次，首版 long instructions −1.866%、cycles −13.058%；
但含块命令多了一次 arena→pending 停放，在 blocks 上 instructions +7.649%、cycles +4.585%。
真实 synthetic 指令净增 +0.699%，队列空 +11.657%，STLI 小降不足抵消新增工作及热布局代价。
冷分离的 `park_words` 是 166 B 的独立函数，hot parse 小了 105 B，但 synthetic cycles 更慢 +3.965%，blocks 指令进一步增至 +8.729%。
这说明调整没有把额外迁移变成免费的 cold 工作。没有采 op-cache miss，不声称它变差了多少。

**L1 成本转移**：首版合并了查找，但短尾每字节还要保持 first-equals 状态。
`marks-l1.asm` 的 `0x64f0a0..0x64f0c1` 含两次比较和两个 cmov；IBS annotate 中该小循环的指令各占函数样本约 6.8~8.3%。
调整版在 `0x64f040..0x64f056` 只找首边界，把额外 equals 状态去掉；赋值值部的 NUL 查找保留在 suffix。
`word_marks` Self 从首版 3.56% 降至调整版 2.59%，与核心负载额外指令从 +1.757% 降到 +0.548% 相符；这些百分比不是每迭代 cycles。
然而新返回/分类组织仍改变 token 热路径，long instructions +11.550%、STLI +29.738%，blocks instructions +3.723%；
收益不普遍，不能凭 default −1.294% 保留。inline 提示后 fill 内无 `Token::word` 独立调用，helper 仍有别的出线实例，
不能把符号还在误判为提示完全无效。fill 变小并没有保证全负载更快。

### IBS / annotate 证据边界

使用 `annotate.sh` 在同一 timing lock 下对 7 个 frozen binary 单独执行 IBS op 诊断：
`perf record --no-buildid-cache -e ibs_op/cnt_ctl=1,swfilt=1/u -c 500000`，CPU7，synthetic `--profile-time 4`，每个 child timeout 20s。
保留 `diag-*.data`、`.report`、`.parse.annotate`、`.cpu55`，另有 G3 的 `.commands.annotate` 和 L1 的 `.marks.annotate`。
7 份 report 均 `Total Lost Samples: 0`。

| 诊断 | 总样本（report 口径） | CPU55 busy | 主要 Self |
| --- | ---: | ---: | --- |
| base | 80K | 6.2‰ | Context::parse 23.25% |
| g3 | 68K | 8.3‰ | Commands::step 15.15%；Context::parse 8.68% |
| g3-adjust | 71K | 17.0‰ | Commands::step 15.08%；Context::parse 8.56% |
| w1 | 78K | **98.1‰ INVALID** | 不用其样本作定量机制证据；保留静态 asm 与有效 ABBA |
| w1-adjust | 73K | 0‰ | Context::parse 24.36% |
| l1 | 80K | 4.2‰ | Context::parse 23.07%；word_marks 3.56% |
| l1-adjust | 80K | 2.1‰ | Context::parse 23.56%；word_marks 2.59% |

这次不是 gated 的 source-line profile：包含启动、preflight、setup/drop，没有 Context::parse probe 扣基数，
没有 per-iteration ops 归一、line-tables-only 重建或调用栈。只用来确认具体指令站点与函数边界，**没有**用它替代 ABBA 或宣称 ops/iteration 收益。
未按 PID 附着；collector 直接启动自己的 bounded child，未额外保存 PID/starttime/NSpid gate ACK。用户给的 p9 50.94M op/iteration 是参考，不与此诊断总样本混算。

## Criterion（完整负载组）

仍用现有 `compare.sh`，按 baseline→candidate 交错；parse 与 load 分成两个调用，各 `timeout 235`。
原 benchmark 配置 30 samples、1s warmup、2s measurement 未改。参数为用户指定的七 parse group regex 和 `^load-real/`。
全部 A/B point estimates、原 stdout、estimates/sample JSON、preflight 在每个 `*-criterion*` 目录和附录 A。

下表为有效轮变化。G3 load 用 `criterion2`，W1 load 用 `criterion3`，W1-adjust load 用 `criterion2`；其它用首次目录。

| 负载 | G3 | G3-adjust | W1 | W1-adjust | L1 | L1-adjust |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| default parse | +20.091% | +14.554% | −1.161% | −0.320% | +2.361% | −1.025% |
| synthetic parse | +17.867% | +11.730% | −0.427% | −1.095% | +0.916% | −1.768% |
| long parse | −14.290% | −3.840% | −15.481% | −17.908% | +4.402% | +5.452% |
| example parse | +1.688% | +2.103% | −5.565% | −5.530% | +5.139% | +4.698% |
| blocks parse | +58.011% | +34.684% | +4.545% | +7.590% | +7.837% | +3.788% |
| inline-if parse | +8.369% | +6.730% | +4.233% | +7.932% | +0.097% | −1.744% |
| multiline-if parse | +2.840% | +0.907% | +5.064% | −3.733% | +0.011% | −0.910% |
| default load | +10.178% | +8.103% | +3.454% | +1.096% | +0.885% | +0.790% |
| synthetic load | +9.493% | +8.487% | +0.200% | +0.946% | +0.030% | +2.369% |

无效 Criterion 原样保留，不参与上表：

- `g3-criterion-loads`：baseline CPU55 111.0‰，candidate 2.6‰；原 default/synthetic 变化 +0.557%/+11.130%。
- `w1-criterion-loads`：baseline 71.6‰，candidate 24.7‰；原 −2.022%/−2.236%。
- `w1-criterion2-loads`：baseline 51.4‰，candidate 1.4‰；原 −2.127%/−1.941%。
- `w1-adjust-criterion-loads`：baseline 317.6‰，candidate 8.3‰；原 −5.002%/−1.091%。

W1-adjust 的 long ABBA +5.136% 与 Criterion −17.908% 的方向不同，保留两者，不任意选“看起来合理”的一侧。
两种观测窗口不同且二进制布局敏感；没有实测频率或独立 cache 状态证据，不把差异断言为频率问题。
该版已在核心 ABBA 与 blocks Criterion 失败，窗口分歧不会改变撤回决定。

## 尺寸、布局与冻结 SHA-256

`size-*.txt` 来自 `size -A`，`symbols-*.txt` 来自完整 `nm -n -S -C`。地址是 ELF 地址；大小是字节。
Statements::step 在所有版本均没有独立符号；Commands::step 仅 G3 两版出线。

| 版本 | .text B | 对 base 增量 | Context::parse 地址 / B | Buffer fill 地址 / B | Buffer Commands::step |
| --- | ---: | ---: | --- | --- | --- |
| base / final | 5831360 | 0 | 0x515290 / 7655 | 0x4634d0 / 4993 | 内联 |
| g3 | 5834544 | +3184 | 0x5167e0 / 5832 | 0x465120 / 4993 | 0x347550 / 2971 |
| g3-adjust | 5833584 | +2224 | 0x516550 / 5393 | 0x465080 / 4993 | 0x3474d0 / 2947 |
| w1 | 5831872 | +512 | 0x515390 / 7913 | 0x4634d0 / 4993 | 内联 |
| w1-adjust | 5831984 | +624 | 0x5154d0 / 7808 | 0x463690 / 4993 | 内联 |
| l1 | 5830880 | −480 | 0x515020 / 7655 | 0x463500 / 4605 | 内联 |
| l1-adjust | 5830896 | −464 | 0x514fe0 / 7655 | 0x4634e0 / 4573 | 内联 |

G3 的 `finish_statement` 两个源实例均 460 B；W1-adjust 的 `park_words` 两实例均 166 B。
L1 `word_marks` 196 B，调整版 246 B。L1-adjust fill 仍有 5 个 callee-saved push，局部栈 152 B；没有消除每 token 的 fill 序言/尾声。
最终 binary 等于 base，证明撤回没有留下生产 codegen 差异。

| 冻结文件 | SHA-256 |
| --- | --- |
| parser-base / parser-final | `29b73d306d826696ba6e593d438249f10de3a0f298ff984329e5330b5944b406` |
| parser-g3 | `774059c87abfad693847b78a67233d78ca9adfb8719142c7960b02be89178dc3` |
| parser-g3-adjust | `979cfd6172220e88e4983c90d4692d6a67c074b51afd1ea1615dd01058d78533` |
| parser-w1 | `855b117327f3f91ec5beab8d1150c4cf1ece911d42816a4f6d374ed37390495f` |
| parser-w1-adjust | `181630f1a2d6cacb22ef32a0216de3d9b76a6cc4708b2012d254f20685ea71a6` |
| parser-l1 | `d9cc6ad4e3a892b545d02188cd9e57263e5cb482296622cfa61ac96a6eeca7d2` |
| parser-l1-adjust | `3a2379d7c010fa776dedf31ef1a11cc7a37a0ff8665801735162d91e8fac2f61` |

已实际执行 `sha256sum -c SHA256SUMS`，8 份 binary 和最终 patch 全部成功。该 manifest 的相对路径以主仓库根为 cwd。

## 最终验证、未验证项与清理

所有最终命令在 pin cwd、私有 target、指定 affinity 下执行，完整日志 `final-*.log`：

| 命令 | 结果 |
| --- | --- |
| `just check-lib` | PASS |
| `just typecheck` | PASS |
| `just check-parser-bench` | PASS |
| `just lint-files src/command/parser/grammar.rs src/command/parser/lexer.rs` | clean |
| `just test-lib -E "'test(/command::/) \| test(/config::/) \| test(/ui::/) \| test(/mux::/) \| test(/app::/) \| test(/format::/) \| test(/deep_stack/)'"` | 1478/1478，917 skipped |
| `just test` | 2460/2460，0 skipped；doctest 0 |
| `just --command rustfmt --edition 2024 --config skip_children=true <两文件>`，然后 `--check` | PASS |
| `just bench-parser --no-run`（撤回后的最终状态） | PASS；parser-final 与 parser-base 哈希相同 |

没有启动 LSP；没有使用 subagent；没有增加依赖、unsafe、全局/thread_local 状态或递归。
没有修改 benches、frozen OLD fixture、arguments.rs、cmd.rs、arg_string.rs、docs、AGENTS 或主题 README/exploration；没有提交或改变 Git 状态。

**未验证 / 不声称：**

- 按要求没有运行 `just verify --full` 或 parser differential，交主线程合并后执行。
- 未新增真实 PTY/server 验证；最终生产代码没变，不把本地 parser 测试称为完整固定 C 用户面验收。
- File 的语义经过 File capacities / transcript，但未测 File 性能。
- W1-adjust multiline ABBA 没有严格有效轮；其无效数据不证明该项速度。
- 没有 gated IBS ops/iteration、BRS、op-cache miss 或频率测量；没有完整 caller/inclusive 归因。
- 每个优化版本都过 parser/deep 语义检查或 benchmark preflight；完整所有 target 门禁只用于最终撤回状态，不声称六个性能版本分别跑过全仓门禁。

源码阅读路径已对齐：最终原生产主流程不变，新测试直接给出可观察契约，没有半完成生产代码或待决定的新 API。
`g3-adjust.patch`、`w1-adjust.patch`、`l1-adjust.patch` 仅为撤回实验的设计证据，**不是**最终交付 patch。

最终 diff 使用指定命令，退出 1 为预期：

```sh
diff -ruN /data/Work/JackDrogon/Code/Soma/_ref/tmp/pin/lines9/src \
  /data/Work/JackDrogon/Code/Soma/_ref/tmp/pin/gram/src \
  > /data/Work/JackDrogon/Code/Soma/_ref/progress/cmd-pipeline-perf/evidence/p12-grammar/gram.patch
```

`gram.patch` SHA-256：**`9452ff3fbcb02f41f151d5f81f821667b3e18ff171308661c9fc19d780632d27`**。

已从主仓库根运行一次 `taskset -c 8-47,56-95 timeout 120 just agent-target-clean gram` 并确认 target 不存在；
已删除 `_ref/tmp/gram-build.log`。保留 pin tree、所有 frozen binary、全部计数/无效轮/诊断/测试日志与报告。
不保留任何未过门的生产候选；需要调用方决定的新增设计：无。
