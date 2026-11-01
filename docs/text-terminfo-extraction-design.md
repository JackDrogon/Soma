# text 与 terminfo 外提为独立 crate

2026-10-24 lead 设计（LIA-134）。用户原话：“crate拆解工作继续推进吧”（transport 外提时），本轮“认真拆解 推进LIA-134”。
承接 [runtime 外提](runtime-extraction-design.md)、[transport 外提](transport-extraction-design.md) 的做法：
先比较候选与剩余依赖，再定拆谁、按什么顺序拆。进度与证据：[`_ref/progress/text-terminfo-extraction/`](../_ref/progress/text-terminfo-extraction/README.md)。

## 1. 选型

“外提”指把代码搬到 `crates/`，让它只依赖外部库和已经独立的 crate（`soma-slots`、`soma-runtime`、`soma-tmux-ipc`、
`soma-tmux-transport`），越界由 Cargo 依赖在编译期挡住。成本有三部分：剩余的上下文依赖要先解开；`crates/` 下每个公开项都要有
可运行的文档示例（`doc-examples` 名单只减不增）；测试要搬进新 crate。候选按 `cargo metadata` 的依赖图和逐处引用取证（2026-10-24）：

| 候选 | 规模 | 生产代码剩余的上下文依赖 | 使用方 | 公开项（≈ 要补的示例） | 结论 |
|---|---|---|---|---|---|
| `crates/soma-tty/src/terminfo/` | 3 个文件、约 2.2k 行、28 个测试 | kernel：`TtyError` 的 3 个 terminfo 变体与 `Result`；platform：`base64::b64_pton`（解码 `TERMINFO=b64:`） | 只有 tty（7 个文件） | 约 10 | **目标**：本身就是一个库（ncurses 语义的 terminfo 读取与 `tparm`），今天只是 tty 里的模块，没有任何编译期边界 |
| `src/text/` | 17 个文件、约 2k 行、38 个测试 | 无（已是独立 package，0 个 `soma-*` 依赖） | 全部上下文 | 64 | **前置**：terminfo 要的 base64 依赖 text（见 §3.1），text 不先独立，terminfo 就独立不了 |
| `crates/soma-platform/src/` | 约 8.8k 行 | kernel 的错误、`Environment`、颜色、几何、命名等领域值 | 大多数上下文 | — | 不拆：先要按概念拆分 platform（日志、compat、信号名…），是另一项设计 |
| `crates/soma-language/src/` + `crates/soma-parser/src/` | 约 15k 行 | kernel 的错误与目标、platform 日志、config 选项 | 9 个上下文 | 191 | 不拆：错误类型与日志的归属要先设计，示例量也大 |
| `crates/soma-kernel/src/` | 约 16k 行 | 只依赖 text（另有独立的 `soma-slots`） | 全部上下文 | — | 不拆：kernel 装的就是领域值，与“独立 crate 不含领域词”相反 |

其余上下文（deadline、resource_probe、process、buffer、config、queue……）本身就是领域概念或依赖更多上下文，不列入。

推荐：**下一个外提的是 terminfo，text 作为它的前置先外提**（同 runtime 外提先下沉 `soma-slots`）。text 外提本身也有独立价值：它是全仓
最底层的上下文，以后任何独立 crate 只要用到 UTF-8、宽度或 vis，都需要它先独立。

## 2. 目标与边界

- 终态：`crates/soma-text/`（原 `src/text/`）与 `crates/soma-terminfo/`（原 `crates/soma-tty/src/terminfo/`）是普通独立 crate，与现有四个并列。
  `soma-text` 只依赖 `bitflags`、`unicode-width`；`soma-terminfo` 只依赖 `soma-text`、`terminfokit`、`bstr`、`rustix`。测试在各自 crate 里跑。
  （2026-10-24 T4 实施时订正：数据库候选文件以 `O_NONBLOCK` 打开（`rustix::fs::OFlags::NONBLOCK`），防止 FIFO 等特殊文件让 client
  卡在 `open` 上；初版设计漏列 `rustix`。不改用硬编码常量或去掉该标志：前者不可移植，后者改变行为。）
- 边界靠 Cargo 依赖保证，不新增词法扫描规则；`tests/source/check.py` 只改已有数据表（§3.6）。
- 不改用户可见行为：terminfo 的查找顺序与错误文案、`TERMINFO=hex:/b64:` 的接受范围、OSC 52 的 base64 编解码、宽度与 vis 输出全部不变。

## 3. 决定

### 3.1 base64 并入 text

