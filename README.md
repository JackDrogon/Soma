# Soma

Soma 以固定 tmux 基线的 1:1 C2Rust 翻译为底座，其余生成模块仍保留 C 的结构、`unsafe` 与资源管理；不是 Rust 化重构，也不表示已完成 tmux 行为兼容性验收。

事件基础设施已完成第二阶段的定向替换：事件循环、缓冲与信号由项目自有的 Rust facade 加 Tokio 承载，`src/runtime/` 是唯一的产品后端。legacy libevent 后端、`tokio-backend` Cargo feature 和原生 libevent 链接均已删除，构建与运行不再有后端选择开关，也没有回退路径。本轮功能型迁移已通过独立门禁，适用范围及已知测试限制见下文；性能预算与原生 async/actor 最佳实践改造仍按授权延期，历史性能 FAIL 不改写为通过。其后的 Tokio native 化（单驱动角色循环、`JoinSet` 监督、热路径 I/O 由角色 core 直接服务）已通过功能与资源门，进度见 [计划](plans/tokio-native-architecture.md)；性能门暂停，现状见 [性能优化复盘](docs/perf-optimization-review.md)。

## 工程布局

```text
Cargo.toml                 soma package，tmux binary
Cargo.lock                 已锁定的生成代码依赖
rust-toolchain.toml         nightly-2026-09-24，default profile 加 rust-analyzer、rust-src
build.rs                   固定仍需使用的系统原生库链接
src/lib.rs                 单库入口、生成模块清单及保留的 starter 测试
src/main.rs                tmux 薄入口
src/*.rs                   tmux 翻译模块，含已授权的事件与进程边界接线
src/compat/*.rs            当前 C 配置选中的 compat 翻译模块
src/libc_bindings.rs       从生成模块中集中提取的 C-runtime-family 声明、类型与常量
src/runtime/*.rs           唯一的事件后端：Tokio 资源表、流控、deadline、信号唤醒与缓冲
src/terminfo.rs            client 侧 terminfo 数据库查找与 typed capability 查询
src/terminfo/tparm.rs      保留固定 ncurses 展开语义的 Rust 参数解释器
tests/                     Cargo、隔离 e2e 与固定上游回归入口
scripts/perf/              PID-scoped 观测入口（USDT、PTY/BCC），不属于产品运行路径
docs/devguide.md           开发方法、工程约定与性能分析流程
DIFF.md                    已授权的用户可见行为差异及适用边界
```

## 来源

