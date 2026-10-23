# flag 识别掩码与 quiet-path 打印优化

## 结论

**KEEP：保留 D2' 与 D8 的合并候选。** 按预先登记的外部原因剔除规则，Criterion 与计数实验各尝试 8 块、各有 7 块有效；不追加轮次。

- `load-real/default-bindings308`：**−1.01%**，95% CI **[−1.27%, −0.75%]**。
- `load-real/synthetic10k`：**−0.60%**，95% CI **[−1.17%, −0.04%]**。
- 两项 load 均值为负，且两项区间均低于 0；其余实测组的区间上界均低于 +2%，满足 keep rule。
- build 两项分别 **−1.77% / −1.15%**；计数窗口的指令 **−2.58%**，cycles **+0.98%**、区间跨 0。硬件窗口包括 setup/drop，不与 Criterion 的 build 计时混算。
- 最终指定域测试 **1487/1487 PASS**（1482 个基线测试 + 5 个新增测试），源码规则 **14/14 PASS**。

限制：不是“8/8 完整测量”；缺失块及原因见下文。D2' 与 D8 同时进入本候选，不能从这组实验分别估计二者收益。

## 设计与阅读路径

### 模板是唯一事实源

`FlagRules::new(&CStr)` 是 const fn，由现有模板生成三个 `u128`：`known`、`takes_value`、`optional_value`。

- 只为 ASCII alphanumeric 字节置位；模板中的 `:`、`?`、标点及高位字节不会成为可接受的 flag。
- 同一 flag 只采用模板中第一次出现的位置，保持原 `position` 查找的语义，即使后续重复项带不同的冒号也不覆盖。
- 第一个紧邻冒号表示带值，第二个紧邻冒号表示可选值；不改变 value 消费逻辑。
- validity 使用编译时生成的 ASCII alphanumeric 位图。逐字符仍先处理 `?`，再判断 validity，再判断 known，最后判断 value 规则。
- 移位先限于 0..127，再独立拒绝高位字节，避免非 ASCII 字节别名到可接受 flag；覆盖了全部 256 字节。

### 在注册表边界预计算，不迁移 202 个 literal

选择 `CMD_TABLE` 的 const 编译视图，而不是给 `ArgumentParseSpec` 增加必须由每个 literal 填入的字段：

1. `REGISTERED_COMMANDS` 由原 `CMD_TABLE` const 构造，每条记录包含原 `CommandEntry` 引用与派生掩码。
2. 既有 spelling 缓存保存注册记录引用；缩写与拒绝仍按原表序规则处理。
3. 生产 `Command::parse_entry` 返回 `(entry, rules)`，供原地 `parse_append` 和现有共享测试入口使用；测试入口不直接读新增私有字段。
4. `ArgumentParseSpec::parse_into` 接收预计算规则，`flags` 对每个字符只做有界位运算，不再扫描模板或读取冒号。

全部 **202 处 spec 声明保持原样**，`Command`、`CommandEntry` 和 `ArgumentParseSpec` 的字段布局不变；不新增每个解析结果的状态、额外哈希查找、依赖、unsafe、target-cpu 或运行时 CPU 分派。

预计算覆盖注册表中的 **92 条根命令**。非注册 spec 的现有 `ArgumentParseSpec::parse` 入口（例如 copy-mode 的局部 spec）每次 parse 派生一次掩码，再共用同一个解析实现；没有宣称这些入口也已 const 预计算，亦未对它们单独测量。其逐 flag 识别同样为 O(1)。

阅读路径：原命令模板 → const 注册记录 → 名称解析同时取得 entry/rules → 原地参数解析 → 位图规则 → 原有 value 消费。

### verbose 打印

`ListBuilder::start_command` 与 `finish` 的调用点直接检查 `item` 和 `VERBOSE`；只有两者满足才构造 group slice 并调用打印。
`Context::print_group` 显式接收 `QueueItemId`，标记 `#[cold]`、`#[inline(never)]`；quiet path 不再调用它，verbose 输出内容和行号保持。

