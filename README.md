# Soma

Soma 是用 Rust 实现的终端复用器。用户可见行为以固定版本的 tmux 为准：命令、配置、按键、输出与 control mode
都按 tmux 的语义实现。它从 tmux 的 C2Rust 翻译起步，现已原地重构为 Rust native 实现，不包装 tmux 二进制，
也不链接 tmux 的 C 代码。

## 现状

- 兼容基线：tmux [`95c1c3d7`](https://github.com/tmux/tmux/commit/95c1c3d7c50795170fd95ec8614bf45fea09faab)
  （`next-3.9`）。与它的已知差异逐条记在 [DIFF.md](DIFF.md)。没有宣称完整兼容 tmux。
- 验证平台只有 Linux x86_64；utempter、utf8proc、systemd、cgroups、sixel、jemalloc 等可选功能未启用。
- 为方便与 tmux 对照，二进制名与版本输出仍是 `tmux` / `next-3.9`；构建产物在 `target/`，不安装到系统。
- 性能验收暂停，现状见[性能优化复盘](docs/perf-optimization-review.md)。

## 构建与测试

需要：[`just`](https://github.com/casey/just)、[cargo-nextest](https://nexte.st/)、`bwrap`（隔离的端到端测试用）、
验收用的 `typos`、`cargo-shear`、`cargo-deny`，以及系统 terminfo 数据。工具链由 [`rust-toolchain.toml`](rust-toolchain.toml) 固定为 nightly。除 libc 外不链接任何原生库，没有 `build.rs`。

```sh
just b                 # 构建
./target/debug/tmux -V
just test              # 单元、集成测试与 doctest
just verify            # 日常验收；交付前用 just verify --full
```

全部任务都在 [`justfile`](justfile) 里；测试入口与隔离方式见 [tests/README.md](tests/README.md)。

## 仓库结构

| 位置 | 内容 |
| ---- | ---- |
| `src/main.rs` | 二进制入口，只调用 `soma_app::entry::main` |
| `crates/` | 全部实现，每个上下文一个 crate；分层与 crate 地图见 [crates/AGENTS.md](crates/AGENTS.md) |
| `tests/` | 集成测试、端到端测试、上游回归与验收入口 `verify.sh` |
| `benches/` | 解析器基准 |
| `docs/` | 开发指南、编码风格、性能与设计文档 |
| `plans/` | 已批准的计划 |
| `scripts/perf/` | 观测工具（USDT、PTY），不在产品运行路径上 |

## 文档

- [开发指南](docs/devguide.md)：开发方法、工程约定、依赖选择。
- [Rust 编码风格](docs/rust-coding-style.md)、[测试归位设计](docs/test-placement-design.md)、[性能工程指南](docs/perf.md)。
- 参与开发先读 [CONTRIBUTING.md](CONTRIBUTING.md)；在仓库里工作的规则（含 AI agent）写在 [AGENTS.md](AGENTS.md)，按目录逐层细化。

## 来源与许可

Soma 是 [tmux](https://github.com/tmux/tmux) 的派生作品：以 tmux `e880cf63e0a9fe095d7c5d313761520fb1a8653c`
（`next-3.9`）为基线，用 C2Rust 做 1:1 翻译后原地重构为 Rust，2026-10 按[上游同步计划](plans/upstream-sync.md)
同步到 `95c1c3d7c50795170fd95ec8614bf45fea09faab`。tmux 主要采用 ISC 许可，`compat/` 下部分文件另有 BSD 等许可，
版权与许可以这两个 commit 的上游源文件头部及 `COPYING` 为准。terminfo 的查找与参数展开参考 ncurses `6.6`；base64 与
vis 编码来自 tmux `compat/`（BIND / BSD）。

Soma 自身的整体许可证尚未选定。