Soma 从 [tmux](https://github.com/tmux/tmux) 迁移而来：以固定 commit
`e880cf63e0a9fe095d7c5d313761520fb1a8653c`（`next-3.9`）为基线，先用 C2Rust 做 1:1 翻译，
再原地重构为 Rust 实现，属于 tmux 的派生作品。tmux 主要采用 ISC 许可，其 `compat/` 下部分文件
另有 BSD 等许可；版权与许可声明以该 commit 的上游源文件头部及 `COPYING` 为准。
terminfo 的查找与参数展开参考 ncurses `6.6`，base64 与 vis 编码来自 tmux `compat/`（BIND / BSD）。
Soma 自身的整体许可证尚未选定。

## 构建

固定输入为 tmux `e880cf63e0a9fe095d7c5d313761520fb1a8653c`（`next-3.9`），C2Rust `627cc9f96f8c8b1754acca77c43024497bd36e5a` 加已记录的 DFExpr 修复。当前验证平台为 Linux x86_64；生成代码使用 edition 2024 和固定 nightly，不承诺 stable MSRV。

原生库仅保留系统 libc：原先的 libm（`fabs`/`fmod`/`round`）与 libresolv（base64）调用已改为 Rust 实现，`build.rs` 不再添加任何原生链接，也不添加 ncurses 或 libevent 的链接、搜索路径或 RUNPATH。产品不需要 ncurses 开发头文件或运行库，也不调用外部 `tput`/`infocmp` 代替库；固定 C 参考工具仍可使用原 ncurses `6.6` 与 libevent。链接与运行无需临时 `RUSTFLAGS` 或 `LD_LIBRARY_PATH`，不会编译或链接原 tmux C core。

Cargo 直接依赖为 `c2rust-bitfields`、`nix`（仅 `fs`、`ioctl`、`term`）、
`signal-hook-registry`、`terminfokit`、Rust 惯用化迁移使用的 `bitflags`、`bstr`（仅 `std`）、
`smallvec` 与 `tokio`（仅 `rt`、`net`、`time`、`sync`、`macros`；角色信号由
`signal-hook-registry` 计数并经一个共享 socket 唤醒，不使用 Tokio 的信号驱动），
`Cargo.toml` 只写兼容版本下限（caret 语义，跟随最新兼容版本），实际解析版本由 `Cargo.lock` 锁定。process 域在父侧复用已准备的 null-terminated argv/envp 指针表，
仅为 `ENOEXEC` shell fallback 可失败地预建候选参数；fork 后唯一新增 OS 调用边界是现有 `nix`
公开重导出的 `libc::execve`，没有手写 `extern "C"` 声明或额外 exec 依赖。`terminfokit`
关闭 default features，仅复用二进制解码和能力元数据，
不采用其数据库搜索或参数解释器；该早期版本的 API 通过私有适配隔离。`default` feature 为空；
唯一可选 feature 是观测用的 `usdt-probes`，普通构建不启用它，也不存在选择事件后端的 feature。

使用全局已安装的固定 nightly 工具链，直接在根目录构建：

```bash
just b
```

版本由 `rust-toolchain.toml` 固定为 `nightly-2026-09-24`，并声明 `rust-analyzer`、`rust-src`
组件（rust-analyzer 不在 default profile 中，缺少时编辑器与 agent 的 LSP 无法启动）；项目不覆盖
`RUSTUP_HOME` 或 `CARGO_HOME`，继续使用调用者的全局 Rust 与 Cargo 配置。
其他 Cargo 检查也可显式运行：

```bash
rustup run nightly-2026-09-24 cargo check --workspace --locked
rustup run nightly-2026-09-24 cargo build --workspace --locked
rustup run nightly-2026-09-24 cargo build --workspace --locked --release
rustup run nightly-2026-09-24 cargo test --workspace --locked --lib
rustup run nightly-2026-09-24 cargo nextest run --workspace --locked --all-targets
./target/debug/tmux -V
./target/release/tmux -V
```

`just test` 与 `tests/verify.sh` 用 [cargo-nextest](https://nexte.st/) 逐进程并行运行测试
（配置见 `.config/nextest.toml`），doctest 仍走 `cargo test --doc`；未安装 nextest 时可用
`just test-cargo`。Cargo 始终使用根目录默认的 `target/`。`_ref` 中的工具链和原始转换证据可以用于复现，但根工程不通过路径引用其中的生成实现。

下面是**首次移植验收当时**的记录，不描述当前后端的验证状态：根工程实际通过了上述
locked check、debug/release build，以及 `cargo test --workspace --locked --all-targets`
（2 passed：原库测试与新增的 argv 集成测试）；`just b` 构建入口已修复，两个二进制均输出
`tmux next-3.9`。测试数量其后随事件后端迁移大幅增加，以本次实际运行结果为准。
首次移植验收时，156 个生成模块与归档逐字节一致；`tmux.rs` 仅修正生成入口对 Unix
非 UTF-8 argv 的读取，保留原始字节，新增对应集成测试。后续授权的 libc 声明聚合
会改变模块的声明区，因此该字节一致性结论仅描述首次验收的归档状态。
根配置的
`unused_must_use = "deny"` 保留，仅生成命名空间恢复为 `warn`，以保留 C2Rust
的原始表达式及告警；没有全局关闭告警或运行自动修复。

## terminfo 数据与兼容边界

删除 ncurses 库不等于删除 terminfo 数据。client 仍按自己的 `TERM`、环境与外部数据库
读取能力，并通过原 identify IPC 发送独立快照；server 不重新读取自己的 `TERM`。
`terminal-features`、`terminal-overrides`、padding 剥除及屏幕渲染保持原有路径。

固定 Linux 配置的查找顺序为 `TERMINFO`、`$HOME/.terminfo`、`TERMINFO_DIRS`，最后是
`/home/linuxbrew/.linuxbrew/Cellar/ncurses/6.6/share/terminfo`、`/etc/terminfo`、
`/lib/terminfo`、`/usr/share/terminfo`。`TERMINFO_DIRS` 的空元素表示第一个固定默认目录。
保留 Cellar **数据目录**不构成对其 C 库的依赖；可用环境变量指定其他数据提供者。
支持名称/文件别名、symlink、扩展能力和 `TERMINFO` 的 `hex:`/`b64:` 数据。
`b64:` 同时接受标准和 ncurses quickdump 的 URL-safe 字母表；名称区按原始字节匹配，
不要求 legacy 名称、描述或未使用的扩展 capability 名为 UTF-8。只在交给 Rust decoder 的临时副本中等长替换不用的名称元数据，
不会修改数据库或能力值；与 string value 共用的非法名字节保持原样，由 decoder 拒绝该候选。环境读取沿用固定 ncurses 构建配置，不额外引入 AT_SECURE 门禁。
本阶段保持固定 Linux 构建的首字节子目录规则，不新增 hex-only 目录或 hashed database 后端，
也不据此承诺其他平台。

参数展开由 Rust 移植固定 ncurses `6.6` 的 typed 参数分析与解释规则，保留原始字节、
参数数量/类型检查与大小写变量生命周期，展开结果以拥有型字节返回（在首个 NUL 处截断，同 C 字符串）；不引入新的渲染框架、
固定 ANSI 替代路径或 native fallback。

## 运行时测试

当前 libc-family 整合将 system libc 和 `src/compat` 提供的 BSD
libc-compatible 接口声明集中到 `src/libc_bindings.rs`，原模块显式导入或重导出；
不以第三方 `libc` crate 替换这些定义；该直接依赖已移除。唯一经审计的例外是 process child
trampoline 通过已有 `nix` 的公开重导出调用一次 `libc::execve`，不复制类型或声明。`client`、`proc`、`cmd_parse`
中仅替换了绕过共享模块的绑定引用，不改变业务逻辑、C 资源管理或当时的 libevent/ncurses
声明；这些原生声明此后已随各自迁移删除。`src/platform/libc_bindings.rs` 的 `mod tests` 使用 system `cc` 编译 C 头文件探针，
对照共享类型的大小、对齐、关键字段偏移及 `intptr_t`/`SIG_IGN` 表示；
源码文本审计不再作为 Cargo 测试。
这些检查面向当前 Linux x86_64 GNU 基线。

可重复的 CLI/server smoke、32-fact 真实 PTY 生命周期检查和参数化的固定 151 项上游
回归入口已整理到 [`tests/README.md`](tests/README.md)。它们只在 bwrap 私有环境运行，
接受显式 binary/source 参数，日志与工作目录写入 `_ref/tmp`；sandbox 不可用时不会
回退到宿主执行。日常统一入口为 `just verify`；完整 151 项必须显式使用
`just verify --full`。指定单独上游 case 仍可使用
`just upstream-regress <source-tree> <case>...`。

## 当前边界

- 仅覆盖同一份 Linux base C 配置；utempter、utf8proc、systemd、cgroups、sixel、jemalloc 关闭。
- 包名保留 `soma`，迁移对照阶段的二进制名与版本输出仍为 `tmux` / `next-3.9`，不覆盖系统安装。
- 事件后端只有 Tokio 一种，没有后端选择 feature、运行时 fallback 或 legacy 变体可选。固定平台上的功能型迁移已结项；release补充回归保留一项固定C共有的cursor采样竞态限制，不宣称完整tmux兼容或所有历史测试全绿。性能验收按授权延期，暂停时的现状见 [性能优化复盘](docs/perf-optimization-review.md)；[Tokio 架构分析](docs/tokio-architecture-performance.md) 保留其时点的证据边界。验收结果及限制只查 [迁移主题记录](_ref/progress/tokio-migration/README.md)。
- 以下两条是**第一阶段翻译验收**的历史记录，描述的是当时的 libevent 构建，不代表当前后端的验收状态：
  - 步骤四与步骤五均已完成，并已通过一次独立只读 gate 复核（verdict APPROVE，无 blocker），结论见 [gate 复核](_ref/progress/tmux-rust-port/evidence/20260912T182626Z/final/review.md)。C/Rust CLI 输出逐字节一致；三次相互独立的真实 PTY 检查各 32/32 项通过。上游 `pane-ops.sh` 暴露的非 UTF-8 argv panic 已最小修复。
  - 固定 151 项上游回归三边均已完整遍历：debug 151/151 首次 PASS；release 首次 150 PASS，`screen-redraw-menus` 失败一次，其后两次原样重跑 PASS；C 基准首次 150 PASS，`cursor-test2` 失败一次，其后三次原样重跑 PASS。两处首次失败原样保留，重跑通过不抵消；这不等于完整 tmux 兼容。
- `justfile` 仅保留运行时测试入口并使用全局 Rust 工具链，CI 与格式/lint 配置保留；其中 stable/fmt/Clippy 门禁不是当前 C2Rust 验收标准。不要对生成代码自动运行格式化、`cargo fix` 或 Rust 化重构。
- 来源说明见上文“来源”一节；不据此替 Soma 选择项目整体许可证。
