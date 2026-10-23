# A3 有界原型：字节 arena raw AST

## 结论

**Verdict：uncertain，不晋级，不合入主树。** 功能门禁通过，表示压缩和解析侧机制成立，但预注册主测量只有
1 个有效轮次，不能计算 95% CI，不能证明 `load-real` 均值 ≤ −5%、区间上界 < −2.5%。唯一有效轮次的
default load 为 **+0.87%**，synthetic load 为 **−1.93%**，点估计也没有达到晋级线。

8 轮全部按登记的编号尝试，没有补轮，没有把缺少 SMT 记录的轮次补造为有效数据。7 轮被 58 秒外层 timeout
截断，按原分析脚本排除；原始 Criterion JSON、日志和不完整目录均保留。解析/构建机制计数分别完成 8 块，
其中解析 8/8 有效、构建 7/8 有效。

交付物为 `a3.patch` 和本报告；源代码只在 `pin/a3` 修改，未修改主树源码、`lines9` 或 `gram`，没有 Git 写操作。

## 基线与构建身份

- 日期：2026-10-06；Linux x86_64，AMD EPYC 7R13，96 logical CPUs，SMT=2。
- tmux 契约基线：`e880cf63e0a9fe095d7c5d313761520fb1a8653c`（`next-3.9`）。本实验的实现对照为
  `pipeline-p9`，不是最新主树，也没有混入另一路 D2/D8 改动。
- 工具链：`nightly-2026-09-24`，rustc `1.100.0-nightly (6eeff9a52 2026-09-23)`，LLVM 23.1.1。
- bench profile：opt-level=3，thin LTO，codegen-units=1；Criterion 0.8.2，30 samples，warmup 1 s，measurement 2 s。
- 同路径编译：`_ref/tmp/pin/a3`；私有 target：`_ref/tmp/target/a3`。先编译未修改基线并冻结，后修改、编译并冻结候选。
- 编译 CPU：`8-47,56-95`；主测量和 stat CPU=7、SMT sibling=55；诊断 perf record CPU=24。
- 未新增依赖、unsafe、target-cpu 配置、runtime dispatch 或单项 `#[cfg(test)]`。

二进制 SHA-256（文件均已 `chmod a-w`，完整记录见 `sha256.txt`）：

| 二进制 | SHA-256 |
| --- | --- |
| `parser-base` | `64107c843ccbfa5758d7b21d9e50dea8fb1ed8d174e586e128408dd20471f22f` |
| `parser-a3` | `b54e90842b3b223e8d6b61266c0024c39cf720a5dc3da4b0fda2223ecebebc6a` |

指定的构建命令原样清空 `RUSTFLAGS` / `CARGO_ENCODED_RUSTFLAGS` 并设置 `RUSTC_WRAPPER=`；没有启停 sccache。
但这并不屏蔽全局 Cargo 配置：本机 `~/.cargo/config.toml` 仍有 `target-cpu=native` 和 frame pointer / lld
选项，两边同样继承。本实验没有调整这些选项，结果不是 generic CPU 构建结果。

另一个继承的测量限制：harness=false bench 使用 `cfg(test)`，固定 p9 的 `process::tests::ForkAwareTestAllocator`
会对分配作原子计数；候选 `annotate-window.txt` 可见 `lock incq ... ALLOCATIONS`。Criterion 主测量没有添加 perf
probe 或本次插桩，但不能把此既有 bench 说成完全没有测试分配器开销的产品二进制。本实验未改该测量边界。

## 设计决定

### 字节归属与物化

1. `Lexer` 持有一个 `ByteArena(Vec<u8>)`。buffer 按源长度预留，file 按读取增长；解析成功时将 arena 移交
   `ParseTree`，没有每词独立所有权或引用计数。
2. `Token::{Word,Assignment,Format}` 和 raw AST 的 `Word` 使用 `Range<u32>`。lexer 仍在原路径完成引号删除、
   转义、变量和 home 展开，词法输出仍在首个 NUL 处截断。`%` 关键字不必存进 arena，数字 `%` 词和条件 format 会存。
