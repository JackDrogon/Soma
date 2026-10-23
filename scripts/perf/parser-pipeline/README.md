# Parser 流水线性能证据归档

本目录保存 2026-10-05 至 2026-10-08 的可读文本证据，供 `docs/parser-perf/` 引用。
这是证据归档，不是新的性能测试，也不是完整历史源码、二进制或 tmux 兼容性承诺。
流水线证据的实测环境为 Linux x86_64、AMD EPYC 7R13、固定 nightly 工具链。

## 目录索引

主题目录下的 `data/` 放测量与报告；下列九个主题与交付文档的主题文件同名。
一个测量同时支持多篇文档时只存一份：例如菜单游标在构建交接报告内，首次转义直写与二分查找的合测在二分实验目录内。

| 目录 | 对应内容 |
| --- | --- |
| `common/` | 计时块、计数、近似 top-down、行级 profile、BRS、分配计数与 parser 差分工具；共用路径策略 |
| `method/data/` | A/A 标定、短协议、失败的并行配对与作废的并发计时 |
| `overall/data/` | 初始基线、扁平树检查点、后续合并检查点、分配与差分摘要 |
| `flat-parse-tree-arena/data/` | 扁平 raw AST、arena 分配与按输入长度预留 |
| `argument-value-representation/data/` | 共享字节串、SmallVec、自有 niche 小字节串 |
| `lexer-bulk-copy-and-bitmap/data/` | 连续字节拷贝、位图分类及相邻合并状态 |
| `command-lookup-hash/data/` | 精确拼写哈希；实际配对基线是二分查找版，不是流水线最初版本 |
| `print-escape-and-frames/data/` | 打印帧原地推进、转义分类与打印复测 |
| `build-traversal-in-place/data/` | 第一批原地构建、复制遍历与单语句内联集合 |
| `store-forwarding-handoffs/data/` | 直接持值、builder 槽、内联 peek、借词槽、命令槽、直接词 sink |
| `source-monomorphization/data/` | 按输入源单态化、File 冷入口与 Buffer 内联 |
| `build-flag-mask-and-menu-cursor/data/` | flag 掩码、quiet 打印；菜单游标的合测引用构建交接报告 |
| `recursive-descent-rewrite/` | 递归下降主题所有者维护；不属于本次流水线归档的修改范围 |
| `explicit-stack-traversal/` | 栈安全主题所有者维护 |
| `disabled-log-check/` | 栈安全主题所有者维护 |
| `command-tree-allocation-cuts/` | 栈安全主题所有者维护 |

`experiments/` 的每个目录对应同名决策页，均包含 `data/`：

| 实验目录 | 内容 |
| --- | --- |
| `reject-binary-search-lookup/` | 二分查找与首次转义直写的 point 表；调用比较次数另有工作记录摘录 |
| `reject-short-run-simd-scan/` | 短普通字节段逐次 SIMD 扫描 |
| `reject-reserving-lifo-stacks/` | 栈预留无效，反向得到 arena 预留；共享计数在扁平树目录 |
| `withdraw-single-char-token-fast-path/` | 单字符 token 特例路径 |
| `withdraw-batch-plain-words/` | grammar 与 lexer 两版普通词批量读取 |
| `withdraw-memchr-slow-word/` | 慢路径词扫描与 marks 调整 |
| `withdraw-copy-micro-optimizations/` | 精确容量、结构化 flag 复制、窗口检测 |
| `withdraw-arena-range-words/` | 字节区间词原型及最终槽位物化调整版 |
| `withdraw-streaming-build/` | 可回滚的边解析边构建原型 |
| `withdraw-statement-frame-skip/` | 普通语句不压帧；合并报告也涉及直写 arena 与慢路径扫描 |
| `withdraw-direct-arena-words/` | 块槽内写与无块词直接写 arena；它们是不同实验 |
| `reject-grammar-frame-shrink/` | 先测量再否决；仅有工作记录测量摘要 |
| `defer-pgo/` | 训练集等于测量集的乐观上限，不是产品构建参数 |
| `defer-memory-pool-and-output-arena/` | 未实施方案及当时理由，没有对照实验 |
| `withdraw-inline-copy-stack/` | 栈安全主题所有者维护的额外历史实验；不属于流水线归档修改范围 |

## 文件命名与证据强度

- 复制的文件保留原名；历史版本标签可能出现在文件名、报告、哈希和数据列中，目录使用描述性短语。
- `report.md` 是当时报告的保留副本，不是本次重写的主题文档。其局部链接可能指向未入库的原始采样或旧路径；
  正式交付文档必须链接本目录内实际存在的证据，不直接照抄历史报告链接。
- `summary.tsv` 保留当时打印的舍入值；`point-estimates.tsv` 从 Criterion estimates 提取 typical point 和进程内区间，单位 ns。
- `rounds.tsv` 保存每轮两侧 typical point、原 block 名和 SMT ticks，使用 17 位有效数字；
  有 slope 就用 slope，否则 mean。缺失 ticks 留空，不能补造。原始 Criterion samples 未复制，故不能对归档表使用 `--quantile`。
