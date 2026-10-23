# Streaming build 有界原型

日期：2026-10-06。**结论：功能定向门禁通过，性能晋级 FAIL，不建议合入。**

主指标 `load-real` 两个负载分别退化 **+21.63%**、**+25.25%**，95% 区间均完全高于 0；不满足
“两档均值 ≤ −10%，区间上界 < −5%”的晋级线。保留原型、冻结二进制和原始证据，不追加测量轮次，未实施调整变体。

## 范围与身份

- 源码只修改 `_ref/tmp/pin/stream/` 的 `src/command/parser/{grammar,tree,mod}.rs` 和
  `src/command/cmd.rs`；未修改主树源码、lexer、参数规则、命令注册表、上游参考或 benchmark 源码。
- 基线为 HEAD `0d0bd4e`，从**同一 pin 路径、同一 target 路径**构建的冻结 `parser-base`：
  `f19640097e75ad1f1ec6e7189aa08dca7149d08acbb683fa2672a351c270981a`。
- 候选 `parser-stream`：`cd27ae80b96b2bcfd889fc1b5f523758a607446e4ae76fa3e06f3938bf789acf`，已 `chmod a-w`；
  身份追加到 `sha256.txt`。源码和补丁身份见 `source-sha256.txt`。
- `stream.patch` 是四个改动文件相对 HEAD 的 `diff -ruN`，路径前缀为 `stream-base/`、`stream/`，可用 `patch -p1`；
  已在原始 HEAD 副本上 `--dry-run --batch --fuzz=0` 检查四个文件成功。差分快照为
  `_ref/tmp/snapshots/stream-proto.patch`，对应 `stream-proto-files/` 是空目录。
- 保留 `_ref/tmp/pin/stream` 和 `_ref/tmp/target/stream`；已清理只用于本次差分的 `pipe-diff-stream` pin/target、
  用于生成补丁的 `stream-base` 副本和测量脚本的 `__pycache__`。没有 Git 写操作，没有停止或启动 sccache。

## 实际设计

`Context::parse_source` 仅在入口包含 `NO_ALIAS` 且不包含 `VERBOSE` 时选 streaming。其余调用仍整次走
`parse → build`，没有重解析；argv 仍走原构建器。基准的纯 AST adapter 直接调用 `Context::parse`，也仍走 raw-tree 路径。

新路径沿用同一个 grammar、lexer 和栈计数。每个真实列表（输入或 `{ }`）持一个活动 `ListBuilder`，条件分支不另建列表。
grammar 完成一条命令时，`Commands::step` 调用不内联的 `finish_command` 收尾，最终把待定词的
`&mut [ArgValue]` 直接传给已有 `CmdList::parse_append`。不经 `ParseArgument` 包装后再收集 `values`，不做布局强转。

已构建命令暂存于活动列表，尚未向调用方发布。`CommandScope` 保存列表长度、当前 group、原始分组行、构建游标及
“检查点之前是否已有失败”。现有 `discard` 一并撤销构建结果、候选错误和行状态。`cmd.rs` 仅新增两个 crate-private hook：
`parse_checkpoint`、`parse_rollback`，用于删除列表后缀并恢复追加 group。

子块完成时交回 `BuiltList`，携带 `Rc<CmdList>`、可选最终构建游标和候选错误；父命令的词存储旁边用扁平
`FinishedBlock` 数组记录这些元数据。父命令按参数顺序消费它们，再执行查找和参数检查。空块不推进父游标。
主 grammar 成功之前，候选构建错误不从入口返回；主输入失败直接返回它自己的诊断和 lexer 行。

### 九条护栏

