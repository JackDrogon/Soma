# 命令列表 build：D5a / D6 / D7

日期：2026-10-06。状态：**三步均保留，指定门禁通过**。最终冻结二进制为 `parser-b4`。
未提交；未修改 lexer、grammar、ArgString、参数打印器/复制器、依赖、冻结 OLD fixture 或历史进度文档。

## 结论

三步串行构建、冻结和测量；每个保留版本均对 p8 做四个指定 filter 的 ABBA。
D6、D7 另对前一步做完整四项增量 ABBA，避免把前一步的收益算成后一步的收益。

| 步骤 | 冻结版本 | 增量 ABBA 的 cycles 变化：synthetic build / 默认绑定 build / deep build / synthetic load | 决定 |
| --- | --- | --- | --- |
| D5a | b1，基线 p8 | −2.79% / −1.79% / −2.82% / −1.97% | 保留 |
| D6 | b3，基线 b1 | −3.17% / −2.27% / −6.05% / −2.53% | 保留独立调用版；不保留 b2 的自动内联版 |
| D7 | b4，基线 b3 | −2.77% / −2.99% / −0.38% / −2.80% | 保留 |

最终 p8 → b4 的 Criterion：synthetic build **4.7868 → 3.7696 ms（−21.25%）**，默认绑定 build
**188.21 → 153.26 µs（−18.57%）**，synthetic load **10.353 → 9.4953 ms（−8.28%）**。
这些是一次同会话交错的微基准点估计，不是产品端到端性能承诺。

## 设计与语义边界

### D5a：借 arena 槽中的值，而非按值匹配整个 ParseArgument

`CommandBuilder::next_block` 改为 `match &mut tree.arguments[index]`：
普通词只 `mem::take(value)`，块只取走其 `Range`。不改变参数顺序、块构建顺序、别名展开或行号。
取走值的槽留下 `Value(ArgValue::None)`，取走块的槽留下空区间；槽不会再次构建，其析构不再持有被移动的资源。
没有加入无块命令直接解析 arena 的第二条路径，范围仅为 D5a。

### D6：先占最终槽，再把 Args 写入槽内

`CmdList::parse_append` 先用唯一的 `Command::parse_entry` 查找命令，向列表加入空 Args 的命令壳，
再通过 `Command::parse_arguments` → `ArgumentParseSpec::parse_into(&mut command.args, …)` 原地填入参数。
失败用 `truncate(index)` 去掉未完成槽；成功才清除 `printed`。失败不会改变已有命令、组号或已缓存的文本。
`start_group`、普通 `append`、`append_all` 和复制流程不变。

错误检测仍是命令查找 → flags → 各位置的 callback/kind → lower → upper；
usage 不包裹，其余参数错误仍包裹为 `ArgumentsCommand { name, cause }`。
builder 仍在块全部完成后解析命令，仍清空可复用的 values 缓冲，仍在相同位置包装源文件/行号错误。

命令解析只有一份规则实现：保留原签名的 `Command::parse` 作为测试/bench 薄包装；
保留 `ArgumentParseSpec::parse` 作为生产 copy-mode 和测试的薄包装，二者都调用原地解析实现。
无需修改 `benches/parser/lifecycle.rs`、OLD 调用点或 `benches/README.md`。

保留的 `#[inline(never)]` 是经过 b2/b3 实验确定的命令事务边界，不是遍布热路径的强制内联策略。
**没有宣称零拷贝**：空命令壳入 SmallVec 仍有搬运，扩容仍能移动已有元素；去掉的是已填好的
144 B Args 和 184 B Command 经返回值、临时 Command 和 append 再次搬运的链条。

### D7：一次解析内的 callback 游标

callback 增加 `&mut usize` 游标，`parse_into` 每个命令初始化为 0，按位置递增调用。
其余七个 callback 只增加未使用的参数，规则不变。

