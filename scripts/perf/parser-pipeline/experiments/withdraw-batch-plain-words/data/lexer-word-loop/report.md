# 普通参数词批量读取实验（2026-10-06）

## 结论与交付状态

**C1-B 未达到保留条件，全部生产优化已经撤回。** 三个冻结候选均没有同时使
synthetic10k 和 default-bindings308 的两次候选 parse cycles 优于两次 p6。
long-args 的明显收益不能抵消这个失败。没有保留 batch API、writer、尾部包装类型或实验属性。

最终保留两个回归测试及其 `cfg(test)` 文件容量适配：

- `src/command/parser/grammar.rs`：`sources_equal`、`markers`。
- `src/command/parser/lexer.rs`：仅 `Source::file_capacity`，供 grammar 等价测试选择读取容量。
- `src/command/arg_string.rs`：实验改动全部撤回，SHA 与任务起点完全相同。
- 本目录：冻结二进制、ABBA 原始 CSV/日志、STLI profile、annotate、汇编、验证日志与本报告。

功能门通过：指定库测试 **1470/1470**、全 target/all-feature 测试 **2452/2452**、doctest **0/0**。
三份 transcript 的原哈希断言没有改动且通过。未提交或操作 index/branch/stash。
作为性能优化不能交给 git-ops；是否保留测试-only diff，交由调用方决定。

## 设计与实验次序

### w1：lexer 内循环，词直接构造在 Vec 槽位

API 为 `Lexer::append_plain_words(&mut Vec<ParseArgument>, limit: usize) -> usize`：
名字直接说明追加副作用，返回成功追加的词数，预算由 grammar 的栈契约决定。
这里没有 fallible 操作的词法错误分支，遇到通用路径边界就返回，错误仍由原 `next_token` 产生，
因此不需要 `Result<Option<Token>>` 或另一套通用 lexer。

实际收词位置是 **`Commands::step` 的 Step 2**；任务描述称 `Statements::step`，但提供的行号和
`word_start` 都属于 `Commands`。只在 `word_start.is_some()` 且 lookahead 为空时调用。
命令名、前置 assignment 仍走原 token 路径，参数中的 `NAME=value` 不再检查 assignment。

循环约束：

1. `escapes != 0`、pending EOL、condition 或 EOF 状态时不追加。
2. 用既有 block mask 跳过 blanks，扫描 `WordUnquoted`。
3. 长度为零、首字节 `{/#/%`、未完成的词均停止；只消费 blanks，不消费该词。
4. NUL 优先使用 `marks`，跨块时用 `c_string_bytes`；消费完整源词而非 NUL-cut 长度。
5. 用已安装标准库的 `Vec::push_mut` 创建默认 String 槽位，再借用该槽的 `ArgString` 填写。
   该 API 在固定工具链的 alloc 源码中标记为 since 1.95.0，不需要新增 feature。
6. 栈预算为 `PARSER_STACK_LIMIT - 1 - stack_height`，追加数量直接增加 stack height。
   将第一次会失败的 push 留给原 peek/shift/push，因此 token 与错误行不变。

复用的最小规则边界为 `finishes_plain_word`、`log_plain_word`、`Inline::window`：分别共享
delimiter/source 判定、逐词日志、23-byte 窗口条件，避免第二事实源。普通日志调用保留。
`append_plain_words` 和 `fill_window` 保持 out-of-line；没有 force-inline 通用 token 路径。
`from_window` 仍直接构造返回值，**没有**改成 default + fill + return。

### w2：尝试把 offset 16 的尾部写成一个 qword

w1 的窗口 fill 实际写 `[15,23)` qword、`[0,16)` xmm、最后单独写 length byte。
为试验尾部合写，引入私有、8-byte 的 `#[repr(C)] WindowTail { bytes: [u8; 7], len: InlineLen }`，
通过小的 out-of-line 构造返回寄存器中的整块尾部，然后在最终槽位写 16 + 8 bytes。
没有 unsafe/transmute，也没有返回一个临时 ArgString。

汇编确实生成了 `mov %rax,0x10(%rbx)`，但增加了每词的打包与一次小函数调用。
synthetic 指令和前端事件都更差，long-args 的 STLI/词也没有进一步改善，撤回此变体。

### w3：唯一一次冷热隔离试验

