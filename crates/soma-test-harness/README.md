# soma-test-harness

Soma 各 crate 单元测试共用的测试进程工具，提供隔离子进程、fork 回收与分配计数。

## 公开接口

| 项 | 作用 |
|---|---|
| `ChildTest`、`run_isolated_child`、`assert_one_test_ran` | 子进程或私有 bwrap 沙箱里的单测试重跑 |
| `repo_root` | 查找仓库根 |
| `OwnedChild`、`CHILD_DEADLINE`、`SignalMaskGuard`、`_exit` | fork 子进程回收与信号屏蔽 |
| `ForkAwareTestAllocator`、`allocation_count`、`ForkAllocatorTrapGuard`、`forbid_child_allocations`、`fork_allocator_trap_state`、`ALLOCATOR_FAILURE` | 分配计数与 fork 后分配陷阱 |

## 分配器由测试二进制声明

要用陷阱或分配计数的测试二进制在 crate 根声明：

```rust
use soma_test_harness::allocator::ForkAwareTestAllocator;

#[global_allocator]
static ALLOCATOR: ForkAwareTestAllocator = ForkAwareTestAllocator;
```

## 测试

```sh
just test-lib          # 含 -p soma-test-harness
```

接口契约见 [rustdoc](src/lib.rs)，测试归属见[设计](../../docs/test-placement-design.md)，文件布局与维护约束见 [AGENTS.md](AGENTS.md)。
