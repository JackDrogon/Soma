# 打印转义直写与打印帧原地推进

> 一句话结论：先让转义直接写进输出缓冲，并对可打印 ASCII 跳过 `strvis`，print 约快 2.6 倍；
> 之后再让打印帧在栈槽里原地推进、用一张 256 项类别表单遍判定转义，print 再快约 1.7 至 1.8 倍。状态：落地。

## 为什么做

- 初始基线的 print 采样里，`Utf8State::strvis` 占 20.70%，`args_escape` 9.21%，`vis::encode` 8.27%
  （[初始 print 采样摘要](../../../scripts/perf/parser-pipeline/overall/data/baseline/perf/print-flat.txt)，实测：采样归因）。
  工作记录把它们与 `TextPieces` 合计为约 52%，且每个词要分配一个临时 `Vec`（工作记录摘要）。
- 转义直写之后，print 剩余的热点变成：`CommandPrinter::finish` 39%、`args_escape_into` 32%、`start_command` 9%
  （工作记录摘要，原始采样未入库）。每处理一个值就把 88 B 的 Args 打印帧 pop 出再 push 回；
  `start_command` 有约 40% 样本落在新帧按值返回后入栈的宽读上；转义判定对每个词扫三遍（两个字节集合加一次可打印检查）。
  归档报告保留了 annotate 摘录：`start_command+0xb1` 的 `vmovups` 占该符号 40.51%
  （[打印优化报告](../../../scripts/perf/parser-pipeline/print-escape-and-frames/data/print-frames-and-classification/report.md)，实测：采样归因，有 skid）。
- 对应负载：配置回显、`list-keys`、命令打印与日志，见[业务模型](../workload-model.md)。

## 原理（为什么有效）

- 用到的基础理论：[store-to-load forwarding 与转发停顿](../fundamentals.md)、[分配次数与触达内存](../fundamentals.md)、
  [内联的代价模型](../fundamentals.md)。
- 转义直写：可打印 ASCII 且不含 `\`、`"`、`$` 时，vis 编码是恒等变换，直接 `extend_from_slice`；
  其余词才调 `strvis_into` 写入同一个输出缓冲。省掉了每词一次临时分配和一次拷贝。
- 帧原地推进：旧代码每处理一个值就把整个帧按值 pop 出、改几个字段、再 push 回去。按字段的窄写之后紧跟整帧的宽读，
  正是转发失败的形状。改成借用 `frames.last_mut()` 在原槽推进游标，作用域耗尽才 pop，宽读就消失了。
- 单遍类别表：一个字节同时记录 DOUBLE、SINGLE、VIS 三位，循环只做 OR，三次扫描变一次，分支也从逐字节判断变成读位。
- 运行前的预测：帧原地推进应主要降低 STLI 与 cycles，指令数小降；类别表应主要降低指令和误预测。
  实测与预测一致：帧原地推进 STLI 降 83% 至 86%，类别表增量指令 −27%、误预测 −53%（下文数据）。
- 适用条件：词大多是可打印 ASCII 时直写快路径占优；大量含控制字节或非 ASCII 的词仍要走 `strvis_into`（推断）。

## 做法（怎么做）

- 代码（[`src/command/arguments.rs`](../../../src/command/arguments.rs)）：
  - `args_escape_into(utf8, word, out)`：空词写 `''`；用 `ESCAPE_CLASSES` 单遍 OR 出类别；决定引号；
    单个需引用字节或 `~` 用反斜线；`classes & ESCAPE_VIS == 0` 时直写，否则 `utf8.strvis_into(out, word, flags)`。
    `args_escape` 只是分配一个 `Vec` 后调它的包装。
  - `ESCAPE_CLASSES: [u8; 256]` 是 `const` 表，三类集合与旧的三个字节集合逐项对应。
  - `CommandPrinter::start_args` 先把新帧放进 `Vec` 槽，再在该槽上打印 bare flag 组；`finish` 借 `frames.last_mut()` 推进，
    子列表在父帧借用结束后才 push。
- 正确性：改实现前先在旧代码上录制黄金语料（`escape_append::golden_printer_corpus`，哈希 `3_293_910_840_007_864_197`），
  覆盖 0 至 255 每个单字节、空词、`~`、NUL、2048 个随机词以及各种 flag 与分组组合；新实现必须得到同一哈希。
  三份 transcript 哈希也保持不变。flag 字节可以是 0，NUL 截断规则保留。
- 复现与验证的通用步骤见[维护须知](../maintenance.md)。

## 数据

### 首次转义直写

与二分查找命令表同批构建，基线是流水线初始版本。print 路径不经过命令查找，所以 print 的变化归于转义直写（推断）。

