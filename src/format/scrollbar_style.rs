use crate::config::scrollbar_style::{ScrollbarStyleSource, finish_scrollbar_style};
use crate::emulator::style_links::StyleHyperlinkStore;
use crate::format::{FormatBorrow, FormatTree};
use crate::kernel::cell::GRID_DEFAULT_CELL;
use crate::kernel::style::Style;

/// Expands and parses the default before expanding the value in another fresh default-context tree.
/// Invalid defaults are fatal; an invalid value reapplies the default on the same style and keeps link puts.
pub fn expand_scrollbar_style(
    source: ScrollbarStyleSource,
    formats: FormatBorrow<'_>,
    links: &StyleHyperlinkStore,
) -> Style {
    let expand = |text: &[u8]| FormatTree::expand_single(formats, None, text, None, None, None, None);

    let default_text = expand(source.default_bytes);
    let mut style = Style::from(GRID_DEFAULT_CELL);
    if style
        .parse(links, GRID_DEFAULT_CELL, &default_text)
        .is_err()
    {
        crate::fatalx!("bad pane-scrollbars-style default");
    }

    // Do not evaluate the value before validating the default, or undo its failed parse's link puts.
    let expanded = expand(&source.value_bytes);
    if style
        .parse(links, GRID_DEFAULT_CELL, &expanded)
        .is_err()
    {
        let _ = style.parse(links, GRID_DEFAULT_CELL, &default_text);
    }
    finish_scrollbar_style(style)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::options::{OptionDef, OptionOwner};
    use crate::config::scrollbar_style::{PANE_SCROLLBARS_STYLE, scrollbar_style_source};

    /// C style.c:528–536: retained source bytes expand outside the option borrow, with default parsing first.
    #[test]
    fn owned_source_survives_option_replacement_before_expansion() {
        let core = crate::app::core::test_support::test_core();
        let globals = core
            .mux_borrow()
            .globals();
        let formats = core.format_borrow();
        globals
            .global_window_options()
            .borrow_mut()
            .set_default(OptionDef::find(b"pane-scrollbars-style").unwrap(), None);
        globals
            .global_window_options()
            .borrow_mut()
            .set_string(b"pane-scrollbars-style", b"#{l:width=4,pad=2}", false);
        let source = core
            .options(OptionOwner::GlobalWindow)
            .with_entry(PANE_SCROLLBARS_STYLE, |entry| scrollbar_style_source(entry, formats.characters()));
        globals
            .global_window_options()
            .borrow_mut()
            .set_string(b"pane-scrollbars-style", b"width=9,pad=8", false);

        let style = expand_scrollbar_style(source, formats, formats.style_links());

        assert_eq!(style.width, Some(4));
        assert_eq!(style.pad, Some(2));
    }
}
