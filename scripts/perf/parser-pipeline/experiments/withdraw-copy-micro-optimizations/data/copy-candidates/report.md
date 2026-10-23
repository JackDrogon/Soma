# Template copy：K2 → K1 → K3

日期：2026-10-06。**实验完成、功能门禁通过，但没有达到保留规则的优化。**
K2、K1、K3 的生产改动均已完全撤回；最终只新增 4 个语义回归测试。
最终冻结 `parser-final` 与任务开始时的私有构建、p9 **逐字节一致**，SHA-256 均为
`be889709084714a358f4d079802dcc7fe43695f64d077e4873eec6b5f701e291`。
没有提交，也没有修改其他人的 hunks、parser、bench、依赖或历史进度文档。

## 结论与保留决定

按顺序完成 K2 初版及一次调整版 → 撤回 → K1 → 撤回 → K3 初版及一次调整版 → 撤回。
没有在同一候选中混入尚未判定的下一步，也没有重跑有效失败来筛选有利结果。

| 步骤 / 冻结版本 | synthetic copy cycles 均值变化 | 默认绑定 copy cycles 均值变化 | 决定 |
| --- | ---: | ---: | --- |
| K2 / k2，结构化追加 | +0.481% | −0.584% | 撤回：两个 copy-real 都未满足两次 B 优于两次 A；load 一次 B 回退超过 2% |
| K2 一次调整 / k2a，flag 进入函数不内联 | +3.747% | +3.167% | 撤回：真实复制均退化；deep 也退化超过 2% |
| K1 / k1，精确预留 | +4.620% | +3.594% | 撤回：仅省少量 realloc，额外指令/分支抵消收益；load 也退化 |
| K3 / k3，固定 SIMD 窗口 | +4.421% | +4.231% | 撤回：指令与误预测下降，但 STLI 上升，cycles 退化 |
| K3 一次调整 / k3a，先借源词扫描 | +1.179% | +0.000% | 撤回：synthetic 两次 B 都慢；默认绑定未严格胜出；Criterion shallow +3.124% |

均值只帮助分析，**没有代替逐次保留判定**。K2 没有被保留，因此 K1 的“上一保留状态”是 p9；
K1 也没有被保留，因此 K3 的“上一保留状态”仍是 p9。各轮对 p9 的 ABBA 同时就是独立增量对照。
没有将 K1 对失败的 K2 的差异称作增量收益，也没有假造 K1+K2 或 K3+K1 的组合测量。

## 设计与语义

### K2：按源的 flag 顺序构建

`enter_flag` 向空目标的 `flags` 追加一个 `ArgEntry`，`accept` 向同下标 entry 的 `values` 追加。
源 flags 已按 byte 排序，不再对每个 flag occurrence 做二分查找和插入。
`optional_value` 固定为 false；无值 entry 使用源 `count`，有值 entry 使用源 `values.len()`。
值容器不存在 `ArgValue::None`（`Args::set` 已过滤）；位置参数、块遍历和组发放不变。
此步没有改容量。

初版把建 entry 的 SmallVec push/growth 分支内联进 `next_child`；唯一调整版只给既有
`enter_flag` 增加 `#[inline(never)]`，把构建和增长路径移出逐值循环。没有给热函数乱加 cold。
两版语义定向测试均通过，但都不满足性能规则，连同属性和注释全部撤回。

### K1：保留原 occurrence 重放，仅改容量

在 K2 撤回后的原实现上，`new` 用 `reserve_exact(source.flags.len())` 预留 flags。
首个 flag value 经原 `set` 创建 entry 后，用 `reserve_exact(source.values.len() - 1)` 预留剩余值。
这样值容量为 `max(1, source.values.len())`，flags 为 `max(2, source.flags.len())`；
仍只有 ≥2 个 flag values 时才上堆，之后不再因复制剩余值增长。位置参数容量策略未改。

临时 `copy_capacity` 遍历 0..=8 个 flags × 0..=8 个 values：原实现红（容量 4，而要求 3），
候选绿；日志分别为 `test-capacity-before.log`、`test-k1.log`。撤回 K1 时同时去掉这个仅约束
候选内部容量的测试，未减少任务开始时的既有覆盖。最终仍保留全部 4 个新增语义测试。

