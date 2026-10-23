# 命令打印优化：帧原地推进与单遍转义分类

日期：2026-10-06。范围仅为 `src/command/arguments.rs` 的打印器、转义判定及打印测试。
**通过：P1a、P1b 都保留，最终冻结版为 pr3。** 四项最终 ABBA 都通过保留门；
真实负载 Criterion synthetic10k 2.8640 → 1.6105 ms（−43.8%，1.78×），
default-bindings308 105.94 → 60.103 µs（−43.3%，1.76×）。黄金语料及三份 transcript 哈希不变。

## 设计与正确性

- **P1a / pr1**：`finish` 借用 `frames.last_mut()`，列表游标、flag/value 迭代器在原槽推进；
  只在作用域耗尽时 pop。子列表 push 在父帧借用结束后发生。`start_args` 先将纯字段帧放入 Vec，
  再在该槽运行 `bare_flags`，不再按值返回一个刚被输出操作零碎修改过的大帧。
  保留原来的 slice 迭代器与 88 B `PrintFrame` 布局，没有为压缩游标引入窄整数上限。
- **P1b / pr2**：256 项 `const ESCAPE_CLASSES`，每个字节同时记录 DOUBLE、SINGLE、VIS 三位。
  一次遍历 OR 类别，原先的三个扫描改为读位；双引号优先、单字节反斜线、首 `~`、空词、vis flags
  和 `strvis_into` 的调用规则都不变。复用已有 vis 实现，没有新依赖、unsafe、static 或 inline 属性。
- bare flag group 始终先打印并重复 count 次，之后 flag 按字节顺序走值，再打印位置参数；
  optional flag 的最后状态、` --`、None 的分隔符、命令名后的可撤销空格、块花括号、四种列表分隔符均保留。
- NUL **词值**经 vis 编码，而不是由打印器截断输入词；真正进入 Args 输出的 NUL（例如原始 flag 字节 0）
  在该 Args scope 结束时截断。子 scope 的 NUL 不污染父 scope 的标记；父 scope 自己的 NUL 仍截断其后续输出。
  语料同时覆盖这两种情况，未改变旧行为。

### 先冻结黄金语料

新增 `command::arguments::tests::escape_append::golden_printer_corpus`。改实现前先以 HASH=0 录制旧输出，
得到 `3_293_910_840_007_864_197`，固定期望后在旧实现运行 **2/2 PASS**：黄金语料和 argument transcript。
旧实现绿色运行的 nextest ID：`f55785ea-5b79-40ff-bf32-a891efc98197`。

语料复用已有逃逸词集，再加入每个单字节 0..255、空词、首/中 `~`、组合类别字节、固定 xorshift seed
`0x739a5c21` 的 2048 个 0..40 B 任意字节词；此外包括重复 bare flags、多个 valued flag 值、count 大于
值个数、optional 最后/非最后、flag/位置参数中的 NUL、原始 NUL flag、None、三层嵌套、空块、多个 group。
逐一录制 `Args::print`、`Command::print`，再录制四种 `CmdListPrint` 组合和两次 `printed_text`。
哈希针对原始输出的 `escape_ascii` 无损表示。失配且设置 `SOMA_DUMP_PRINTER_CORPUS` 时打印完整语料。
P1a、P1b 均通过同一冻结哈希，没有根据新实现更新期望。

## 构建身份与测量方法

主机 AMD EPYC 7R13 / Zen 3，Linux x86_64；固定 `nightly-2026-09-24`。
release bench，根 profile 与全局 Cargo 配置不变（native AVX2、frame pointers、lld）。
初始化一次 `just agent-target printer`；所有 just/Cargo 检查绑定 `8-47,56-95`，使用私有
`CARGO_TARGET_DIR=$PWD/_ref/tmp/target/printer`，没有写默认 target。

构建命令（每次外层 tool timeout 235 s，目标 timeout 230 s）：