回到 w1 的尾部写法，只将 `fill_window` 的 generic constructor 路径提取成
`#[cold] #[inline(never)] fill_without_window`。窗口 writer 从约 528 B 缩到 112 B。
batch 仍保持 out-of-line，通用 lexer 没有被复制。

long-args 再改善，但两个真实 parse filter 仍不满足严格双边胜出条件，故连同 w1 的实现全部撤回。
`w3-source.tar` 保存撤回前的三个拥有文件；没有继续试第四种布局，也没有扩大到 C2 或 build/print。

## 可比环境、质量与命令

- Linux x86_64；AMD EPYC 7R13 / Zen 3；timing CPU 7、SMT sibling CPU 55。
- rustc `1.100.0-nightly (6eeff9a52 2026-09-23)`、LLVM 23.1.1、perf 7.0.14。
- Criterion 0.8.2；bench opt-level=3、thin LTO、1 codegen unit、32 MiB bench 线程。
- 清除环境 RUSTFLAGS/CARGO_ENCODED_RUSTFLAGS；全局 Cargo 配置中的 native、frame pointers、lld 仍保留。
- 所有构建/检查使用 `_ref/tmp/target/lexbatch` 与 CPUs `8-47,56-95`，未用默认 target。
- 冻结后只测不可写副本。timing 串行，使用既有 CPU-7 lock；busy 退出保留，不抢锁并发测量。
- 原始脚本是 `profile-time=4` 的整个 loop 计数，减去 nomatch 启动/预检，再除以 parse uprobe 次数；
  包含计时外 setup/drop 成本，不等同于 Criterion routine 的内部 timer。

首次 bench 构建失败于共享 sccache 的临时目录已删除：
`_ref/tmp/pin/diffp7/_ref/tmp/sccache...`，保留于 `build-w1-failed.log`。
后续仅对本次命令设置 `RUSTC_WRAPPER=`，绕过共享 cache，不停止服务或改配置。
`TMPDIR` 显式指向项目 `_ref/tmp`；编译器和 flags 不变。

```sh
taskset -c 8-47,56-95 timeout 120 just agent-target lexbatch

RUSTC_WRAPPER= TMPDIR=$PWD/_ref/tmp CARGO_TARGET_DIR=$PWD/_ref/tmp/target/lexbatch \
  env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS taskset -c 8-47,56-95 \
  timeout --signal=TERM --kill-after=2s 230s just bench-parser --no-run
```

w1、w2、w3、final 成功构建分别约 149、142、141、139 秒，无编译 timeout。
executable 为 `_ref/tmp/target/lexbatch/release/build/soma/7aa08e582444b18d/out/parser-7aa08e582444b18d`。
每次复制到本目录唯一名称后 `chmod a-w`。

主 ABBA 均按用户指定六事件执行，每次一个 filter：

```sh
s() { awk '/^cpu55 /{print $2+$3+$4+$7+$8, $2+$3+$4+$5+$6+$7+$8}' /proc/stat; }
read b0 t0 <<<"$(s)"
EVENTS=cycles:u,instructions:u,ls_bad_status2.stli_other:u,branch-misses:u,de_dis_uop_queue_empty_di0:u,op_cache_hit_miss.op_cache_miss:u \
  timeout 235 bash _ref/progress/cmd-pipeline-perf/script/perf-stat.sh \
  <out-dir> 4 '<filter>' p6a=<p6> wNa=<candidate> wNb=<candidate> p6b=<p6>
read b1 t1 <<<"$(s)"
printf 'cpu55 busy=%s%%\n' "$((100*(b1-b0)/(t1-t0)))"
```

遇到 busy 后，部分重试先用 `timeout 65 flock -w 60 ... true` 有界等待，释放锁再让脚本自行取得锁；
这类脚本外层 timeout 改为 165 秒，整条前台调用仍小于 240 秒。没有 sleep/polling。

**PMU 限制不能省略：六硬件事件原始 CSV 的 running 约 83%，有 multiplex。**
`nmi_watchdog=1`；没有修改它。下列六事件表是 perf 的缩放估计，不能当精确硬件计数。
“有效”仅表示通过用户指定的 sibling ≤5% 与双 p6 cycles 漂移 ≤2% 两项门。
另补分组计数（见后文），两组 running 均为 100%，作为拒绝结论的独立质量核对。

filter 缩写：