考察过的反向/调整：维持原增长策略可省下逐值的 `next == 1` 分支和容量读取；
把预留前移到进入 flag 则要额外创建占位 occurrence/重置 count，或重新引入已失败的结构化构建。
实测每命令只省约 0.005 次 realloc，尚不足以支持再加这条路径，因此没有试第二形态。
本轮选回原增长策略，不把“减少分配”单独当作性能成功。

### K3：23 字节窗口，长度掩码是必要规则

`ArgString::has_percent` 对 Inline 用 `[0..16]`、`[7..23]` 两个重叠 `u8x16` 窗口，
将第二个 equality bitmask 左移 7 合并，再与 `(1_u32 << len) - 1` 相与。
两个固定加载均完全位于已初始化的 23 B payload 内，不读取 `len` 字节或对象外存储。
Shared 保留 slice `contains`。没有 unsafe、额外依赖、CPU dispatch 或新增编译参数。

初版仍先 clone 再检查。一次调整版用标准库 `Cow<ArgString>` 先借源词，只有替换时才拥有新词，
最终 `into_owned`；每个 replacement 前仍重新检查，以保留替换结果引入后续 `%` 的语义。
该调整针对宽读跨刚写入的克隆字段，并非取消长度掩码。两版都通过定向测试，但性能失败，
方法、SIMD import、Cow 和调用点全部撤回；最终仍是原 slice search。

## 构建、冻结与采集口径

- 主工作树路径：`/data/Work/JackDrogon/Code/Soma`；Linux x86_64、AMD EPYC 7R13 / Zen 3，
  仓库固定 `nightly-2026-09-24`。
- 首先在**任何源码改动前**运行一次 `taskset -c 8-47,56-95 timeout 120 just agent-target kcopy`，
  再构建未改动树。它与 p9 的 SHA 相同，所以实际所有 A 使用 `evidence/p9/parser-p9`。
- 构建/检查/测试均用 `RUSTC_WRAPPER=`、私有 `CARGO_TARGET_DIR=$PWD/_ref/tmp/target/kcopy`，
  CPU `8-47,56-95`，`timeout --signal=TERM --kill-after=2s 235s`。
  bench 构建额外 `env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS`，继承同一全局 Cargo 配置。
  没有停止/重启 sccache，没有为 Cargo 设置 TMPDIR。
- 每个候选都先构建、复制至 `parser-<label>`、`chmod a-w`，然后才测量；`nm -C` 核对 probe，
  实际地址见各 `measure.log` 和 `probes.txt`。
- 串行 CPU7 计时，CPU55 为 SMT sibling；包装器先执行 `timeout 65 flock -w 60 .../bench-cpu7.lock true`，
  collector 自身非阻塞持锁。没有并发计时，也没有修改其他用户进程的 affinity。
- 仅 5 个 hardware events：`cycles:u,instructions:u,ls_bad_status2.stli_other:u,branch-misses:u,de_dis_uop_queue_empty_di0:u`。
  全部采集没有 multiplex；另有软件 uprobe 计迭代。
- copy probe 为 `<parser::command::cmd::CmdList>::copy_with_template`，load 明确 unset PROBE，
  使用默认 `<parser::command::parser::Context>::parse`。
- stat 是 `(run − nomatch) / probe iterations`，包含计时外 setup 和 copy 的 Drop；
  **不是纯 copy 函数内部 cycles**。Criterion 提供复制计时区间内的延迟。
- 每轮保存 `/proc/stat` 的 CPU55 前后 busy/total ticks，busy ≤50‰ 且 A cycles drift ≤2% 才有效。
  drift 用 `abs(A1-A2)/min(A1,A2)`。无效原目录保留，重采使用新目录。

实际 bench 构建命令（所有冻结版本同样执行）：

```sh
RUSTC_WRAPPER= CARGO_TARGET_DIR=$PWD/_ref/tmp/target/kcopy \
  env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS \
  taskset -c 8-47,56-95 timeout --signal=TERM --kill-after=2s 235s \
  just bench-parser --no-run 2>&1 | tail -1 > _ref/tmp/kcopy-build.log
```

