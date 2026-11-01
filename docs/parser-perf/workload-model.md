# 业务模型：命令解析流水线

对象是 Soma 的命令解析：把配置文件、按键绑定和交互命令的文本变成 `CmdList`，以及之后的打印、模板复制和释放。
每一项标来源：**实测**（预检输出、调用方代码）、**规范**（固定 tmux 基线 `cmd-parse.y` 与手册）、**用户确认**、**假设**。
标“假设”的项写明它影响哪些结论。

## 输入格式与规则

| 项 | 内容 | 来源 |
| --- | --- | --- |
| 语法 | tmux 配置语法：命令、`;` 列表、`{ }` 块、`%if/%elif/%else/%endif`、`%hidden`、赋值、引号、续行、`#{}` 格式、`~` 展开 | 规范（`cmd-parse.y`，基线见仓库 `AGENTS.md`） |
| 深度与长度上限 | bison 栈上限 `YYMAXDEPTH` 10000 的语义：单行 `%if` 最深 9996、多行 4998、单行块 2499、跨行块 1999、参数 9996；再深一层报 `memory exhausted` | 规范 + 实测（[深度边界](../../scripts/perf/parser-pipeline/recursive-descent-rewrite/data/depth-boundaries.txt)） |
| 错误输入 | 第一个错误即中止，lexer 诊断优先于随后的语法错误；行号与消息保持 | 规范，经特征测试钉住（[手写递归下降](topics/recursive-descent-rewrite.md)） |
| 兼容口径 | parser 层面兼容：接受 / 拒绝、命令与参数结构、错误消息与位置、打印形式、赋值与 `%if` 效果保持；group-id 数值与发放顺序、debug 日志文本、内部表示可变 | 用户确认：“行为是parser兼容莫不是字节级兼容” |

## 输入分布

| 维度 | 分布 | 来源 |
| --- | --- | --- |
| 默认按键绑定 | 308 条绑定合成一个配置，33,413 B，958 条命令（含嵌套），553 个块，最大深度 4 | 实测（[预检](../../scripts/perf/parser-pipeline/overall/data/baseline/smoke/preflight.txt)） |
| 上游示例配置 | `example_tmux.conf`，1,819 B，37 条命令 | 实测（同上） |
| 大配置 | 合成约 1 万行：绑定、赋值、注释、续行、`%if`；945,590 B，26,632 条命令，15,238 个块，最大深度 4 | 实测（同上）；分布本身是**假设**：真实用户配置的组成比例未采样，影响“真实负载”收益的权重以及“普通词连续段很短”这类结论 |
| 词长 | 默认绑定的普通词连续段平均约 2.13 个；大部分词不超过 23 B | 实测（工作记录摘要，见[普通词批量读取](decisions/withdraw-batch-plain-words.md)）；23 B 阈值来自[参数值表示](topics/argument-value-representation.md) |
| 嵌套深度 | 真实配置很浅（深度 ≤ 4）；深链只在压力输入出现，上限由语法决定 | 实测（预检）；“真实配置都很浅”对外部用户是**假设**，影响显式栈常数回退是否可以接受 |
| 压力形状 | 2499 层块、9996 层单行 `%if`、4998 层多行 `%if`、单命令 9996 个参数 | 规范（各形状的语法上限） |

## 调用模式与结果生命周期

| 项 | 内容 | 来源 |
| --- | --- | --- |
| 配置加载 | 启动或 `source-file` 时一次解析整个文件，结果立即构建成 `CmdList` 并入队执行 | 规范（上游 `cfg.c`）+ 调用方代码 |
| 默认按键绑定 | 每个 server 启动时解析一次 | 调用方代码（`crates/soma-config/src/key_bindings.rs`） |
| 交互命令 | 命令提示符、`bind-key` 触发的命令：每次一条短文本，频率是人的操作速度 | 规范；频率是**假设**，影响“copy 每条交互命令只跑一次、常数回退可接受”的判断 |
| 模板复制 | `confirm-before`、菜单等带 `%1` 的模板，每次触发复制一次子树并替换 | 调用方代码 |
| 结果生命周期 | `CmdList` 由 `Rc` 共享，可能被按键表、队列项同时持有；最后一个引用释放时整棵树析构 | 调用方代码 |
| 结果是否依赖输入缓冲区 | 不依赖：输入是临时 buffer 或文件流，`CmdList` 要比它活得久 | 调用方代码；这条排除了“结果直接借用输入”的零拷贝方案 |
| 线程 | 单线程，在 server 的主循环里调用 | 调用方代码 |