3. 赋值长度检查、environment put 和 `%if` format 展开直接借 arena 字节，仍在原来的 shift / reduction 时点执行；
   没有把 build 提前，也没有整行预词法。
4. build 每次消费一个 raw word 时才执行一次 `ArgString::from_window(arena_suffix, logical_length)`。
   **不是**将精确 word slice 交给构造器：后面的 arena 字节作为可读 slack，保留固定 23 字节窗口路径。
   `arg_string.rs` 无须改动，打印/克隆仍使用原有 `ArgString`。
5. `split_arguments` 接收的 argv 已是值，不重新词法化。字符串先沿用原来的末尾 `;` / `\;` 规则，再存 byte range；
   已建 `Rc<CmdList>` 放入 `Vec<Option<Rc<CmdList>>>` 旁表，raw 参数只存 `usize` 索引，build 时 `take`，保留共享身份。
   特别注意：**已建 argv 字符串**原本可以保留内嵌 NUL；此入口不能套用 lexer 的 NUL 截断，否则会改变参数结构。
   新增 `argv_bytes` 测试锁住这一现有契约。

### 丢弃、别名和上限

- `CommandScope::discard` 只截断 AST。arena 保持 append-only；被丢弃分支、赋值和条件的字节可留到本次 parse 结束。
- 别名拼接除了 command/argument 偏移外，还重定位 byte offset 和已建列表旁表索引。调用方 extra words 保留自己的
  byte range；尾部 fallback 搬运仍正确。既有嵌套/重复别名测试保留，新增旁表拼接身份测试。
- 为避免 `Commands(Range<usize>)` 继续撑大 raw enum，raw block 边也压成 `Range<u32>`；遍历边界再转 `usize`。
  `ParseCommand.words`、root 和旁表索引仍为 `usize`。
- byte arena 总长度（包括保留的丢弃字节、条件字节、别名并入字节）最多 `u32::MAX`。append 与 alias append
  **在写入和重定位前**用 checked addition / `TryFrom` 检查，超限走明确 fatal：
  `parser byte arena exceeds u32 offsets`，不静默截断或回绕。
- compact block end / alias command arena 超限同样 fatal：`parser command arena exceeds u32 offsets`。
  这是原型新增的明确容量上限，不是无上限兼容性承诺。
- 语法错误、未知命令与别名解析、赋值副作用、块末行号向父命令传播均保留既有顺序。没有修改错误表示或增加吞错 fallback。

### 实际布局

由同路径 library tests 的 `size_of` 断言与 TRACE 验证，不按源码猜大小：

| 类型 | p9 baseline | A3 | 变化 |
| --- | ---: | ---: | ---: |
| `ParseArgument` | 24 B | 16 B | −33.3% |
| `Token` | 32 B | 12 B | −62.5% |
| `ArgValue` | 24 B | 24 B | 不变 |
| `CommandBuilder` | 40 B | 40 B | 不变 |
| `ListBuilder` | 40 B | 40 B | 不变 |

A3 的 `needs_drop::<ParseArgument>()` 与 `needs_drop::<Token>()` 都是 false。真正拥有列表的旁表仍需 drop；这是
argv 边界的所有权，不再附着到每个 raw 参数槽位。baseline Token 的 32 B 由 baseline layout 测试断言实际通过确认。

## 改动与功能门禁

`a3.patch` 仅含四个文件：

- `src/command/parser/tree.rs`：arena、紧凑 raw 参数、旁表、别名重定位、build 物化和回归测试。
- `src/command/parser/lexer.rs`：token 产出区间；词法字节语义不变。
- `src/command/parser/grammar.rs`：按区间借词执行动作、成功时移交 arena、测试读表示适配。
- `benches/parser/descent.rs`：独立拓扑预检读取 byte range；计时 routine 和 workload 不变。

`mod.rs`、`arg_string.rs` 未修改。lexer 内继承的单函数 `cfg(test) with_capacity` 改为生产 `from_reader` 构造，
以模块测试传入小容量 reader；没有新增测试后门。固定快照在 `cmd.rs::Command::parse` 还存在另一处既有单函数
`cfg(test)`，不在本补丁中扩大范围修它；本补丁的新增/修改测试门控遵循 module-only。