`measure.sh` 原样调用用户指定 collector；例如：

```sh
timeout 240 bash _ref/progress/cmd-pipeline-perf/evidence/p11-copy/measure.sh \
  stat k2-syn k2 '^copy-real/synthetic10k$'
```

其内部 stat 是 `timeout 235 bash .../script/perf-stat.sh <新目录> 4 <filter> basea=<p9> ka=<候选> kb=<候选> baseb=<p9>`；
Criterion 是 `timeout 235 bash .../script/compare.sh <新目录> base=<p9> k=<候选> '^copy-real/' '^copy-current/' '^load-real/'`。
前后 ticks 与运行身份均落盘，不用未记录的跨轮点估计推算收益。

## ABBA：所有有效轮次

单位 M cycles/迭代；顺序 A1 → B1 → B2 → A2。S = copy-real/synthetic10k，
D = copy-real/default-bindings308，H = copy-current/deep2499，L = load-real/synthetic10k。
**所有轮次，包括无效轮次的完整五事件表**是本报告的附件 [`abba-tables.md`](abba-tables.md)；
原始整数 CSV、log 和 `quality.json` 在同名目录。这里的四舍五入不参与判定。

| 候选 / filter / 目录 | A1 | B1 | B2 | A2 | CPU55 ticks | drift |
| --- | ---: | ---: | ---: | ---: | --- | ---: |
| k2 / S / k2-syn | 14.481625 | 14.538154 | 14.649317 | 14.566047 | 24/1971 | 0.583% |
| k2 / D / k2-def | 0.553800 | 0.554248 | 0.549506 | 0.556437 | 30/1976 | 0.476% |
| k2 / H / k2-deep | 1.028998 | 1.024774 | 1.035060 | 1.020025 | 27/1948 | 0.880% |
| k2 / L / k2-load | 33.661257 | 34.636804 | 33.774997 | 33.788987 | 11/1955 | 0.379% |
| k2a / S / k2a-syn | 14.568627 | 15.370126 | 15.050338 | 14.753140 | 17/1970 | 1.267% |
| k2a / D / k2a-def-r2 | 0.556991 | 0.573225 | 0.570188 | 0.551319 | 47/1972 | 1.029% |
| k2a / H / k2a-deep | 1.043310 | 1.089341 | 1.057301 | 1.034660 | 85/1953 | 0.836% |
| k2a / L / k2a-load-r2 | 33.912879 | 33.672504 | 33.554588 | 33.972407 | 27/1957 | 0.176% |
| k1 / S / k1-syn | 14.557646 | 15.420368 | 15.111666 | 14.626231 | 42/1956 | 0.471% |
| k1 / D / k1-def-r2 | 0.549028 | 0.571193 | 0.571348 | 0.553877 | 29/1971 | 0.883% |
| k1 / H / k1-deep-r2 | 1.031915 | 1.047312 | 1.020212 | 1.020115 | 57/1937 | 1.157% |
| k1 / L / k1-load | 33.821100 | 33.887013 | 35.539498 | 33.883569 | 47/1924 | 0.185% |
| k3 / S / k3-syn-r2 | 14.719450 | 15.374858 | 15.265739 | 14.623990 | 13/1972 | 0.653% |
| k3 / D / k3-def-r2 | 0.548957 | 0.574936 | 0.574301 | 0.553634 | 31/1969 | 0.852% |
| k3 / H / k3-deep | 1.023049 | 1.077595 | 1.008364 | 1.036537 | 66/1951 | 1.318% |
| k3 / L / k3-load | 33.833450 | 33.822377 | 34.275793 | 34.416864 | 38/1949 | 1.724% |
| k3a / S / k3a-syn | 14.497242 | 14.720705 | 14.601136 | 14.483026 | 13/1958 | 0.098% |
| k3a / D / k3a-def-r2 | 0.548481 | 0.549004 | 0.552149 | 0.552670 | 19/1957 | 0.764% |
| k3a / H / k3a-deep | 1.016907 | 1.023766 | 1.034336 | 1.021132 | 21/1954 | 0.415% |
| k3a / L / k3a-load | 33.910055 | 33.751652 | 34.362386 | 33.841440 | 41/1959 | 0.203% |

