#![allow(unsafe_code, reason = "audited OS boundary; every unsafe block carries `// SAFETY:`")]

use std::alloc::{GlobalAlloc, Layout, System};
use std::process;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use crate::fork::_exit;

/// Exit status used when a forked child violates the allocator trap.
pub const ALLOCATOR_FAILURE: i32 = 90;

static FORBID_CHILD_ALLOCATIONS: AtomicBool = AtomicBool::new(false);
static ALLOCATION_ALLOWED_PID: AtomicUsize = AtomicUsize::new(0);
static ALLOCATIONS: AtomicU64 = AtomicU64::new(0);

fn child_allocations_are_forbidden() -> bool {
    FORBID_CHILD_ALLOCATIONS.load(Ordering::Relaxed)
        && ALLOCATION_ALLOWED_PID.load(Ordering::Relaxed) != process::id() as usize
}

/// Returns whether the trap is armed and which process is allowed to allocate.
pub fn fork_allocator_trap_state() -> (bool, usize) {
    (FORBID_CHILD_ALLOCATIONS.load(Ordering::Relaxed), ALLOCATION_ALLOWED_PID.load(Ordering::Relaxed))
}

/// Counts allocations through System and traps forbidden allocations in forked children.
pub struct ForkAwareTestAllocator;

// SAFETY: every operation forwards the caller's allocation contract to System;
// the child trap uses only atomic loads and the async-signal-safe _exit.
unsafe impl GlobalAlloc for ForkAwareTestAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if child_allocations_are_forbidden() {
            _exit(ALLOCATOR_FAILURE);
        }
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: the caller's `GlobalAlloc::alloc` contract (non-zero `layout`) is forwarded unchanged.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if child_allocations_are_forbidden() {
            _exit(ALLOCATOR_FAILURE);
        }
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: the caller's `GlobalAlloc::alloc_zeroed` contract is forwarded unchanged.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if child_allocations_are_forbidden() {
            _exit(ALLOCATOR_FAILURE);
        }
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: `pointer` came from this allocator, which always forwards to System, with `layout`.
        unsafe { System.realloc(pointer, layout, new_size) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        if child_allocations_are_forbidden() {
            _exit(ALLOCATOR_FAILURE);
        }
        // SAFETY: `pointer` came from this allocator, which always forwards to System, with `layout`.
        unsafe { System.dealloc(pointer, layout) };
    }
}

/// Arms the child allocation trap while allowing this process to allocate, restoring it on drop.
pub struct ForkAllocatorTrapGuard {
    previous_forbid: bool,
    previous_allowed_pid: usize,
}

impl ForkAllocatorTrapGuard {
    /// Requires the fork-aware global allocator and arms the trap for children of this process.
    pub fn enable() -> Self {
        assert_installed();
        let previous_allowed_pid = ALLOCATION_ALLOWED_PID.swap(process::id() as usize, Ordering::Relaxed);
        let previous_forbid = FORBID_CHILD_ALLOCATIONS.swap(true, Ordering::Relaxed);
        Self {
            previous_forbid,
            previous_allowed_pid,
        }
    }
}

impl Drop for ForkAllocatorTrapGuard {
    fn drop(&mut self) {
        FORBID_CHILD_ALLOCATIONS.store(false, Ordering::Relaxed);
        ALLOCATION_ALLOWED_PID.store(self.previous_allowed_pid, Ordering::Relaxed);
        FORBID_CHILD_ALLOCATIONS.store(self.previous_forbid, Ordering::Relaxed);
    }
}

/// Allocations made through the fork-aware allocator so far, by every thread.
///
/// # Panics
///
/// When the fork-aware allocator is not this test binary's `#[global_allocator]`.
pub fn allocation_count() -> u64 {
    assert_installed();
    ALLOCATIONS.load(Ordering::Relaxed)
}

/// Arms the trap in a forked child: from now on an allocation ends this process with [`ALLOCATOR_FAILURE`] unless it is
/// the process a [`ForkAllocatorTrapGuard`] allowed. Allocation-free and async-signal-safe, for use between fork and exec.
pub fn forbid_child_allocations() {
    FORBID_CHILD_ALLOCATIONS.store(true, Ordering::Relaxed);
}

/// Fails unless the fork-aware allocator is this binary's global allocator. libtest allocates its test list before any
/// test runs, so a zero count means every allocation went to another allocator and the trap would never fire.
fn assert_installed() {
    assert!(
        ALLOCATIONS.load(Ordering::Relaxed) > 0,
        "the fork-aware allocator is not this test binary's #[global_allocator]; declare it at the crate root"
    );
}