| 检查 | 结果 | 证据 |
| --- | --- | --- |
| 未修改基线 parser tests | **71/71** | `gate-base.log` |
| A3 `just check-lib` | PASS | `gate-final-r3.log` |
| A3 `just check-parser-bench` | PASS | 同上 |
| A3 `just test-lib -E "'test(/command::parser::/)'"` | **75/75** | 同上 |
| A3 `just test-lib -E "'test(/command::/)'"` | **358/358** | 同上 |
| `just fmt-check` | PASS | 同上 |
| `just lint-files src/command/parser src/command/arg_string.rs benches/parser/descent.rs` | clean | 同上 |
| 候选 bench `--test '^(load-real|build-real|lex-grammar-ast)/'` | **18 项成功**；全 7 个 parser workload 拓扑/字节预检一致 | `smoke.log`、`smoke/preflight.txt` |
| patch 对未改 `lines9` 的只读 apply check | PASS | `git apply --check --directory=_ref/tmp/pin/lines9 a3.patch` |

输入预计 baseline 为 75，但 `pipeline-p9` / untouched `lines9` 实际为 71；没有从主树复制后续四个测试凑基线数。
A3 新增四项：offset 极值、窗口物化/slack、argv NUL 字节、alias 旁表身份。其余既有测试仅适配内部表示，
不改用户行为期望。既有 transcript、assignment/%if、别名块/分组/行号、不同 file chunk、NUL/equals、stack limit
及错误优先级测试均通过。

首次实现验证有一处测试 `BStr::as_ref` 类型推断错误；修正后测试通过。定向 Clippy 再发现三处新增 needless borrow，
去掉后格式检查发现少一个尾逗号；最终格式化并复验全部门禁通过。失败日志原样保留，不以重跑覆盖。
额外构建和命令尝试也记录在交付说明中：最初 `agent-target` 的种子复制被 30 秒 timeout 截断；从仓库根重新调用
recipe 后正常返回路径，Cargo 自行补齐需要的产物，没有清 target 或操作 sccache。一次在 pin 内误调用 `agent-target`
因不存在 pin-local `target/debug` 失败，没有改源码。一次 nextest filter 只用一层 shell 引号被 recipe shell 拒绝，
随后使用用户给定的双层引号形式。

这是性能原型，不是产品合并验收：没有跑 `just verify --full`、完整上游回归、额外随机差分、Miri 或实际 PTY；没有
启动 server。LSP 未为 pin 启动独立 client，以免其隐式构建落入主 target；以 pin 的 compiler / Clippy 诊断完成验证。

## 预注册主测量

原样调用 `blocks.sh crit`，编号 1..8，奇偶轮交替 AB/BA；每轮外层 `timeout 58s`，每次前台不超过 4 轮。
filter 原样为 `^load-real/`、`^build-real/`、
`^lex-grammar-ast/(default-bindings308|synthetic10k|long-args9996)/descent`。
分析为 `blocks.py crit --max-sibling 50`，使用块间 log ratio / Student t 95% CI，不利用单个 Criterion 内部 CI 充当轮间 CI。

`criterion-analysis.txt` 的正式结果：

| 组 | 有效 n | baseline | A3 | 变化 | 轮间 95% CI |
| --- | ---: | ---: | ---: | ---: | --- |
| load default-bindings308 | 1 | 325.23 µs | 328.04 µs | **+0.87%** | 不可计算 |
| load synthetic10k | 1 | 8.7024 ms | 8.5343 ms | **−1.93%** | 不可计算 |
| build default-bindings308 | 1 | 157.72 µs | 171.31 µs | +8.61% | 不可计算 |
| build synthetic10k | 1 | 3.8496 ms | 4.3177 ms | +12.16% | 不可计算 |
| parse default-bindings308 | 1 | 159.99 µs | 137.46 µs | −14.08% | 不可计算 |
| parse synthetic10k | 1 | 4.7828 ms | 4.2247 ms | −11.67% | 不可计算 |
| parse long-args9996 | 1 | 192.72 µs | 169.48 µs | −12.06% | 不可计算 |

