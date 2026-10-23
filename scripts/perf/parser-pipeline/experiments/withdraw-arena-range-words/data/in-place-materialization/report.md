# A3 唯一调整版：最终槽位物化 + 长词共享旁表

## 结论

**Verdict：FAIL，不晋级，不合入主树。** 两处指定的数据路径调整均在安全 Rust 中完成，功能门禁全部通过，
但预注册的 8 轮主测量全部有效后，两个 `load-real` 的均值仍未达到 ≤ −5%、95% CI 上界 < −2.5% 的晋级线：

| load-real | 有效 n | 调整版 / p9 | 块间 95% CI | 晋级 |
| --- | ---: | ---: | --- | --- |
| default-bindings308 | 8 | **+3.64%** | [−0.88%, +8.36%] | FAIL |
| synthetic10k | 8 | **+1.67%** | [−6.11%, +10.09%] | 未满足 |

不能据此声称 load 确定变慢：两个区间均跨 0；synthetic 的区间也覆盖目标效应。
但 default 的整个区间已高于晋级线，双负载晋级条件明确失败，所以总体不是 PROMOTE，也不追加轮次。

与原型相比，build 退化确实缩小：原型为 +9.4% / +14.1%，本版为 **+5.73% / +5.64%**。
代价是解析由原型的 −11~14% 反转为 **+6.84% / +5.67%**；全是短参数的 `long-args9996` 更慢 **35.58%**。
本任务只实现并测量这一版；没有根据结果改内联、布局、预留容量、阈值或测量协议。

## 身份与范围

- 日期：2026-10-06；Linux x86_64，AMD EPYC 7R13，96 logical CPUs。CPU 7 的 SMT sibling 为 55，
  governor 观察值为 `schedutil`；没有修改 governor 或主机设置。CPU 资料见 `environment-cpu.txt`。
- tmux 用户面基线：`e880cf63e0a9fe095d7c5d313761520fb1a8653c`（`next-3.9`）。实现对照为固定 `pipeline-p9`，
  没有混入主树后续 D2/D8 或其他实验。
- 从仓库根执行 `timeout 30 just pin-tree a3 pipeline-p9`，先对 `a3.patch` 做 `patch --dry-run`，再实际应用。
  在仓库根执行 `sha256sum -c _ref/progress/cmd-pipeline-perf/evidence/p14-a3/source-sha256.txt`，
  **四个原型文件与四个 lines9 文件全部成功**。
- 只在 `_ref/tmp/pin/a3` 修改源码；主树源码、`lines9`、其他 pin 和旧 evidence 均未修改。
  主树下仅生成本次明确要求的 `evidence/p15-a3b/` 证据，没有 Git 写操作。
- 工具链：`nightly-2026-09-24`，rustc `1.100.0-nightly (6eeff9a52 2026-09-23)`，LLVM 23.1.1，见 `toolchain.txt`。
- Criterion 0.8.2；bench profile 为 opt-level=3、thin LTO、codegen-units=1；30 samples、warmup 1 s、measurement 2 s。
- 所有编译清空 `RUSTFLAGS` / `CARGO_ENCODED_RUSTFLAGS`、设置 `RUSTC_WRAPPER=`，CPU 亲和性为 `8-47,56-95`。
  私有 target 为 `_ref/tmp/target/a3`。未停止或启动 sccache。
- 全局 `~/.cargo/config.toml` 仍为 x86_64 配置 `target-cpu=native`、frame pointers 和 lld；两侧继承同一环境。
  清空环境变量不等于屏蔽此配置，本报告不把这些二进制说成 generic CPU 构建。

| 冻结二进制 | SHA-256 |
| --- | --- |
| p14 `parser-base` | `64107c843ccbfa5758d7b21d9e50dea8fb1ed8d174e586e128408dd20471f22f` |
| p14 `parser-a3` | `b54e90842b3b223e8d6b61266c0024c39cf720a5dc3da4b0fda2223ecebebc6a` |
| 本版 `parser-a3b` | `74387eb1232ecbcc96e6b6261f694380720660445209b59d5d886960caca0376` |

三份权限均为 555；测量完成后重新执行 `sha256sum -c sha256.txt`，全部成功。
最终源码五文件的身份保存在 `source-sha256.txt`，测量后、清理前亦全部复核成功。

## 唯一调整版的实现

### 1. 短词直接写入 values 最终槽位

