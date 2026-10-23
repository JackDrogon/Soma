# 构建侧算法：flag 掩码、菜单参数游标、分组打印早退

> 一句话结论：构建命令时三处“每次都重新算”的工作改成预先算好或按位置推进：flag 判定改用编译期 128 位掩码，
> 菜单参数分类从 O(n²) 改为每次解析一个游标，安静模式下不再调用分组打印。load 默认绑定 / 合成配置分别快 1.01% / 0.60%（flag 与打印合测），
> 菜单游标的增量 cycles −2.8~3.0%。全部落地，随提交 `ba92a5b0fa2bafd11aadf451f85040e2cee55b9f` 入库。

## 为什么做

- 观测：构建侧的 op 归因很散，参数解析一组（`parse_into`、`flags`、`parsed_as`、`Args::set` 等）合计约 9M op，
  没有单个大热点（工作记录摘要，build 的行级归因见 [合入后的 build 行级归因](../../../scripts/perf/parser-pipeline/overall/data/source-and-build-checkpoint/lines/ibs-build.txt)）。
  搬运问题已由 [交接原地化](store-forwarding-handoffs.md) 处理，剩下的是算法层面的重复工作：
  - 每个 flag 字符都在模板字符串（例如 `"bt:"`）里线性查找位置，再看后面有几个冒号；
  - 菜单命令（`display-menu`）的参数回调 `cmd_display_menu_args_parse` 对每个位置都从 0 重走菜单三元组，C 版也是这样；
    默认绑定里的菜单命令约 40 个参数；
  - 不带 `VERBOSE` 时，构建器仍对每个命令调用分组打印函数，进去才发现没有队列项。
- 负载：默认按键绑定（含菜单）与合成配置的 `load-real`、`build-real`，见 [业务模型](../workload-model.md)。

## 原理（为什么有效）

- 基础理论：[哈希与比较次数](../fundamentals.md)、[内联的代价模型](../fundamentals.md)。
- flag 掩码：模板是编译期常量，判定“这个字符是不是已知 flag、要不要值、值是否可选”只需三次位测试，
  每个字符从 O(模板长度) 降到 O(1)。改变的是**指令数**，不是延迟界。
- 菜单游标：菜单参数按“名字、按键、命令”三元组排列，空名字只占一个位置。旧回调为了知道当前位置属于哪种，每次从头数，
  一条命令 n 个参数共 O(n²) 次读取；游标记住“下一个名字在哪”，每次 O(1)，总共 O(n)。
- 分组打印早退：判定放在调用方并内联，安静路径只剩一次分支；真正打印的函数标 `#[cold] #[inline(never)]`，不占热路径。
- 运行前的预测：三者都减少指令、几乎不动转发停顿。对立假设：flag 规则的预计算让 `parse_into` 变大，抵消收益。
  实测两者都出现了：计数窗口指令 −2.58%，cycles +0.98%（区间跨 0），`parse_into` 3,662 → 4,441 B，转发停顿 +5.45%；
  但 Criterion 的 build 与 load 区间都低于 0。菜单游标增量指令 −3.6%、转发停顿基本不变，符合“算法收益而非搬运”。
- 适用条件：flag 只用 ASCII 字母数字（掩码 128 位够用）；菜单游标依赖“每个命令解析从 0 开始、位置单调递增”这一调用顺序。

## 做法（怎么做）

- [`arguments.rs`](../../../src/command/arguments.rs)：`FlagRules::new(&CStr)` 是 const fn，从模板派生 `known`、`takes_value`、
  `optional_value` 三个 `u128`。只为 ASCII 字母数字置位；重复项只取第一次出现（保持原 `position` 查找语义）；
  移位前把字节限制在 0..127，高位字节另外拒绝，避免别名到合法 flag。逐字符仍按 `?` → 合法性 → 已知 → 值规则的顺序判，错误优先级不变。
- [`cmd.rs`](../../../src/command/cmd.rs)：`REGISTERED_COMMANDS` 由 `CMD_TABLE` const 构造（92 条根命令），
  `parse_entry` 返回 `(entry, rules)`。202 处 spec 字面量不动；非注册 spec（例如 copy-mode 的局部 spec）每次解析时派生一次。
- 菜单游标：参数回调签名改为 `fn(&Args, usize, &mut usize)`，`parse_into` 每个命令把游标置 0、按位置递增调用；
  菜单回调在 [`cmd_display_menu.rs`](../../../src/command/cmd_display_menu.rs) 的 `cmd_display_menu_args_parse`，
  空名字前进 1，非空前进 3；其余七个回调只多一个不用的参数。游标不跨命令、不跨构建器槽位。
- [`tree.rs`](../../../src/command/parser/tree.rs)：`ListBuilder` 的调用点先判 `item` 与 `VERBOSE`，满足才构造分组切片并调用
  `#[cold] #[inline(never)] print_group`。
