# Parser 流水线性能证据归档

本目录保存 2026-10-05 至 2026-10-08 的可读文本证据，供 [parser 性能文档](../../../docs/parser-perf/README.md)引用。
这是证据归档，不是新的性能测试，也不是完整历史源码、二进制或 tmux 兼容性承诺。

## 目录索引

主题目录与文档同名，`data/` 放测量与报告；共用测量只存一份：菜单游标见构建交接报告，首次转义直写与二分查找合测见二分实验目录。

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
| `recursive-descent-rewrite/` | 递归下降主题的独立归档 |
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
| `withdraw-inline-copy-stack/` | 栈安全主题的额外历史实验 |

## 文件命名与证据强度

- 文件保留原名；历史版本标签可能出现在文件名、报告、哈希和数据列中，目录使用描述性短语。
- `report.md` 是历史报告副本；局部链接可能指向未入库采样或旧路径，引用时应指向本目录实际存在的证据。
- `summary.tsv` 保留当时打印的舍入值；`point-estimates.tsv` 从 Criterion estimates 提取 typical point 和进程内区间，单位 ns。
- `rounds.tsv` 保存每轮两侧 typical point、原 block 名和 SMT ticks，17 位有效数字；有 slope 用 slope，否则 mean。缺失 ticks 留空，不补造；原始 samples 未复制，不能使用 `--quantile`。
- `counter-runs.tsv` 的 `file` 列保留原文件名与描述性目录，`csv_row` 逐字保留原 CSV 行；`blocks.py` 直接支持，归一化、对数比、排除规则和统计公式不变。
- `*.source-lines.tsv` 保留数值与源码行，去掉截断函数显示；外部符号只留库名，不删计数行。`*.text-size.tsv` 只留 `.text` 与 Total，均不是完整反汇编。
- `record-summary.md` 是工作记录摘录，不是原始测量或重新取得的区间；已清理的历史 `verify-*` 只能标为“工作记录摘要，原始报告已删除”。
- 原始 perf/IBS/BRS 采样、`perf.data`、dump、二进制、构建产物、源码 tar、Criterion 原始样本目录、完整会话导出、其它主题及敏感会话资料未入库；过大或重复显示用处理表替代。
- `overall/data/flat-tree-checkpoint/` 只覆盖扁平树阶段，不是直接词 sink 的最新端到端对照；不同会话增量收益不能连乘后冒充同会话实测。

机器地址与截断符号的显示文本不盲改：能保留数值的生成处理表，其余不入库。区间词补丁仅移除一条不影响应用的 `index` 元数据行；
差分 harness 的一个字节字面量改为等价十六进制转义；flag 报告的重定位 section 名改为中文说明，数字不变。溯源与排除清单见历史 consolidation 产出。

## 脚本怎么运行

从仓库根调用：输出参数 `-` 默认写入 `_ref/tmp/parser-perf/`，可用 `PARSER_PERF_OUT` 覆盖；通过 `git rev-parse --show-toplevel` 定位仓库，拒绝覆盖归档。
计时锁与历史入口共享 `_ref/tmp/bench-cpu<CPU>.lock`；addr2line 从 PATH 查找，可设 `ADDR2LINE`。只读复算示例：

```sh
PYTHONDONTWRITEBYTECODE=1 python3 scripts/perf/parser-pipeline/common/blocks.py \
  scripts/perf/parser-pipeline/store-forwarding-handoffs/data/direct-word-sink/crit-main --max-sibling 50
PYTHONDONTWRITEBYTECODE=1 python3 scripts/perf/parser-pipeline/common/blocks.py \
  scripts/perf/parser-pipeline/method/data/counterbalanced-calibration/parse --max-sibling 50 --event cycles:u
```

`common/` 测量入口：`blocks.sh`、`compare.sh`、`perf-stat.sh`、`alloc.sh`、`parser-diff.sh`；采样分析入口：`topdown.py`、`line-profile.py`、`brs-callers.py`、`hot-footprint.py`。
测量需显式提供冻结 bench binary；perf 还需 Linux 权限与计数事件。`alloc.sh` 默认取输出根的 `alloccount.so`，可设 `ALLOC_COUNT_SO`；归档只有 `alloccount.c`，需自行编译，其 libc 私有入口转发不是跨分配器产品能力。
差分 runner 需调用方准备快照与 pin tree；边界见 [`common/parser-diff.md`](common/parser-diff.md)。历史补丁不保证适用于当前 HEAD，归档不补造源码或启动构建。

实测环境、历史结果与 smoke 记录见 [parser 性能文档](../../../docs/parser-perf/README.md)及[维护指南](../../../docs/parser-perf/maintenance.md)；当前基准运行见 [benches/README.md](../../../benches/README.md)。