`CommandBuilder::next_block` 先向已经预留容量的 `values` 追加空的 `ArgValue::String(ArgString::default())`，
然后借用这个最终槽位的 `ArgString`，调用 `ByteArena::materialize(word, destination)`。
短词从 arena 后缀加逻辑长度调用 `destination.write_window(...)`，不返回待 push 的物化临时值。

原 `ArgString::from_window` 改为 `#[inline(never)] write_window(&mut self, source, length)`。
固定 23 B 窗口规则只有这一份，边界 fallback 仍委托既有 `From<&[u8]>`；没有复制窗口规则，也没有保留新近无调用的
返回值构造入口。内联容量常量仅改为 crate 内可见，让旁表阈值与字符串表示使用同一事实源。

空槽初始化不是词物化，但仍有真实开销：反汇编可见 16 B + 8 B 的零写，以及新槽的长度/类型检查。
没有为消掉这些检查使用 unsafe、未初始化 Vec 槽位或改变错误处理。

### 2. 长词在 lexer 中建最终共享存储

选择用户给出的**长词直接拥有最终共享存储**路线，而不是 arena 到 Rc 的路线：原型的长词构造已使用
`Rc::from(&[u8])`，没有可以再去掉的中间 Vec；仅在 build 中直接调用 Rc 并不能消除 lexer 到 arena 的那次复制。

`RawWord` 为 `Short(Range<u32>) | Shared(u32)`。`ByteArena` 只将 ≤23 B 的词追加到 `short: Vec<u8>`；
长词通过既有 `ArgString::from(bytes)` 一次复制至最终 `Rc<[u8]>`，保存在 `Vec<Option<ArgString>>` 旁表中。
build 对旁表执行 `take`，搬移共享描述符，不复制 payload，也不增加引用计数。赋值和 `%if` 仍直接借用 raw word 对应字节。

这里的“一次复制”指与 p9 相同的**完成词到最终共享存储**的复制。慢路径为了去引号、转义及展开仍使用原有 scratch；
file reader、scratch 自身增长和 Vec 扩容的搬运没有被宣称消失。`split_arguments` 仍保留原有 argv 分隔/转义所需的工作副本。

别名拼接分别重定位短词 byte offsets 和长词旁表索引，原已建 `Rc<CmdList>` 旁表保持不变。
丢弃分支仍只截 AST，短词字节与长词存储均保留到本次 parse 结束。另保留总展开字节计数，
在写入/并入前检查原型的 `u32::MAX` 总字节上限；没有因长词移出 byte Vec 悄悄放宽上限。
每个长词至少 24 B，总字节上限也保证长词旁表索引可表示。

lexer 的 NUL 截断、argv 内嵌 NUL、赋值时机、别名解析时机、块构建顺序及错误顺序均未调整。
没有新增依赖或 unsafe；新增/修改的测试门控只有模块级 `#[cfg(test)]`。

### 实测布局

| 类型 | p9 | 原 A3 | 调整版 |
| --- | ---: | ---: | ---: |
| `ParseArgument` | 24 B | 16 B | **16 B** |
| `Token` | 32 B | 12 B | **16 B** |
| `ArgValue` | 24 B | 24 B | **24 B** |

调整版 `ParseArgument` 和 `Token` 均无 drop glue，布局断言在 `value_layout` 中实际通过。
长词所有权只在旁表。混合 RawWord 的额外标签使 Token 比原型大 4 B；这不是免费保留原型 12 B Token 的实现。

## 反汇编证据

数据来自冻结的实际测量二进制，`nm -S -C` 身份/大小见 `symbols-sizes.txt`，不是另一个行表或诊断构建。

### 物化 sret → Vec 的额外 24 B 搬运已消失

原型 `disasm-prototype-move.txt`：

- `4ebbd2 lea -0x230(%rbp),%rdi`：将栈返回槽交给 `from_window`；`4ebbdf call from_window`。
- 返回后在 `4ebb54` 读临时尾部 8 B，`4ebb67` 读临时前 16 B，分别写入 `values`（`4ebb62` / `4ebb6f`）。

本版 `disasm-build.txt`：

- `4f1a4c` 从 builder 取得 values buffer，`4f1a73` 计算 `3 * 新长度`，
  `4f1a88 lea (...,8),%r15` 和 `4f1a8c lea -0x18(%r15),%rdi` 得到 **values 最后一个 24 B 槽位**。
- 短词分支保持这个 `%rdi`，在 `4f1bc5 call write_window`。
- 返回后 `4f1bca–4f1bd6` 只恢复循环状态并读下一词，没有将物化返回槽再读出并写入 Vec。