### 无效轮次（全部保留，不能用于判定）

| 目录 | CPU55 busy / total ticks | drift | INVALID 原因 |
| --- | --- | ---: | --- |
| k2a-def | 50/1966 = 2.543235% | 2.059223% | A drift 超限 |
| k2a-load | 487/2022 = 24.085064% | 41.589242% | CPU55 与 A drift 超限 |
| k1-def | 182/1943 = 9.366958% | 4.547860% | CPU55 与 A drift 超限 |
| k1-deep | 1051/1934 = 54.343330% | 8.145204% | CPU55 与 A drift 超限 |
| k3-syn | 71/2004 = 3.542914% | 7.719717% | A drift 超限 |
| k3-def | 53/1978 = 2.679474% | 2.023090% | A drift 超限 |
| k3a-def | 1253/1962 = 63.863405% | 42.294736% | CPU55 与 A drift 超限 |

共 27 次 ABBA：20 有效、7 无效。5 次 Criterion 的 CPU55 均有效，没有覆盖旧目录。

## 机制：五事件变化与反汇编

下表为同轮有效 synthetic copy 均值；其他 filter 的全部变化见附件，不把 STLI、前端代价藏起来。

| 候选 | cycles | instructions | STLI | branch misses | op queue empty |
| --- | ---: | ---: | ---: | ---: | ---: |
| k2 | +0.481% | −3.904% | −1.510% | −1.964% | +2.698% |
| k2a | +3.747% | −1.425% | +4.947% | −1.729% | +15.614% |
| k1 | +4.620% | +2.837% | +1.524% | +2.974% | +11.104% |
| k3 | +4.421% | −3.244% | +5.161% | −27.038% | +8.649% |
| k3a | +1.179% | −2.532% | +0.474% | +9.832% | +63.498% |

反汇编命令为 `objdump -d --no-show-raw-insn -C --disassemble='<symbol>' <冻结二进制>`；
函数地址/大小见 `probes.txt`。保存了 baseline、k2、k2a、k3、k3a 的 `next_child`，
baseline/k1 的 `accept`，k1 的 `new` 和 k2a 的 `enter_flag`。

- **K2 算法确实去掉 lookup，但成本没有消失**：`next_child` 由 2020 B 增至 2458 B，栈局部从
  `0xc8` 增至 `0xf8`。`k2-next-child.asm` 的 `4f1ef7…4f1f97` 和 `4f2058…4f2100`
  均可见建 40 B entry 的临时存储、宽复制和增长分支；baseline 对应路径调用 out-of-line `Args::set`。
  值提交的 `accept` 也由 200 B 增至 435 B。指令减少是真实的，但更大的热窗口/搬运与前端计数上升
  没换来 cycles 改善，默认绑定 B1 仍慢于 A1。
- **K2 的反向试验已实际测量**：k2a 把建 entry 留在独立函数，`next_child` 缩至 1680 B、
  栈局部缩至 `0xb8`，`4f2026` 变为 `enter_flag` 调用。代价是每个 flag 的调用/游标回读，
  指令节省从 3.904% 收缩为 1.425%，STLI 和前端空队列都上升。减小函数尺寸并不等于净性能改善。
  k2a 的 load 恰好更快，而 copy 变慢，说明布局效应不能借 load 的收益替 copy 过关。
- **K1 少量 realloc 换取常驻热路径成本**：`accept` 由 200 B 增至 425 B。
  `k1-accept.asm` 的 `4f2786` 仍调用 `set`，`4f278b` 新增首值判断，之后取 source/destination
  的 SmallVec 状态并在 `4f2805` 调 `try_grow`。为预留保持了更多寄存器与 source/index 状态。
  默认绑定 instructions +2.591%、branch misses +7.604%，与该额外路径一致。
  load 的指令仅 +0.033%，但 cycles +2.543%、前端空队列 +19.813%，属于需防守的布局成本，
  不是复制容量能改善的业务工作。
