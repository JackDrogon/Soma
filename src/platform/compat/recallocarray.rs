//! OpenBSD `recallocarray(3)`, adapted from tmux `compat/recallocarray.c`
//! (Copyright (c) 2008, 2017 Otto Moerbeek).
//!
//! Resizes a C-heap array, zeroing any growth and clearing the old block before
//! it is freed. The objects it serves are still `calloc`/`free` managed, so it
//! stays on the C heap until those owners migrate together. Failures come back
//! as the `Errno` C would have left in `errno`; nothing here writes `errno`.

use core::ffi::c_void;
use core::ptr::NonNull;

use nix::errno::Errno;

use crate::platform::libc_bindings::{calloc, explicit_bzero, free, getpagesize, malloc};

/// # Safety
/// `ptr` must be null or a live C-heap block of at least `oldnmemb * size`
/// bytes. On success the old block must no longer be used unless the same
/// pointer is returned; on failure it is left untouched.
pub(crate) unsafe fn recallocarray(
    ptr: *mut c_void,
    oldnmemb: usize,
    newnmemb: usize,
    size: usize,
) -> Result<NonNull<c_void>, Errno> {
    if ptr.is_null() {
        // SAFETY: plain allocation; calloc checks the product itself.
        return NonNull::new(unsafe { calloc(newnmemb, size) }).ok_or_else(Errno::last);
    }
    // An overflowing new size is an allocation failure; an overflowing old size
    // means the caller's bookkeeping is wrong.
    let newsize = newnmemb
        .checked_mul(size)
        .ok_or(Errno::ENOMEM)?;
    let oldsize = oldnmemb
        .checked_mul(size)
        .ok_or(Errno::EINVAL)?;

    // A small shrink keeps the block and clears the tail in place.
    // SAFETY: `getpagesize` has no preconditions.
    let page = unsafe { getpagesize() } as usize;
    if newsize <= oldsize {
        let tail = oldsize - newsize;
        if tail < oldsize / 2 && tail < page {
            // SAFETY: `newsize..oldsize` lies inside the caller's block.
            unsafe {
                ptr.cast::<u8>()
                    .add(newsize)
                    .write_bytes(0, tail)
            };
            // SAFETY: checked non-null above.
            return Ok(unsafe { NonNull::new_unchecked(ptr) });
        }
    }

    // SAFETY: plain allocation.
    let newptr = NonNull::new(unsafe { malloc(newsize) }).ok_or_else(Errno::last)?;
    // SAFETY: both blocks hold at least `min(oldsize, newsize)` bytes and are
    // distinct; the growth `oldsize..newsize` lies inside the new block. The old
    // block is cleared with a call the optimizer cannot drop, then freed.
    unsafe {
        let kept = oldsize.min(newsize);
        let dst = newptr
            .as_ptr()
            .cast::<u8>();
        core::ptr::copy_nonoverlapping(ptr.cast::<u8>(), dst, kept);
        dst.add(kept)
            .write_bytes(0, newsize - kept);
        explicit_bzero(ptr, oldsize);
        free(ptr);
    }
    Ok(newptr)
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe fn filled(len: usize) -> *mut c_void {
        let block = unsafe { malloc(len) }.cast::<u8>();
        for i in 0..len {
            unsafe { *block.add(i) = i as u8 + 1 };
        }
        block.cast()
    }

    unsafe fn bytes<'a>(block: NonNull<c_void>, len: usize) -> &'a [u8] {
        unsafe {
            core::slice::from_raw_parts(
                block
                    .as_ptr()
                    .cast::<u8>(),
                len,
            )
        }
    }

    #[test]
    fn growth_keeps_the_prefix_and_zeroes_the_rest() {
        unsafe {
            let grown = recallocarray(filled(4), 2, 5, 2).unwrap();
            assert_eq!(bytes(grown, 10), [1, 2, 3, 4, 0, 0, 0, 0, 0, 0]);
            free(grown.as_ptr());
        }
    }

    #[test]
    fn small_shrink_clears_the_tail_in_place() {
        unsafe {
            let block = filled(8);
            let same = recallocarray(block, 8, 6, 1).unwrap();
            assert_eq!(same.as_ptr(), block);
            assert_eq!(bytes(same, 8), [1, 2, 3, 4, 5, 6, 0, 0]);
            free(same.as_ptr());
        }
    }

    #[test]
    fn large_shrink_moves_to_a_new_block() {
        unsafe {
            let shrunk = recallocarray(filled(8), 8, 2, 1).unwrap();
            assert_eq!(bytes(shrunk, 2), [1, 2]);
            free(shrunk.as_ptr());
        }
    }

    #[test]
    fn overflow_is_enomem_for_new_and_einval_for_old() {
        unsafe {
            let block = filled(4);
            assert_eq!(recallocarray(block, 1, usize::MAX, 2), Err(Errno::ENOMEM));
            assert_eq!(recallocarray(block, usize::MAX, 1, 2), Err(Errno::EINVAL));
            free(block);
        }
    }

    #[test]
    fn null_allocates_zeroed() {
        unsafe {
            let block = recallocarray(core::ptr::null_mut(), 0, 3, 2).unwrap();
            assert_eq!(bytes(block, 6), [0; 6]);
            free(block.as_ptr());
        }
    }
}