| 护栏 | 实施方式与验证 |
| --- | --- |
| 1：结果与错误服从语法删除 | `CommandScope::discard` 回滚列表长度、group、行和新增失败。单独赋值清空 `;` 列表后恢复构建；`rollback` 覆盖普通错误、子块错误、保留前一行的前缀。 |
| 2：条件最终选择不同于 taken 标志 | `Condition::step` 原来的最终选择仍调用同一 `discard`，撤销非最终分支的构建产物和错误；赋值仍只由原 `assign` 控制，不回滚。`selection`、`outer` 覆盖相关区别。 |
| 3：主输入错误优先且效果截止 | 构建错误记录在活动列表，不中断读取；主输入仍在原 grammar 首次失败处停止。`syntax`、`source_errors` 检查语法、lexer、环境长度错误优先及后续变量未生效；`depth` 检查栈上限。 |
| 4：别名先于块构建 | 本轮不把别名接入 streaming；入口没有 `NO_ALIAS` 时仍用原两阶段路径。原别名测试和差分通过，不新增混合别名机制。 |
| 5：深度优先保留顺序决定首错 | 子块在父查找之前完成；父按参数顺序读取子块元数据，传播第一个保留失败。已有父级失败不被后续子块失败替换。`cursors` 检查 child 错误先于 parent、later；最终分支删除由护栏 1/2 保证。 |
| 6：三个行游标分离 | grammar 原始行仍来自结束命令的 lookahead；共享 `ListBuilder::start_command` 用它分组。子块 `cursor` 只推进构建行；发布成功或构建失败时返回相应构建游标，主输入失败返回 lexer 行。`cursors`、`comment`、`effects` 覆盖空块、父/尾命令、注释与失败位置。 |
| 7：PARSE_ONLY 仍构建 | streaming 的选择不排除 `PARSE_ONLY`，照常调用 `parse_append`；原 `assign` 仍禁止其赋值。`parse_only` 固定第二行 unknown command 与环境不变，`load-real` 也实际构建完整产物。 |
| 8：VERBOSE 截止事件 | 有 `VERBOSE` 时整次退回原路径，不做预打印或日志 journal。既有 `verbose_queue`、config verbose 测试通过；本轮未改其事件机制。 |
| 9：深度与销毁 | 原 Bison 等效栈计数保持；新增数组和帧是扁平存储，块所有权经现有 `CmdList` 迭代 Drop 释放。`depth` 在 2 MiB 线程上覆盖 2499 层成功、深层构建错误、完整深子树后的语法错误、2500 层超限；既有 `deep_stack` 测试也通过。 |

无新依赖，无新增 unsafe。未实施 VERBOSE journal、混合别名、argv 优化或 debug 日志顺序兼容。

## 测试与门禁

先只新增 `parser::tests::stream` 的 11 个测试，**生产实现未修改时**以两阶段路径跑过 **11/11**；
Nextest run ID 为 `cf77c92d-960e-494e-adff-8fabba600d03`。实施后同组再次 **11/11**，run ID 为
`44fb21aa-e89a-4703-ace2-7042ed8bc6cf`。

新增测试：`syntax`、`effects`、`rollback`、`selection`、`outer`、`cursors`、`comment`、`parse_only`、`callbacks`、
`source_errors`、`depth`。每项均测试默认 flags、`NO_ALIAS`、`NO_ALIAS | ONE_GROUP`；`parse_only` 另外加 `PARSE_ONLY`。
包含 plain/escaped 打印、输入 flags、最终行、命令行、group 等价关系、环境值和回调参数类型检查。

pin 中构建/检查/测试均设置 `RUSTC_WRAPPER=`、
`CARGO_TARGET_DIR=/data/Work/JackDrogon/Code/Soma/_ref/tmp/target/stream`、`taskset -c 8-47,56-95`，单次前台 timeout ≤ 230 s。

| 命令 | 结果 |
| --- | --- |
| `just test-lib -E "'test(/parser::tests::stream/)'"` | 参考与原型各 11/11。首次传参未保留 recipe 内的引号，shell 在启动 Cargo 前拒绝；修正调用引号后运行成功，未改测试。 |
| `just check-lib` | PASS，12.51 s。 |
| `just check-parser-bench` | PASS，29.03 s。 |
| `just test-lib -E "'test(/command::/) \| test(/config::/) \| test(/deep_stack/)'"` | 最终 **462/462**，1953 skipped，1.082 s；见 `tests.txt`。表中的 `\|` 仅为 Markdown 转义，实际 filter 用 `|`。 |
| `just lint-files src/command/parser/grammar.rs src/command/parser/tree.rs src/command/parser/mod.rs src/command/cmd.rs` | PASS，`lint-files: clean`。 |
| `just --command rustfmt --edition 2024 --config skip_children=true <四文件>`，随后 `--check` | PASS。 |
| `env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS … just bench-parser --no-run` | PASS，2m23s；从同一路径产物复制冻结候选。 |

首次域门禁为 **461/462**：`deep_owned_drop` 在 `deep_process_tests.rs:32` 启动子进程时报 `ENOENT`。
该 helper 的 cwd 是 pin 的 `_ref/tmp`，该目录在运行开始前尚未创建，后续 grammar fixture 测试才创建它。
这是测试前置目录问题，不是深树 Drop 失败；没有修改 helper 或 Drop。确认目录存在后原样 filter 复跑 **462/462**。
首次完整输出保留于 `gates-first.txt`，不把首次失败改写为通过。

未跑 `just verify --full`、server/PTY 或固定 C binary 全面验收：本轮是限定 parser pin 实验，只执行任务规定的定向门禁与 OLD 差分。
此处通过不构成整体 tmux 兼容性结论。文件级诊断以本次 rustc 检查和 `lint-files` 为证据。

## OLD 表驱动差分