| 用例 | 初始版本 | 转义直写 | 变化 |
|---|---:|---:|---:|
| print-real/synthetic10k | 10.739 ms | 4.115 ms | −61.7%（2.61×） |
| print-real/default-bindings308 | 367.95 µs | 134.40 µs | −63.5%（2.74×） |

证据：[二分查找与首次转义直写的对照](../../../scripts/perf/parser-pipeline/experiments/reject-binary-search-lookup/data/binary-search-and-direct-escape/compare/point-estimates.tsv)。
强度：实测（配对计时，单会话）。

### 帧原地推进与类别表

计数是每次打印的 ABBA 四次运行，user-only 六事件，PMU 约 83% running（复用后缩放，不是精确全窗口计数）。

| 步骤 | 负载 | cycles 均值变化 | 其它 |
|---|---|---:|---|
| 帧原地推进，对比之前版本 | synthetic10k | −16.4% | STLI −86%，op 队列空增加 |
| 帧原地推进，对比之前版本 | default-bindings308 | −16.7% | STLI −83% |
| 类别表增量，对比帧原地推进 | synthetic10k | −29.9% | 指令 −27%，误预测 −53%，op cache 缺失约 24 倍 |
| 类别表增量，对比帧原地推进 | default-bindings308 | −27.2% | 同上方向 |
| 两步合计（最终构建） | synthetic / default / deep / medium | −42.6% / −42.3% / −42.2% / −35.2% | 每个 filter 都没有超过 2% 的退化 |

证据：[打印优化报告](../../../scripts/perf/parser-pipeline/print-escape-and-frames/data/print-frames-and-classification/report.md)
与[打印计数打包表](../../../scripts/perf/parser-pipeline/print-escape-and-frames/data/counter-runs.tsv)。强度：实测（计数）。

Criterion 时间（同会话 A → B）：

| 用例 | 之前版本 | 两步之后 | 变化 | 证据 |
|---|---:|---:|---:|---|
| print-real/synthetic10k | 2.8640 ms | 1.6105 ms | −43.8%（1.78×） | [最终真实负载对照](../../../scripts/perf/parser-pipeline/print-escape-and-frames/data/print-frames-and-classification/criterion-final-real/point-estimates.tsv) |
| print-real/default-bindings308 | 105.94 µs | 60.10 µs | −43.3%（1.76×） | 同上 |
| print-real/synthetic10k（另一会话复测） | 2.8052 ms | 1.6625 ms | −40.7%（1.69×） | [打印检查点复测](../../../scripts/perf/parser-pipeline/overall/data/print-checkpoint/cmp-print/point-estimates.tsv) |
| print-real/default-bindings308（另一会话复测） | 104.35 µs | 62.32 µs | −40.3%（1.67×） | 同上 |

两次会话的数字不同是正常的会话间差异，各自只与同表基线比较。首次转义直写的 2.6 倍与这里的约 1.7 倍是两次独立对照，
不要连乘成“一次实测的 4.5 倍”。

## 影响与取舍

- 收益：两段对照的倍数相乘约为 4.6 至 4.8 倍（推断：两段分别实测，乘积不是同会话实测）。
- 代价：`args_escape_into` 从约 786 B 长到 2972 B，LLVM 把查表 OR 自动展开成 16/128 B 的标量索引加载加 `vpinsrb`/`vpor`；
  真实负载的 op cache 缺失约增 24 倍。但 op 队列空没有上升，净 cycles 大降，因此保留（实测：计数与代码比对）。
- 决定见[采用打印转义直写与帧原地推进](../decisions/adopt-print-direct-escape.md)。

## 本篇的弯路与失败

| 尝试或判断 | 结果 | 原因 | 教训（问题类与防线） |
|---|---|---|---|
| 只看 op cache 缺失 ×24 就想否决类别表 | 实际净 cycles −27% 至 −30% | 单个前端事件变差不等于前端受限 | 用 cycles 定输赢，机制事件只做解释 |
| 多次 ABBA 因 SMT sibling 忙或基线漂移作废 | 共 7 个目录作废或未采样，全部保留 | 共享机器 | 质量门（sibling busy ≤5%、基线漂移 ≤2%）先判有效再看结果，不覆盖无效数据 |
| 黄金测试里内联了一份 FNV 折叠 | 主线程审阅时改为复用同文件的 `snapshot::digest` | 新造了第二个事实源 | 新增测试工具先搜已有实现 |
| 最终重建与中间构建二进制不同 | 另冻一份补测，不拿中间构建冒充最终版 | 共享工作树里有并行改动 | 每个结论绑定一个冻结二进制的哈希 |
| 曾想加 inline 属性或显式向量化控制 | 未做 | 没有测量支持 | 未测量的属性不进代码 |