```sh
CARGO_TARGET_DIR=$PWD/_ref/tmp/target/printer env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS \
  taskset -c 8-47,56-95 timeout --signal=TERM --kill-after=2s 230s just bench-parser --no-run
```

日志中实际产物：`_ref/tmp/target/printer/release/build/soma/7aa08e582444b18d/out/parser-7aa08e582444b18d`。
pr1/pr2/最终重建各用 2m34s / 2m24s / 2m21s，均没有超时。复制后 `chmod a-w`，全部测量使用冻结副本。

| 二进制 | 内容 | SHA-256 |
| --- | --- | --- |
| `../p6/parser-p6` | 指定基线 | `cc4fafe6c605a421c32aba4b1df5500318c06f2e6eece4f50cf8e617555feaec` |
| `parser-pr1` | 仅 P1a | `600f507fd68a888d3482320825cb349775815d9aa785a4be80cf5a3b0e00315a` |
| `parser-pr2` | P1a + P1b，测试 lint 修正前的构建 | `153aab905298a6c015a9c64a896efafbcce24d5ee19503bd8967df651f6dd79e` |
| `parser-pr3` | 最终重建 | `165fca56f5eea87802614543f5453e392d09ea3d6a69a538a5761e446c3f4596` |

最终 `arguments.rs` SHA-256：`15563ba0ed050b4a384c1875d761ea91c904aff73dd08c87872643ae7e261e33`。
共享工作树有并行 parser 任务；本任务没有编辑它们，也不把整个二进制身份差异归因于本任务。
最终重建与 pr2 的 `cmp` 不同，因此另冻 pr3 并补测，不用 pr2 冒充最终版。

测量由本目录 `measure.sh` 复用指定 `../../script/perf-stat.sh`，每次只跑一个 filter、4 s profile-time，
ABBA 顺序为基线 a、候选 a、候选 b、基线 b。CPU 7；持 `_ref/tmp/bench-cpu7.lock`，遇 busy 拒绝运行，
先做非计时检查后再试，没有同时跑两个 timing job。
`PROBE='<parser::command::arguments::CommandPrinter>::list'` 在每个冻结二进制上经 nm 确认 out of line。
计数使用 `(run - nomatch preflight) / (run probe calls - base probe calls)`，打印迭代不调用 parse。

六事件全部 user-only：C=`cycles:u`，I=`instructions:u`，S=`ls_bad_status2.stli_other:u`，
B=`branch-misses:u`，F=`de_dis_uop_queue_empty_di0:u`，O=`op_cache_hit_miss.op_cache_miss:u`。
**PMU 原始 CSV 显示约 83% running（multiplex 后缩放），不是精确全窗口计数**；不由此构造精确 top-down/IPC。
质量门另要求 sibling 55 实际 busy ≤5%、两端基线 C 的 `max/min - 1` ≤2%。
表中 busy 用原始 ticks 算实际比例，不使用 shell 向下取整后的百分比放宽边界。
所有完成/无效轮次的六事件原始 CSV、日志、完整六行 ABBA 汇总和 sibling ticks 都保留在具名目录。

## P1a：pr1 对 p6

### synthetic10k — `pr1-synthetic`，busy 3.43%，基线漂移 0.13%，有效

| 事件/次打印 | p6a | pr1a | pr1b | p6b |
| --- | ---: | ---: | ---: | ---: |
| C | 9,649,600 | 7,855,400 | 8,297,600 | 9,661,700 |
| I | 30,560,000 | 24,153,000 | 24,163,000 | 30,560,000 |
| S | 803,570 | 112,000 | 110,720 | 800,240 |
| B | 34,669 | 36,156 | 34,832 | 35,119 |
| F | 299,520 | 360,840 | 477,220 | 301,280 |
| O | 12,834 | 10,947 | 19,612 | 14,047 |

### default-bindings308 — `pr1-default`，busy 0.05%，漂移 0.51%，有效