按指定工具从快照重建，先 build-only，再一次运行 seeds `1 2 3 4 5 6 7 8`：

```sh
SOMA_PARSER_DIFF_BUILD_ONLY=1 taskset -c 8-47,56-95 timeout 237s \
  _ref/progress/cmd-pipeline-perf/script/parser-diff.sh \
  stream-proto pipe-diff-stream _ref/progress/cmd-pipeline-perf/evidence/p16-stream/diff
taskset -c 8-47,56-95 timeout 237s \
  _ref/progress/cmd-pipeline-perf/script/parser-diff.sh \
  stream-proto pipe-diff-stream _ref/progress/cmd-pipeline-perf/evidence/p16-stream/diff 1 2 3 4 5 6 7 8
```

| seed | compared | mismatches | 秒 |
| --- | ---: | ---: | ---: |
| 1 | 59,415 | 0 | 6.3 |
| 2 | 59,415 | 0 | 11.6 |
| 3 | 59,415 | 0 | 10.5 |
| 4 | 59,415 | 0 | 7.0 |
| 5 | 59,415 | 0 | 8.1 |
| 6 | 59,415 | 0 | 7.7 |
| 7 | 59,415 | 0 | 6.0 |
| 8 | 59,415 | 0 | 8.3 |
| **TOTAL** | **475,320** | **0** | **65.5** |

**差分确实覆盖 streaming，不仅覆盖 fallback。** harness `FLAGS` 包含 `NO_ALIAS`、`PARSE_ONLY | NO_ALIAS`、
`ONE_GROUP | NO_ALIAS`，普通 source 随机选择这些 flags 后用于 text/config/file；深树也包含 `NO_ALIAS`。
这些 source 入口实际进入新路径；argv 不进入。比较面包括接受/拒绝、字节诊断、plain/escaped、嵌套参数、
file/line/flags、group 等价关系、最终输入行和源赋值效果。具体深树比较限制与 OLD 共享生产命令/参数类型的边界，沿用
`script/parser-diff.md`，不宣称独立 C 全流水线差分。每个 seed 的日志、摘要、退出码及构建输入身份保存在 `diff/`。

## 指定短协议测量

Linux x86_64，本机 Zen 3 EPYC；固定工具链 `nightly-2026-09-24`。bench 为 opt-level=3、thin LTO、codegen-units=1；
按主题已有记录，本机全局 Cargo 配置仍含 `target-cpu=native`，不是产品承诺。
测量 CPU **7**、SMT sibling **55**，每轮交替先后，两个冻结二进制串行运行。没有在测量时并行构建或测试。

```sh
E=/data/Work/JackDrogon/Code/Soma/_ref/progress/cmd-pipeline-perf/evidence/p16-stream
# 主指标：一次前台 loop，12 轮，每轮 timeout 30 s
for i in {1..12}; do
  CRIT_ARGS='--sample-size 10 --warm-up-time 0.5 --measurement-time 1' timeout 30 \
    bash _ref/progress/cmd-pipeline-perf/script/blocks.sh crit \
    "$E/crit" "$i" "$E/parser-base" "$E/parser-stream" '^load-real/'
done
python3 _ref/progress/cmd-pipeline-perf/script/blocks.py "$E/crit" --max-sibling 50
# 机制：另一次同参数 12 轮，输出 crit-mech，filters 如下
# '^build-real/' '^lex-grammar-ast/(default-bindings308|synthetic10k)/descent'
```

两组各 **12/12 有效、0 剔除**，sibling 均低于 50‰；以块间 log 比值均值和 Student-t 95% 区间判定。
原始 Criterion estimates/sample、运行日志、顺序、hash、sibling ticks 在 `crit/`、`crit-mech/`；摘要为
`crit-summary.txt`、`crit-mech-summary.txt`。没有补测轮次或择优剔除。

| 指标 | 负载 | 候选变化 | 95% CI | 块间 sd |
| --- | --- | ---: | --- | ---: |
| **load-real** | default-bindings308，958 commands | **+21.63%** | **[+21.03%, +22.23%]** | 0.78% |
| **load-real** | synthetic10k，26,632 commands | **+25.25%** | **[+24.55%, +25.96%]** | 0.88% |
| build-real | default-bindings308 | +2.96% | [+2.42%, +3.51%] | 0.83% |
| build-real | synthetic10k | +3.52% | [+2.98%, +4.06%] | 0.82% |
| lex-grammar-ast/descent | default-bindings308 | +38.97% | [+37.80%, +40.15%] | 1.33% |
| lex-grammar-ast/descent | synthetic10k | +36.13% | [+35.10%, +37.16%] | 1.19% |