- parse：`^lex-grammar-ast/synthetic10k/descent$`
- default：`^lex-grammar-ast/default-bindings308/descent$`
- args：`^lex-grammar-ast/long-args9996/descent$`
- example：`^lex-grammar-ast/example_tmux.conf/descent$`
- load：`^load-real/synthetic10k$`

事件缩写和单位：C = cycles:u（M）；I = instructions:u（M）；S = STLI（k）；B = branch-misses:u（k）；
Q = de_dis_uop_queue_empty_di0:u（k cycles）；O = op_cache_hit_miss.op_cache_miss:u（k）。
表内全为每迭代，非总数；数值按脚本输出精度记录。百分比仅用于摘要，不能代替双边保留规则。

## w1：完整六事件 ABBA

| filter | 采用的目录 | CPU55 busy | 双 p6 漂移 | 候选均值 cycles 相对 p6 均值 |
| --- | --- | ---: | ---: | ---: |
| parse | stat-w1-parse3 | 0% | 0.12% | +0.8% |
| default | stat-w1-default | 0% | 0.76% | +0.6% |
| args | stat-w1-args | 0% | 0.19% | −38.5% |
| example | stat-w1-example3 | 4% | 1.91% | −2.6% |
| load | stat-w1-load | 0% | 0.33% | −0.9% |

| filter | event | p6a | w1a | w1b | p6b |
| --- | --- | ---: | ---: | ---: | ---: |
| parse | C | 19.488 | 19.618 | 19.649 | 19.465 |
| parse | I | 65.383 | 65.539 | 65.574 | 65.294 |
| parse | S | 1197.1 | 1069.7 | 1065.3 | 1198.3 |
| parse | B | 74.660 | 73.649 | 73.865 | 74.666 |
| parse | Q | 1001.6 | 947.35 | 963.87 | 991.20 |
| parse | O | 796.19 | 1027.2 | 1058.0 | 801.20 |
| default | C | 0.65049 | 0.65497 | 0.65832 | 0.65542 |
| default | I | 2.2375 | 2.2524 | 2.2521 | 2.2390 |
| default | S | 44.723 | 36.189 | 36.013 | 44.694 |
| default | B | 2.2479 | 2.2604 | 2.2732 | 2.2076 |
| default | Q | 30.919 | 28.485 | 28.966 | 31.902 |
| default | O | 24.251 | 31.263 | 31.552 | 24.509 |
| args | C | 0.71948 | 0.44277 | 0.44075 | 0.71812 |
| args | I | 2.8899 | 1.8687 | 1.8682 | 2.8866 |
| args | S | 120.67 | 36.868 | 37.858 | 119.47 |
| args | B | 0.34759 | 0.34830 | 0.34941 | 0.35368 |
| args | Q | 4.7658 | 5.2192 | 4.3352 | 4.7578 |
| args | O | 1.2166 | 1.4834 | 1.2955 | 1.1842 |
| example | C | 0.030184 | 0.028441 | 0.029822 | 0.029618 |
| example | I | 0.10215 | 0.095781 | 0.095746 | 0.10213 |
| example | S | 1.9581 | 1.5151 | 1.5329 | 1.9862 |
| example | B | 0.042091 | 0.038023 | 0.038732 | 0.042290 |
| example | Q | 1.7689 | 1.6075 | 1.9033 | 1.5207 |
| example | O | 2.1239 | 2.4723 | 2.4743 | 2.0163 |
| load | C | 40.047 | 39.777 | 39.471 | 39.916 |
| load | I | 123.04 | 123.23 | 123.25 | 123.02 |
| load | S | 3637.9 | 3514.0 | 3513.2 | 3703.6 |
| load | B | 115.70 | 113.18 | 114.71 | 116.23 |
| load | Q | 1629.5 | 1491.0 | 1442.8 | 1618.2 |
| load | O | 1388.5 | 1938.3 | 1911.2 | 1393.8 |

判定：parse 两个候选都慢于两个 p6；default 也没有双边胜出，**不保留**。

## w2：完整六事件 ABBA

| filter | 采用的目录 | CPU55 busy | 双 p6 漂移 | 候选均值 cycles 相对 p6 均值 |
| --- | --- | ---: | ---: | ---: |
| parse | stat-w2-parse2 | 1% | 0.02% | +2.4% |
| default | stat-w2-default | 0% | 0.34% | +3.3% |
| args | stat-w2-args2 | 0% | 0.46% | −37.3% |
| example | stat-w2-example2 | 1% | 1.51% | −4.3% |
| load | stat-w2-load2 | 0% | 0.90% | +0.9% |