- 验证：flag 规则新增 5 个测试，其中 `registry` 对 92 × 256 = 23,552 个注册入口与直接 spec 入口比较结果和错误；
  菜单游标用测试专用的旧 O(n²) 实现对照，512 个生成序列 × 0..=60 个位置，共 31,232 次分类判定。
  通用复现步骤见 [维护与操作指南](../maintenance.md)。

## 数据

### flag 掩码与分组打印早退（合测，8 轮中 7 轮有效）

| 用例 | 变化 | 95% 区间 |
|---|---:|---|
| load-real default-bindings308 | −1.01% | [−1.27%, −0.75%] |
| load-real synthetic10k | −0.60% | [−1.17%, −0.04%] |
| build-real default-bindings308 | −1.77% | [−2.68%, −0.85%] |
| build-real synthetic10k | −1.15% | [−1.96%, −0.34%] |
| 纯解析 default / synthetic | −0.24% / −0.23% | 跨 0，不变 |

计数块（build-real synthetic，含 setup 与 drop）：指令 −2.58%，cycles +0.98% [−0.14%, +2.12%]，转发停顿 +5.45%，op 队列空 +8.77%（区间跨 0）。
一轮因与另一实验抢锁超时，按预先登记的外部原因剔除。短协议阳性对照（同一对二进制，12 轮）：load −1.08% / −0.59%，结论一致。
两项同批合入，**不能分别估计各自收益**。
证据：[Criterion 汇总](../../../scripts/perf/parser-pipeline/build-flag-mask-and-menu-cursor/data/flag-mask-and-quiet-print/crit-table.txt)、
[逐轮表](../../../scripts/perf/parser-pipeline/build-flag-mask-and-menu-cursor/data/flag-mask-and-quiet-print/crit/rounds.tsv)、
[计数汇总](../../../scripts/perf/parser-pipeline/build-flag-mask-and-menu-cursor/data/flag-mask-and-quiet-print/stat-table.txt)、
[短协议对照](../../../scripts/perf/parser-pipeline/build-flag-mask-and-menu-cursor/data/flag-mask-and-quiet-print/short-analysis.txt)、
[实验报告](../../../scripts/perf/parser-pipeline/build-flag-mask-and-menu-cursor/data/flag-mask-and-quiet-print/report.md)。
结论强度：实测（配对计时 + 计数）。

### 菜单参数游标（对命令槽内构造之后的版本做增量 ABBA）

| 负载 | cycles（ABBA 均值） | 指令 |
|---|---:|---:|
| build-real synthetic10k | −2.77% | −3.55% |
| build-real default-bindings308 | −2.99% | −3.61% |
| build-current deep2499 | −0.38% | |
| load-real synthetic10k | −2.80% | −3.55%（同表 load 行） |

证据：[实验报告](../../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/borrowed-words-and-command-slots/report.md)、
[ABBA 五事件表](../../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/borrowed-words-and-command-slots/abba-tables.md)、
[打包计数](../../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/counter-runs.tsv)（file 前缀 `borrowed-words-and-command-slots/menu-cursor-inc-`）。
反汇编确认分类路径没有扫描循环，只剩游标比较、至多一次名字读取和 1/3 的前进。
菜单游标与交接原地化在同一实验目录里串行测量，Criterion 合计见 [交接处的转发停顿](store-forwarding-handoffs.md)；
菜单游标是对前一构建版本的增量计数，不能和 flag 掩码的百分比相加。结论强度：实测（计数 + 代码比对）。

## 影响与取舍

- 收益：load 约 −1%（flag 与打印）；构建的菜单命令不再随参数数平方增长。
- 代价：`parse_into` 变大约 0.8 KB，转发停顿上升约 5%；每个参数回调多一个参数。
- 对使用方：无 API、语义变化；flag 错误文本与优先级由 23,552 次对照钉住。
- 决定：[采纳构建侧算法修正](../decisions/adopt-build-algorithm-fixes.md)。

## 本篇的弯路与失败

| 尝试或判断 | 结果 | 原因 | 教训（问题类与防线） |
|---|---|---|---|
| 只看计数块判断 flag 掩码 | cycles +0.98%（跨 0），差点判为无效 | 计数窗口含 setup 与 drop，且 `parse_into` 变大 | 收益不大时以预先登记的 Criterion 主判据为准，计数只解释机制 |
| 两项同批合入 | 无法拆分各自收益 | 为节省测量轮次 | 需要单项归因的改动分开冻结 |
| 一轮与另一实验抢锁超时 | 按外部原因剔除，未追加轮次 | 外层 timeout 太短 | 事先登记剔除规则，不追加轮次挑结果 |
| 首次门禁两条源码规则发现 | 共享测试入口改走生产 `parse_entry` 后通过，未加豁免 | 测试直接读了私有字段 | 测试也走生产入口 |