**阶段口径限制：** 此原型没有把纯 AST bench 偷换成 streaming。`lex-grammar-ast` 仍测 raw-tree grammar，
`build-real` 仍消费计时外准备的 raw AST；它们反映共用代码的额外调度和 codegen 影响，**不是新 streaming load 的两个组成阶段**。
不能将它们相加来解释候选 load，也不能把 grammar 内已提前完成的构建排除后称为“纯解析收益”。主指标始终完整执行
`PARSE_ONLY | NO_ALIAS` 的源读取与构建。

### 分配次数

双边执行 `script/alloc.sh <bin> <out>`，显式 `TMPDIR=_ref/tmp`；一次 `--test` 迭代减 preflight baseline，
不是计时或峰值内存测量。完整结果见 `alloc-base.txt`、`alloc-stream.txt`。

| 每命令 load 分配 | base malloc | stream malloc | base realloc | stream realloc |
| --- | ---: | ---: | ---: | ---: |
| default-bindings308 | 1.05 | 1.04 | 0.14 | 0.12 |
| synthetic10k | 1.03 | 1.03 | 0.07 | 0.07 |

分配调用数几乎不变；消除 raw arena 没有消除产物的 `Rc<CmdList>` 或长词存储。没有以分配器实现作为拒绝优化的理由，
也没有把上述两位小数计数当作精确内存字节收益。未另测峰值内存或每迭代指令计数。

## 失败归因与有界后续

按要求在 CPU **24** 对两个冻结二进制各采样一次：
`sudo -n perf record -e cycles:u -F 4000`，`load-real/synthetic10k --profile-time 3`，随后
`sudo -n chown -R`。原始 data、record 日志、flat report、grammar annotate 和 `nm -C --size-sort` 全部在 `profile/`。
采样含计时外预检、setup 和结果释放，不把占比当作 Criterion 内的精确成本分解。

证据支持以下解释：

1. **grammar 承担了显著新增簿记。** 基线 grammar 主循环内联在 `Context::parse`，符号 7655 B，采样自身约 10.55%；
   候选独立 `Parser<BufferInput>::read_input` 为 9694 B，约 21.47%。原始帧在反汇编中按 `shl $0x6` 寻址（64 B），
   候选按 `imul $0x68` 寻址（104 B）。`CommandScope` 同时携带 raw checkpoint 与 streaming checkpoint，增加了每次帧搬运的宽度。
   纯 raw AST benchmark 也退化 36–39%，支持“新增共用调度成本”而不是“节省遍历但构建变贵”这一解释。
2. **每词和每块的分派没有免费消失。** 候选 `add_word` 成为 217 B 的 out-of-line 函数，约 0.96% 采样；
   `CommandScope::new` 263 B，约 1.35%；`Streaming::add_block` 319 B，约 2.86%；
   `enter_list` 269 B，约 2.13%；新的 `finish_command` 1245 B，约 1.90%。这些占比只说明新增热点存在，不是可直接相加的每迭代差值。
3. **省掉的搬运被检查点、活动状态和元数据消费抵消。** 待定词已直接交给 `parse_append`，分配次数也略降，
   但列表/作用域完成元数据及更宽 grammar 帧增加调度与状态搬运，完整 load 仍明显变慢。
   本次 `Commands::step` 仍内联进 `read_input`，没有出现此前那种大型独立 `Commands::step` 符号；
   因此不把本次失败错误归因于“又把整个 step 放到了 out-of-line”。
4. **旧构建器也有小幅 codegen 影响。** `ListBuilder` 初始化提取为共用 `start_empty`，其生成符号为 364 B；
   fallback build-real 退化约 3%。与 load 的 22–25% 退化相比，这不是主要解释。

本轮停止是因为规定的原型、守卫验证、差分、12 轮测量和失败归因已完成，不是语义设计受阻。没有用更多轮次寻找有利结果。
不做唯一可选调整变体：更值得验证的下一切片是**在不复制 grammar 的前提下，让 raw/stream 调度状态互斥或静态专门化，
避免 raw 帧同时负担 streaming checkpoint**；先证明原有 raw-tree 主循环不退化，再重新跑 streaming 完整 load。
这涉及调度表示的另一个设计切片，不在本轮继续扩展，也不预先声称它一定能达到 −10%。

## 交付状态

- 完成：四文件原型、11 个先行参考测试、指定定向门禁、8 seed 差分、冻结 binary、两组规定的 12 轮测量、分配与 perf 归因、补丁。
- 没有半成品源码项；本轮性能目标**未达到**。
- 阅读路径已按入口选择 → grammar 收尾 → 可回滚列表事务 → 子块元数据组织；性能残余是共用 grammar 的宽状态和动态分派。
- **不可交给 git-ops 合入**：性能晋级 FAIL。主线程决定是否保留方向、批准下一切片；这不是提交授权。
