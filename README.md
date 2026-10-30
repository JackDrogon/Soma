# Soma

Soma 以固定 tmux 基线的 1:1 C2Rust 翻译为起点，其后按
[Rust 惯用化计划](plans/rust-idiom-migration.md) 原地重构为惯用
Rust：按领域划分模块，使用拥有型类型、RAII、typed ID 与 registry，不再有 `no_mangle`、foreign
声明、`static mut`、C ABI 布局壳、`union`、`C2Rust_Unnamed` 或裸指针字段。`Cargo.toml` 设置
`unsafe_code = "deny"`，剩余的生产 `unsafe` 只在白名单内的 OS 边界（fork 子进程路径、信号注册、NSS
的 `getpwuid_r`、一处读缓冲 `set_len`），每处带 `// SAFETY:`；`just lint`（全 feature Clippy
`-D warnings`）与 `just fmt-check` 均通过。这不表示已完成 tmux 行为兼容性验收。

事件基础设施已完成第二阶段的定向替换：事件循环、缓冲与信号由项目自有的 Rust facade 加 Tokio
承载，`crates/soma-runtime/` 是唯一的产品后端。legacy libevent 后端、`tokio-backend` Cargo feature 和原生
libevent
链接均已删除，构建与运行不再有后端选择开关，也没有回退路径。本轮功能型迁移已通过独立门禁，适用范围及已知测试限制见下文；性能预算与原生
async/actor 最佳实践改造仍按授权延期，历史性能 FAIL 不改写为通过。其后的 Tokio native
化（单驱动角色循环、`JoinSet` 监督、热路径 I/O 由角色 core 直接服务）已通过功能与资源门，进度见
[计划](plans/tokio-native-architecture.md)；性能门暂停，现状见
[性能优化复盘](docs/perf-optimization-review.md)。

## 工程布局

```text
Cargo.toml                 workspace（22 个上下文 crate、soma-reach 与 crates/ 下的 soma-runtime、soma-tmux-ipc、soma-tmux-transport、soma-slots、soma-text、soma-terminfo、soma-test-harness）与根 soma package（tmux binary、集成测试、parser bench）
crates/soma-tmux-ipc/      tmux 私有 client/server 协议的无状态规则（消息类型号、协议版本、帧头布局、每种消息的载荷编解码），只用 std，只有传输与两端依赖它
crates/soma-tmux-transport/ tmux 私有协议的传输（imsg 分帧、描述符传递、peer 表与发送能力、监听 socket），只依赖 soma-runtime、soma-tmux-ipc 与外部库，只有两端依赖它
crates/soma-slots/         代际 slot 存储与它的 key（`key_type!`、`SlotMap`、`CompanionSlots`），只用 std，只有 kernel 与 runtime 依赖它
Cargo.lock                 已锁定的生成代码依赖
rust-toolchain.toml         nightly-2026-09-24，default profile 加 rust-analyzer、rust-src
src/<ctx>/{Cargo.toml,lib.rs}
                           上下文 crate soma-<ctx>：lib.rs 以 #[path = "mod.rs"] pub mod <ctx>; 包装模块树
src/reach.rs               soma-reach（tests/reach/）的 crate 根：整棵源码编成一个 crate 只做 check，多余的 pub 以死代码告警暴露
src/main.rs                tmux 薄入口，调用 soma_app::app::main::main
src/kernel/                共享内核
crates/soma-text/          纯文本工具：UTF-8 编解码、宽度表、vis/unvis、base64、strtonum 与 C 空白字节分类
src/app/                   组合根：入口、client/server 进程角色、driver 与 CoreState
src/server/                server 级应用服务：ACL、socket、查询、维护与选项传播
src/client/                server 侧 Client 会话与 file/ 文件传输
src/buffer/                paste buffer 存储、命名与顺序
src/{command,config,control,emulator,events,format,mux,platform,process,tty,ui}/
                           领域模块，职责见 AGENTS.md 的代码定位表
src/platform/compat/       当前 C 配置选中的 compat 能力的 Rust 实现
crates/soma-runtime/       唯一的事件后端：Tokio 资源表、流控、deadline 表机制、信号唤醒与缓冲；独立 crate，只依赖外部库与 soma-slots
src/deadline/              角色定时器的领域 owner 与 kind（DeadlineOwner、DeadlineKind、DeadlineState）
src/resource_probe/        内部资源探针的场景记录器（仅 probe cfg 下记录）
crates/soma-terminfo/      client 侧 terminfo 查找、typed capability 查询与 ncurses 语义的 tparm
crates/soma-test-harness/  测试进程工具（子进程重跑单个测试、仓库根、fork 子进程与分配器陷阱），只作开发依赖，普通构建不含它
tests/                     Cargo、隔离 e2e 与固定上游回归入口
scripts/perf/              PID-scoped 观测入口（USDT、PTY/BCC），不属于产品运行路径
docs/devguide.md           开发方法、工程约定与性能分析流程
DIFF.md                    已授权的用户可见行为差异及适用边界
```

