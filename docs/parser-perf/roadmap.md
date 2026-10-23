# 路线图

还没做的候选，以及需要用户拍板的事。候选按“影响 × 把握 ÷ 成本”粗排；影响写预期量级和依据，把握写依据有多硬。
被撤回或否决的方向不在这里，见[假设登记](hypotheses.md)和对应决策页。

## 前提：先在当前主树重新 profile

词直接写入待定栈（`6cf4b83`）之后，`Token` 只有 1 字节，synthetic 解析的转发停顿降了约 38%（实测，pin 树计数），Buffer `fill_lookahead` 的栈预留从 168 B 降到 152 B
（代码比对），两项都见[词写入实验报告](../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/direct-word-sink/report.md)；
主树 load 的计时见[交接处的转发停顿](topics/store-forwarding-handoffs.md)。
下面多数候选的依据来自这之前的 profile，热点分布已经变了。第一步是在当前主树用 `line-profile.py` 重做按源码行的 cycles 与转发停顿
profile，再按新数据重排下表。做法见[维护须知](maintenance.md)的操作指南。

## 候选

| 排序 | 候选 | 影响（预期与依据） | 把握 | 成本 | 备注 |
| --- | --- | --- | --- | --- | --- |
| 1 | 命令查找单项缓存：连续同名命令直接复用上次结果 | 命令查找加 memcmp 约占 build 7%（旧 profile，工作记录摘要）；预期 build −3~5%、load −1.5~2%（推断） | 中：配置里同名命令常连续出现（如成串 `bind-key`），但哈希已是一次探测，缓存判断本身也有成本 | 低：一处局部改动，`lookup_matches_scan` 守语义 | 缓存必须以 `scan_table` 的结果为准，不能形成第二套匹配规则 |
| 2 | 缩小每 token 的 lexer 入口栈帧：热路径只留缓存块内的普通词与单字符 token，其余移出，减少 callee-saved 保存 | 旧 profile 入口与返回约 2.4M op，每 token 约 17 op（工作记录摘要）；词写入后帧已缩小，要按新 profile 重估 | 中低：同类拆分（普通语句不压帧）曾因丢内联而大幅变慢 | 中 | 必须比对拆分后 `fill_lookahead` 与驱动循环的内联状态 |
| 3 | 无 `{` 的命令直接在 arena 切片上构建，不经构建器取词与压栈 | 中转约占 load 6~8%（工作记录摘要）；预期 load −2~4%（推断） | 中：边解析边构建失败的原因是共用语法帧变宽，这里只改构建侧，不碰语法 | 中 | 带块命令仍走原路径；两条路径要共用参数规则，不能复制 |
| 4 | 重测 PGO 上限 | 上次测得指令与误预测大降，但转发停顿上升，净 cycles 只约 −2%（[PGO 只量上限](decisions/defer-pgo.md)）；转发停顿已降，上限可能变化 | 低到中 | 低：只量上限，不进产品构建 | 训练集等于测量集，只是乐观上限 |
| 5 | 块槽内写词复测 | 机制有效（转发停顿下降），但当时布局平移让 op cache 缺失上升、cycles 变慢（[撤回词直接写 arena](decisions/withdraw-direct-arena-words.md)） | 低：词写入改动后槽位布局已变 | 低：原型补丁在归档里 | 先确认原型能否应用到当前主树 |
| 6 | 位置参数回调与模板扫描的固定开销 | `ArgumentParseSpec::parse` 自身约占 build 16%（旧 profile，工作记录摘要） | 中低：没有具体方案 | 中 | 先在新 profile 里拆出可省部分 |
| 7 | 冷热分离：罕用分支 `#[cold]` 或不内联，缩小热窗口 | 主要换稳定性：同一指令数下 op 队列空可差约三分之一、cycles 差 1~3%（工作记录摘要） | 低：收益难预估 | 中：要逐个确认分支确实冷 | 判断前端代价看 op 队列空，不看缺失数 |
| 8 | 复核每命令约 1.22 次 malloc 的来源 | 分配次数见[扁平树检查点分配表](../../scripts/perf/parser-pipeline/overall/data/flat-tree-checkpoint/alloc-per-command.txt)；大头推断是每块一个 `Rc<CmdList>`、长词共享存储、根列表扩容 | 中 | 低：`alloc.sh` 加调用栈归因 | 只是复核，结果决定是否值得处理每块的 `Rc<CmdList>` 分配 |
| 9 | 变长 memcpy 的误预测 | 词长不定使 memmove 内部分支误预测；自有小字节串的定长窗口已去掉一部分 | 低 | 中 | 先量剩余的变长拷贝还有多少 |
| 10 | 每个 `{ }` 块的 `Rc<CmdList>` 分配 | 剩余分配的大头（推断） | 低 | 高：影响面超出 parser，安全 Rust 无法池化 `Rc` 本体 | 需要用户决定，见下 |

## 待用户决定

| 事项 | 选项与影响 |
| --- | --- |
| 是否把归档脚本接入 `just` | 接入后复现更方便；但脚本依赖 perf 权限、冻结二进制和 CPU 锁，不适合进默认验收。可以只加不进 `verify` 的 perf 组 recipe |
| 是否引入自动化回归门禁 | 指令数阈值、关键函数内联检查、栈帧宽度检查（[维护须知](maintenance.md)里列的建议，均未实现）。需要 perf 权限与固定工具链，进 CI 前要定阈值与噪声 |
| 是否处理每块的 `Rc<CmdList>` 分配 | 要改命令树的共享方式或引入输出树 arena（需 `unsafe impl Allocator`，与 crate 级 `unsafe_code = "deny"` 冲突），见[内存池与输出 arena](decisions/defer-memory-pool-and-output-arena.md) |
| 是否扩大测量覆盖 | 目前只在一台 Zen 3、一个工具链、`target-cpu=native` 下测过，见[适用范围](scope.md)。要不要加 generic ISA 或其它 CPU 的复测 |