本版 `disasm-window.txt`：`404988` 将目的地址保存到 `%rbx`；完整窗口路径在 `404a44` / `404a48` 从源的
offset 0 / 15 读取 16 B / 8 B，并在 `404a4c` / `404a50` **直接写 `%rbx` 指向的最终槽位**，
`404a54` 写逻辑长度。这条路径没有 sret 临时值，也没有返回后的 24 B push 搬运。
末尾不足 23 B 的 fallback 仍有既有的局部小缓冲；不将其误称为被消除的跨调用 sret → Vec 搬运。

### 长词 lexer → arena → Rc 的额外 payload 复制已消失

`disasm-append.txt`：`51cc41 cmp $0x17,%r15` 后，长词路径在 `51cc6f` 分配 Rc 存储，
初始化两个引用计数，将目的地址设为 allocation + 16，在 `51cc9e` **仅一次 memcpy**，随后存共享描述符并返回。
长词不走从 `51ccf2` 开始的短词 byte Vec 追加路径。

`disasm-build.txt` 的 Shared 分支 `4f1a96–4f1b17` 取旁表描述符、将旁表槽设为 None，再把描述符交给最终槽位。
该分支没有 payload memcpy，也没有调用 `write_window` 或分配 Rc；描述符的栈暂存不等于又复制了一份长词字节。
`materialization`（0..=64 B）及新增 `arena::shared_alias` 测试同时断言原 long storage 与最终值的 payload 指针相同，
覆盖普通 lexer 路径、两树旁表偏移和别名拼接后的交付。

这两处数据路径消除已经确认；**没有新增 cycles profile**，因此不声称原型中那 42% samples 或 memmove 占比按比例消失。

## 改动与门禁

`a3b.patch` 是对 untouched `lines9` 的五文件 unified diff，包含原 A3 改动和此次调整：

- `src/command/arg_string.rs`：原地窗口构造、共用容量常量、既有窗口测试扩展（含 Shared/Inline 替换）。
- `src/command/parser/tree.rs`：混合 raw word、共享旁表、最终槽位物化、别名重定位及身份测试。
- `src/command/parser/lexer.rs`：Token 使用 RawWord，字节读取与展开规则不变。
- `src/command/parser/grammar.rs`：借 RawWord 字节执行原动作；时点不变。
- `benches/parser/descent.rs`：继承 A3 的 raw-AST 预检适配，并经指定 rustfmt 格式化；计时 routine、workload 不变。

| 实际检查 | 结果 | 证据 |
| --- | --- | --- |
| `just check-lib` | PASS | `gate-check-lib.log` |
| `just check-parser-bench` | PASS | `gate-check-bench.log` |
| `just test-lib -E "'test(/command::parser::/)'"` | **76/76 PASS** | `gate-parser.log` |
| `just test-lib -E "'test(/command::/)'"` | **359/359 PASS** | `gate-command.log` |
| `just lint-files`（上述五文件） | clean | `gate-lint.log` |
| `rustfmt --edition 2024 --config skip_children=true`，随后 `--check` | PASS | `gate-format.log` |
| `just bench-parser --no-run` | PASS，2m25s | `build.log` |
| 冻结候选 `--bench --test '^(load-real\|build-real\|lex-grammar-ast)/'` | **18 项成功**，7 个 parser 负载拓扑/字节一致 | `smoke.log`、`smoke/` |
| 对 lines9 的 `patch -p1 --dry-run` | 五文件 PASS，未实际修改 lines9 | `patch-check.log` |

75/358 是原型测试数，本版新增一个 `shared_alias`，故变为 76/359；没有删掉原有测试。
parser/command/argument transcript、assignment/%if、语法错误优先级、NUL、File chunk、深栈、块与别名测试均通过。
改动文件诊断使用 pin 的 compiler / Clippy；没有启动可能隐式写主 target 的 LSP client。

实现门禁没有失败或修正轮次。准备/封装命令有三处非源码失败，均未启动额外测量：首次检查不存在的 pin `_ref` 导致
mkdir/format 链未执行；一次循环变量 `status` 命中 zsh 只读变量；生成 patch 时变量 `path` 命中 zsh PATH 特殊变量。
分别从已确认的 pin 根创建目录、改用 `exit_code` 和 `source_file` 后继续；没有改方案、清编译缓存或操作 sccache。