菜单 callback 的游标是当前/下一个 item 的 name 位置：name 被接受后的下一次调用才读它；
空 name 前进 1，非空 name 前进 3。`index + 1 == next_item` 时接受 commands-or-string，其余位置接受 string。
每个 name 最多读取一次，无从位置 0 开始的扫描，也无跨命令或跨 builder 槽的持久状态。
因此每个位置的分类是 O(1)，总分类为 O(n)，空分隔项和未完成的尾部三元组与旧算法一致。
这只是菜单参数的分类成本；日志、块打印或其它命令工作不在该复杂度声明内。

## 构建与测量口径

- 平台：Linux x86_64、AMD EPYC 7R13 / Zen 3；固定 nightly-2026-09-24。
- bench profile：opt-level=3、thin LTO、codegen-units=1；继承本机全局 Cargo 的 native/FP/lld 配置，
  与 p8 相同，不使用额外 RUSTFLAGS、PGO 或插桩变体。
- 所有显式 Cargo/just 构建和测试均使用 `RUSTC_WRAPPER=`、私有 `_ref/tmp/target/buildside`，
  并绑定 `8-47,56-95`。未停止或重启 sccache，显式构建命令未使用默认 target。
- 计时绑定 CPU 7，检查 CPU 55 原始 busy/total ticks；持共享 `bench-cpu7.lock`，没有并发计时。
- 每次 stat 只有 cycles、instructions、STLI、branch-misses、前端空队列这 **5** 个硬件事件，另有软件 uprobe。
  所有以下有效轮次均无 multiplex；基线 cycles 差异 ≤2%，CPU 55 busy ≤5%。
- 三个 build filter 的 probe 均是 out-of-line `Context::build`；load 使用默认 `Context::parse`。
  perf-stat 每个二进制都以 `nm -C` 核对并记录实际地址，没有更换 probe。
- **stat 计数包括计时外 setup 和 Drop**，公式是 `(run - nomatch base) / probe iterations`。
  build probe 只用于归一化，并不把计数窗口裁到 build 内部。因此下面 build filter 的 cycles 不能标作纯 build cycles；
  真正排除解析/setup/Drop 的 build 延迟由 Criterion 给出。
- Criterion 0.8.2，30 samples、1 s warmup、2 s measurement、95% CI；32 MiB benchmark 线程。
  `cmp-b4/crit-b/preflight.txt` 确认实际 `Cpus_allowed_list: 7`，七个 AST 负载的拓扑/字节预检均通过。

实际构建入口（每步冻结前运行；最后一行所给路径用于复制）：

```sh
taskset -c 8-47,56-95 timeout 120 just agent-target buildside
RUSTC_WRAPPER= CARGO_TARGET_DIR=$PWD/_ref/tmp/target/buildside \
  env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS \
  taskset -c 8-47,56-95 timeout --signal=TERM --kill-after=2s 230s \
  just bench-parser --no-run 2>&1 | tail -1 > _ref/tmp/buildside-build.log
```

`measure.sh` 是本证据目录内的有界包装器，调用已有 `script/perf-stat.sh`，保存原始 CSV、log、
probe 地址、前后 ticks 和质量判断。例如最终 synthetic build：

```sh
timeout 240 bash _ref/progress/cmd-pipeline-perf/evidence/p9-build/measure.sh \
  b4-syn '^build-real/synthetic10k$' b4 \
  "$PWD/_ref/progress/cmd-pipeline-perf/evidence/p9-build/parser-b4"
```

重跑必须使用新的目录名。`-inc-` 轮次最后一个参数显式指定 b1 或 b3 基线；
collector 的标签仍叫 p8a/p8b，但基线真实路径写在 `measure.log`，下表用 A/B 标明身份。

## ABBA：逐步对 p8

cycles 单位 M/迭代；ABBA 顺序为 A1 → B1 → B2 → A2。完整五事件表见
[`abba-tables.md`](abba-tables.md)，原始整数计数和迭代数在各目录的 CSV；表格四舍五入不参与质量判断。
S = `^build-real/synthetic10k$`，D = `^build-real/default-bindings308$`，
H = `^build-current/deep2499$`，L = `^load-real/synthetic10k$`。