| filter | event | p6a | w2a | w2b | p6b |
| --- | --- | ---: | ---: | ---: | ---: |
| parse | C | 19.599 | 20.119 | 20.031 | 19.603 |
| parse | I | 65.326 | 66.265 | 66.241 | 65.340 |
| parse | S | 1194.7 | 989.48 | 953.01 | 1190.4 |
| parse | B | 75.287 | 73.250 | 73.764 | 75.326 |
| parse | Q | 1063.6 | 1175.0 | 1134.6 | 1037.0 |
| parse | O | 804.29 | 1259.3 | 1280.9 | 799.58 |
| default | C | 0.65416 | 0.68702 | 0.66677 | 0.65641 |
| default | I | 2.2394 | 2.2755 | 2.2750 | 2.2372 |
| default | S | 44.062 | 33.227 | 34.016 | 42.300 |
| default | B | 2.2364 | 2.2922 | 2.2311 | 2.2388 |
| default | Q | 31.863 | 44.940 | 33.458 | 31.924 |
| default | O | 24.571 | 42.467 | 41.032 | 24.639 |
| args | C | 0.72419 | 0.45330 | 0.45231 | 0.72090 |
| args | I | 2.8894 | 2.0176 | 2.0179 | 2.8884 |
| args | S | 123.92 | 41.792 | 40.101 | 120.42 |
| args | B | 0.34718 | 0.34833 | 0.34976 | 0.35865 |
| args | Q | 6.5049 | 4.7884 | 4.3892 | 5.4687 |
| args | O | 1.4744 | 1.2680 | 1.2186 | 1.3445 |
| example | C | 0.030449 | 0.029039 | 0.028797 | 0.029995 |
| example | I | 0.10219 | 0.097237 | 0.097164 | 0.10216 |
| example | S | 1.9587 | 1.4189 | 1.3947 | 1.9454 |
| example | B | 0.042920 | 0.038236 | 0.039448 | 0.043423 |
| example | Q | 1.7451 | 1.8402 | 1.7029 | 1.7014 |
| example | O | 2.0949 | 2.6395 | 2.6987 | 2.0559 |
| load | C | 39.763 | 40.021 | 39.856 | 39.408 |
| load | I | 122.93 | 123.97 | 123.99 | 123.03 |
| load | S | 3676.6 | 3459.6 | 3457.1 | 3662.3 |
| load | B | 120.14 | 116.22 | 113.51 | 116.51 |
| load | Q | 1740.4 | 1743.0 | 1702.7 | 1636.9 |
| load | O | 1408.1 | 2005.9 | 2002.5 | 1400.3 |

判定：parse/default 退化，且 load 更慢。STLI 的下降不抵消 cycles/指令/前端成本，**撤回**。

## w3：完整六事件 ABBA

| filter | 采用的目录 | CPU55 busy | 双 p6 漂移 | 候选均值 cycles 相对 p6 均值 |
| --- | --- | ---: | ---: | ---: |
| parse | stat-w3-parse | 1% | 0.62% | +1.6% |
| default | stat-w3-default3 | 2% | 0.92% | +0.5% |
| args | stat-w3-args | 2% | 0.58% | −43.7% |
| example | stat-w3-example | 2% | 0.02% | −6.0% |
| load | stat-w3-load2 | 0% | 0.20% | −0.2% |

