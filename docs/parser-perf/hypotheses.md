# 假设登记

这段时间提出过的全部性能假设，包括被证伪的和还没验证的。状态只有三种：证实、证伪、未验证。
“关键实验”写最终定案的那次；数据与过程在“证据”列链接的主题或决策页。没有对立假设记录的，写出当时实际被排除的那个解释。

## 解析：lexer 与语法

| 假设 | 提出时的依据 | 对立假设 | 关键实验 | 状态 | 证据 |
| --- | --- | --- | --- | --- | --- |
| 手写递归下降与显式帧栈比表驱动解析快，且能逐字节对齐诊断 | 表驱动每 token 查表、归约开销固定 | 收益被兼容所需的特殊处理吃掉 | 正式 Criterion 纯解析组与 8 seed 差分 | 证实 | [递归下降重写](topics/recursive-descent-rewrite.md) |
| 解析树改成扁平 arena 能大幅减分配并加速 | 逐节点分配约 12.5 次每命令 | 剩余分配主要在输出树，解析侧收益小 | 同会话交错对照与分配计数 | 证实 | [扁平解析树](topics/flat-parse-tree-arena.md) |
| 预留两个 LIFO 栈能减少扩容 | 栈反复增长 | 栈在第一条命令就到峰值，真正反复扩容的是 arena | 计数：指令几乎不变，load 略慢；反过来按输入长度预留 arena 有效 | 证伪（反向得到 arena 预留） | [否决预留 LIFO 栈](decisions/reject-reserving-lifo-stacks.md) |
| 每次调用的 u8x16 字节段扫描比查表快 | SIMD 一次比 16 字节 | 配置里字节段只有几字节，建向量的固定成本更高 | 同会话对照，long-args 最差 | 证伪 | [否决短字节段 SIMD 扫描](decisions/reject-short-run-simd-scan.md) |
| 把分类摊到 64 字节块，查询只剩移位，能加速 lexer | 上一条的反向 | 位图簿记本身太重 | 首版反而变慢；修正掩码读取与查询内联后对照与计数 | 证实（首版失败的原因是代码生成，不是分类成本） | [lexer 整段拷贝与位图](topics/lexer-bulk-copy-and-bitmap.md) |
| 自有 niche 小字节串比 hipstr 快 | hipstr 内联构造走变长 memmove；无 niche 多一次标签写 | 只是分配少了，不一定更快 | 同会话对照与 top-down | 证实（内联构造两版更慢，改不内联窗口构造后才成立） | [参数值表示](topics/argument-value-representation.md) |
| 单字符 token 走首字节快路径能省指令 | 每 token 一次通用逐字节路径 | 这类 token 占比小，省下的十条左右指令被布局波动淹没 | 两次 ABBA 计数块 | 证伪（噪声内） | [撤回单字符快路径](decisions/withdraw-single-char-token-fast-path.md) |
| 连续普通词批量读取（语法侧或 lexer 侧）能降每词开销 | long-args 每词约 289 条指令，大多是往返 | 真实配置里普通词连续段很短，进出开销抵消节省 | ABBA 复核：long-args 大降，真实负载不降或变慢 | 证伪（要降的是所有 token 的单位开销） | [撤回批量普通词](decisions/withdraw-batch-plain-words.md) |
| 慢路径词找 NUL 或 `=` 改用 memchr 更快 | 逐字节扫描闭包是热点之一 | 改动波及所有普通词的返回路径 | 计数与计时对照 | 证伪 | [撤回 memchr 慢路径](decisions/withdraw-memchr-slow-word.md) |
| `peek` 每次付 lexer 大栈帧的序言与尾声，内联快路径能省掉 | 行级 profile 里 `peek` 自身行占比高 | 开销在 lexer 本体 | 指令与转发停顿计数、计时 | 证实 | [交接处的转发停顿](topics/store-forwarding-handoffs.md) |
| 输入源按类型单态化能去掉热循环里的分派 | 每次查询一次 match | 单态化让代码膨胀、内联变化，抵消收益 | 同树对照；首版 long-args 变慢，File 入口 `#[cold]` 后消除 | 证实 | [输入源单态化](topics/source-monomorphization.md) |
| 解析里剩余的大头是 token 交接处的转发停顿 | 转发停顿约占解析 15%（工作记录摘要） | 语法帧宽度才是大头 | 按源码行的转发停顿采样：`fill_lookahead` 约四成，与帧相关约 5% | 证实 | [交接处的转发停顿](topics/store-forwarding-handoffs.md) |
| 缩小语法帧能明显降低转发停顿 | 边解析边构建原型里帧变宽就慢了三成 | 帧在内联的驱动循环里本来就便宜 | 先测量：与帧相关的停顿只约 5%，上限不到 1%（推断） | 证伪（未实施） | [否决缩小语法帧](decisions/reject-grammar-frame-shrink.md) |
| 普通语句不压帧能省掉帧搬运 | 帧写入与 SmallVec 操作约 2M op | 拆出的 `step` 不再内联，每条语句多付一次大栈帧 | 计数与计时对照 | 证伪 | [撤回普通语句不压帧](decisions/withdraw-statement-frame-skip.md) |
| 无块命令的词直接写 arena 能省一次复制 | 待定栈到 arena 的复制约 0.67M op | 带块命令要把词挪回，布局变化抵消 | 计数对照；块槽内写也测过 | 证伪（块槽内写待新布局复测，未验证） | [撤回词直接写 arena](decisions/withdraw-direct-arena-words.md) |
| 解析树的词改存字节区间能去掉 lexer 的字符串构造与宽搬运 | Token 与参数 32 B 搬运 | 构建侧要多一次物化与长词二次拷贝 | 7 轮正式计时与调整版 8 轮 | 证伪（未达晋级线） | [撤回区间词](decisions/withdraw-arena-range-words.md) |
| 词直接写入待定栈、`Token` 只带种类能消掉交接停顿 | 上一行的停顿分布 | 尾槽所有权让语法更复杂、更慢 | 12 轮主树计时、计数块与差分 | 证实 | [词直接写入待定栈](decisions/adopt-direct-word-sink.md) |