`crates/soma-platform/src/base64.rs`（tmux `compat/base64.c` 的移植，`b64_ntop`/`b64_pton`）搬到 `src/text/base64.rs`，经 `text::base64` 公开；
platform 删除该模块。使用方 4 处改路径：tty `keys/tty_keys.rs`、`client_tty/tty.rs`，emulator `input/parser/clipboard_requests.rs`，
terminfo `database.rs`。

- 放哪、为什么：base64 是“字节与可打印文本之间的编解码”，不含 tmux 策略，与 text 里已有的 vis/unvis 同类；它唯一的内部依赖
  `is_c_space` 就在 text。platform 里的同类 compat 移植（`strtonum`、`vis`）早已搬进 text，base64 是剩下的一个。
- 被否决：新建 `crates/soma-base64`（解码要 C 的空白判断，独立 crate 依赖不了 text，只能再写一份 `is_c_space`，同一事实两份实现）；
  改用 crates.io 的 `base64`（BIND 语义的空白跳过、NUL 截断、填充规则是用户可见契约，替换有行为风险）；terminfo 自带解码器（重复）。

### 3.2 text 外提

text 已经是独立 package、没有任何 `soma-*` 依赖，所以只是搬家（同 runtime 外提 §3.6）：

- `src/text/` → `crates/soma-text/src/`；`lib.rs` 即原 `mod.rs` 的内容，内部 `crate::text::` → `crate::`。
- 使用方的 crate 根把 `use soma_text::text;` 换成 `use soma_text as text;`（19 处），所有 `crate::text::…` 路径因此不变；
  `src/unit.rs` 与 `benches/parser.rs` 的 `#[path] mod text;` 同样换成 `use soma_text as text;`，根 package 的依赖表加 `soma-text`。
- text 的 `pub(crate)` 项（`vis_into`、`is_printable_ascii`、`Utf8Char::{bytes_mut, decoded, set_decoded}`、`WidthTable::override_width`）
  只在 text 内部使用（已核对），外提后不需要 `test-support` 接缝，也不放宽可见性。
- `src/text/AGENTS.md` 随目录搬到 `crates/soma-text/AGENTS.md`，另补 `README.md`（同其他独立 crate）。

### 3.3 terminfo 的错误归自己

terminfo 定义 `LoadError { Hardcopy { name }, Missing { name }, NoDatabase }`（`name: BString`），`load` 返回
`Result<Database, LoadError>`。kernel 的 `TtyError::{TerminfoHardcopy, TerminfoMissing, TerminfoNoDatabase}` 与它们的文案不动——那是
tmux 报给用户的错误；tty 在唯一的调用点 `term.rs`（`load(name)?`）用一个具名函数把 `LoadError` 换成对应的 `TtyError`。
不写 `From`：tty 里为 terminfo 的类型实现 kernel 类型的 `From` 违反孤儿规则，kernel 也不该为一个错误依赖 terminfo。

### 3.4 terminfo 外提

- `crates/soma-tty/src/terminfo/` → `crates/soma-terminfo/src/`；`lib.rs` 即原 `mod.rs`，`database`、`tparm` 保持模块划分。
- 今天的 `pub(crate)` 公开面原样改为 `pub`：`Database`（`flag`/`number`/`string`）、`load`、`LoadError`、`tparm::{Variables, Param,
  expand, expand_into}`。没有别的项需要公开。
- tty 的 crate 根写 `use soma_terminfo as terminfo;`，tty 内 `crate::tty::terminfo::…` 改成 `crate::terminfo::…`（7 个文件）；
  `tty/Cargo.toml` 的 `terminfokit` 依赖移到 `soma-terminfo`（只有 terminfo 用它）。
- 内置的数据目录常量（固定 Linux 配置的 Cellar 与系统路径）随代码搬走，含义不变：它们是数据路径，不是原生库。

### 3.5 测试归属

- text 的 38 个测试随代码进 `soma-text`，`test_support.rs` 只有 text 自己用，一起搬。
- terminfo 的测试进 `soma-terminfo`，断言不变，只改两类入口：
  - 错误断言从 `Code::Tty(TtyError::TerminfoMissing { .. })` 改成匹配 `LoadError::Missing { .. }`（同一事实，换成 terminfo 自己的类型）；
  - 临时数据库目录（`_ref/tmp/soma-terminfo-loader-*`）的仓库根：独立 crate 用不了 `soma-unit` 的 `test_support::repo_root()`，
    借 `soma-runtime` 的会把 runtime 记成 terminfo 的依赖（`crate-manifest` 规则把 dev 依赖也算作边），所以在测试模块里按
    `CARGO_MANIFEST_DIR` 向上找 `Cargo.lock`，同 runtime 自己的那份。跨 crate 测试辅助的统一另由 `LIA-151` 一类任务处理。