| filter | event | p6a | w3a | w3b | p6b |
| --- | --- | ---: | ---: | ---: | ---: |
| parse | C | 19.536 | 19.926 | 19.898 | 19.657 |
| parse | I | 65.357 | 65.157 | 65.130 | 65.381 |
| parse | S | 1153.4 | 1078.4 | 1080.8 | 1198.1 |
| parse | B | 73.924 | 73.004 | 73.202 | 76.159 |
| parse | Q | 1023.5 | 1054.1 | 999.09 | 1040.0 |
| parse | O | 807.78 | 1002.2 | 1006.9 | 802.32 |
| default | C | 0.64450 | 0.65099 | 0.65091 | 0.65042 |
| default | I | 2.2389 | 2.2366 | 2.2365 | 2.2374 |
| default | S | 44.608 | 35.633 | 35.582 | 45.077 |
| default | B | 2.2455 | 2.3590 | 2.3010 | 2.2950 |
| default | Q | 29.717 | 27.771 | 28.962 | 30.542 |
| default | O | 23.774 | 27.952 | 27.223 | 24.359 |
| args | C | 0.72494 | 0.40927 | 0.40882 | 0.72917 |
| args | I | 2.8901 | 1.7789 | 1.7796 | 2.8901 |
| args | S | 118.99 | 32.122 | 32.977 | 118.25 |
| args | B | 0.35280 | 0.34949 | 0.35030 | 0.35560 |
| args | Q | 5.1246 | 5.3652 | 5.1404 | 5.8200 |
| args | O | 1.2386 | 1.2453 | 1.2817 | 1.1937 |
| example | C | 0.029935 | 0.027999 | 0.028301 | 0.029928 |
| example | I | 0.10209 | 0.094903 | 0.094892 | 0.10218 |
| example | S | 1.8594 | 1.4983 | 1.3383 | 1.9726 |
| example | B | 0.043315 | 0.039019 | 0.038662 | 0.044846 |
| example | Q | 1.5416 | 1.5520 | 1.6172 | 1.6164 |
| example | O | 2.1093 | 2.5174 | 2.5554 | 2.0916 |
| load | C | 39.574 | 39.484 | 39.568 | 39.653 |
| load | I | 123.00 | 122.78 | 122.80 | 123.01 |
| load | S | 3724.2 | 3493.5 | 3490.5 | 3676.5 |
| load | B | 115.61 | 115.58 | 116.42 | 116.53 |
| load | Q | 1549.9 | 1568.8 | 1581.3 | 1720.2 |
| load | O | 1378.9 | 2072.0 | 2075.9 | 1407.0 |

判定：parse/default 的两次候选均未优于两次 p6，**不保留**。没有满足规则的候选，所以未运行
仅对保留候选要求的 Criterion `compare.sh`，不把 profile-time 数据称为 Criterion time estimates。

## 100% running 分组补测

不改变六事件主试验；另对 synthetic parse 执行两组：

- `EVENTS=cycles:u,instructions:u,ls_bad_status2.stli_other:u,branch-misses:u`
- `EVENTS=cycles:u,de_dis_uop_queue_empty_di0:u,op_cache_hit_miss.op_cache_miss:u`

顺序为 p6a → w1a → w2a → w3a → w3b → w2b → w1b → p6b，同一脚本、4 秒、同一 lock。
backend 与 frontend 两轮 CPU55 busy 都为 0%，双 p6 cycles 漂移分别 0.22%、0.42%。
原始 CSV 两组均 100% running，无 unsupported/not-counted。产物为 `stat-split-{backend,frontend}/`。

| backend event | p6a | w1a | w2a | w3a | w3b | w2b | w1b | p6b |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| C | 19.402 | 19.485 | 19.856 | 19.366 | 19.425 | 19.826 | 19.456 | 19.445 |
| I | 65.328 | 65.552 | 66.246 | 65.135 | 65.135 | 66.246 | 65.552 | 65.328 |
| S | 1200.9 | 1027.9 | 950.48 | 918.19 | 1014.2 | 954.66 | 1023.2 | 1187.5 |
| B | 74.456 | 72.520 | 72.837 | 73.323 | 73.375 | 72.576 | 73.086 | 74.086 |

| frontend event | p6a | w1a | w2a | w3a | w3b | w2b | w1b | p6b |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| C | 19.556 | 19.580 | 19.972 | 19.448 | 19.399 | 20.056 | 19.524 | 19.638 |
| Q | 1035.3 | 966.92 | 1124.5 | 937.04 | 923.32 | 1163.4 | 932.59 | 1083.1 |
| O | 785.82 | 1030.0 | 1259.2 | 992.85 | 981.35 | 1285.0 | 1028.4 | 801.66 |

w1/w2 的 op-cache 增长得到独立支持。w3 在 frontend 补测中小幅领先，但 backend 补测的 w3b
仍慢于 p6a，且主 ABBA 的 default 没胜出；不能挑这一轮将其保留。
因此结论是“未建立满足预算的净收益”，不是声称 w3 在所有环境都稳定慢 1.6%。

## 无效及拒锁记录（保留，不覆盖）