这里只列有效 block-2，其 SMT busy 为 `47/5208` ticks（9.0‰）。block 1、3、4、5、6、7、8 都缺少
`sibling.txt`，不纳入统计；它们的完整或部分 paired estimates 只作为原始记录，不能被拿来填充 CI。

超时的可复现证据不是“机器噪声很大”的猜测。例如 block-3 的目录 birth 为 18:51:08.082，内层 trace birth 为
18:51:19.530，即等锁/启动约 11.45 s；内层 compare 完成于 18:52:11.803（自身约 52.27 s），总计约 63.72 s。
58 s 外层预算包含了锁等待。嵌套 timeout 的内层进程组可继续把 compare 日志写完，但被终止的 blocks 父脚本无法
记录结束 SMT ticks。随后各轮继续经共享锁串行，不修改协议、不补做被删失轮次。不能仅因出现 `summary.txt` 就认定
整块有效。若要再次判定，需调用方先登记把锁等待与计时预算分开的新实验，而不是给本实验追加轮次。

## 机制计数

使用原 `blocks.sh stat`，parse 与 build 各 8 块，4 s profile-time，ABBA / BAAB 交替；每块前台外层限 110 s，
每次前台两块，继续使用 CPU=7/sibling=55、50‰ 排除线。stat 事件保持脚本默认，分母保持默认每迭代一次
`Context::parse` probe；未按不利计数排除块。

| synthetic10k 计数窗口 | 指标 | 有效 n | 变化 | 95% CI |
| --- | --- | ---: | ---: | --- |
| parse profile | instructions | 8 | **−14.01%** | [−14.01%, −14.01%] |
| parse profile | cycles | 8 | **−15.35%** | [−16.24%, −14.45%] |
| parse profile | STLI | 8 | **−59.27%** | [−60.46%, −58.03%] |
| parse profile | branch misses | 8 | −10.10% | [−10.66%, −9.53%] |
| parse profile | op queue empty | 8 | −12.01% | [−17.04%, −6.68%] |
| build-real profile | instructions | 7 | **−2.17%** | [−2.17%, −2.17%] |
| build-real profile | cycles | 7 | **−1.18%** | [−1.85%, −0.51%] |
| build-real profile | STLI | 7 | **−16.51%** | [−17.36%, −15.65%] |
| build-real profile | branch misses | 7 | +0.91% | [+0.48%, +1.35%] |
| build-real profile | op queue empty | 7 | **+15.50%** | [+12.66%, +18.42%] |

build block-1 SMT 为 195/1952 ticks，99.9‰，按登记规则排除，没有替补。软件事件的小差分有零值/负值，
其较少的有效 n 不作为硬件结论。详细数据见 `stat-{parse,build}-analysis.txt` 和各块 CSV。

**计数窗口限制：** parse profile 包含整个 profile loop 的 setup 和 raw AST Drop；build-real profile 还包含每迭代
一次解析 setup、build 和结果析构。probe 只改分母，不切换 PMU 窗口。因此 build-real profile 的 −1.18% **不是**
纯 build 快了 1.18%；纯 build 的有效 Criterion 轮反而是 +12.16%。同理 parse 的 stat 收益比 Criterion 更大，
包含了 raw AST drop glue 消失的收益。不能将两个跨窗口计数直接当作精确分阶段减法。

## 原因与一次调整的考虑

已证实：表示压缩确实显著减少解析侧搬运/生命周期成本，尤其 STLI；但 `ArgString` 构造只是被移到 build，
load 没有获得相同幅度的净收益。唯一有效 Criterion 轮显示纯 parse 节省约 0.56 ms，build 多约 0.47 ms，
与近乎抵消的总生命周期结果一致；阶段是在不同运行里采样，不能将相减结果视为精确 load 预测。