| 事件/次打印 | p6a | pr1a | pr1b | p6b |
| --- | ---: | ---: | ---: | ---: |
| C | 361,010 | 296,920 | 302,740 | 359,190 |
| I | 1,115,600 | 884,990 | 885,430 | 1,115,100 |
| S | 29,237 | 4,837.4 | 5,032.4 | 28,857 |
| B | 1,302.4 | 1,272.3 | 1,265.4 | 1,294.7 |
| F | 12,951 | 15,898 | 18,637 | 13,164 |
| O | 1,157 | 1,430.1 | 1,275.6 | 1,379.3 |

### deep2499/plain — `pr1-deep`，busy 3.55%，漂移 0.49%，有效

| 事件/次打印 | p6a | pr1a | pr1b | p6b |
| --- | ---: | ---: | ---: | ---: |
| C | 469,860 | 274,980 | 284,370 | 472,160 |
| I | 1,196,500 | 829,740 | 830,070 | 1,197,500 |
| S | 59,941 | 11,253 | 11,186 | 60,022 |
| B | 40.269 | 40.545 | 40.490 | 44.216 |
| F | 15,627 | 13,317 | 15,376 | 18,895 |
| O | 2,899 | 2,061.3 | 1,919.8 | 4,002.9 |

### medium512/escaped — `pr1-medium-r2`，busy 1.31%，漂移 1.89%，有效

| 事件/次打印 | p6a | pr1a | pr1b | p6b |
| --- | ---: | ---: | ---: | ---: |
| C | 103,640 | 61,388 | 62,132 | 105,600 |
| I | 264,610 | 188,720 | 188,830 | 264,600 |
| S | 12,336 | 2,153.1 | 2,195.6 | 12,253 |
| B | 28.123 | 28.345 | 28.263 | 28.703 |
| F | 4,369.9 | 2,775.0 | 2,822.2 | 5,259.9 |
| O | 1,188.1 | 877.44 | 949.34 | 1,123.0 |

P1a 两个真实负载中，**较慢候选仍快于较快基线**；平均 C 下降约 16.4% / 16.7%，S 下降约 86% / 83%。
两个控制负载没有退化，C 下降约 41%。F 在真实负载增加，没有掩盖这项代价；净 C 胜出，保留。

## P1b 独立增量：pr2 对 pr1

这里脚本目录中标签仍叫 p6a/p6b，但传入的基线明确是 `parser-pr1`，不是 p6。

### synthetic10k — `pr2-increment-synthetic-r5`，busy 0.72%，漂移 0.28%，有效

| 事件/次打印 | pr1a | pr2a | pr2b | pr1b |
| --- | ---: | ---: | ---: | ---: |
| C | 7,841,100 | 5,486,900 | 5,484,900 | 7,818,900 |
| I | 24,163,000 | 17,599,000 | 17,604,000 | 24,177,000 |
| S | 120,950 | 115,920 | 117,110 | 121,320 |
| B | 33,964 | 15,858 | 15,878 | 33,570 |
| F | 353,270 | 271,210 | 259,840 | 365,340 |
| O | 12,491 | 299,920 | 299,670 | 12,360 |

### default-bindings308 — `pr2-increment-default`，busy 0.86%，漂移 1.37%，有效

| 事件/次打印 | pr1a | pr2a | pr2b | pr1b |
| --- | ---: | ---: | ---: | ---: |
| C | 293,120 | 212,870 | 210,920 | 289,150 |
| I | 885,200 | 646,480 | 646,120 | 884,320 |
| S | 4,042.9 | 3,777.6 | 3,917.0 | 3,985.1 |
| B | 1,273.4 | 582.58 | 580.04 | 1,260.9 |
| F | 13,816 | 11,860 | 11,362 | 12,275 |
| O | 1,207.2 | 11,794 | 11,607 | 1,059.6 |

P1b 独立增量平均 C 再降约 29.9% / 27.2%，I 降约 27%，B 降约 53%。O 明显增加，
但 F 不升反降、C 明显下降，不能把 op-cache miss 增加单独判为机制失败。

## P1a + P1b：pr2 对 p6（中间构建）