`crates/` 下的独立 crate 各有自己的 README：[`soma-runtime`](crates/soma-runtime/README.md)、
[`soma-slots`](crates/soma-slots/README.md)、[`soma-tmux-ipc`](crates/soma-tmux-ipc/README.md)、
[`soma-tmux-transport`](crates/soma-tmux-transport/README.md)、[`soma-text`](crates/soma-text/README.md)、
[`soma-terminfo`](crates/soma-terminfo/README.md)、[`soma-test-harness`](crates/soma-test-harness/README.md)；`src/` 下各上下文 crate 的
职责与约束在各自目录的 `AGENTS.md`。

## 来源

Soma 从 [tmux](https://github.com/tmux/tmux) 迁移而来：以固定 commit
`e880cf63e0a9fe095d7c5d313761520fb1a8653c`（`next-3.9`）为基线，先用 C2Rust 做 1:1 翻译，
再原地重构为 Rust 实现，属于 tmux 的派生作品；2026-10 又按
[上游同步计划](plans/upstream-sync.md) 把 `e880cf63..95c1c3d7` 之间的上游改动移植进来，当前兼容基线为
`95c1c3d7c50795170fd95ec8614bf45fea09faab`。tmux 主要采用 ISC 许可，其 `compat/` 下部分文件另有
BSD 等许可；版权与许可声明以这两个 commit 的上游源文件头部及 `COPYING` 为准。 terminfo
的查找与参数展开参考 ncurses `6.6`，base64 与 vis 编码来自 tmux `compat/`（BIND / BSD）。 Soma
自身的整体许可证尚未选定。

## 构建

固定输入为 tmux `e880cf63e0a9fe095d7c5d313761520fb1a8653c`（`next-3.9`），C2Rust
`627cc9f96f8c8b1754acca77c43024497bd36e5a` 加已记录的 DFExpr 修复。当前验证平台为 Linux
x86_64；代码使用 edition 2024 和固定 nightly，不承诺 stable MSRV。代码可按需使用 nightly
语言特性；`Cargo.toml` 为 profiling profile 启用了 `cargo-features = ["profile-rustflags"]`。

原生库仅保留系统 libc：原先的 libm（`fabs`/`fmod`/`round`）与 libresolv（base64）调用已改为 Rust
实现，工程没有 `build.rs`，不添加任何原生链接，也不添加 ncurses 或 libevent 的链接、搜索路径或
RUNPATH。产品不需要 ncurses 开发头文件或运行库，也不调用外部 `tput`/`infocmp` 代替库；固定 C
参考工具仍可使用原 ncurses `6.6` 与 libevent。链接与运行无需临时 `RUSTFLAGS` 或
`LD_LIBRARY_PATH`，不会编译或链接原 tmux C core。

Cargo 直接依赖为 `nix`、`rustix`（typed OS 调用，features 以 `Cargo.toml` 为准）、
`signal-hook-registry`、`terminfokit`、Rust 惯用化迁移使用的 `bitflags`、`bstr`（仅 `std`）、
`smallvec`、取代 libc 正则与时间的
`regex`（`regex::bytes`）、`jiff`（本地时间与时区）、`pure-rust-locales` （LC_TIME
名称与模板）、`unicode-width`，以及 `tokio`（仅 `rt`、`net`、`time`、`sync`、`macros`；角色信号由
`signal-hook-registry` 计数并经一个共享 socket 唤醒，不使用 Tokio 的信号驱动）， `Cargo.toml`
只写兼容版本下限（caret 语义，跟随最新兼容版本），实际解析版本由 `Cargo.lock` 锁定。系统调用默认走
`rustix`（fd、文件、termios、PTY、socket/cmsg、 uid/gid、`uname` 等）；`nix` 只保留 `rustix`
明确不提供的进程控制族（fork、daemon、setpgid、waitpid、kill/raise、 signal mask 与
sigaction，`Pid`/`Signal` 因此只用 nix 一套类型），以及经其 `libc` 重导出的少数原始调用。process
域在父侧复用已准备的 null-terminated argv/envp 指针表， 仅为 `ENOEXEC` shell fallback
预建候选参数；fork 后唯一新增 OS 调用边界是现有 `nix` 公开重导出的 `libc::execve`，没有手写
`extern "C"` 声明或额外 exec 依赖。`terminfokit` 关闭 default
features，仅复用二进制解码和能力元数据， 不采用其数据库搜索或参数解释器；该早期版本的 API
通过私有适配隔离。`default` feature 为空； 唯一可选 feature 是观测用的
`usdt-probes`，普通构建不启用它，也不存在选择事件后端的 feature。 命令参数词使用自有的
`ArgString`：最多 23 字节内联，长词通过 `Rc<[u8]>` 共享，克隆为 O(1)。

使用全局已安装的固定 nightly 工具链，直接在根目录构建：

```bash
just b
```

版本由 `rust-toolchain.toml` 固定为 `nightly-2026-09-24`，并声明 `rust-analyzer`、`rust-src`
组件（rust-analyzer 不在 default profile 中，缺少时编辑器与 agent 的 LSP 无法启动）；项目不覆盖
`RUSTUP_HOME` 或 `CARGO_HOME`，继续使用调用者的全局 Rust 与 Cargo 配置。 其他 Cargo
检查也可显式运行：

```bash
rustup run nightly-2026-09-24 cargo check --workspace --locked
rustup run nightly-2026-09-24 cargo build --workspace --locked
rustup run nightly-2026-09-24 cargo build --workspace --locked --release
rustup run nightly-2026-09-24 cargo test --workspace --locked --lib
rustup run nightly-2026-09-24 cargo nextest run --workspace --locked --tests --benches
./target/debug/tmux -V
./target/release/tmux -V
```

`just test` 与 `tests/verify.sh` 用 [cargo-nextest](https://nexte.st/) 逐进程并行运行测试 （配置见
`.config/nextest.toml`），doctest 仍走 `cargo test --doc`；未安装 nextest 时可用
`just test-cargo`。Cargo 始终使用根目录默认的 `target/`。`_ref`
中的工具链和原始转换证据可以用于复现，但根工程不通过路径引用其中的生成实现。

下面是**首次移植验收当时**的记录，不描述当前后端的验证状态：根工程实际通过了上述 locked
check、debug/release build，以及 `cargo test --workspace --locked --all-targets` （2
passed：原库测试与新增的 argv 集成测试）；`just b` 构建入口已修复，两个二进制均输出
`tmux next-3.9`。测试数量其后随事件后端迁移大幅增加，以本次实际运行结果为准。 首次移植验收时，156
个生成模块与归档逐字节一致；`tmux.rs` 仅修正生成入口对 Unix 非 UTF-8 argv
的读取，保留原始字节，新增对应集成测试。后续授权的 libc 声明聚合
会改变模块的声明区，因此该字节一致性结论仅描述首次验收的归档状态。 当时根配置的
`unused_must_use = "deny"` 保留，仅生成命名空间恢复为 `warn`；现行 `[lints.rust]` 为
`unused_must_use = "deny"` 与 `unsafe_code = "deny"`，不再有 `warn` 例外命名空间。

## terminfo 数据与兼容边界

删除 ncurses 库不等于删除 terminfo 数据。client 仍按自己的 `TERM`、环境与外部数据库
读取能力，并通过原 identify IPC 发送独立快照；server 不重新读取自己的 `TERM`。
`terminal-features`、`terminal-overrides`、padding 剥除及屏幕渲染保持原有路径。

固定 Linux 配置的查找顺序为 `TERMINFO`、`$HOME/.terminfo`、`TERMINFO_DIRS`，最后是
`/home/linuxbrew/.linuxbrew/Cellar/ncurses/6.6/share/terminfo`、`/etc/terminfo`、
`/lib/terminfo`、`/usr/share/terminfo`。`TERMINFO_DIRS` 的空元素表示第一个固定默认目录。 保留 Cellar
**数据目录**不构成对其 C 库的依赖；可用环境变量指定其他数据提供者。
支持名称/文件别名、symlink、扩展能力和 `TERMINFO` 的 `hex:`/`b64:` 数据。 `b64:` 同时接受标准和
ncurses quickdump 的 URL-safe 字母表；名称区按原始字节匹配， 不要求 legacy 名称、描述或未使用的扩展
capability 名为 UTF-8。只在交给 Rust decoder 的临时副本中等长替换不用的名称元数据，
不会修改数据库或能力值；与 string value 共用的非法名字节保持原样，由 decoder
拒绝该候选。环境读取沿用固定 ncurses 构建配置，不额外引入 AT_SECURE 门禁。 本阶段保持固定 Linux
构建的首字节子目录规则，不新增 hex-only 目录或 hashed database 后端， 也不据此承诺其他平台。

参数展开由 Rust 移植固定 ncurses `6.6` 的 typed 参数分析与解释规则，保留原始字节、
参数数量/类型检查与大小写变量生命周期，展开结果以拥有型字节返回（在首个 NUL 处截断，同 C
字符串）；不引入新的渲染框架、 固定 ANSI 替代路径或 native fallback。

## 运行时测试

C2Rust 留下的集中 libc 声明文件 `libc_bindings.rs` 及其 ABI 探针测试已删除：应用代码不再手写
`extern "C"` 声明或复制 C 类型布局。系统能力经 std、Tokio、`nix`/`rustix` 的 typed API；
仍须直接调用的 C 函数（fork 后的 `execve`/`_exit`/`close_range`、锁屏的 `system` 等）经已有 `nix` 的
`libc` 重导出调用，每处带 `// SAFETY:`。这些检查面向当前 Linux x86_64 GNU 基线。

可重复的 CLI/server smoke、真实 PTY 生命周期检查（当前 41 个 facts）和参数化的固定上游回归入口
（现行基线 `95c1c3d7` 为 216 项）已整理到 [`tests/README.md`](tests/README.md)。它们只在 bwrap 私有环境运行，
接受显式 binary/source 参数，日志与工作目录写入 `_ref/tmp`；sandbox 不可用时不会
回退到宿主执行。日常统一入口为 `just verify`；完整 216 项必须显式使用
`just verify --full`。指定单独上游 case 仍可使用 `just upstream-regress <source-tree> <case>...`。

## 当前边界

- 仅覆盖同一份 Linux base C 配置；utempter、utf8proc、systemd、cgroups、sixel、jemalloc 关闭。
- 包名保留 `soma`，迁移对照阶段的二进制名与版本输出仍为 `tmux` / `next-3.9`，不覆盖系统安装。
- 事件后端只有 Tokio 一种，没有后端选择 feature、运行时 fallback 或 legacy
  变体可选。固定平台上的功能型迁移已结项；release补充回归保留一项固定C共有的cursor采样竞态限制，不宣称完整tmux兼容或所有历史测试全绿。性能验收按授权延期，暂停时的现状见
  [性能优化复盘](docs/perf-optimization-review.md)；[Tokio 架构分析](docs/tokio-architecture-performance.md)
  保留其时点的证据边界。验收结果及限制只查 [迁移主题记录](_ref/progress/tokio-migration/README.md)。
- 以下两条是**第一阶段翻译验收**的历史记录，描述的是当时的 libevent 构建，不代表当前后端的验收状态：
  - 步骤四与步骤五均已完成，并已通过一次独立只读 gate 复核（verdict APPROVE，无 blocker），结论见
    [gate 复核](_ref/progress/tmux-rust-port/evidence/20260912T182626Z/final/review.md)。C/Rust CLI
    输出逐字节一致；三次相互独立的真实 PTY 检查各 32/32 项通过。上游 `pane-ops.sh` 暴露的非 UTF-8
    argv panic 已最小修复。
  - 固定 151 项上游回归三边均已完整遍历：debug 151/151 首次 PASS；release 首次 150
    PASS，`screen-redraw-menus` 失败一次，其后两次原样重跑 PASS；C 基准首次 150 PASS，`cursor-test2`
    失败一次，其后三次原样重跑 PASS。两处首次失败原样保留，重跑通过不抵消；这不等于完整 tmux 兼容。
- 构建、检查与测试统一经根 `justfile`（`just b`、`just typecheck`、`just test`、`just verify`
  等）并使用全局 Rust 工具链；`just fmt-check` 与 `just lint`（Clippy `-D warnings`）是门禁。
- 来源说明见上文“来源”一节；不据此替 Soma 选择项目整体许可证。