## 构建、打印、复制与析构

| 假设 | 提出时的依据 | 对立假设 | 关键实验 | 状态 | 证据 |
| --- | --- | --- | --- | --- | --- |
| 深嵌套构建超线性来自日志关闭时的子树遍历 | 2499 层构建约 0.79 秒 | 来自分配器或日志锁 | 去掉遍历后同会话重放 | 证实 | [显式栈遍历](topics/explicit-stack-traversal.md) |
| 打印超线性来自逐层再转义 | 早期读代码的印象 | 来自逐层重打内层 | 代码比对：`ESCAPED` 只影响当前层分隔符 | 证伪（原因是逐层重打） | [正确性记录](correctness.md) |
| 显式栈后复制的常数回退来自宽帧搬运的转发停顿 | 帧约 230 B | 来自分配器或日志 | 帧缩到约 50 B 后回退缩小；原始采样已清理 | 未验证（推断，原始 perf 缺失） | [显式栈遍历](topics/explicit-stack-traversal.md) |
| SmallVec 帧加强制内联能消除复制回退 | 帧变小、调用变少 | 内联让帧更宽 | 深链复制更慢 | 证伪 | [内联栈实验历史](../../scripts/perf/parser-pipeline/experiments/withdraw-inline-copy-stack/data/history.md) |
| `reserve_exact` 比 `reserve` 少浪费、更快 | 容量已知 | 失去几何增长，后续追加反复扩容 | 计时对照（只留摘要） | 证伪 | [分配削减](topics/command-tree-allocation-cuts.md) |
| 日志关闭检查加锁是可观成本 | 每个日志宏都加解锁 | 宏参数已短路，锁很便宜 | 没有独立 A/B | 未验证（已按代码比对修掉） | [日志关闭检查](topics/disabled-log-check.md) |
| 二分查找命令表就够了 | 线性扫描比较多 | 仍要约 21 次 memcmp | 同会话对照只快约 2.6% | 证伪（反向得到哈希） | [否决二分查找](decisions/reject-binary-search-lookup.md) |
| 预算哈希表能让查找接近一次探测 | 上一行的反向 | 哈希本身比几次比较贵 | 同会话对二分版基线 | 证实 | [命令查找哈希](topics/command-lookup-hash.md) |
| 打印帧原地推进、转义单遍类别表能大幅加速打印 | 帧入栈宽读占样本多 | 只是 op cache 缺失 | 同会话对照 | 证实 | [打印转义与帧](topics/print-escape-and-frames.md) |
| 解析参数直接持值、命令原地构造能消掉构建的搬运停顿 | 每命令约 196 次转发停顿 | 搬运不是主因 | 计时与转发停顿计数；语法侧原地构造三种写法无效 | 证实（构建侧）；语法侧证伪 | [交接处的转发停顿](topics/store-forwarding-handoffs.md) |
| 命令事务自动内联更快 | 少一次调用 | 内联后前端队列空增加 | 计时对照 | 证伪（改为 `#[inline(never)]`） | 同上 |
| flag 掩码与菜单游标能降 build | 逐字符判定与平方回调 | 收益太小，测不出 | 长协议计时与计数 | 证实 | [构建侧算法](topics/build-flag-mask-and-menu-cursor.md) |
| 复制按源精确容量、结构化复制、窗口 SIMD 检测能加速复制 | malloc 族约 19%、`spilled()` 6.4% | 分配大头是每块固有的 `Rc<CmdList>` | 三项各自对照都变慢 | 证伪 | [撤回复制三项](decisions/withdraw-copy-micro-optimizations.md) |