### synthetic10k — `pr2-synthetic`，busy 1.37%，漂移 0.01%，有效

| 事件/次打印 | p6a | pr2a | pr2b | p6b |
| --- | ---: | ---: | ---: | ---: |
| C | 9,765,500 | 5,532,400 | 5,462,200 | 9,766,700 |
| I | 30,581,000 | 17,589,000 | 17,596,000 | 30,564,000 |
| S | 797,820 | 111,650 | 110,530 | 797,950 |
| B | 35,430 | 15,954 | 15,875 | 35,208 |
| F | 322,180 | 270,490 | 252,840 | 336,890 |
| O | 13,339 | 300,580 | 299,960 | 15,090 |

### default-bindings308 — `pr2-default`，busy 1.43%，漂移 0.79%，有效

| 事件/次打印 | p6a | pr2a | pr2b | p6b |
| --- | ---: | ---: | ---: | ---: |
| C | 362,090 | 211,030 | 211,580 | 359,260 |
| I | 1,115,900 | 647,300 | 646,330 | 1,115,400 |
| S | 29,070 | 5,260.1 | 5,066.9 | 28,769 |
| B | 1,333.1 | 603.19 | 589.62 | 1,294.0 |
| F | 12,845 | 10,731 | 10,305 | 12,082 |
| O | 1,246.3 | 11,917 | 12,018 | 1,244.2 |

### deep2499/plain — `pr2-deep-r2`，busy 0.61%，漂移 1.97%，有效

| 事件/次打印 | p6a | pr2a | pr2b | p6b |
| --- | ---: | ---: | ---: | ---: |
| C | 468,530 | 259,700 | 270,870 | 459,460 |
| I | 1,196,700 | 830,680 | 830,810 | 1,196,300 |
| S | 60,975 | 11,269 | 11,552 | 59,316 |
| B | 43.152 | 44.444 | 45.646 | 40.492 |
| F | 14,056 | 6,197.2 | 11,739 | 11,532 |
| O | 2,680.0 | 1,701.0 | 1,829.0 | 2,690.1 |

### medium512/escaped — `pr2-medium-r3`，busy 0.60%，漂移 1.17%，有效

| 事件/次打印 | p6a | pr2a | pr2b | p6b |
| --- | ---: | ---: | ---: | ---: |
| C | 104,570 | 63,827 | 62,780 | 105,790 |
| I | 264,580 | 188,550 | 188,490 | 264,780 |
| S | 12,345 | 2,138.6 | 2,034.7 | 12,310 |
| B | 28.629 | 29.250 | 28.351 | 29.638 |
| F | 4,695.4 | 3,434.8 | 2,307.3 | 5,204.3 |
| O | 915.26 | 809.60 | 799.16 | 1,083.1 |

## 最终 pr3 对 p6

### synthetic10k — `pr3-synthetic`，busy 0.61%，漂移 0.19%，有效

| 事件/次打印 | p6a | pr3a | pr3b | p6b |
| --- | ---: | ---: | ---: | ---: |
| C | 9,667,100 | 5,552,600 | 5,531,700 | 9,648,800 |
| I | 30,546,000 | 17,584,000 | 17,589,000 | 30,560,000 |
| S | 799,100 | 97,267 | 99,455 | 799,860 |
| B | 34,976 | 16,976 | 16,410 | 35,409 |
| F | 308,790 | 265,200 | 262,470 | 304,180 |
| O | 13,032 | 385,270 | 379,360 | 13,122 |

### default-bindings308 — `pr3-default`，busy 3.90%，漂移 1.58%，有效

| 事件/次打印 | p6a | pr3a | pr3b | p6b |
| --- | ---: | ---: | ---: | ---: |
| C | 365,470 | 211,830 | 213,540 | 371,240 |
| I | 1,115,900 | 647,060 | 646,940 | 1,115,200 |
| S | 28,932 | 4,922.1 | 4,904.5 | 28,799 |
| B | 1,317.6 | 597.99 | 608.66 | 1,347.7 |
| F | 13,512 | 11,301 | 11,209 | 14,215 |
| O | 1,297.2 | 15,067 | 14,778 | 1,331.1 |

