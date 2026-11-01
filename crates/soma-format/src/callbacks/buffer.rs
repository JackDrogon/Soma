use bstr::BString;

use crate::format_tree::FormatTree;
use crate::pane_presentation_access::WINDOW_BUFFER_DEFAULT_FORMAT;
use crate::value::{bounded_value, literal_value, number_value};

/// Port of `format_cb_buffer_name()`; produces `#{buffer_name}` as the paste buffer's name.
/// Returns `None` without a target buffer.
pub(super) fn format_cb_buffer_name(tree: &mut FormatTree<'_>) -> Option<BString> {
    tree.paste_buffer()
        .map(|buffer| literal_value(buffer.name()))
}
/// Port of `format_cb_buffer_sample()`; produces `#{buffer_sample}` as an escaped sample of the buffer's start.
/// Returns `None` without a target buffer.
pub(super) fn format_cb_buffer_sample(tree: &mut FormatTree<'_>) -> Option<BString> {
    let sample = tree
        .paste_buffer()?
        .sample(
            tree.borrow()
                .widths(),
        );
    Some(sample)
}
/// Port of `format_cb_buffer_full()`; produces `#{buffer_full}` as buffer bytes up to the first NUL.
/// Returns `None` without a target buffer; an empty buffer produces an empty value.
pub(super) fn format_cb_buffer_full(tree: &mut FormatTree<'_>) -> Option<BString> {
    let buffer = tree.paste_buffer()?;
    Some(bounded_value(buffer.data(), buffer.size()))
}
/// Port of `format_cb_buffer_size()`; produces `#{buffer_size}` as the decimal byte count, including NULs.
/// Returns `None` without a target buffer.
pub(super) fn format_cb_buffer_size(tree: &mut FormatTree<'_>) -> Option<BString> {
    number_value(
        tree.paste_buffer()?
            .size(),
    )
}
/// Port of `format_cb_buffer_created()`; produces `#{buffer_created}` as creation time in Unix seconds.
/// Returns `None` without a target buffer.
pub(super) fn format_cb_buffer_created(tree: &mut FormatTree<'_>) -> Option<i64> {
    Some(
        tree.paste_buffer()?
            .created(),
    )
}
/// Port of `format_cb_buffer_mode_format()`; produces `#{buffer_mode_format}` as the buffer mode template.
/// Needs no target and shares the template with the mode descriptor.
pub(super) fn format_cb_buffer_mode_format(_tree: &mut FormatTree<'_>) -> Option<BString> {
    Some(literal_value(WINDOW_BUFFER_DEFAULT_FORMAT.as_bytes()))
}