| 目录 / 同名 txt | CPU55 busy | 原始 p6a → p6b cycles | 无效原因 |
| --- | ---: | ---: | --- |
| stat-w1-parse2 | 9% | 19.915M → 22.076M | sibling 和基线漂移均超限 |
| stat-w1-example | 2% | 30,969 → 29,746 | 基线漂移约 4.1% |
| stat-w2-args | 1% | 728,520 → 761,220 | 基线漂移约 4.5% |
| stat-w2-example | 2% | 30,827 → 29,657 | 基线漂移约 3.9% |
| stat-w3-default | 4% | 670,660 → 654,110 | 基线漂移约 2.5% |

这些无效轮的六事件完整表保存在各自 `.txt`，所有 base/run CSV 和预检日志也保留。
重试使用新目录，最终选用目录已在各步骤质量表明示。

拒锁、没有执行硬件测量的记录：`stat-w1-parse`、`stat-w1-example2`、`stat-w2-parse`、
`stat-w2-load`、`stat-w3-load`、`stat-w3-default2`。其中 w1-example2 的启动区间 sibling 值为 50%，
其余拒锁记录为 0%；它们不是可用的 ABBA，空目录及拒锁日志未删除。

## 汇编、annotate 与机制判断

使用 `objdump -d --no-show-raw-insn -C`，地址范围取自当前冻结 binary 的 `nm`：

- `w1-batch.asm`：默认槽位直接写 Vec，`0x4d80cf` 调用 `fill_window`；返回后只恢复循环状态、
  消费源数据，没有对一个返回的 24-byte ArgString 做回读。小 batch 独立，未复制通用 lexer。
- `w1-window.asm`：`from_window` 仍直接构造；窗口路径没有转调 fill 或初始化 default 临时。
  fill 的存储为 `0x50de8a` qword offset 15、`0x50de8e` xmm offset 0、`0x50de92` byte offset 23。
- `w2-fill.asm`：`0x45db73` 写 xmm，`0x45db77` **单次写 offset 16 的 qword**。
  `w2-tail.asm` 中小构造以寄存器打包后返回，不经栈上 ArgString 临时；调用前新增 4/2/1-byte
  读取和移位拼接，额外工作不能忽略。
- `w3-fill.asm`：writer 仅 112 B，generic 路径尾跳转到独立 cold 方法，窗口路径没有 generic
  constructor 的大栈帧；原重叠窗口存储保留。

w1 的 STLI 采样：

```sh
timeout 120 flock -w 60 _ref/tmp/bench-cpu7.lock sudo -n timeout 60 \
  perf record -q --no-buildid-cache -e ls_bad_status2.stli_other:u -c 10003 \
  -o prof-w1/stli.data -- taskset -c 7 env SOMA_CRITERION_OUT=<prof-dir>/crit-stli \
  <parser-w1> --bench --profile-time 4 '^lex-grammar-ast/synthetic10k/descent$'
```

实际文件位于本目录 `prof-w1/`；随后 chown 归还调用者，再运行 `perf report --stdio --no-children
--sort sym` 与三个精确符号的 `perf annotate --stdio -s`。约 70k 样本，lost=0。
采样含预检，使用普通 PMU STLI 事件而非零 skid IBS，比例只作定位线索。

Self 分布：peek 25.29%、Context::parse 23.41%、batch 13.35%、fill 2.68%。
`fill-stli.annotate.txt` 中 61.22% 的该符号样本落在读取目标槽标签之后的指令，显示默认写槽后的
标签检查也有成本；不能将所有余量归因于命令末尾的 drain。

`parse-stli.annotate.txt` 在 `0x50f750..0x50f775` 显示：**这个 build 的 drain 读取 length byte、
xmm offset 0、qword offset 15，不是任务预测的 offset 16 load**。w1 fill 的重叠 store 和 drain 的
相邻宽读依然需要关注；改成 qword offset 16 不会自动让所有读取也变成相同宽度。
因此实际试了 w2，并用计数否定“尾部合写必然有净收益”。

long-args 按 9,997 词归一（六事件缩放估计，含 setup/drop）：

| 版本 | instructions/词 | STLI/词 | 相对当轮 p6 的 cycles |
| --- | ---: | ---: | ---: |
| p6（w1 对照） | 288.9 | 12.01 | 基线 |
| w1 | 186.9 | 3.74 | −38.5% |
| w2 | 201.8 | 4.10 | −37.3% |
| w3 | 178.0 | 3.26 | −43.7% |