### deep2499/plain — `pr3-deep-r2`，busy 0.97%，漂移 1.13%，有效

| 事件/次打印 | p6a | pr3a | pr3b | p6b |
| --- | ---: | ---: | ---: | ---: |
| C | 463,060 | 273,320 | 265,270 | 468,280 |
| I | 1,198,000 | 830,970 | 829,920 | 1,198,000 |
| S | 60,573 | 11,727 | 12,020 | 59,532 |
| B | 41.339 | 42.997 | 42.765 | 44.426 |
| F | 11,460 | 12,634 | 8,701.7 | 15,837 |
| O | 2,485.7 | 2,004.1 | 1,705.0 | 3,811.0 |

### medium512/escaped — `pr3-medium-r2`，busy 2.78%，漂移 1.10%，有效

| 事件/次打印 | p6a | pr3a | pr3b | p6b |
| --- | ---: | ---: | ---: | ---: |
| C | 102,950 | 67,511 | 65,201 | 101,830 |
| I | 264,370 | 188,470 | 188,660 | 264,410 |
| S | 12,336 | 2,283.6 | 2,238.0 | 12,271 |
| B | 27.521 | 29.116 | 29.084 | 27.517 |
| F | 3,415.5 | 4,758.2 | 3,990.8 | 3,283.8 |
| O | 920.60 | 974.61 | 903.74 | 946.25 |

最终平均 C 相比 p6：synthetic −42.6%、default −42.3%、deep −42.2%、medium −35.2%。
真实负载两个候选各自均胜过两个基线，四个 filter 都没有超过 2% 的退化，因此保留两个步骤。
medium 的 F 增加也明确保留在表中，不能以净 C 改善假装所有机制指标都改善。

## 无效轮次与试验取舍

不覆盖、不删除首次无效数据。每个目录的 `summary.txt` 有六事件全表，`sibling.txt` 有原始 ticks。

| 目录 | 状态与原因 |
| --- | --- |
| `pr1-medium` | INVALID：基线 C 104,830 / 101,130，漂移 3.66%；sibling 1.17% |
| `pr2-increment-synthetic` | INVALID：sibling 33.10%，基线 8.1711M / 13.144M，漂移 60.86% |
| `pr2-increment-synthetic-r2` | INVALID：sibling 116/1942=5.97%，虽 shell 显示 5%，仍不能通过；基线漂移 1.29% |
| `pr2-increment-synthetic-r3` | BUSY：共享 timing lock，未采样 |
| `pr2-increment-synthetic-r4` | INVALID：基线 8.1768M / 7.9908M，漂移 2.33%；sibling 1.68% |
| `pr2-deep` | INVALID：基线 485,170 / 475,190，漂移 2.10%；sibling 0.91% |
| `pr2-medium` | INVALID：基线 103,250 / 108,370，漂移 4.96%；sibling 2.74% |
| `pr2-medium-r2` | INVALID：基线 103,620 / 106,760，漂移 3.03%；sibling 0.51% |
| `criterion-real` | BUSY：共享 timing lock，未采样；下一次改用新目录 `criterion-real-r2` |
| `pr3-deep` | BUSY：共享 timing lock，未采样 |
| `pr3-medium` | BUSY：共享 timing lock，未采样 |
| `criterion-final-current` | INVALID：sibling 916/8350=10.97%；shallow escaped 与 no-groups 两项出现退化，整轮保留但不用于结论 |

仅实验这两条已批准机制，没有投机性属性或替代表示。P1a 与 P1b 均满足实测保留条件，没有撤回生产步骤。
首次黄金录制时故意使用 HASH=0；第一次 nextest 参数引号未传入 recipe 的 shell，报 `Syntax error: "(" unexpected`，
修正为用户要求的嵌套引号后运行成功。末次 Clippy 指出测试 `[b'a', b'z']` 可用 `*b"az"`，仅修正该测试写法，
再跑所有最终门禁。没有改动生产机制来规避失败。