这是有界性能实验，不是产品合并验收：未跑 `just verify --full`、全仓测试/源码规则、上游回归、随机差分或实际 PTY。
没有启动 server。固定 p9 的 `cmd.rs` 仍有继承的单函数 test 门控，本补丁不扩大范围修它。
门禁通过不能替代产品兼容性/合并门禁。

## 预注册主测量

严格使用原 `blocks.sh crit`，编号 1..8、奇偶先后交替、CPU=7/sibling=55，外层 `timeout 75`；
前台按 3 + 3 + 2 轮拆分。三个 filter 原样为：

```text
^load-real/
^build-real/
^lex-grammar-ast/(default-bindings308|synthetic10k|long-args9996)/descent
```

8/8 完整，没有 timeout 或缺记录。sibling 忙碌为 3.8–49.6‰，均未超过预注册 50‰。
`blocks.py crit --max-sibling 50` 按每轮 log ratio 给块间 Student t 95% CI，结果见 `criterion-analysis.txt`。

| 组 | n | 本版 / p9 | 块间 95% CI |
| --- | ---: | ---: | --- |
| load default-bindings308 | 8 | **+3.64%** | [−0.88%, +8.36%] |
| load synthetic10k | 8 | **+1.67%** | [−6.11%, +10.09%] |
| build default-bindings308 | 8 | **+5.73%** | [+4.89%, +6.58%] |
| build synthetic10k | 8 | **+5.64%** | [+4.42%, +6.88%] |
| parse default-bindings308 | 8 | **+6.84%** | [+5.28%, +8.43%] |
| parse synthetic10k | 8 | **+5.67%** | [+3.68%, +7.70%] |
| parse long-args9996 | 8 | **+35.58%** | [+33.53%, +37.67%] |

load 的块间 log SD 为 5.33% / 9.52%，比历史 A/A 大。原始 block-6 的 baseline load 为 374.47 µs / 11.283 ms，
其余 baseline 约为 321–326 µs / 8.6–8.8 ms；block-6 的 sibling 为 265/5339 ticks（49.6‰），**仍按规则保留**。
没有因为它扩大区间或给候选有利的比值而事后剔除，也没有补轮。

### 相对原型的 build 变化

原型采用题设的 `p14-a3/crit-r2` 有效 7 轮结果，不采用旧报告首次只剩 1 轮的点估计。

| build-real | 原型 / p9 | 本版 / p9 | 缩小的退化 | 历史基线归一后的本版 / 原型 |
| --- | ---: | ---: | ---: | ---: |
| default-bindings308 | +9.4% | +5.73% | −3.67 pp | 约 **−3.35%** |
| synthetic10k | +14.1% | +5.64% | −8.46 pp | 约 **−7.41%** |

最后一列为 `(1 + 本版效应)/(1 + 历史原型效应) − 1`，只是不同实验的基线归一比较；
**不是新增同会话原型对调整版测量，也没有其独立 CI**。本轮没有直接运行原型计时。

## 机制计数

严格完成 8 个 `blocks.sh stat` 块，filter `^build-real/synthetic10k$`、profile-time 4 s、每块外层 timeout 110 s；
每次前台两块，奇数 ABBA、偶数 BAAB。默认事件、默认 `Context::parse` probe 分母不变。
block-6 sibling 为 261/2014 ticks（129.6‰），按 50‰ 规则剔除，**没有替补**；其余 7 块全部有效，没有 multiplex 排除。
详细结果见 `stat-build-analysis.txt` 与 `stat-build/block-*/`。

| build-real profile 指标 | 有效 n | 本版 / p9 | 块间 95% CI |
| --- | ---: | ---: | --- |
| cycles | 7 | **+4.07%** | [+3.84%, +4.29%] |
| instructions | 7 | **+4.68%** | [+4.68%, +4.68%]（显示精度） |
| STLI | 7 | **−1.15%** | [−1.61%, −0.68%] |
| branch misses | 7 | +2.20% | [+0.56%, +3.87%] |
| op queue empty | 7 | −2.83% | [−6.47%, +0.95%] |
| task-clock | 7 | +4.08% | [+3.79%, +4.36%] |