- **K3 消掉短扫描，但读法触发新的搬运成本**：baseline `4f2110…4f211d` 是逐字节 `%` 检查。
  k3 在 `4f20cf…4f20e9` 用两次 `vpcmpeqb`、`vpmovmskb`、合并和 `bzhi` 实现长度掩码；
  不是逐 lane masked load。此前 `4f2037…4f2044` 刚把克隆的 8+8+4+4/tag 字段写到栈上，
  `4f20d7` 的 16 B 尾窗口从 `-0x49(%rbp)` 横跨多个新 store。STLI +5.161% 支持这个风险，
  即使分支误预测 −27.038%，净 cycles 仍 +4.421%。
- **K3 调整的方向有效但未足够**：k3a `4f20ac/4f20b0` 首次直接从借来的 source 指针和 `+7`
  读，而不是先扫克隆的栈槽；合计 STLI 增幅降到 +0.474%。但 Cow 的 borrowed/owned 选择仍见于
  `4f2075…4f209c`，后续替换结果仍在栈上。默认绑定 STLI 仍 +4.894%，cycles 只持平。
  synthetic B1/B2 的前端空队列约为 **1,087,385 / 334,612**，branch misses 约为 **50,960 / 26,307**，
  存在显著的不对称；这轮 CPU55 和 A drift 都合格，不能为获得收益而丢掉 B1。
  两次 B cycles 都慢，Criterion synthetic 也 +4.034%，因此撤回。

以上汇编与聚合 PMU 是机制证据，不是每条指令的成本归因。未新增 IBS/annotate 样本，
不能证明全部 STLI 或前端变化都来自某一个站点。输入提供的 p8 IBS（malloc/free 约19%、
SmallVec spilled 6.4%、memchr_naive 3.1%）只是候选依据，不当作本轮新 profile。

## Criterion：每个冻结候选

同会话按组 A → B 交错；30 samples、1 s warmup、2 s measurement、95% CI。
完整区间/sample JSON、日志、预检在 `cmp-*`；所有 35 项点估计与变化见
[`criterion-tables.md`](criterion-tables.md)。下表为 p9 → 候选，不能跨列推算增量。

| 项目 | k2 | k2a | k1 | k3 | k3a |
| --- | --- | --- | --- | --- | --- |
| copy-real/synthetic10k | 3.1784 → 3.1819 ms | 3.1896 → 3.2803 ms | 3.1922 → 3.3477 ms | 3.1543 → 3.4239 ms | 3.1783 → 3.3065 ms |
| copy-real/default-bindings308 | 121.40 → 121.86 µs | 122.13 → 126.82 µs | 121.66 → 127.85 µs | 121.55 → 127.67 µs | 122.13 → 124.47 µs |
| copy-current/deep2499 | 211.31 → 203.84 µs | 212.68 → 215.23 µs | 208.46 → 206.25 µs | 205.41 → 207.44 µs | 205.34 → 204.05 µs |
| copy-current/medium512 | 42.861 → 43.271 µs | 43.353 → 47.096 µs | 43.653 → 42.857 µs | 43.739 → 42.921 µs | 43.113 → 43.370 µs |
| copy-current/shallow64 | 6.2118 → 6.4176 µs | 6.0615 → 6.2246 µs | 6.0853 → 6.0985 µs | 6.2038 → 6.1543 µs | 5.9597 → 6.1459 µs |
| load-real/synthetic10k | 8.7972 → 8.8574 ms | 8.7794 → 8.6687 ms | 8.7862 → 8.7669 ms | 8.7414 → 8.6999 ms | 8.7976 → 8.6996 ms |
| load-real/default-bindings308 | 327.03 → 325.79 µs | 325.16 → 320.36 µs | 325.71 → 324.12 µs | 323.97 → 323.26 µs | 324.05 → 325.11 µs |
| CPU55 busy/total | 41/5207 = 0.787402% | 76/4829 = 1.573825% | 47/5012 = 0.937749% | 41/5019 = 0.816896% | 15/5200 = 0.288462% |

Criterion 的 k2 shallow +3.313%、k2a medium +8.634%、k3a shallow +3.124% 没有隐藏；
这些候选已因有效 ABBA 失败撤回，没有用部分微基准的改善为它们辩护。

## 分配调用次数