为了定位抵消成本，额外在 CPU 24 对 base/A3 各作一次 `sudo -n perf record -e cycles:u -F 4000`，
filter `^build-real/synthetic10k$`、profile-time 8 s，随后 `sudo -n chown -R`，从同份 perf.data 做
`perf report` 和 `perf annotate --stdio`。这两次是诊断，不是追加主测量轮次；lost samples=0，每侧约 32K cycles samples。

| Self cycles 占比（整个 build-real profile） | baseline | A3 |
| --- | ---: | ---: |
| `fill_lookahead` | 19.86% | 11.92% |
| `Context::parse` | 10.12% | 15.42% |
| `Context::build` | 8.46% | **12.36%** |
| `ArgString::from_window` | 2.73% | 1.42% |
| `__memmove_avx_unaligned_erms` | 2.15% | **3.89%** |

`profile-build-a3/annotate-build.txt` 中，物化调用 `4ebbdf` 后将结果从临时返回槽搬入 values：
`4ebb54 mov -0x220(%rbp),%rdx` 附近的 `4ebb5b lea ...` 集中 **41.78% 本函数 cycles**，约占整个 profile 的 5.16%。
这与“新物化后仍经返回临时槽→Vec，再搬一个 24 B ArgValue”的依赖/forwarding 代价相符。
cycles 采样存在 skid，不能据此把一条 LEA 宣称为 STLI 的硬件因果证明。整个 build-real profile 的前端 op queue empty
也变多，不能只看总 STLI 下降就预测晋级。

`annotate-window.txt` 仍可见短词固定读取 offset 0 的 16 B 和 offset 15 的 8 B，说明没有丢失固定窗口构造路径。
长词仍由构造器产生共享 Rc 存储；现在它先被复制进 byte arena，build 再复制到最终存储。memmove 占比上升和这条
数据路径一致，但没有单独量出每种拷贝的贡献。

**只考虑一个调整版，不实施、不测：** 将固定窗口物化安全地写入 builder 最终 value 槽位，保持构造规则唯一，
避免 sret 临时值再搬入 Vec。需验证空槽初始化是否又带来成本，并继续满足无 unsafe、一次物化、原错误顺序。
本轮主门没有足够有效样本，不能以一个新的代码布局赌运气，也不应在缺少 CI 时启动开放式胶水调优。

## 复现与交付边界

根目录准备：

```sh
timeout 30 just pin-tree a3 pipeline-p9
just agent-target a3
```

在 pin 内按同一命令构建两侧：

```sh
env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS \
  RUSTC_WRAPPER= CARGO_TARGET_DIR=/data/Work/JackDrogon/Code/Soma/_ref/tmp/target/a3 \
  taskset -c 8-47,56-95 timeout --signal=TERM --kill-after=2s 230s \
  just bench-parser --no-run
```

patch 是对 untouched `lines9` 四个文件的 `git diff --no-index`，仅规范化路径前缀为 `a/` / `b/`；没有修改原文件。
`source-sha256.txt` 保存两侧文件身份。patch 已做只读 apply check；`parser-base`、`parser-a3`、全部测量/失败目录、
profile 和报告保留在本 evidence 目录。清理只针对本次 `a3` pin / target 和指定的脚本 `__pycache__`，不清理其他 agent。

技术状态：原型和 patch 可交付，阅读路径已对齐（lexer 存字节 → grammar 执行动作/存范围 → builder 物化）。
**不可作为晋级实现交给 git-ops 合并**：主门证据不足，且本任务明确仅要求原型 patch/report，没有合并授权。

交付后清理已实际完成：从仓库根运行 `just pin-tree-clean a3` 与 `just agent-target-clean a3`，确认两个目录不存在；
指定的 `script/__pycache__` 已清理。随后在本 evidence 目录运行 `sha256sum -c sha256.txt`，两份冻结二进制均成功，
权限均为 555。首次从仓库根执行相对路径 checksum 检查因 cwd 不正确报找不到文件，切换到 evidence cwd 后验证成功；
二进制未被替换。证据、patch、报告及其他 pin 均保留。