| A → B | Filter / 证据目录 | A1 | B1 | B2 | A2 | CPU55 busy：raw ticks | 基线 drift |
| --- | --- | ---: | ---: | ---: | ---: | --- | ---: |
| p8 → b1 | S / b1-syn-r3 | 40.906 | 39.555 | 39.323 | 40.239 | 0.460%：9/1955 | 1.658% |
| p8 → b1 | D / b1-def | 1.4970 | 1.4661 | 1.4653 | 1.4879 | 0.255%：5/1960 | 0.608% |
| p8 → b1 | H / b1-deep | 2.7225 | 2.6696 | 2.6706 | 2.7725 | 1.762%：34/1930 | 1.836% |
| p8 → b1 | L / b1-load | 39.811 | 38.945 | 39.084 | 39.785 | 0.202%：4/1980 | 0.064% |
| p8 → b3 | S / b3-syn | 40.743 | 38.645 | 38.445 | 40.483 | 0.964%：19/1970 | 0.641% |
| p8 → b3 | D / b3-def | 1.4911 | 1.4456 | 1.4390 | 1.4908 | 0.911%：18/1975 | 0.016% |
| p8 → b3 | H / b3-deep | 2.7034 | 2.4920 | 2.5119 | 2.7345 | 0.926%：18/1944 | 1.153% |
| p8 → b3 | L / b3-load | 40.151 | 38.702 | 38.253 | 40.028 | 1.164%：23/1976 | 0.306% |
| p8 → b4 | S / b4-syn | 40.898 | 37.563 | 37.230 | 40.199 | 0.153%：3/1960 | 1.740% |
| p8 → b4 | D / b4-def | 1.4855 | 1.3918 | 1.4008 | 1.4825 | 0.255%：5/1962 | 0.206% |
| p8 → b4 | H / b4-deep | 2.6968 | 2.4847 | 2.5123 | 2.7034 | 0.102%：2/1955 | 0.245% |
| p8 → b4 | L / b4-load | 39.726 | 36.743 | 36.847 | 39.655 | 0.000%：0/1977 | 0.177% |

## ABBA：D6、D7 独立增量

| A → B | Filter / 证据目录 | A1 | B1 | B2 | A2 | CPU55 busy：raw ticks | 基线 drift |
| --- | --- | ---: | ---: | ---: | ---: | --- | ---: |
| b1 → b3 | S / b3-inc-syn | 39.267 | 38.509 | 38.241 | 39.992 | 0.410%：8/1953 | 1.845% |
| b1 → b3 | D / b3-inc-def | 1.4695 | 1.4483 | 1.4306 | 1.4762 | 0.255%：5/1960 | 0.452% |
| b1 → b3 | H / b3-inc-deep | 2.6659 | 2.4998 | 2.5080 | 2.6641 | 0.154%：3/1953 | 0.066% |
| b1 → b3 | L / b3-inc-load | 38.889 | 37.725 | 38.064 | 38.867 | 0.920%：18/1957 | 0.057% |
| b3 → b4 | S / b4-inc-syn | 37.883 | 36.894 | 37.318 | 38.445 | 0.204%：4/1963 | 1.484% |
| b3 → b4 | D / b4-inc-def | 1.4513 | 1.4051 | 1.3942 | 1.4343 | 0.407%：8/1966 | 1.187% |
| b3 → b4 | H / b4-inc-deep | 2.4987 | 2.4850 | 2.4882 | 2.4936 | 0.355%：7/1970 | 0.207% |
| b3 → b4 | L / b4-inc-load | 38.103 | 37.000 | 36.839 | 37.863 | 0.356%：7/1966 | 0.632% |

所有保留步骤的两次候选均在两个真实 build filter 上优于两次基线；load 不变慢，deep 不退化。
没有使用均值掩盖交错次序中的失败。

## 机制：计数与汇编 / annotate

synthetic load 的同轮 ABBA 均值变化如下；前端计数没有因后端改善而被隐藏：

