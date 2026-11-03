//! Test-process tools shared by the unit tests of every Soma crate.
//!
//! They depend on std, nix, rustix and tokio only, so any crate's tests can use them without depending on a context or
//! on the event runtime:
//!
//! - running a test's async body on a current-thread runtime inside a `LocalSet` (`run_local`);
//!
//! - re-running one test of the current test binary alone in a child process or a private bwrap sandbox, bounded by a
//!   time limit and required to select exactly one test (`ChildTest`, `run_isolated_child`, `assert_one_test_ran`),
//!   or on a bounded 2 MiB stack in that child (`run_deep_stack`);
//! - a child test's private run directory under `_ref/tmp`, its run with the C locale, and the log it leaves there
//!   (`new_run_root`, `run_child`, `child_log`, `assert_timestamped_fatal`);
//! - the repository root, where tests place their run directories (`_ref/tmp`) and find fixtures (`repo_root`);
//! - owning and reaping a forked child, and blocking signals around a fork (`OwnedChild`, `SignalMaskGuard`, `_exit`);
//! - the fork-aware allocator: it counts allocations, and while a `ForkAllocatorTrapGuard` is armed it ends any forked
//!   child that allocates with `ALLOCATOR_FAILURE`. A library must not choose the process allocator, so each test
//!   binary that uses the trap or the counter declares it as its `#[global_allocator]`; both fail loudly when it is
//!   not installed.
//!
//! Only dev-dependencies reach this crate; ordinary builds never compile it.

/// Allocation counting and traps for allocations in forked test children.
pub mod allocator;
pub mod child_run;
/// Exact single-test reruns in child processes or isolated sandboxes and repository-root lookup.
pub mod child_test;
/// Ownership and reaping of forked children with signal-mask guards.
pub mod fork;
pub mod local_runtime;
pub mod local_task;