## 本任务修改的文件

| 文件 | 修改 |
| --- | --- |
| `src/command/arguments.rs` | const 掩码、O(1) flag 规则查询、parse 入口规则传递、5 个定向测试 |
| `src/command/cmd.rs` | const 注册视图、spelling/表序 lookup 携带规则、生产与测试解析入口接线、必要的 lookup 测试适配 |
| `src/command/parser/tree.rs` | 调用点 guard、cold/out-of-line verbose 打印 |
| 本目录 `report.md` | 本次设计、门禁和性能证据 |

这是已有脏工作区上的增量修改；没有回滚既有优化，没有改 spec literal、冻结 OLD fixture、AGENTS.md 或另一 agent 的 pin tree，没有 stage/commit/reset/stash/checkout/restore。

## TDD 与功能验证

先添加 `arguments.rs::tests::flag_rules` 的 5 个短名测试：

- `bytes`：空/异常模板与全部 256 字节，精确区分 Usage、FlagInvalid、FlagUnknown。
- `order`：混合 flag group 的首个错误优先级，以及带值 flag 的后缀不再按 flag 验证。
- `first`：重复模板项采用首个值规则。
- `values`：必需/可选值、`--`、负数、空串、高位字节、非字符串拒绝及消费边界。
- `registry`：92 × 256 = **23,552** 个注册入口/直接 spec 入口对照，比较成功参数和错误 code/message。

原实现先运行上述测试及既有 `verbose_queue`：**6/6 PASS**；本任务为保行为优化，没有制造虚假的语义失败。
实现后定向 `arguments/cmd/tree`：**101/101 PASS**，最后一次实际源码修正后再次 **101/101 PASS**。

最终 gate 使用 `taskset -c 8-47,56-95`、默认 `target/`，均有显式有界 timeout。格式只处理本任务三处源文件。

| 命令 | 最终结果 | 证据 |
| --- | --- | --- |
| `just --command rustfmt --edition 2024 --config skip_children=true <三处源文件>`，随后同命令加 `--check` | PASS | 两条命令 exit 0 |
| `just check-lib` | PASS，0 诊断 | `gate-check-lib-ready.log` |
| `just typecheck` | PASS，全部 targets | `gate-typecheck-ready.log` |
| `just check-parser-bench` | PASS | `gate-check-parser-bench-ready.log` |
| `just lint-files src/command/arguments.rs src/command/cmd.rs src/command/parser/tree.rs` | PASS，clean | `gate-lint-files-ready.log` |
| `just test-lib -E "'test(/command::/) \| test(/config::/) \| test(/ui::/) \| test(/mux::/) \| test(/app::/) \| test(/format::/) \| test(/deep_stack/)'"` | **1487 PASS，917 skipped** | `gate-test-lib-ready.log` |
| `timeout 120 python3 tests/source/check.py` | **14/14 PASS，0 new** | `gate-source-final.log` |
| 三处文件 LSP diagnostics | PASS，无诊断 | 最终源码状态的实际工具返回 |
| 只读 `git diff --check`（仅三处源文件） | PASS | exit 0 |
| `sha256sum --check sha256.txt` | PASS，源文件与冻结对象均未变 | 5/5 成功 |

首次定向测试调用缺少 just 展开所需的内层 shell 引号，未启动测试；修正调用后才取得 6/6 的 TDD 基线。
初次门禁有两轮真实源码修正，首次失败和日志均保留：

1. Clippy 的两条 byte-char-slice 告警：仅将新增测试的 `[b't', b'o']` 改为 `*b"to"`。
2. `test-backdoors` 的两条新增发现：共享测试入口不再读取注册记录的 `.entry/.flag_rules`，改由生产 `parse_entry` 返回 pair。

未加豁免。修正后重新验证最终源码，因此门禁调用总次数并非各一次；`*-ready.log` 与 `gate-source-final.log` 是最终通过记录。
首次源码规则的具体发现另存 `gate-source-findings.txt`；本任务创建的两个 `soma-source-*` 目录均已删除，`script/__pycache__` 已删除。