## 性能目标与部署环境

| 项 | 内容 | 来源 |
| --- | --- | --- |
| 目标 | 配置加载与按键绑定解析的延迟；深嵌套不得溢栈；核心不依赖 AI 或网络 | 用户确认（三个主题的授权）+ 仓库 `AGENTS.md` |
| 测量环境 | AMD EPYC 7R13（Zen 3），Linux x86_64，nightly 工具链，glibc 分配器 | 实测（[环境记录](../../scripts/perf/parser-pipeline/store-forwarding-handoffs/data/direct-word-sink/environment.txt)） |
| 部署环境 | 产品构建不设 `target-cpu`、不做运行时分派；用户机器的 CPU 与分配器未知 | 仓库约定；对外推的影响见[适用范围](scope.md) |

## 推导出的 benchmark

benchmark 定义以 [`parser-bench.md`](../parser-bench.md)、运行方式以 [`benches/README.md`](../../benches/README.md) 为准，这里只写它们对应哪种负载。

| 组 | 对应的负载 | 业务权重 | 输入是否随机化 |
| --- | --- | --- | --- |
| `load-real/` 两档 | 配置加载与默认按键绑定（解析 + 构建） | 高，流水线主题的主判据 | 否；合成配置固定 |
| `build-real/`、`print-real/`、`copy-real/`、`drop-real/` | 同一真实树的各阶段 | 中，用来解释机制 | 否 |
| `lex-grammar-ast/` 七个负载 | 纯解析，含压力形状；与冻结的表驱动解析器对照 | 中（真实两档）/ 低（压力形状） | 否 |
| `build-current/` 等生命周期组，深度 64 / 512 / 2499 | 深嵌套的每层成本与栈安全 | 低，作为不能变坏的护栏 | 否 |
| 差分工具（8 个 seed，每个 59,415 次） | 随机语料上与旧实现逐项比对 | 正确性，不计时 | 是（[差分工具](../../scripts/perf/parser-pipeline/common/parser-diff.md)） |

没有随机化输入的计时用例，这是已知的效度缺口，见[适用范围](scope.md)。

## 约束清单

改 API 或改结果生命周期的方案，都要逐条对照这里。

| 约束 | 来源 | 违反的后果 |
| --- | --- | --- |
| 可以用 nightly 语言特性（如 `std::simd`） | 用户确认：“这个项目不要标注不用nightly，完全是可以是可以使用nightly的” | 不能以“要稳定版”为由否决候选 |
| parser 层面兼容，不要求字节级 | 用户确认（见上） | group-id、日志文本、内部表示可以改；接受 / 拒绝与错误位置不能改 |
| 允许全局与 `thread_local` 内存池 | 用户确认：“这里的内存池我是允许全局和thread local的，因为这是必须要的才能达成目标” | 更正：栈安全主题早先记录“池被禁止”，已被这句替换；最终没用池是设计判断，见[内存池与输出 arena](decisions/defer-memory-pool-and-output-arena.md) |
| 不假设 glibc malloc 的行为 | 用户确认：“内存的malloc和free也是过于严重了，这里不要做使用glibc的malloc/free的假设” | 用分配调用次数与触达内存衡量，不能用“tcache 很快”否决分配削减 |
| crate 级 `unsafe_code = "deny"` | 仓库约定 | 需要 `unsafe` 的方案（自定义 `Allocator`、池化 `Rc`）不可行或需另行决定 |
| 仓库不设 `target-cpu`、不做运行时分派 | 仓库约定 | SIMD 代码要在基线 x86-64 上正确；收益可能随 ISA 变化 |
| 本机全局 Cargo 配置带 `-C target-cpu=native` | 实测（2026-10-06 发现） | 本主题所有 bench 二进制都是 Zen 3 AVX2 codegen；结论外推到基线 ISA 时要复测，见[适用范围](scope.md) |
| 深嵌套不得溢栈，也不能靠加大线程栈 | 用户授权（栈安全主题） | 递归遍历不可接受；显式栈的常数代价要接受 |
| 结果不借用输入缓冲区 | 调用方代码 | 解析树可以借输入（扁平 arena），输出 `CmdList` 必须自带存储 |
| 迭代要快，不过度思考 | 用户确认：“尽量快速迭代，不要过度thinking” | 推动测量协议压缩到每候选约 1.5 分钟，见[测量协议](decisions/measurement-protocol.md) |