## 结构与编译

| 假设 | 提出时的依据 | 对立假设 | 关键实验 | 状态 | 证据 |
| --- | --- | --- | --- | --- | --- |
| 边解析边构建能省 load 15~25% | 中间树写入读回、取词压栈 | 那些搬运仍要做，中转本身只占 load 约 6~8%（工作记录摘要） | 保语义原型：差分 0 不一致，load 退化两成以上 | 证伪 | [撤回边解析边构建](decisions/withdraw-streaming-build.md) |
| 边解析边构建会改变错误与赋值时机，所以不能做 | 最初读代码的判断 | 用回滚与错误延后可以保语义 | 复核后设计出保语义原型并通过差分 | 证伪（能做，但性能失败） | 同上 |
| 内存池是达成目标所必需的 | 分配次数多 | 剩余分配是 `Rc<CmdList>` 本身，安全 Rust 无法池化；arena 已覆盖解析侧 | 未做对照实验 | 未验证 | [内存池与输出 arena](decisions/defer-memory-pool-and-output-arena.md) |
| PGO 能显著降低 parse 耗时 | 热函数大、分支密 | 转发停顿随内联漂移，抵消前端收益 | 上限测量：指令与误预测大降，转发停顿上升，净 cycles 很小 | 证伪（上限不足；转发停顿降低后待重测） | [PGO 只量上限](decisions/defer-pgo.md) |
| 冷热分离能降低布局敏感 | 覆盖九成采样需上百个 64 B 窗口 | 前端代价要看 op 队列空，不是缺失数 | 未做 | 未验证 | [路线图](roadmap.md) |
| 命令查找单项缓存能省连续同名命令的哈希与比较 | 命令查找加 memcmp 约占 build 7%（工作记录摘要） | 哈希已是一次探测，缓存判断本身不省 | 未做 | 未验证 | [路线图](roadmap.md) |
| 缩小每 token 的 lexer 入口栈帧能省序言与尾声 | 入口与返回约 2.4M op（旧 profile，工作记录摘要） | 词直接写入待定栈后热点已变 | 未做；需先在当前主树重新 profile | 未验证 | [路线图](roadmap.md) |
| 只看分配次数就能推断更快 | 分配调用少了 | 尺寸、搬运与布局变化抵消 | 多次出现分配降而 build 回退 | 证伪（不再单独据此推断） | [参数值表示](topics/argument-value-representation.md) |
