use super::*;

pub(super) fn format_cb_buffer_name(tree: &mut FormatTree) -> Option<BString> {
    tree.paste_buffer()
        .map(|buffer| literal_value(buffer.name()))
}
pub(super) fn format_cb_buffer_sample(tree: &mut FormatTree) -> Option<BString> {
    let sample = tree
        .paste_buffer()?
        .sample(
            tree.core()
                .utf8(),
        );
    Some(
        sample
            .into_bytes()
            .into(),
    )
}
pub(super) fn format_cb_buffer_full(tree: &mut FormatTree) -> Option<BString> {
    let buffer = tree.paste_buffer()?;
    Some(bounded_value(buffer.data(), buffer.size()))
}
pub(super) fn format_cb_buffer_size(tree: &mut FormatTree) -> Option<BString> {
    number_value(
        tree.paste_buffer()?
            .size(),
    )
}
pub(super) fn format_cb_buffer_created(tree: &mut FormatTree) -> Option<i64> {
    Some(
        tree.paste_buffer()?
            .created(),
    )
}
pub(super) fn format_cb_buffer_mode_format(_ft: &mut FormatTree) -> Option<BString> {
    Some(literal_value(
        WINDOW_BUFFER_MODE
            .default_format?
            .to_bytes(),
    ))
}