- `tparm` 的“复用输出缓冲不分配”测试读 process 测试支持里的全局计数分配器，只用 terminfo 的公开 API：它是组合测试，搬到 tty 的
  `mod tests`（`soma-unit` 里），断言不变。不在 `soma-terminfo` 里另装一个计数分配器（第二份实现）。
- `b64_ntop` 只在测试里用来造 `b64:` 输入，改走 `text::base64`。
- 搬家前后用 nextest 列表核对测试名一一对应、总数不变（只允许二进制与路径变化）。

### 3.6 门禁与文档数据（不加规则）

- `check.py`（同 runtime 的做法）：`CONTEXT_PREFIXES` 删除 `text`；`ALLOWED_DEPS` 里的 `text` 留作边标签，给每个上下文补 `text`
  的循环不变，`ALLOWED_DEPS["tty"]` 加边标签 `terminfo`；`soma-text` 进 `STANDALONE_PACKAGES`（使用方由含 `text` 边的上下文推出，
  即全部）与 `STANDALONE_DEPS`（`bitflags`、`unicode-width`）；`soma-terminfo` 进 `STANDALONE_PACKAGES`（只有 `tty`）与
  `STANDALONE_DEPS`（`soma-text`、`terminfokit`、`bstr`、`rustix`）；`CRATE_ROOT_ALIASES` 加 `crate::text`、`crate::terminfo`；
  known 清单路径随搬家更新。
- `justfile`：`test-lib`、`doc-check` 加 `-p soma-text -p soma-terminfo`。
- `doc-examples`：两个新 crate 的公开项（约 66 + 10）全部补可运行示例，名单不加条目。这是工作量最大的一部分。
- 文档：根 `AGENTS.md` 的定位表（text、terminfo 两行）、`README.md` 工程布局、`tests/README.md` 中 terminfo 与 text 测试的入口行、
  `crates/soma-tty/AGENTS.md` 的 terminfo 行；`crates/soma-platform/AGENTS.md` 的 base64 行移到 text 的 `AGENTS.md`（T1）。

## 4. 阶段

| 阶段 | 内容 | 退出条件 |
|---|---|---|
| T1 base64 并入 text | §3.1 | `rg 'platform::base64'` 无匹配；quick verify PASS |
| T2 text 外提 | §3.2、§3.5 text 部分、§3.6 中 text 的数据与示例 | `cargo tree -p soma-text` 无 `soma-*`；doc-examples 无新条目；`just verify --full` PASS，测试总数不变 |
| T3 terminfo 原地解耦 | §3.3，代码仍在 `crates/soma-tty/src/terminfo/`；含 T1 之后的 base64 路径 | terminfo 源码不再出现 `crate::kernel`、`crate::platform`；quick verify PASS |
| T4 terminfo 外提 | §3.4、§3.5 terminfo 部分、§3.6 中 terminfo 的数据与示例 | `cargo tree -p soma-terminfo` 只有 `soma-text`；`just verify --full` PASS，probe 等于基线，测试总数不变 |

顺序：T1 → T2、T1 → T3（T3 改的 `database.rs` 与 T1 重叠一行），T2 与 T3 可并行，T4 等 T2、T3 都完成。每阶段收口由 lead 跑一次门禁。

## 5. 不变量

- terminfo：搜索顺序（`TERMINFO`、`$HOME/.terminfo`、`TERMINFO_DIRS`、固定默认目录）、别名与 raw bytes 名称匹配、`hex:`/`b64:` 的接受范围、
  条目上限与损坏输入处理、错误文案（`can't use hardcopy terminal: …` 等）逐字节不变；`tests/terminfo.rs`、`e2e/terminfo.sh` 不改。
- base64：OSC 52 剪贴板与 `b64:` 解码的边界行为不变（空白跳过、NUL 截断、填充、尾部非零位）。
- 搬走的测试只改入口与路径，断言不变、强度不降；每组改过入口的测试各做一次能让它变红的变异。

## 6. 验收

- `cargo tree -p soma-text`、`cargo tree -p soma-terminfo` 只有 §2 列出的依赖。
- T2、T4 末各跑 `just verify --full`（分段）+ probe 基线对比 + 测试清单数量对比；改动测试的变异红绿存证据。

## 7. 风险

- 文档示例量大（约 76 个），且每个都要真能运行：按模块切卡，示例只演示契约里的一个典型用法，不顺手改 API。
- `soma-unit` 不再编译 text 与 terminfo 源码后，若有测试借道它们的私有项会编译失败——已核对 text 没有；terminfo 只有 §3.5 列出的入口。
- 根 package 的 parser bench 改用外部 `soma-text` 后编译单元变化，基准数字不可与此前直接对比（不属于门禁）。
