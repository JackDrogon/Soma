# src/AGENTS.md

仓库内全部 Rust 代码的通用约束；产品、兼容性与验证见[根指南](../AGENTS.md)。

## 迁移原则

- 首次 C2Rust
  翻译仅要求保行为，该阶段已结束。现按[计划](../plans/rust-idiom-migration.md)原地渐进重构：
  每步保持用户可见行为且可独立验证；结构体、框架、命名、内部表示与算法可演进，只约束用户行为、资源安全与来源可追溯；不做
  greenfield 重写，不长期并存两套实现。
- 目标是 Rust native：领域间走普通 Rust 调用与自有类型，内存和资源交给原生容器及 RAII，不用
  malloc/realloc/free 手工管理。 句柄用拥有/借用强类型（`OwnedFd`、`BorrowedFd` 及 typed
  API），不用裸 `RawFd`；应用自身的 `extern "C"`、`no_mangle` 与 C 布局壳是过渡产物，应用 C
  ABI/布局不是长期兼容承诺。
- 状态显式传递，不用全局单例或 `thread_local!`；函数收 `&CoreState` 或只借所需部分的
  ctx（`CmdCtx`、`ModeCtx`、`EventContext`，可新增）。 根由 `Arc` 拥有以支持未来多线程（计划
  D11），仅跨调用长期持有者克隆 `Arc`，registry 对象不持强引用根。 存量 `current_core()`
  和生产代码的 `thread_local!` 须迁移，不新增 `thread_local!`。
- OS 能力优先经 std、Tokio 或契约吻合的 typed crate；依赖内部的 syscall/libc 是实现细节，不构成应用
  ABI 承诺，不要求消除依赖链 libc。 自身 `platform/libc_bindings.rs` 与 OS 类 compat
  是过渡边界，按计划删除。
- 模块归组不算 Rust 化；表示私有、类型唯一、调用走 Rust、旧实现及过渡桥删除后才算已转换。

## unsafe 与指针

- 不要求一次消除全部 `unsafe`。calloc/free 对象不得嵌入需 Drop
  的字段；分配、使用、销毁须闭合迁移，不长期混用两套管理。 剩余
  unsafe/外部边界随迁移收敛到明确不变量；终态 crate 级 `unsafe_code = "deny"`，unsafe 只在审计过的
  OS 白名单内，每处写 `// SAFETY:`。
- 重构同一步消除触及的 unsafe，不延期；各触及文件的 `unsafe`
  计数不得上升。仅纯搬移允许同组文件间转移，但组合计不得上升，切片结束时拥有范围合计须下降。
  新访问器、算法与辅助函数能 safe 即用 safe `fn`；函数体无 unsafe 操作时去掉 `unsafe`，仅 Rust
  调用时同时去掉 `extern "C"`/`no_mangle`。 能用拥有型数据（`&T`/`&mut T` 加
  key）操作的逻辑，不再经裸指针句柄访问。
- 所改代码持有引用而非裸指针：借用期间无其他别名读写时参数与局部变量用 `&T`/`&mut T`，写
  `target.session()` 而非 `(*target).session()`；裸指针在来源处一次转换为引用并写
  `// SAFETY:`，不逐个调用点解引用。
- 不写多重解引用（`(*(*target).window()).sx`、`(*find_state_window(target)).sx`）：经指针到达的对象先绑定为有名字
  的引用局部变量（`let window = …;`），再写 `window.sx`。
- 不写全路径（如 `::core::ptr::null_mut::<T>()`）；`use std::ptr;` 后用
  `ptr::null_mut()`，可推断时省略 turbofish。 `::core::ffi::`、`::core::mem::` 同理导入，`size_of`
  用 prelude。
- 根 `unused_must_use = "deny"` 保留；尚未转换的生成模块命名空间暂按已复现的 C 表达式丢弃值告警使用
  `warn`， 该豁免随领域完成转换撤销，不单独为消除告警改写模块。其他手写代码仍为 deny。
- 优先 safe Rust 与 RAII；隔离必要的 `unsafe`/FFI，写清安全不变量、描述符所有权和信号/线程约束。

## 类型、值域与写法

- 重构目标是简化：改后更短，或同样短且更易读。真实使用中有界的值直接用自然类型的普通运算，不为不可能情况绕道
  `i64`、加 `checked_*`/`try_from`/分支/helper/测试；做不到更简单就不改。
- 改算术、类型、哨兵或边界前，先弄清值在真实 tmux 中的来源、实际大小和用法（值域事实表见
  [`value-ranges.md`](../_ref/progress/rust-idiom-migration/value-ranges.md)，均出自固定 C
  源码）。不为不可能状态加 分支、测试或“回绕”注释；真实可达的回绕在生产方显式化，保留的 `wrapping_*`
  注释写明触发它的具体场景；不用扩宽后 取模、截断等写法伪装回绕。
