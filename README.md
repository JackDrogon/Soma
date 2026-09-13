# Soma

Soma 当前处于固定 tmux 基线的 1:1 C2Rust 翻译阶段。根工程集成原始生成模块，保留 C 的结构、`unsafe`、资源管理和原生依赖；不是 Rust 化重构，也不表示已完成 tmux 行为兼容性验收。

## 工程布局

```text
Cargo.toml                 soma package，tmux binary
Cargo.lock                 已锁定的生成代码依赖
rust-toolchain.toml         nightly-2026-03-03，default profile
build.rs                   固定原生库链接与 tmux RUNPATH
src/lib.rs                 单库入口、生成模块清单及保留的 starter 测试
src/main.rs                tmux 薄入口
src/*.rs                   原样导入的 tmux 翻译模块
src/compat/*.rs            当前 C 配置选中的 compat 翻译模块
src/libc_bindings.rs       从生成模块中集中提取的 C-runtime-family 声明、类型与常量
tests/                     Cargo、隔离 e2e 与固定上游回归入口
THIRD_PARTY_NOTICES.md      上游来源、版权和许可通知
third_party/tmux-sources.tsv  逐文件来源与通知映射
```

## 构建

固定输入为 tmux `e880cf63e0a9fe095d7c5d313761520fb1a8653c`（`next-3.9`），C2Rust `627cc9f96f8c8b1754acca77c43024497bd36e5a` 加已记录的 DFExpr 修复。当前验证平台为 Linux x86_64；生成代码使用 edition 2024 和固定 nightly，不承诺 stable MSRV。

原生库沿用该 C 基准：ncurses `6.6`、libevent `2.1.13`、系统 libc/libm/libresolv。`build.rs` 的 Homebrew Cellar 路径属于这份固定配置，不是跨主机自动发现机制。链接与运行无需临时 `RUSTFLAGS` 或 `LD_LIBRARY_PATH`，也不会编译或链接原 tmux C core。

使用全局已安装的固定 nightly 工具链，直接在根目录构建：

```bash
just b
```

版本由 `rust-toolchain.toml` 固定为 `nightly-2026-03-03`；项目不覆盖
`RUSTUP_HOME` 或 `CARGO_HOME`，继续使用调用者的全局 Rust 与 Cargo 配置。
其他 Cargo 检查也可显式运行：

```bash
rustup run nightly-2026-03-03 cargo check --workspace --locked
rustup run nightly-2026-03-03 cargo build --workspace --locked
rustup run nightly-2026-03-03 cargo build --workspace --locked --release
rustup run nightly-2026-03-03 cargo test --workspace --locked --lib
./target/debug/tmux -V
./target/release/tmux -V
```

Cargo 始终使用根目录默认的 `target/`。`_ref` 中的工具链和原始转换证据可以用于复现，但根工程不通过路径引用其中的生成实现。

根工程已实际通过上述 locked check、debug/release build，以及
`cargo test --workspace --locked --all-targets`（2 passed：原库测试与新增的
argv 集成测试）；`just b` 构建入口已修复，两个二进制均输出 `tmux next-3.9`。
首次移植验收时，156 个生成模块与归档逐字节一致；`tmux.rs` 仅修正生成入口对 Unix
非 UTF-8 argv 的读取，保留原始字节，新增对应集成测试。后续授权的 libc 声明聚合
会改变模块的声明区，因此该字节一致性结论仅描述首次验收的归档状态。
根配置的
`unused_must_use = "deny"` 保留，仅生成命名空间恢复为 `warn`，以保留 C2Rust
的原始表达式及告警；没有全局关闭告警或运行自动修复。

## 运行时测试

当前 libc-family 整合将 system libc、libm、libresolv 和 `src/compat` 提供的 BSD
libc-compatible 接口声明集中到 `src/libc_bindings.rs`，原模块显式导入或重导出；
不以第三方 `libc` crate 替换这些定义；该直接依赖已移除。`client`、`proc`、`cmd_parse`
中仅替换了绕过共享模块的绑定引用，不改变业务逻辑、C 资源管理或 libevent/ncurses
声明。`tests/libc_abi.rs` 使用 system `cc` 编译 C 头文件探针，
对照共享类型的大小、对齐、关键字段偏移及 `intptr_t`/`SIG_IGN` 表示；
`tests/libc_bindings_source.rs` 阻止 direct third-party libc 引用和已分类接口的独立声明。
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
- 步骤四与步骤五均已完成，并已通过一次独立只读 gate 复核（verdict APPROVE，无 blocker），结论见 [gate 复核](_ref/progress/tmux-rust-port/evidence/20260912T182626Z/final/review.md)。C/Rust CLI 输出逐字节一致；三次相互独立的真实 PTY 检查各 32/32 项通过。上游 `pane-ops.sh` 暴露的非 UTF-8 argv panic 已最小修复。
- 固定 151 项上游回归三边均已完整遍历：debug 151/151 首次 PASS；release 首次 150 PASS，`screen-redraw-menus` 失败一次，其后两次原样重跑 PASS；C 基准首次 150 PASS，`cursor-test2` 失败一次，其后三次原样重跑 PASS。两处首次失败原样保留，重跑通过不抵消；这不等于完整 tmux 兼容。
- `justfile` 仅保留运行时测试入口并使用全局 Rust 工具链，CI 与格式/lint 配置保留；其中 stable/fmt/Clippy 门禁不是当前 C2Rust 验收标准。不要对生成代码自动运行格式化、`cargo fix` 或 Rust 化重构。
- 保留适用的上游通知，不据此替 Soma 选择项目整体许可证。详见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。
