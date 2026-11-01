/// Records one more use; `None` when the count cannot grow (the count is left unchanged).
pub(super) fn increment(count: &mut usize) -> Option<usize> {
    *count = count.checked_add(1)?;
    Some(*count)
}

/// Releases one use; `None` when none is outstanding (the count is left unchanged).
pub(super) fn decrement(count: &mut usize) -> Option<usize> {
    *count = count.checked_sub(1)?;
    Some(*count)
}