- `counter-runs.tsv` 将大量小 CSV 打包为可读 TSV：`file` 列保留原文件名与描述性目录，
  `csv_row` 列逐字保留原 CSV 行；`blocks.py` 直接支持此格式，归一化、对数比、排除规则和统计公式不变。
- `*.source-lines.tsv` 保留所有数值与源码行，去掉截断的函数显示；外部符号只保留库名，不删计数行。
  `*.text-size.tsv` 只保留 `.text` 与 Total。它们是处理表，不是完整反汇编。
- `record-summary.md` 明确表示工作记录摘录，不能当成原始测量或重新取得的区间。

为通过仓库 `typos`，机器地址与截断符号触发的显示文本没有盲目纠正：能保留数值的生成处理表，其余不入库。
区间词原型补丁仅移除一条不影响 patch 应用的 `index` 元数据行；差分 harness 的一个字节字面量改为等价十六进制转义；
flag 报告中的重定位 section 名改为中文说明，数字不变。详细溯源与排除清单保留在本次工作记录的 consolidation 产出中。

## 脚本怎么运行

从仓库根目录调用。写输出的入口用 `-` 表示默认输出位置，默认根为 `_ref/tmp/parser-perf/`；
`PARSER_PERF_OUT` 可以覆盖该根。路径策略通过 `git rev-parse --show-toplevel` 定位仓库，拒绝覆盖本归档。
计时锁仍与历史入口共享 `_ref/tmp/bench-cpu<CPU>.lock`。需要 addr2line 的工具通过 PATH 查找，可设 `ADDR2LINE`。

只读复算示例（本次已实际运行）：

```sh
PYTHONDONTWRITEBYTECODE=1 python3 scripts/perf/parser-pipeline/common/blocks.py \
  scripts/perf/parser-pipeline/store-forwarding-handoffs/data/direct-word-sink/crit-main --max-sibling 50
PYTHONDONTWRITEBYTECODE=1 python3 scripts/perf/parser-pipeline/common/blocks.py \
  scripts/perf/parser-pipeline/method/data/counterbalanced-calibration/parse --max-sibling 50 --event cycles:u
```

测量入口的 usage：`blocks.sh`、`compare.sh`、`perf-stat.sh`、`alloc.sh`、`parser-diff.sh`；
采样分析入口：`topdown.py`、`line-profile.py`、`brs-callers.py`、`hot-footprint.py`。
它们需要调用方明确提供冻结 bench binary；perf 入口还需要相应 Linux 权限与计数事件。
`alloc.sh` 默认从输出根取 `alloccount.so`，也可设 `ALLOC_COUNT_SO`；仅归档了 `alloccount.c`，本次没有编译它。
该计数器通过 libc 私有入口转发调用，是本次 Linux 测量工具，不是跨分配器通用的产品能力。

差分 runner 仍使用调用方准备的快照和 pin tree；`parser-diff.md` 解释构建与测试边界。
历史快照是相对当时 HEAD 的补丁，不保证能直接用于当前 HEAD；本归档不暗中补造缺失源码或启动构建。

### 本次 smoke 结果

- 五个 Bash 文件语法检查、全部 Python AST 检查和十个 usage 入口通过；`topdown.py` 保留 usage 返回 2 的原约定。
- 15 份逐轮 Criterion 表与 3 份计数数据集用归档 `blocks.py` 复算，所有指标和排除原因与原脚本一致。
- 主树直接词 sink：load 两档 −3.66% / −3.85%，12 轮，零排除；
  A/A parse cycles：块间标准差 0.42%，10 块，零排除。
- harness 副本与原文逐字比对：差异仅为输出默认路径与等价字节转义，没有更改生成器、比较面或测量逻辑。
- 完整只读复算记录见 `method/data/script-smoke.txt`；主树五文件快照为直接词 sink 目录内的 `wordsink-main.patch`。
- 未运行构建、bench、perf 采样、差分测试执行或全量验收；本次 smoke 不代表这些运行路径已重新通过。

## 没有入库的内容

原始 perf/IBS/BRS 采样、`perf.data`、dump、二进制、构建产物、源码 tar、Criterion 原始样本目录、完整会话导出均未入库。
也没有复制其它主题或敏感会话资料。超过大小阈值的文件以及大量重复的逐进程显示优先用处理表替代。

历史 `verify-*` 目录在临时目录清理后已不存在：相关通过/失败只能标为“工作记录摘要，原始报告已删除”。
`overall/data/flat-tree-checkpoint/` 是扁平树阶段的整体对照，**不是**截至直接词 sink 的最新端到端对照；
不能把不同会话的增量收益连乘后冒充同会话实测。