实际执行 `timeout 120 bash .../script/alloc.sh <bin> <out>`，用于 p9 和 K1，
输出为 `alloc-base.txt`、`alloc-k1.txt`。仅该非 Cargo 工具的临时目录显式设到 `_ref/tmp`。
没有保留步骤，因此不存在遗漏的“保留步骤 alloc”。另用同一 interposer 和同一 nomatch 减法，
在 `alloc-raw-base/`、`alloc-raw-k1/` 保存未经两位小数舍入的调用次数与 bench 日志。

| Copy 负载 / 版本 | malloc | realloc | free | malloc/命令 | realloc/命令 | free/命令 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 默认绑定 / p9 | 966 | 122 | 966 | 1.00835073 | 0.12734864 | 1.00835073 |
| 默认绑定 / k1 | 966 | 117 | 966 | 1.00835073 | 0.12212944 | 1.00835073 |
| synthetic / p9 | 24351 | 2519 | 24351 | 0.91435116 | 0.09458546 | 0.91435116 |
| synthetic / k1 | 24351 | 2386 | 24351 | 0.91435116 | 0.08959147 | 0.91435116 |

K1 确实少了默认绑定 **5 次**、synthetic **133 次** realloc（−4.10% / −5.28%），
malloc/free 未变；但每命令仅约 0.005 次的差异。调用计数没有给出分配字节、峰值 RSS，
也没有证明整条 copy 路径零 realloc（列表、位置参数、替换字符串等容量策略未变）。

## TDD 与最终门禁

任何生产改动之前，4 个短名测试已进入各文件末尾既有 `mod tests`，带 Given/When/Then 注释：

- `arguments::tests::copy_flags`：0/1/many values，三次无值 flag，mixed count>values、None 过滤，
  optional marks 丢弃、flags byte 顺序、values occurrence 顺序、打印和源不变。
- `copy_words`：flag/位置上的 `%1`、`%%`、`%1%`（含单引号/美元转义）、23/24 B 边界、空字符串、
  positional None；`from_window` 的 live `plain` 后有 `%1`，不得影响 live 文本。
- `copy_groups`：两层真实 `{ }`，内层 flag 与位置值、分组边界、打印结果和源不变。
- `arg_string::tests::percent_scan`：0..=64 的 live 长度 × 0..=64 的 `%` 位置，共 4225 次，
  其余字节为 0xff；覆盖 inline 全部 slack、shared 和含高位字节。候选时测试新 scanner，
  撤回后回到原 slice search。

首次原实现测试 8/9：测试误把 `CmdList::parse` 当成“每行一组”，而真实 API 文档明确一组。
仅改测试入口为 `parse_config`，**原生产代码未动**，`test-before-green.log` 为 9/9。
失败原日志 `test-before.log` 保留，不把它称为生产 bug。
候选 k2/k2a/k3/k3a 的上述定向集合为 9/9，k1 加容量检查为 10/10。

最终生产代码恢复后实际运行下列命令；公共前缀均为
`RUSTC_WRAPPER= CARGO_TARGET_DIR=$PWD/_ref/tmp/target/kcopy taskset -c 8-47,56-95 timeout --signal=TERM --kill-after=2s 235s`。

| 命令 / 工具 | 结果 | 证据 |
| --- | --- | --- |
| just check-lib | 通过 | check-final.log |
| just typecheck | 通过 | typecheck.log |
| just check-parser-bench | 通过 | check-bench.log |
| just lint-files src/command/arguments.rs src/command/arg_string.rs | 两文件 clean | lint.log |
| just test-lib -E "'test(/command::/) \| test(/config::/) \| test(/ui::/) \| test(/mux::/) \| test(/app::/) \| test(/format::/) \| test(/deep_stack/)'" | **1478/1478**，917 skipped | test-focused.log |
| just test | **2460/2460**，0 skipped；doctest 0 failed | test-all.log |
| just --command rustfmt --edition 2024 --config skip_children=true（两文件）；再加 --check | 通过 | fmt-final.log、fmt-check-final.log |
| lsp_diagnostics（两文件，all） | 均 No diagnostics found | 会话工具结果 |
| 最终 just bench-parser --no-run、SHA 比对 | 与 p9 字节一致 | parser-final、frozen.sha256 |

