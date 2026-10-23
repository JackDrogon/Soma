# 基础理论

只写这次工作用到的原理。每条分三部分：原理、在本项目中的体现、用到它的主题。
主题文档链接到本页时用概念名，不加锚点；下面每个二级标题就是概念名。

## store-to-load forwarding 与转发停顿

**原理**：刚写入的数据还在 store buffer 里时，随后的读可以直接从 store buffer 取值（转发），不必等写入 L1。
转发要求读的范围被一次写完整覆盖、对齐合适。几次窄写之后接一次宽读（例如分四次写 8 B，再一次读 32 B），
或者读跨越两次写，转发就失败，读要等这些写提交，代价是十几个周期。Zen 3 上的计数事件是
`ls_bad_status2.stli_other`（下文简称 STLI）。按值返回大结构体、`Option<T>` 的取出与放回、枚举重新打标签，都容易
产生“分片写、整块读”。

**在本项目中的体现**：位图版之后，解析的剩余热点落在 32 B `Token` 与解析参数的搬运处，转发停顿约占解析 15%
（工作记录摘要）。直接持值把每命令约 196 次 STLI 降了约 25%；词直接写入待定栈把 `Token` 从 32 B 变成 1 B，解析 STLI
−38%。反例同样来自这里：复制路径用 16 B 窗口读刚写入的字段，STLI +5%，复制变慢。

**用到它的主题**：[交接处转发停顿](topics/store-forwarding-handoffs.md)、[显式栈遍历](topics/explicit-stack-traversal.md)、
[遍历原地处理](topics/build-traversal-in-place.md)、[参数值表示](topics/argument-value-representation.md)、
[复制路径微优化](decisions/withdraw-copy-micro-optimizations.md)。

## Zen 3 的近似 top-down 与 op cache

**原理**：top-down 把每个发射槽位归到 retiring、前端受限、坏推测、后端受限四类，用来判断该改哪一层。
Intel 有官方口径；Zen 3 没有，只能用事件近似。Zen 3 每周期最多派发 6 个宏操作，解码后的宏操作缓存在 op cache 里，
热循环如果装不进 op cache 或跨越太多 64 B 窗口，就退回较慢的解码器，表现为 op 队列空。

**在本项目中的体现**：口径固定为 retiring = `ex_ret_ops` / (6 × cycles)；前端 = `de_dis_uop_queue_empty_di0`、
`ic_fetch_stall.*`、op cache 缺失；坏推测 ≈ `ex_ret_brn_misp` × 约 15 周期；后端 = `de_dis_dispatch_token_stalls{1,2}.*`
与 STLI。经验是判断前端代价看 op 队列空，不只看 op cache 缺失数：打印帧改动让缺失数上升，op 队列空却没变，时间也没变。
`nmi_watchdog` 占一个计数器时，6 事件会复用（running 约 83%），要分组到每组 ≤5 个硬件事件。

**用到它的主题**：[方法](method.md)、[输入源单态化](topics/source-monomorphization.md)、
[打印转义与帧](topics/print-escape-and-frames.md)、[词直接写 arena](decisions/withdraw-direct-arena-words.md)、[PGO](decisions/defer-pgo.md)。

## 内联的代价模型

**原理**：内联去掉调用与返回、让调用方看到被调方的常量，但会扩大调用方的栈帧和寄存器压力。一个函数用到的
callee-saved 寄存器越多、栈帧越宽，序言与尾声就越重，而它们在每次调用时都要付。大函数内联进热循环会把冷代码带进
热窗口，代码布局随之移动，op cache 与分支预测的结果也会变。所以内联既可能快很多，也可能慢很多，必须测。

**在本项目中的体现**：`peek` 每个 token 调 2 到 3 次，每次付大栈帧的序言与尾声；改成内联快路径、慢路径
`fill_lookahead` 不内联之后，解析 −6.4%。反方向的例子：普通语句不压帧让 `Commands::step` 从内联变成独立大函数，
synthetic +17%；边解析边构建让共用语法帧从 64 B 涨到 104 B，load +21.6%；输入源单态化首版把 File 实例内联进
`Context::parse`，long-args +5.4%，File 入口标 `#[cold]` 后降到 +0.64%。