| 对照 | cycles | instructions | STLI | branch-misses | 前端空队列 |
| --- | ---: | ---: | ---: | ---: | ---: |
| p8 → b1 | −1.97% | +0.33% | −8.10% | +4.47% | −10.26% |
| p8 → b2（不保留） | −1.72% | −0.23% | −35.78% | +7.38% | +24.29% |
| p8 → b3 | −4.02% | +0.08% | −36.23% | +4.43% | +28.54% |
| b1 → b3 | −2.53% | −0.16% | −30.11% | −0.11% | +35.62% |
| b3 → b4 | −2.80% | −3.55% | +0.51% | −3.53% | −3.93% |
| p8 → b4 | −7.29% | −3.47% | −35.86% | +0.71% | +27.02% |

检查命令使用 `objdump -d --no-show-raw-insn -C --disassemble='<symbol>'`；
D5a 还保存了 `--start-address/--stop-address` 的整个 build 反汇编。
复用了已提供的 p6 `build-stli.data`，实际重新运行 `perf annotate --stdio --no-source -i … -s …`，
输出保存在 `p6-build-stli.annotate` 和 `p6-command-stli.annotate`。没有将旧样本当作 b4 的新 profile。

- **D5a**：p8 `4d5f58/4d5f5b` 从尾部 16/19 偏移读两次 4 B，`4d5f5e/4d5f62` 重叠写到临时尾部，
  `4d5f65` 单写 tag，随后 `4d5f8b` 读回 8 B。b1 `4d5f35/4d5f3d` 直接按 8 B 读写尾部，
  `4d5f44/4d5f48` 按 16 B 读写前部；旧的 4+4+tag 重组消失。
  p6 annotate 在对应宽读后的 `4d5e22` 有 31.10% 本符号 STLI 样本（普通 PMU 有 skid，不能把后一条 lea 当成致因）。
  b1 的计数下降支持这条搬运链被消除，不只是源码推断。
- **D6**：b3 `parse_append` 在 `50daf0` 取得最终元素地址，`50db05` 把它直接交给 `parse_arguments`；
  `parse_into` 的参数是该命令内的 Args 地址。成功返回只检查状态，不搬出 Args。
  空壳入槽仍可见于 `50d9c8…50da2d`，不把它描述为已完全消除的 Command 复制。
  p6 的 `Command::parse` annotate 仍显示旧 Result<Args> 回读热点；新数据由聚合 STLI 的约 −30% 增量验证。
  b2 把事务内联进 build，build 符号为 10260 B；b3 保持事务 out-of-line，build 为 8890 B。
  **这并未证明前端变好**：b3 前端计数仍高于 p8/b1，但其后端收益足以使所有有效 ABBA 的净 cycles 降低。
  不用减少的函数尺寸或 STLI 单独替代净收益判定。
- **D7**：`b4-menu.asm` 的分类路径没有菜单扫描循环，只做游标比较、至多一次 name 读取、1/3 的游标前进和 kind 选择。
  反汇编中其它跳转是值种类/缓存初始化分支，不是随 index 增长的回走。
  b3 → b4 两个真实 build filter 的指令数分别 −3.55% / −3.61%；STLI 基本不变，符合算法而非搬运优化的预期。

## 尝试、撤回与无效运行

**b2 不保留**：四项有效 ABBA 在 `b2-syn-r3`、`b2-def`、`b2-deep-r3`、`b2-load-r3`。
其中 load 的 ABBA 为 **39.899 / 38.098 / 40.410 / 39.984 M cycles**。
B2 慢于两次基线，虽均值 −1.72%、STLI −35.78%，仍不符合规则。前端空队列 +24.29%，
结合内联体扩大，下一版只改变事务调用边界。b3 按相同规则完整重测并通过；未保留 b2 的内联形态。
没有通过重跑同一份 b2 来筛掉这次有效失败。

无效/未获得锁的原始目录全部保留：

| 目录 | 原因 | 用于保留判定？ |
| --- | --- | --- |
| b1-syn | CPU7 锁忙，未开始计时 | 否 |
| b1-syn-r2 | CPU55 144/1946 ticks = 7.399794% | 否 |
| b2-syn | CPU55 149/1933 ticks = 7.708226% | 否 |
| b2-deep、b2-load | CPU7 锁忙 | 否 |
| b2-syn-r2、b2-deep-r2、b2-load-r2 | CPU7 锁忙 | 否 |

