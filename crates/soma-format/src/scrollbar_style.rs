use soma_config::options::option_owner::OptionOwner;
use soma_config::scrollbar_style::{
    PANE_SCROLLBARS_STYLE, ScrollbarStyleSource, finish_scrollbar_style, scrollbar_style_source,
};
use soma_emulator::style_links::StyleHyperlinkStore;
use soma_kernel::cell::GRID_DEFAULT_CELL;
use soma_kernel::model_key::PaneKey;
use soma_kernel::style::Style;

use crate::format_borrow::FormatBorrow;
use crate::format_tree::FormatTree;

/// Expands a live pane's inherited `pane-scrollbars-style`: default then value, each parsed in
/// its own fresh format tree, with failed-value hyperlinks registered in the style store.
pub fn pane_scrollbar_style(formats: FormatBorrow<'_>, pane: PaneKey) -> Style {
    let source = formats
        .options(OptionOwner::Pane(pane))
        .with_entry(PANE_SCROLLBARS_STYLE, |entry| scrollbar_style_source(entry, formats.characters()));
    expand_scrollbar_style(source, formats, formats.style_links())
}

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
        soma_platform::fatalx!("bad pane-scrollbars-style default");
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
    use soma_config::options::option_def::OptionDef;
    use soma_config::options::option_owner::OptionOwner;
    use soma_config::scrollbar_style::{PANE_SCROLLBARS_STYLE, scrollbar_style_source};
    use soma_platform::text_diagnostics::LoggedCharacterTable;

    use super::*;
    use crate::test_fixtures::FormatFixture;

    /// C style.c:528–536: retained source bytes expand outside the option borrow, with default parsing first.
    #[test]
    fn owned_source_survives_option_replacement_before_expansion() {
        let fixture = FormatFixture::new();
        let globals = fixture
            .mux()
            .globals();
        let formats = fixture.borrow();
        globals
            .global_window_options()
            .borrow_mut()
            .set_default(OptionDef::find(b"pane-scrollbars-style").unwrap(), None);
        globals
            .global_window_options()
            .borrow_mut()
            .set_string(b"pane-scrollbars-style", b"#{l:width=4,pad=2}", false);
        let source = formats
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

    fn pane_scrollbar_style(
        owner: OptionOwner,
        characters: &LoggedCharacterTable,
        formats: FormatBorrow<'_>,
        links: &StyleHyperlinkStore,
    ) -> Style {
        let source = formats
            .options(owner)
            .with_entry(PANE_SCROLLBARS_STYLE, |entry| scrollbar_style_source(entry, characters));
        expand_scrollbar_style(source, formats, links)
    }

    /// C style.c:528–534 expands and parses the default before expanding the value in another default tree.
    #[test]
    fn default_expansion_and_parse_precede_the_values_fresh_default_tree() {
        use std::{env, fs};
        const CHILD_ENV: &str = "SOMA_SCROLLBAR_EXPANSION_CHILD";
        if env::var_os(CHILD_ENV).is_some() {
            use soma_kernel::colour::colour::{AnsiColour, Colour};
            use soma_platform::log::logger::{log_add_level, log_close, log_open};

            let fixture = FormatFixture::new();
            let globals = fixture
                .mux()
                .globals();
            static DEFINITION: OptionDef = OptionDef {
                default_string: Some("#{l:fg=red},link=default-tree"),
                name: "pane-scrollbars-style",
                ..OptionDef::UNSPECIFIED
            };
            {
                let mut options = globals
                    .global_window_options()
                    .borrow_mut();
                options.set_default(&DEFINITION, None);
                options.set_string(b"pane-scrollbars-style", b"#{l:pad=3},link=value-tree", false);
            }
            log_add_level();
            log_open(b"scrollbar-order");
            let style = pane_scrollbar_style(
                OptionOwner::GlobalWindow,
                fixture
                    .borrow()
                    .characters(),
                fixture.borrow(),
                fixture
                    .borrow()
                    .style_links(),
            );
            log_close();
            assert_eq!(
                style
                    .cell
                    .foreground,
                Colour::Basic(AnsiColour::Red)
            );
            assert_eq!(style.pad, Some(3));
            assert_eq!(
                style
                    .link
                    .map(u32::from),
                Some(2)
            );
            return;
        }

        use soma_test_harness::child_run::{child_log, new_run_root, run_child};
        let root = new_run_root("scrollbar-expansion-order");
        let output = run_child(
            &root,
            CHILD_ENV,
            "scrollbar_style::tests::default_expansion_and_parse_precede_the_values_fresh_default_tree",
        );
        assert!(
            output
                .status
                .success(),
            "child failed: {output:?}"
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        let log = child_log(&root, "tmux-scrollbar-order-");
        let stages: Vec<_> = log
            .lines()
            .filter_map(|line| {
                line.split_once(' ')
                    .map(|(_, message)| message)
            })
            .filter(|message| message.starts_with("format_defaults: c=") || message.starts_with("style_parse:"))
            .collect();
        assert_eq!(
            stages,
            [
                "format_defaults: c=none",
                "style_parse: fg=red,link=default-tree",
                "style_parse: fg=red",
                "style_parse: link=default-tree",
                "format_defaults: c=none",
                "style_parse: pad=3,link=value-tree",
                "style_parse: pad=3",
                "style_parse: link=value-tree",
            ],
            "real default-context construction and parsing must interleave: {log}",
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn scrollbar_reapplies_default_but_keeps_failed_value_link_puts() {
        let fixture = FormatFixture::new();
        let mux = fixture.mux();
        let globals = mux.globals();
        let formats = fixture.borrow();
        globals
            .global_window_options()
            .borrow_mut()
            .set_default(OptionDef::find(b"pane-scrollbars-style").unwrap(), None);
        let owner = OptionOwner::GlobalWindow;
        let style_links = formats.style_links();
        let default = pane_scrollbar_style(owner, formats.characters(), formats, style_links);
        globals
            .global_window_options()
            .borrow_mut()
            .set_string(b"pane-scrollbars-style", b"link=kept,width=0,bogus", false);
        let style = pane_scrollbar_style(owner, formats.characters(), formats, style_links);
        assert_eq!(style.cell, default.cell);
        assert_eq!(style.width, default.width);
        assert_eq!(style.pad, default.pad);
        {
            use soma_kernel::style::{StyleLinkSnapshot, StyleLinks};
            let kept = style_links
                .put(b"kept")
                .unwrap();
            assert_eq!(u32::from(kept), 1);
            assert_eq!(
                style_links
                    .resolve(kept)
                    .unwrap()
                    .uri(),
                b"kept"
            );
        }

        globals
            .global_window_options()
            .borrow_mut()
            .set_string(b"pane-scrollbars-style", b"width=0,pad=3", false);
        let style = pane_scrollbar_style(owner, formats.characters(), formats, style_links);
        assert_eq!(style.width, Some(1));
        assert_eq!(style.pad, Some(3));
        assert_eq!(
            style
                .cell
                .character
                .as_bytes(),
            b" "
        );
    }
}