机制在连续普通参数上有效，但混合配置里批量尝试还要检查状态、blanks、边界，停止的词又会
回到通用路径；synthetic 的净指令削减极小（w1 还略增，w3 仅约 −0.3%），不足以形成稳健净收益。
w2 同时增加指令和 op-queue-empty/op-cache 缺失，是新增工作与布局负担共同作用；
w1/w3 的 op-cache 缺失增加但 Q 没一致恶化，**不将全部 cycles 差异武断归因于纯布局损失**。
按授权做过一次冷热隔离仍未通过，所以不继续堆叠布局猜测。

`size -A` 的实际 `.text`：p6 5,805,344 B；w1 5,806,160 B（+816）；w2 5,808,400 B（+3,056）；
w3 5,808,352 B（+3,008）；final 5,806,608 B。没有 p7 那种通用 lexer 强制内联两份的 7.5 KB 增长。
这些是全 binary 的布局，不是仅本次拥有文件的独立影响；共享工作树同时有其他 agent 工作，
本次没有建立完整隔离源码快照来排除其影响，不把小幅跨 build 差异全部归因于唯一一处源码。

## 测试与最终验证

先加 tests，在未修改生产 parser 的状态验证，再开始 w1。
TDD 初期一处数组 Vec/slice 类型错误已修正；`markers` 的首次测试期望误以为在第一个 EOF marker
之后的真实 EOF 还能产生第二个 final newline。实际既有 `end_of_file` 状态不会这样做，故把该 case
末尾加显式 newline，再断言 line 18；没有修改生产行为来迁就错误期望。
`test-before.log` 保留 74/75 的首次运行，`test-before-fixed.log` 为 **75/75**。

新增 tests：

- `grammar::tests::sources_equal`：**62 个 corpus × 5 个 File 容量 = 310 个 Buffer/File 比较**，
  容量 1、2、3、7、默认。比较 raw tree 根/命令区间、参数字节/块区间、错误文本、最终行与 stack height。
  覆盖 64-byte 跨块、源末尾词、NUL、name/argument 的 `=`、紧邻 quotes/$/~/escape、
  `; } { #` 的有/无空白、CRLF/裸 CR、续行、comment、单/多行 `%if`、嵌套块，
  9995/9996/9997 参数与 2498/2499/2500 层块。
- `grammar::tests::markers`：3 个 Buffer 专项，分别钉住词尾 marker、词中 marker、词间 marker。
  **File 的 0xff 是数据、Buffer 的 0xff 是 EOF，不能要求含 marker 的同字节输入恒等**；
  所以公共 corpus 不含 0xff，专项测试明确检查 Buffer 既有语义，已有 lexer `file_markers` 保持通过。
- 实验期间扩展 `arg_string::tests::windows` 同时验证 fill 与 from_window 的字节/inline 边界；
  writer 撤回时一起撤回该 API 测试，没有留下半成品测试入口。

保持通过的既有 pins：lexer `byte_tokens`、`word_roles`、`file_input::sources_equal`；grammar
`word_roles`、`limit_token`、`word_error`、`rules::stack_limit_per_shape`。
w1/w2/w3 各自定向运行均 **75/75**，日志分别为 `test-w{1,2,3}.log`。

最终命令均带 `RUSTC_WRAPPER= TMPDIR=$PWD/_ref/tmp CARGO_TARGET_DIR=$PWD/_ref/tmp/target/lexbatch`、
`taskset -c 8-47,56-95`，显式 timeout：

