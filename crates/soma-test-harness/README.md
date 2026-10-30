# soma-test-harness

Soma 各 crate 单元测试共用的测试进程工具。只依赖 std、nix、rustix，不认识任何领域概念，也不依赖事件运行时，
所以最底层的上下文（如 platform）的测试也能用。它只进测试构建：各包在 `[dev-dependencies]` 里引用它；给别的 crate 测试用的
夹具要用它时，写成只由本包 `test-support` feature 打开的可选依赖。`tests/source/check.py` 的 `crate-manifest` 规则
（`harness-edge`）对其他任何写法报错，所以产品二进制不会含它。

## 内容

| 关注点 | 项 | 位置 |
|---|---|---|
| 把当前测试二进制里的一个测试放进子进程或私有 bwrap 沙箱单独重跑：有时限，超时连同进程组杀掉，必须恰好选中一个测试（拼错的名字不会静默通过） | `ChildTest`、`run_isolated_child`、`assert_one_test_ran` | `src/child_test.rs` |
| 仓库根（测试在 `_ref/tmp` 建运行目录、读 fixture）：从本 crate 的 manifest 目录向上找 workspace 的 `Cargo.lock` | `repo_root` | `src/child_test.rs` |
| fork 出的子进程：拥有并在限时内回收（`Drop` 时 SIGKILL 并回收），fork 前屏蔽全部信号，子进程里不分配、不跑析构的 `_exit` | `OwnedChild`、`CHILD_DEADLINE`、`SignalMaskGuard`、`_exit` | `src/fork.rs` |
| fork 感知分配器：计数全部分配；`ForkAllocatorTrapGuard` 打开期间，fork 出的子进程一分配就以 `ALLOCATOR_FAILURE` 结束 | `ForkAwareTestAllocator`、`allocation_count`、`ForkAllocatorTrapGuard`、`forbid_child_allocations`、`fork_allocator_trap_state`、`ALLOCATOR_FAILURE` | `src/allocator.rs` |

## 分配器由测试二进制声明

库不能替进程选分配器，所以本 crate 不写 `#[global_allocator]`。要用陷阱或分配计数的测试二进制在 crate 根声明：

```rust
#[global_allocator]
static ALLOCATOR: soma_test_harness::ForkAwareTestAllocator = soma_test_harness::ForkAwareTestAllocator;
```

没声明时 `allocation_count()` 与 `ForkAllocatorTrapGuard::enable()` 直接失败，不会出现“守卫开着、陷阱没装”的静默失效。
目前声明它的是各上下文 crate 的单元测试构建（`src/<ctx>/lib.rs` 的 `cfg(test)` 模块）和 parser bench（`benches/parser.rs`）。

## 测试

`ChildTest` 自己的测试在本 crate 的 libtest 二进制里（`just test-lib` 带 `-p soma-test-harness`）。分配器与 fork 工具的行为由
使用它们的测试覆盖（`src/process/pipe_pane_spawn_data.rs`、`src/process/pane/pane_spawn_data.rs` 的分配器对照用例）。