锁忙时实际使用 `timeout 65 flock -w 60 _ref/tmp/bench-cpu7.lock true`。
初次在两个前台调用之间等待会被主线程抢回锁；包装器随后把有界等待放到采集前，避免前台调用间隙。
每次重试使用新目录，没有两项计时同时运行。

Criterion `cmp-b3` 首次的 p8 默认绑定为 280.49 µs，明显偏离其它对照，原始 JSON/log 保留；
未以该轮的夸大提升作结论。`cmp-b3-r2` 重新采集，并记录 CPU55 30/5277 ticks = 0.568505%。

D5a 首次 Criterion shallow64 为 11.938 → 12.192 µs（+2.13%），没有隐藏。
额外有效 ABBA `b1-shallow` 的 cycles 为 79515 / 78825 / 79240 / 80170，
CPU55 95/1934 = 4.912099%、基线 drift 0.824125%，两次候选都不慢于基线；
最终合并状态的该项 Criterion 为 11.957 → 10.521 µs。没有把首轮墙钟波动当成确定收益。

## Criterion：每个保留版本

每轮实际执行已有 `compare.sh <new-dir> p8=<p8> b=<candidate> '^build-real/' '^load-real/' '^build-current/'`，
外层 `timeout 235`（带 CPU55 记录的包装器总 timeout 240）。三个组未超时，无须减少 samples 或拆组。
完整 estimates、sample JSON、日志与 `summary.tsv` 分别在 `cmp-b1`、`cmp-b3-r2`、`cmp-b4`。
最终轮 CPU55 10/5232 ticks = 0.191131%。

| 项目 | p8 → b1（cmp-b1） | p8 → b3（cmp-b3-r2） | p8 → b4（cmp-b4） |
| --- | --- | --- | --- |
| build-real/synthetic10k | 4.8414 → 4.6250 ms | 4.8668 → 4.1383 ms | 4.7868 → 3.7696 ms |
| build-real/default-bindings308 | 189.44 → 185.19 µs | 190.26 → 166.72 µs | 188.21 → 153.26 µs |
| load-real/synthetic10k | 10.542 → 10.548 ms | 10.418 → 9.7274 ms | 10.353 → 9.4953 ms |
| load-real/default-bindings308 | 386.36 → 381.71 µs | 383.65 → 359.95 µs | 383.97 → 352.33 µs |
| build-current/deep2499 | 426.17 → 410.78 µs | 426.12 → 354.28 µs | 426.13 → 358.54 µs |
| build-current/medium512 | 89.301 → 89.174 µs | 89.068 → 74.697 µs | 89.476 → 76.490 µs |
| build-current/shallow64 | 11.938 → 12.192 µs | 11.995 → 10.588 µs | 11.957 → 10.521 µs |

b1 synthetic load 的 +0.057% 点估计视为持平；保留判定依据其有效 ABBA，两次候选均低于两次 p8。
不同 Criterion 轮次的基线存在波动，不用跨轮点估计计算独立增量；独立增量使用上述同轮 ABBA。

## TDD、最终门禁与未验证项

修改实现前新增三个现有 `mod tests` 内的短名测试，带 Given/When/Then 文档注释；
原实现连同既有 pins **17/17 通过**（`test-before.log`）：

- `tree::tests::word_moves`：23 B 内联词、24 B 共享长词、已构建块、原始块及尾词；
  核对阶段推进、顺序、共享存储地址和 Rc 身份/引用计数。
- `cmd::tests::parse_errors`：无命令、未知命令、非法/未知 flag、缺 flag 值、非字符串 flag 值、
  错位置 kind、过少/过多、usage；钉住错误文本/包装/检测先后，以及空/单个/溢出列表的命令、组和 printed 缓存不变。
  接入原地 API 后还验证成功才清缓存，且 file/line/parse_flags 与 start_group 传播正确。
- `arguments::tests::menu_kinds`：测试专用旧 O(n²) walk 与真实 callback 比较，
  512 个生成序列 × 0..=60 的位置，共 31232 次 kind 判定；包括空/非空、None/块文本及每个未完成尾部位置。
  实现前跑旧 callback，接入游标后只机械调整测试调用签名。