## asm / annotate

命令：`objdump -d --no-show-raw-insn --demangle <frozen-bin>`，本目录保存 `pr1.asm`、`pr2.asm`、`pr3.asm`。
用 `nm -S -C` 核对符号大小；用 `perf annotate --stdio -i ../p6/prof-build/print-cycles.data
-s '<parser::command::arguments::CommandPrinter>::start_command'` 重读指定的同一份原始 profile，
输出保存在 `p6-start-command.annotate`（6179 个该符号样本）。

- 基线 `start_command+0xb1` 的 `vmovups -0x70(%rbp),%ymm1` 占本符号 40.51%，紧跟 `ArgsPrintFrame::new`；
  基线 `finish` annotation 中 pop 后的帧标签加载占本符号 9.57%，还要加载/拼接/回写其余字段。
  基线 `args_escape_into` annotation 的三段循环正对应集合扫描、单引号集合扫描与 printable/vis 检查。
  cycles 采样有 skid，局部百分比不是精确单指令延迟；STLI 计数与指令消失构成旁证。
- pr1 `start_args+0x79..+0xc4` 直接以 qword/byte stores 初始化 Vec 槽；没有从栈返回值进行 ymm 宽读。
  `finish` 主循环读最后一个槽并直接更新迭代器；Args string/None 路径不再减少再增加 frames.len。
  `start_command` 被正常优化内联，未通过额外 inline 属性迫使编译器这样做。
- pr2 `args_escape_into` 从原来的约 786 B 增到 **2972 B**（`0xb9c`）：LLVM 自动把查表 reduction
  展开为 16/128 B 的标量索引加载加 `vpinsrb`/`vpor`，短词走 `movzbl; or table[index]`。
  并非硬件 byte gather，也不是本任务手写 SIMD。这样确实减少三次扫描与大量分支，但代码更大，
  对应真实负载 O 上升到约 0.30M/次，独立增量约 24 倍；仍省约 6.57M 指令和 2.34M cycles/次。
  不把 O 变差等同于净性能变差，也不添加未经批准/测量的向量化控制或 inline 属性。
- pr3 的 `start_args/list/finish` 相比 pr2 各平移 **48 B**，`args_escape_into` 平移 **64 B**，
  四个符号大小都不变（571 / 189 / 1897 / 2972 B）。pr3 真实 synthetic O 约 0.38M，比 pr2 的约 0.30M
  再增约 27%，但有效 C 仍约 5.54M（pr2 约 5.50M），机制收益大于这一布局差异。
  没有仅凭地址平移断言具体 op-cache 冲突映射，更没有把两个二进制混为同一性能身份。

## Criterion

按脚本 header，拆为 `^print-real/` 与 `^print-current/` 两次运行，每次上限 235 s。
真实负载与生命周期控制组都对同一对冻结二进制使用相同 Criterion 配置（30 samples），
输出目录固定在本目录，持相同 timing lock。中间 pr2 的数据保留在 `criterion-real-r2`、`criterion-current`：
真实 synthetic 2.8807 → 1.6056 ms，default 105.39 → 61.191 µs；12 个 print-current 均改善。
最终命令：

```sh
timeout 235 bash _ref/progress/cmd-pipeline-perf/script/compare.sh \
  _ref/progress/cmd-pipeline-perf/evidence/p8-print/criterion-final-real \
  p6=$PWD/_ref/progress/cmd-pipeline-perf/evidence/p6/parser-p6 \
  pr=$PWD/_ref/progress/cmd-pipeline-perf/evidence/p8-print/parser-pr3 '^print-real/'
# print-current 第一次 sibling 干扰；同命令用新目录 criterion-final-current-r2 重跑。
# filter 为 '^print-current/'，保留初次目录 criterion-final-current。
```