未运行 `just verify --full`、全部 all-features/集成测试或新增 CLI/PTY 场景：本轮按指定 parser 优化门禁交付，不将上述测试或性能预检声称为全产品验收。

## 冻结身份

构建命令：

```sh
env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS taskset -c 8-47,56-95 \
  timeout --signal=TERM --kill-after=2s 230s just bench-parser --no-run
```

`build.log` 确认实际 executable 为 `target/release/build/soma/7aa08e582444b18d/out/parser-7aa08e582444b18d`。
复制为本目录 `parser-d2`，权限 **555**；未改 Cargo/global 编译配置、未启停 sccache。

| 对象 | SHA-256 |
| --- | --- |
| `p9/parser-p9` | `be889709084714a358f4d079802dcc7fe43695f64d077e4873eec6b5f701e291` |
| `p13-d2/parser-d2` | `8fc7b4294490454d73c190e8bd5f0a897fb86403d35636882eba2301d408455d` |
| `arguments.rs` | `79797ed258d227fc1941d78e82025cdd37f56a8474ac9608dbf576094c7cc198` |
| `cmd.rs` | `255560f13113a741b0f94d56fa522121ea7e01a601673580045d371d34356ff3` |
| `parser/tree.rs` | `8f2ab80adfc89db8c18f26a71f4cfec443e77804fae18a894be0167790537578` |

## 固定轮数与异常处理

使用既有 `blocks.sh`，CPU **7**、SMT sibling **55**，不改变 Criterion samples/warmup/measurement。

- Criterion：索引 **1..8**，奇数 base→candidate，偶数 candidate→base；指定 load/build/两项 descent filter。
- 计数：索引 **1..8**，每次 profile **4 秒**，`^build-real/synthetic10k$`，奇数 ABBA、偶数 BAAB。
- 分析：`blocks.py <out> --max-sibling 50`，按块对数比、块间 95% t 区间，不按单进程 Criterion CI 或计数好坏筛样本。

Criterion **block-8** 和计数 **block-2** 在与另一实验共享 CPU7 锁时触及外层 58 秒时限。
嵌套的有界 worker 后来完成了内部输出，但父进程已退出，没有写出 `sibling.txt`；`blocks.py` 按 **no sibling ticks** 自动剔除二者。
观察到另一实验的 `p14-a3/crit` 进程正在使用同一测量锁/CPU，未终止或修改它。没有补造 sibling 记录、重新使用已有目录或追加索引。

计数块 **3..8** 的外层时限改为 **113 秒**，每个前台命令最多两块，以覆盖最长 60 秒锁等待加约 20 秒计数时间；4 秒测量窗口、顺序和事件未变。
有效 Criterion 块的 sibling 为约 **4.6..13.0‰**，有效计数块约 **2.0..26.2‰**，均低于 50‰。
因此两张结果表均是 **8 attempted / 7 valid / 1 excluded**，不是补轮后的精选结果。

## Criterion：blocks.py 结果

原始输出：`crit-table.txt`；逐轮 JSON、stdout/stderr、trace 保存在 `crit/block-*`。

| metric | n | change | 95% CI | block sd |
| --- | ---: | ---: | --- | ---: |
| build-real/default-bindings308 | 7 | −1.77% | [−2.68%, −0.85%] | 1.01% |
| build-real/synthetic10k | 7 | −1.15% | [−1.96%, −0.34%] | 0.89% |
| lex-grammar-ast/default-bindings308/descent | 7 | −0.24% | [−1.45%, +0.98%] | 1.32% |
| lex-grammar-ast/synthetic10k/descent | 7 | −0.23% | [−1.38%, +0.93%] | 1.25% |
| load-real/default-bindings308 | 7 | −1.01% | [−1.27%, −0.75%] | 0.28% |
| load-real/synthetic10k | 7 | −0.60% | [−1.17%, −0.04%] | 0.61% |