本次两项局部构建问题均已修正并复验，失败证据保留：
首次 patch 同文件的重复 section 导致方法落地遗漏（`test-b2.log`），以及把生产 copy-mode 所需的
`ArgumentParseSpec::parse` 错设为 test-only（`build-b2-error.log`）。保留薄包装后 `check-b2.log` 和 bench 构建通过。
最初 test filter 命令缺 recipe 所需的内层引号，由 shell 拒绝；修正命令后才记录原实现绿色基线。

以下最终命令均带公共前缀
`RUSTC_WRAPPER= CARGO_TARGET_DIR=$PWD/_ref/tmp/target/buildside taskset -c 8-47,56-95 timeout <limit>`：

| 命令 / 工具 | 结果 | 证据 |
| --- | --- | --- |
| just check-lib | 通过 | check-final.log |
| just test-lib -E "'test(/command::/) \| test(/config::/) \| test(/ui::/) \| test(/mux::/) \| test(/app::/) \| test(/format::/) \| test(/deep_stack/)'" | 1473/1473 | test-focused.log |
| just test | 2455/2455；doctest 0 失败 | test-all.log |
| just check-parser-bench | 通过 | check-bench.log |
| just typecheck | 通过 | typecheck.log |
| just lint-files（11 个改动 Rust 文件） | clean | lint.log |
| just --command rustfmt --edition 2024 --config skip_children=true（仅这些文件）；最终加 --check | 通过 | 前台执行 |
| lsp_diagnostics（11 个文件，all） | 均 No diagnostics found | 本会话工具结果 |

`positional_kinds`、`grouping::*`、`verbose_queue`、`debug_log::order` 均通过；原有哈希常量未改：

| Pin | 哈希 |
| --- | ---: |
| parser transcript | 8_597_205_528_742_223_290 |
| command transcript | 7_502_695_116_266_572_114 |
| argument transcript | 15_248_573_545_854_796_605 |
| printer golden | 3_293_910_840_007_864_197 |

未在本切片运行独立 parser fuzz 差分、`just verify --full` 或完整上游回归；
本任务要求的单位/集成门禁、bench 原有 OLD/current AST 预检与 transcript 闭环已完成，不把它们说成全产品兼容验收。
没有终端处理/生命周期行为改动，没有为此增加或修改真实 PTY 测试。

## 冻结身份与清理

二进制均在测量前复制到本主题证据目录并 `chmod a-w`。
完整清单为 `frozen.sha256`，最终 11 个源码文件身份为 `source-final.sha256`。

| 文件 | 内容 | SHA-256 |
| --- | --- | --- |
| ../p8/parser-p8 | 基线 | 209c4a2985ba5ceadc40832f44422f6265bb193c4e82936678717077b7453c63 |
| parser-b1 | D5a | 9ba4204bdabcf523aafa94387eb2eafe6d7d9b9c09f37c95d609a33f27d3fd87 |
| parser-b2 | D5a + D6 自动内联版，不保留 | 98ca23b5508db29d2bd95d469ad1ec167e4b46a1c04a0818a766096297209eb9 |
| parser-b3 | D5a + D6 独立调用版 | daca8a7c5f0ee71a7d5520be58774c9e283f321976fb1a75fb0cc4d1ff1f5d9a |
| parser-b4 | D5a + D6 + D7，最终 | be7c369118b1c92b0518461c0e2ff8953bcbc78d18810e0d2b5df2f663bc4b75 |
| ../p6/parser-p6 | 旧 annotate 的二进制 | cc4fafe6c605a421c32aba4b1df5500318c06f2e6eece4f50cf8e617555feaec |

OLD fixture 仍为 `662817178dfe7c783f8a3ef944f4b1c4855b20feaf10f7bbcf3143fa3fcad487`，
因此没有追加新的 README 身份句子。

任务结束已执行一次 `just agent-target-clean buildside`（私有 target、RUSTC_WRAPPER=、相同 CPU mask、timeout 120），
并删除 `_ref/tmp/buildside-build.log`；保留所有测量、失败、反汇编、报告和冻结二进制。
