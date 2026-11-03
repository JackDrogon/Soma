# soma-test-harness

Soma 各 crate 单元测试共用的测试进程工具，提供隔离子进程、fork 回收与分配计数。

## 公开接口

| 项 | 作用 |
|---|---|
| `ChildTest`、`run_isolated_child`、`assert_one_test_ran` | 子进程或私有 bwrap 沙箱里的单测试重跑 |
| `repo_root` | 查找仓库根 |
| `local_runtime::{run_local, LocalRuntime, is_entered}` | async 测试的 current-thread 运行时与 `LocalSet`；同步夹具的 reactor 所有权与进入守卫 |
| `local_runtime::{sleep, timeout, timeout_at, spawn_local, yield_now}`、`local_task::LocalTask` | 测试用时间驱动、本地任务与完成结果；超时和任务失败返回 `io::Error` |
| `OwnedChild`、`CHILD_DEADLINE`、`SignalMaskGuard`、`_exit` | fork 子进程回收与信号屏蔽 |
| `ForkAwareTestAllocator`、`allocation_count`、`ForkAllocatorTrapGuard`、`forbid_child_allocations`、`fork_allocator_trap_state`、`ALLOCATOR_FAILURE` | 分配计数与 fork 后分配陷阱 |

## 测试运行时

运行时、休眠、超时与本地任务统一从 `local_runtime` 取得，不在使用方直接依赖 Tokio：

```rust
use std::time::Duration;

use soma_test_harness::local_runtime;

#[test]
fn local_work_finishes() {
    local_runtime::run_local(|| async {
        let task = local_runtime::spawn_local(async {
            local_runtime::sleep(Duration::ZERO).await;
            7
        });

        let value = local_runtime::timeout(Duration::from_secs(1), task).await.unwrap().unwrap();
        assert_eq!(value, 7);
    }).unwrap();
}
```

同步资源夹具用 `LocalRuntime::try_new()` 持有 reactor，再用 `enter()` 的守卫限定登记范围；守卫按逆序释放且不能比运行时活得久。
`enter()` 不推进任务，`block_on()` 推进 reactor 但不提供 `LocalSet`；需要本地任务的测试用 `run_local`。
夹具要在另一个 async 测试内释放私有运行时，用 `shutdown_background()`，不等待阻塞任务退出。
只有实现流替身的标准 IO trait 时，测试才直接命名 `tokio::io`。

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