`excluded block-8: no sibling ticks`。其他实测组最大区间上界为 **+0.98%**，低于 +2%；没有测 print/copy/drop，不能据此声称它们性能无退化。

## 机制：blocks.py 结果

原始输出：`stat-table.txt`；perf CSV、preflight 与 trace 保存在 `stat-build/block-*`。

| metric | n | change | 95% CI | block sd | A1/A2 sd |
| --- | ---: | ---: | --- | ---: | ---: |
| branch-misses:u | 7 | −0.87% | [−2.85%, +1.15%] | 2.18% | 0.77% |
| context-switches | 1 | −21.30% | n/a | n/a | 102.29% |
| cycles:u | 7 | +0.98% | [−0.14%, +2.12%] | 1.21% | 0.73% |
| de_dis_uop_queue_empty_di0:u | 7 | +8.77% | [−0.30%, +18.67%] | 9.42% | 4.46% |
| instructions:u | 7 | −2.58% | [−2.58%, −2.58%] | 0.00% | 0.00% |
| ls_bad_status2.stli_other:u | 7 | +5.45% | [+4.50%, +6.42%] | 0.98% | 0.99% |
| page-faults | 3 | −11.27% | [−89.21%, +629.73%] | 84.82% | 105.33% |
| task-clock | 7 | +0.94% | [−0.19%, +2.07%] | 1.21% | 0.96% |

`excluded block-2: no sibling ticks`。零/负的基线扣除软件计数不能取对数，部分 metric 的 n 因而更小；不解读它们的性能方向。

## 原因分析与代价

1. **算法机制有效，但不是单条机器指令。** 模板扫描与逐字符冒号访问被移到 const 构造，计数窗口指令由约 **109.28M → 106.46M/iteration**（block-1），全有效块为 −2.58%。
2. **收益有限且伴随 codegen 代价。** `u128` 位运算和额外规则参数不意味着 hot function 必然缩小：`parse_into` 从 **3662 → 4441 B**，增加 **779 B**；总 `.text` 从 **5,831,360 → 5,831,808 B**，增加 **448 B**。STLI 上升 +5.45%，前端队列空计数上升的 CI 跨 0。不能用指令下降推导 cycles 必然下降。
3. **固定元数据代价很小且不进入每个结果。** `REGISTERED_COMMANDS` 的实际符号大小为 **5888 B**（92 × 64）；`.data.rel.ro` 增加 **5896 B**，动态重定位 section 增加 **2208 B**。没有扩大 `Command`，没有增加 flag 热路径的分配或查找。
4. **D8 的 quiet call 被移除。** `print_group` 从 **1829 → 1798 B**，打印留在冷函数，两个调用点先检查 guard；既有精确 verbose 输出测试通过。
5. **不混淆测量边界。** stat 使用既有 `Context::parse` probe 做每轮分母，窗口覆盖 profile 循环及 setup/drop；Criterion build 排除 lexer/grammar、setup 和返回树析构。故 stat cycles 的 +0.98% 不能替代主判据，也不能证明 Criterion build 退化。原始 counter 与负面结果完整保留。

大小与符号证据：`size.txt`、`symbols-p9.txt`、`symbols-d2.txt`，由实际 `size -A` 和 `nm -C -S --size-sort` 取得。
本轮满足主判据，没有运行调整变体，也没有追加测量或作 perf annotate 因果定位；STLI/布局对 cycles 的具体贡献尚未分解，不把相关性写成已证实根因。

## 交付状态

- 完成文件：三处源文件与本报告；半完成文件：无。
- 功能/指定门禁：**通过**；性能：按有效块和预注册规则 **KEEP**，明确保留缺失块限制。
- 阅读路径：已对齐；未扩展到非注册 spec 的 const 缓存或其他优化候选。
- 可交给 git-ops：**是，技术就绪；不是提交授权**。工作区原有改动需继续按任务 hunk 保护。