最终 real：sibling 17/1648=1.03%。最终 current-r2：252/8019=3.14%。
下面为脚本输出的点估计，置信区间与 30 samples 原始数据均在相应 Criterion 目录；
Criterion 是 A→B 微基准补充，不冒充 ABBA PMU 或完整产品验收。

| 负载 | p6 | 最终 pr3 |
| --- | ---: | ---: |
| print-real/default-bindings308 | 105.94 µs | 60.103 µs |
| print-real/synthetic10k | 2.8640 ms | 1.6105 ms |
| print-current/deep2499/plain | 134.52 µs | 74.646 µs |
| print-current/deep2499/escaped | 134.30 µs | 74.311 µs |
| print-current/deep2499/no-groups | 134.18 µs | 74.682 µs |
| print-current/deep2499/escaped-no-groups | 134.45 µs | 74.381 µs |
| print-current/medium512/plain | 31.540 µs | 17.470 µs |
| print-current/medium512/escaped | 29.319 µs | 17.343 µs |
| print-current/medium512/no-groups | 31.072 µs | 17.570 µs |
| print-current/medium512/escaped-no-groups | 32.307 µs | 17.729 µs |
| print-current/shallow64/plain | 4.1131 µs | 2.5767 µs |
| print-current/shallow64/escaped | 4.0863 µs | 2.4878 µs |
| print-current/shallow64/no-groups | 4.1003 µs | 2.5231 µs |
| print-current/shallow64/escaped-no-groups | 4.0135 µs | 2.5954 µs |

最终全部 14 项改善，current 点估计降低约 35%–45%。首次被 SMT 干扰的 Criterion 原样保留，未以重跑覆盖。

## 最终门禁

所有检查使用上述私有 target / taskset；实际命令与日志：

| 命令 | 结果 / 证据 |
| --- | --- |
| `just check-lib` | PASS，`check-lib-final.log` |
| `just test-lib -E "'test(/command::/) \| test(/config::/) \| test(/ui::/) \| test(/mux::/) \| test(/app::/) \| test(/format::/) \| test(/deep_stack/)'"` | **1470/1470 PASS**，`test-lib-final.log` |
| `just test` | **2452/2452 PASS**，doctest 0/0，`test-final.log` |
| `just check-parser-bench` | PASS，`check-parser-bench-final.log` |
| `just typecheck` | PASS，`typecheck-final.log` |
| `just lint-files src/command/arguments.rs` | PASS，`lint-files-final.log`；首次诊断保留 `lint-files.log` |
| `just --command rustfmt --edition 2024 --config skip_children=true src/command/arguments.rs` | PASS，仅本文件；另跑同参数 `--check` PASS |
| LSP diagnostics `arguments.rs` | 最终无诊断 |

本任务新增 1 个测试。实测总数比给定基线 1467/2449 多 3；不把共享树的其余 +2 归为本任务新增。
最终测试包含 `escape_append::{equivalent,home_prefix,printed_words,golden_printer_corpus}`，
以及下列三份不变的 transcript：

| 测试 | 冻结哈希 |
| --- | --- |
| `command::arguments::tests::snapshot::recorded_transcript_unchanged` | `15_248_573_545_854_796_605` |
| `command::cmd::tests::snapshot::parse_print_copy_and_list_operations_match_the_recorded_transcript` | `7_502_695_116_266_572_114` |
| `command::parser::tests::snapshot::parses_match_the_recorded_transcript` | `8_597_205_528_742_223_290` |

未另跑 `just verify --full`/上游 151 项：此次范围为打印热路径，按任务指定的门禁执行；不声称产品完整兼容验收。
清理完成：按相同私有 target / taskset 运行一次 `timeout 120 just agent-target-clean printer`，退出 0，
随后检查该目录不存在；删除 `_ref/tmp/printer-build.log`。证据、首次无效数据与全部只读冻结二进制保留。
清理后再次核对 `arguments.rs` 与最终 pr3 SHA-256，均与本报告记录一致。没有提交或暂存代码。