- C 标量在 Rust 路径上一律改原生写法：浮点 `f64`/`f32`，字节 `u8`（C 字符串类型只在 `docs/devguide.md`
  字节串约定列出的三处 OS 边界内作私有表示），码点 `char`， 真假 `bool`，`time_t` 等系统标量用对应宽度原生整数或 `nix` typed
  类型（`Pid`、`Mode`）。整数：下标/长度 `usize`， 坐标/尺寸 `u32`，字节 `u8`，固定宽度值
  `u16`/`u32`/`u64`；有负值语义的用 `i8`/`i16`/`i32`/`i64`/`isize`（偏移与 增量 `i32`，下标差
  `isize`，时间差 `i64`）；-1 哨兵改 `Option`，0/1 标志改 `bool`；遍历用迭代器而非
  `while (i as usize) < len`。`c_int`/`u_int`/`size_t` 等 C 别名只留在真实 C ABI
  边界并在边界一次转换；截断或变号 转换用 `TryFrom`。
- 链式最多 3 段（`a.b().c().d()`），更长用有意义的临时变量。`Option`/`Result` 的
  `map`/`and_then`/`map_or_else`/`unwrap_or_else` 等组合子串联，优先展开为
  `match`、`if let`、`let … else` 或 `?`；可读性优先于简短。
- 风格以根 `rustfmt.toml` 为准（`max_width = 113`、`chain_width = 0` 等），写完运行
  `just fmt`；并行编辑时只对自己 拥有的文件运行 `rustfmt --edition 2024 <文件>`，全仓 `just fmt`
  由主线程在无并行编辑时执行。
- 代码与注释中不写计划或任务编号（如 `B6`、`B9.T6`、`M8`）；阶段与进度只记在计划和进度文档。

## crate 与可见性

- 每个上下文是一个 crate `soma-<ctx>`：`src/<ctx>/lib.rs` 只写所需 `#![feature]`、每个生产依赖一行
  `use soma_<dep>::<dep>;` 与 `#[path = "mod.rs"] pub mod <ctx>;`，代码里照旧写 `crate::<ctx>::…`。依赖边须在
  `ALLOWED_DEPS` 内，且与 `Cargo.toml` 的 `soma-*` 依赖一致（`crate-manifest` 规则）。
- 项只在被别的 crate 的生产代码使用时才 `pub`，其路径上的 `mod` 与重导出随之 `pub`；只被测试用的项不公开。
  宏展开要点名的项与宏生成的项一律 `pub`。cfg 孪生项（resource-probe 记录版与普通空版）可见性与签名必须一致。
- crate 内可见性只用私有、`pub(super)` 或 `pub(crate)`，不写 `pub(in …)`（用户裁定；`just lint` 检查）。
- 结构体字段不跨 crate：除 `tests/source/pod-structs.txt` 登记的纯值记录外字段一律私有（`pub(crate)` 也不行），
  别的 crate 经 owner 的方法读写。
- 单元测试在被测代码所在的 crate 运行，`#[cfg(test)] mod tests` 照常放在实现文件末尾。
  测试进程工具都在只作开发依赖的 `soma-test-harness`（`crates/soma-test-harness/`），调用点直接写 `soma_test_harness::…`：
  仓库根 `repo_root()`（不直接用 `CARGO_MANIFEST_DIR`）、在子进程或沙箱里单独重跑一个测试的 `ChildTest`/`run_isolated_child`、
  fork 子进程的 `OwnedChild`/`SignalMaskGuard`/`_exit`、分配计数与 fork 后分配陷阱。用到陷阱或计数的测试二进制在 crate 根
  声明 `#[global_allocator] static …: soma_test_harness::ForkAwareTestAllocator`（库不替进程选分配器；没声明时这两样直接失败）。
  按[测试归位设计](../docs/test-placement-design.md)，每个上下文（justfile 的 `context_unit_tests`）在自己的 lib 测试目标里运行，只能用本 crate 与依赖；
  给别的 crate 测试用的夹具放在 `cfg(any(test, feature = "test-support"))` 的 `pub mod test_support` 里，只为测试转调
  `pub(crate)` 项的写成有名字的夹具函数，不放宽原项；这类夹具要用 harness 时，harness 写成只由本包 `test-support` 打开的可选依赖
  （`crate-manifest` 的 `harness-edge` 只接受开发依赖与这一种）。
- 跨 crate 的死代码由 `soma-reach`（`src/reach.rs`，整树只做 check，唯一的 `pub` 是二进制入口）暴露：别的 crate 都不用的
  `pub` 项在 `just typecheck`（零 warning）里报 never used。新增的源码根要同时编进 `src/reach.rs`。
- 改动 resource-probe 门控的代码后，`just typecheck-probe` 也要过；默认 cfg 编过不代表 probe cfg 编过。

## 终端、进程与资源

- 对 client、session、PTY、socket、子进程明确所有权；区分终端解析、屏幕状态、渲染与
  OS/进程交互，不因此给每个概念建 crate 或抽象层。
- client 拆除须恢复终端且不破坏持久 session；销毁 session/pane 须尊重共享 window
  生命周期并释放自有资源。
- 显式处理部分读写、EOF、系统调用失败、resize 和子进程回收；不吞 I/O 错误，不让畸形外部输入 panic。
- 终端输出/IPC 输入是不可信字节流；UTF-8/转义可跨读取，解析状态与缓冲有上界，不丢合法终端行为。
- 自造 PTY、终端解析、Unicode 宽度或 IPC
  前，对比上游行为、标准库、已有依赖与成熟库；契约吻合就复用，本地方案更简单完整时说明理由。
- 不为未来引入异步运行时、庞大 trait 体系或共享抽象；依赖和并发选择须可见，并由当前任务证明必要。