**用到它的主题**：[交接处转发停顿](topics/store-forwarding-handoffs.md)、[输入源单态化](topics/source-monomorphization.md)、
[构建侧 flag 掩码与菜单游标](topics/build-flag-mask-and-menu-cursor.md)、[普通语句不压帧](decisions/withdraw-statement-frame-skip.md)、
[边解析边构建](decisions/withdraw-streaming-build.md)。

## SIMD 分类摊销

**原理**：逐字节判断“这个字节是不是特殊字符”是一串分支。SIMD 可以一次比较 64 个字节，得到一个 64 位位图，之后每次
查询“下一个特殊字节在哪”只是一次移位加 `tzcnt`。分类成本摊到整块；如果每次查询都从头做一次 16 字节比较，而字节段
本身只有几字节，SIMD 反而比查表慢。

**在本项目中的体现**：逐次 u8x16 扫描在短字节段上慢 0.4% 到 9.4%，被否决；反过来把分类摊到 64 字节块、查询只剩移位，
位图版与相邻交接改动合计解析 −27% / −23%。位图首版反而慢 3% 到 11%：`load_or_default` 被展开成逐 lane 分支、查询函数
不内联，修正之后才见到摊销收益。

**用到它的主题**：[lexer 整段拷贝与位图分类](topics/lexer-bulk-copy-and-bitmap.md)、[逐次 u8x16 扫描](decisions/reject-short-run-simd-scan.md)。

## niche 优化与枚举标签

**原理**：Rust 能把枚举的标签塞进某个字段不可能取到的值（niche）里，这样 `Option<T>` 或多变体枚举不比 `T` 大。
没有 niche 的类型包进枚举时要多一个标签字段，构造时多一次写，读时常常变成“窄写后宽读”。

**在本项目中的体现**：hipstr 的小字节串没有可用的 niche，每次包进 `ArgValue` 多一次标签写，再宽读时触发转发停顿。
自有小字节串把长度字节兼作标签，类型 24 B，long-args 解析 −34.7%，load −5.4% / −5.9%。

**用到它的主题**：[参数值表示](topics/argument-value-representation.md)。

## arena 与逐节点分配

**原理**：逐节点分配让每个节点付一次分配与释放，节点散在堆上；arena 一次分配一大块，节点按顺序放进去，用下标
或区间引用，释放时整块归还。arena 只增不减，扩容成本由最大尺寸决定，按输入长度预留可以免掉中途扩容。

**在本项目中的体现**：扁平解析树把解析结果放进参数 arena 与命令 arena，每命令 malloc 2.89 → 1.22，load −12% 到 −14%。
预留两个 LIFO 栈没用，因为栈在第一条命令就到峰值；反过来真正反复扩容的是只增不减的 arena，按输入长度预留之后
解析 cycles 31.17M → 29.83M。

**用到它的主题**：[扁平解析树与 arena](topics/flat-parse-tree-arena.md)、[预留 LIFO 栈](decisions/reject-reserving-lifo-stacks.md)、
[区间词](decisions/withdraw-arena-range-words.md)。

## Rc 共享所有权与无法池化

**原理**：`Rc<T>` 的控制块和值在一次分配里，由标准库分配器管理。安全 Rust 没有办法让 `Rc` 从自定义池里分配
（`Rc::new_in` 需要不稳定的 `Allocator`，实现它要 `unsafe`）。共享子树释放时只能减引用；只有 `Rc::try_unwrap` 成功的
子树才能由当前遍历继续展开。

**在本项目中的体现**：流水线最后剩下约 1.22 次 malloc / 命令，主要是每个 `{ }` 块的 `Rc<CmdList>`，这是用户可见的共享
语义要求的分配，所以虽然用户允许内存池，最终也没有做。析构用显式栈时，只展开独占的子节点，共享节点正常减引用。

**用到它的主题**：[内存池与输出 arena](decisions/defer-memory-pool-and-output-arena.md)、[显式栈遍历](topics/explicit-stack-traversal.md)、
[复制路径微优化](decisions/withdraw-copy-micro-optimizations.md)。