| 实际命令 | timeout | 结果 / 日志 |
| --- | ---: | --- |
| `just check-lib` | 120s | 退出 0，check-lib-final.log |
| `just test-lib -E '"test(/command::/) \| test(/config::/) \| test(/ui::/) \| test(/mux::/) \| test(/app::/) \| test(/format::/) \| test(/deep_stack/)"' --status-level fail --final-status-level fail` | 120s | 1470/1470，test-lib-final.log |
| `just test --status-level fail --final-status-level fail` | 230s | 2452/2452、doctest 0/0，test-all-final.log |
| `just check-parser-bench` | 120s | 退出 0，check-bench-final.log |
| `just typecheck` | 120s | 退出 0，typecheck-final.log |
| `just lint-files src/command/parser/lexer.rs src/command/parser/grammar.rs src/command/arg_string.rs` | 120s | clean，lint-final.log |
| `just --command rustfmt --edition 2024 --config skip_children=true <三个拥有文件>`，随后同参数 `--check` | 10s | 退出 0；没有全仓 fmt |
| `just --command rust-analyzer diagnostics --disable-build-scripts .` | 120s | 退出 1：依赖/宏未构建，lsp-final.log，不声称 clean |
| `just --command rust-analyzer diagnostics --severity error .` | 120s | 退出 1：bench/cfg USDT 的仓库外范围诊断；三个拥有文件无 Error，lsp-final-built.log |
| 再构建 bench 并冻结 parser-final | 230s | 成功，没有复用已撤回的候选 executable |
| `just --command <parser-final> --bench --test '^lex-grammar-ast/.*/descent$'` | 30s | 7/7 release smoke，smoke-final.log |

LSP 使用 rust-analyzer 的 diagnostics CLI，以显式控制私有 target 与 affinity；没有启动不能传入
这些参数的通用 LSP launcher。第二次 scan 的剩余错误只在未修改的 bench adapter 和 USDT 宏路径，
普通 Rust 编译、all-features 测试与 bench typecheck 均通过，没有顺手改这些范围。

三个 transcript 原断言保持：

- parser：`8_597_205_528_742_223_290`
- command：`7_502_695_116_266_572_114`
- argument：`15_248_573_545_854_796_605`

所有测量 binary 启动的七组 OLD parser 字节/拓扑预检和生命周期预检均通过；final release smoke
也记录相同输入量与命令数。没有运行 `just verify --full` / runtime / 上游 151 项：任务禁止默认 target，
且最终没有保留生产行为修改，本次以指定 Cargo/bench 门为范围，不声称通过未跑的产品验收。

## 冻结身份与清理

| 二进制 | SHA-256 |
| --- | --- |
| p6 | cc4fafe6c605a421c32aba4b1df5500318c06f2e6eece4f50cf8e617555feaec |
| parser-w1 | 600f507fd68a888d3482320825cb349775815d9aa785a4be80cf5a3b0e00315a |
| parser-w2 | 89b59c15a6bb831e8089d59aa1a8ca641565a83d49d6c7c2647d8c412fe7135b |
| parser-w3 | 165fca56f5eea87802614543f5453e392d09ea3d6a69a538a5761e446c3f4596 |
| parser-final | 209c4a2985ba5ceadc40832f44422f6265bb193c4e82936678717077b7453c63 |

`cmp -s p6 parser-final` 不相同。这里只撤回本次拥有的生产 hunks，没有回滚并行工作，
不能宣称整个共享工作树或全 binary 已逐字节回到 p6。final 不作为新性能候选测量。

最终拥有文件 SHA-256：

- lexer.rs：`eb5b839f3c786cd475a35421623d002afb56dbf01e4a83966ffbf11b7bf451ea`
- grammar.rs：`df764f68f3e04f59c5785a5d08e7e0cc09a62b920fb8a6d8348a3d73e4286cae`
- arg_string.rs：`17e16318e7569f75b84040962b470aa45e65d602dc2f8fa471b49e5a1605677b`（与起点相同）

没有编辑 `arguments.rs`；最终只为身份记录其 SHA：
`15563ba0ed050b4a384c1875d761ea91c904aff73dd08c87872643ae7e261e33`。
没有编辑 tree、benches、docs、Cargo、任何 AGENTS 或主题 README/exploration。

留存产物 SHA：`prof-w1/stli.data` 为
`97a046462679bfc8b9bed2ae384a1f475d6f44ba1f95fefe5887da7c438298db`；`w3-source.tar` 为
`78d72a5a4659ffb6a8a25a44ef52b1097f53b7ef39f82dd5696bdbc149442083`。

已调用一次 `taskset -c 8-47,56-95 timeout 120 just agent-target-clean lexbatch`，退出 0，
并确认私有目录不存在；`_ref/tmp/lexbatch-build.log` 已删除，最终构建日志另存 `build-final.log`。
清理只针对本次私有 target 与该临时日志；正式证据、首次失败、冻结 binary 保留。
生产阅读路径恢复原状；新增测试在既有 tests 模块中，不留下死代码或实验 inline/cold 属性。