门禁后的唯一源码更正是 `copy_flags` 的测试文档一句（明确 marks drop），没有改可执行代码；
随后重新跑两文件 rustfmt `--check` 和 arguments.rs 的 LSP，均通过。未为这句非行为注释重跑 Cargo。
`source-final.sha256` 和 `arguments-final.rs` 已包含该更正。

下列原常量未改，相关最终测试都通过（可在 `test-focused.log` 找到）：

| Pin | 哈希 |
| --- | ---: |
| parser transcript | 8_597_205_528_742_223_290 |
| command transcript（含 copy） | 7_502_695_116_266_572_114 |
| argument transcript | 15_248_573_545_854_796_605 |
| printer golden | 3_293_910_840_007_864_197 |

## 冻结 SHA-256、源码身份与清理

冻结文件均不可写，测后 `sha256sum -c frozen.sha256` 7/7 通过。完整清单见 `frozen.sha256`。

| 文件 | 状态 | SHA-256 |
| --- | --- | --- |
| parser-baseline、parser-final；../p9/parser-p9 | 原/最终状态 | be889709084714a358f4d079802dcc7fe43695f64d077e4873eec6b5f701e291 |
| parser-k2 | 撤回 | f6278351eb1acd694a1e11d883cbe71f12415bbc2869c668cfbcaf684aaef18b |
| parser-k2a | 撤回的唯一调整版 | bbb5b2db04f887d4319c666f32d40383c6e9e9318438f31bdc79cc7ea249554a |
| parser-k1 | 撤回 | 97bedfaf4412869d20ba73463b9bf0c525edd1fd53b7b575d5c3730e32951554 |
| parser-k3 | 撤回 | 91bdff492a66fadfd37778da078192aff40710fb9e175aa6fb082444680b83ba |
| parser-k3a | 撤回的唯一调整版 | b76271b39aa47edec6ec53b46215014bb7da37c0112ffad08695598d529fa763 |

最终 `arguments.rs` 为 `e828aa29aaed89f77db40bd1308a8031a87e92019e9043ff763b27c840957925`，
`arg_string.rs` 为 `13cd159fb45a61227f98154be8b63031eaf154ba0a9d5846f111eb1a034a2c15`。
原始与各候选源码快照也保留；这是测量身份，不是额外产品实现。
OLD fixture 仍为 `662817178dfe7c783f8a3ef944f4b1c4855b20feaf10f7bbcf3143fa3fcad487`，未编辑。

已且只执行一次 `taskset -c 8-47,56-95 timeout 120 just agent-target-clean kcopy`，
删除 `_ref/tmp/kcopy-build.log` 并检查两者不存在；保留全部 frozen binaries、原始测量、失败日志、
反汇编、源码快照、表格和报告。没有后台计时任务遗留。

## 未验证、边界与交还

- 没有可保留的性能收益，**不是一次成功的 copy 加速**。不能把算法/指令下降或 realloc 减少说成端到端收益。
- 没有测 K2+K1/K3 的组合；严格执行“只有通过才成为下一步基线”。对这种组合的可能收益没有结论。
- 没有第二种 K1 形态、第二次 K2/K3 调整、新 IBS profile、PGO、CPU dispatch 或其它 CPU/平台测试。
- 各性能候选只跑定向语义测试；完整 Cargo 门禁覆盖最终恢复的生产状态，不假称每个被撤回版本都过完整门禁。
- 没有运行独立 parser fuzz 差分、完整固定上游回归或 `just verify --full`（用户明确交由主线程稍后执行）。
  未新增独立 PTY 验证；没有终端处理或生命周期代码改动。`just test` 已覆盖其既有隔离集成入口。
- 阅读路径：最终生产路径未变；新增测试分别钉住 flags、词替换/存储边界和树/分组，没有残留候选 helper。
- 完成文件：`src/command/arguments.rs`、`src/command/arg_string.rs`（仅新增语义测试），以及本证据目录。
  没有半完成的生产改动。技术上可交 git-ops 的是这些回归测试，不是性能改进；没有提交授权或提交动作。