## 哈希与比较次数

**原理**：线性扫描是 O(n) 次比较，二分是 O(log n) 次，哈希是一次哈希加约一次比较。当每次比较是 `memcmp` 调用时，
真正的成本是比较次数乘以每次调用的固定开销，减少轮次不等于减少比较。

**在本项目中的体现**：命令表 92 项，二分之后每次查找仍约 21 次 `memcmp`，load 只快约 2.6%；改成启动时预算全名与别名的
哈希表、8 字节乘法 hasher，load −15.76%（相对二分版）、build −30.79%。

**用到它的主题**：[命令查找哈希](topics/command-lookup-hash.md)、[二分查找命令表](decisions/reject-binary-search-lookup.md)、
[构建侧 flag 掩码与菜单游标](topics/build-flag-mask-and-menu-cursor.md)。

## 递归与显式栈

**原理**：递归遍历让原生调用栈深度等于输入深度，线程栈有限（Soma 工作线程 2 MiB），深输入就会溢栈。显式栈把待处理
的帧放在堆上，调用栈深度固定。代价是每层多一次帧的写入与读回；帧越宽，搬运越贵，也越容易遇到转发停顿。

**在本项目中的体现**：2 MiB 栈下 14 项深树用例原来 11 项溢栈；改显式栈后全部通过。构建原来还有超线性成本（日志关闭
时仍逐层遍历子树），修复后 2499 层 build 785.7 ms → 1.03 ms。复制的帧从约 230 B 缩到约 50 B，回退仍剩约 +10%，作为
常数代价接受。

**用到它的主题**：[手写递归下降](topics/recursive-descent-rewrite.md)、[显式栈遍历](topics/explicit-stack-traversal.md)、
[遍历原地处理](topics/build-traversal-in-place.md)。

## 分配次数与触达内存

**原理**：分配的成本有两部分：分配器调用本身，以及新内存第一次被触达时的缓存缺失。不同分配器差别很大，所以按用户要求
不假设某个分配器很快，而是数调用次数、看触达的内存量（L1D 缺失）。少分配不一定更快：如果省下分配的代价是更宽的帧或
更多搬运，总时间可能变坏。

**在本项目中的体现**：分配计数用 `LD_PRELOAD` 计数器（[计数器源码](../../scripts/perf/parser-pipeline/common/alloccount.c)），
load 每命令 malloc 约 12.5 + realloc 约 2.1 降到 1.22 + 0.07。反例：`SmallVec` 内联减少了分配，却让 build 帧变宽，
中间版本 build 约 +25%；复制按精确容量构建只省了每命令约 0.005 次 realloc，却多了常驻分支，复制 +4.6%。

**用到它的主题**：[扁平解析树与 arena](topics/flat-parse-tree-arena.md)、[参数值表示](topics/argument-value-representation.md)、
[命令树分配削减](topics/command-tree-allocation-cuts.md)、[复制路径微优化](decisions/withdraw-copy-micro-optimizations.md)。

## 配对计时与噪声

**原理**：同一台机器上，频率、其它进程、代码布局都会让单次计时漂移。把基线 A 和候选 B 放在同一会话里交错运行，
每块算一个对数比，用块间方差给区间，可以抵消慢漂移。先用 A/A（同一二进制对自己）量出噪声，再按噪声定样本量；
事先登记门槛，区间跨 0 就报“不确定”，不追加轮次挑结果。“两个 B 都快于两个 A”这类极值规则在小效应上几乎永远
不显著。

**在本项目中的体现**：A/A 下解析 cycles 块间标准差 0.42%；短参数 `load-real` 12 轮的标准差 0.59% / 0.50%，区间半宽约
±0.4%。在这之前分辨不出 1% 到 3% 的效应，主因是每个候选只有 1 到 2 块、再套极值规则，而不是机器噪声。

**用到它的主题**：[方法](method.md)、[测量协议](decisions/measurement-protocol.md)，以及全部流水线主题的数据一节。