软件差分中 context-switches/page-faults 经常为零或负，有效 n 仅 1/2，不据此解释硬件成本；原始值保留。
probe 只改分母，**不会只计 build**：窗口包括解析 setup、build、析构和 profile 循环。
所以 +4.07% 不是纯 build 的精确变化，纯 build 应看 Criterion 的 +5.64%。
原型的同类 profile 曾有 STLI −16.51%，本版相对同一 p9 只剩 −1.15%；不同轮次不作精确分阶段减法。
无 perf probe 的 Criterion 是主判据；其 bench 仍继承 p9 的测试分配器原子计数，
反汇编中可见 `ALLOCATIONS` 的 `lock incq`，不是完全没有测试分配器开销的产品二进制。

## 原因与解释边界

已证实的变化：

1. 短词窗口写入 final values，原型的跨调用 24 B sret→push 搬运消失；长词不再经过 byte arena 后二次复制到 Rc。
2. build 的退化比原型小，但仍比 p9 慢；解析三个负载的区间均明确高于 0，原型的解析收益已丢失。
3. 新的混合存储入口 `ByteArena::append` 被 LLVM 编译为 **381 B 的独立函数**，序言保存 5 个 callee-saved registers，
   有 0x28 B 栈空间，返回 `RawWord` 经内存写入。Buffer `fill_lookahead` 在 `464461`、`46455e`、`464760`
   调用它，见 `disasm-fill.txt`。即使是短词也要进入包含 long/shared 分支的这个调用边界。
4. Token 从原型 12 B 增至 16 B；最终值槽先做 24 B 零初始化。
   通用 `write_window` 还保留“替换已有 Shared 值”的 drop 检查及调用序言；build 虽只给它空 Inline 槽，跨调用不会消掉所有检查。
5. profile 指令数 +4.68%、cycles +4.07%，而 STLI 只小降；op queue empty 的区间跨 0，不能声称前端改善已被确定量出。

最小解释是：减少特定数据搬运不等于减少全流水线成本，混合存储的每词调用/返回、标签传播、旁表管理和最终槽初始化
引入了额外工作。`long-args9996` 的“long”是参数列表很长，词本身很短；它没有长词免复制的补偿，
因此 +35.58% 特别暴露新短词路径的固定成本。
这些解释与反汇编及计数一致，但没有用新 profile 将总退化逐项定量分摊；不把某一条指令或代码布局猜测说成唯一已证根因。

没有后续调优或第二个候选。阅读路径已对齐：lexer 存短词范围/长词索引 → grammar 借字节执行动作 →
builder 写短词最终槽/移交长词存储。**实现机制成立，性能晋级失败**。

## 复现与交付

编译 cwd 为 `_ref/tmp/pin/a3`，实际命令：

```sh
RUSTC_WRAPPER= CARGO_TARGET_DIR=/data/Work/JackDrogon/Code/Soma/_ref/tmp/target/a3 \
  env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS taskset -c 8-47,56-95 \
  timeout --signal=TERM --kill-after=2s 230s just bench-parser --no-run
```

设置 `S=/data/Work/JackDrogon/Code/Soma/_ref/progress/cmd-pipeline-perf/script`、
`E=/data/Work/JackDrogon/Code/Soma/_ref/progress/cmd-pipeline-perf/evidence/p15-a3b`，各编号各执行一次：

```sh
timeout 75 bash "$S/blocks.sh" crit "$E/crit" "$i" "$E/../p14-a3/parser-base" "$E/parser-a3b" \
  '^load-real/' '^build-real/' '^lex-grammar-ast/(default-bindings308|synthetic10k|long-args9996)/descent'
python3 "$S/blocks.py" "$E/crit" --max-sibling 50
timeout 110 bash "$S/blocks.sh" stat "$E/stat-build" 4 '^build-real/synthetic10k$' "$i" \
  "$E/../p14-a3/parser-base" "$E/parser-a3b"
python3 "$S/blocks.py" "$E/stat-build" --max-sibling 50
```

原始 JSON、计数 CSV、stdout/stderr、SMT ticks、二进制 SHA、反汇编、门禁日志及 `a3b.patch` 全部保留。
补丁已对 `lines9` 只读 dry-run 验证；没有对对照实际 apply。
最后已从仓库根实际执行 `timeout 30 just pin-tree-clean a3`、`timeout 30 just agent-target-clean a3`，
并删除指定脚本目录的 `__pycache__`；命令退出 0，三个路径均经 `test ! -e` 确认不存在。
清理只针对这次的 a3 pin/target 和指定缓存，冻结二进制、旧 evidence、lines9 及本次全部证据保留。

**可否交给 git-ops 合入主树：否，性能晋级 FAIL，且本任务没有主树合入授权。** 补丁/报告可作为失败实验完整交付。
