use crate::config::options::OptionEntry;
use crate::kernel::style::Style;
use crate::platform::text_diagnostics::LoggedCharacterTable;
use crate::text::utf8::Utf8Char;
use bstr::BString;

const PANE_SCROLLBARS_DEFAULT_PADDING: u32 = 0;
const PANE_SCROLLBARS_DEFAULT_WIDTH: u32 = 1;
const PANE_SCROLLBARS_CHARACTER: u8 = b' ';
pub const PANE_SCROLLBARS_STYLE: &[u8] = b"pane-scrollbars-style";

/// Unexpanded scrollbar text, retained without holding the option store across format evaluation.
pub struct ScrollbarStyleSource {
    pub default_bytes: &'static [u8],
    pub value_bytes: BString,
}

/// Extracts the schema default and current value from one borrowed entry; a missing entry is fatal.
pub fn scrollbar_style_source(
    entry: Option<&OptionEntry>,
    characters: &LoggedCharacterTable,
) -> ScrollbarStyleSource {
    let Some(entry) = entry else {
        crate::fatalx!("missing pane-scrollbars-style");
    };
    let definition = entry
        .definition()
        .expect("pane-scrollbars-style has a schema entry");
    let default_bytes = definition
        .default_text()
        .as_bytes();
    ScrollbarStyleSource {
        default_bytes,
        value_bytes: entry.to_bytes(characters, None, false),
    }
}

/// Completes a parsed scrollbar style with its required geometry and space character.
pub fn finish_scrollbar_style(mut style: Style) -> Style {
    if style
        .width
        .is_none_or(|width| width < 1)
    {
        style.width = Some(PANE_SCROLLBARS_DEFAULT_WIDTH);
    }
    if style
        .pad
        .is_none()
    {
        style.pad = Some(PANE_SCROLLBARS_DEFAULT_PADDING);
    }
    style
        .cell
        .character = Utf8Char::from_byte(PANE_SCROLLBARS_CHARACTER);
    style
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::core::CoreState;
    use crate::config::options::{OptionDef, OptionOwner};
    use crate::emulator::style_links::StyleHyperlinkStore;
    use crate::format::scrollbar_style::expand_scrollbar_style;

    fn pane_scrollbar_style(
        owner: OptionOwner,
        characters: &LoggedCharacterTable,
        core: &CoreState,
        links: &StyleHyperlinkStore,
    ) -> Style {
        let source = core
            .options(owner)
            .with_entry(PANE_SCROLLBARS_STYLE, |entry| scrollbar_style_source(entry, characters));
        expand_scrollbar_style(source, core.format_borrow(), links)
    }

    /// C style.c:528–534 expands and parses the default before expanding the value in another default tree.
    #[test]
    fn default_expansion_and_parse_precede_the_values_fresh_default_tree() {
        const CHILD_ENV: &str = "SOMA_SCROLLBAR_EXPANSION_CHILD";
        if std::env::var_os(CHILD_ENV).is_some() {
            use crate::kernel::colour::{AnsiColour, Colour};
            use crate::platform::log::{log_add_level, log_close, log_open};

            let core = crate::app::core::test_support::test_core();
            let globals = core
                .mux_borrow()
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
                core.format_borrow()
                    .characters(),
                &core,
                core.format_borrow()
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

        use crate::app::test_support::{child_log, new_run_root, run_child};
        let root = new_run_root("scrollbar-expansion-order");
        let output = run_child(
            &root,
            CHILD_ENV,
            "config::scrollbar_style::tests::default_expansion_and_parse_precede_the_values_fresh_default_tree",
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
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn scrollbar_reapplies_default_but_keeps_failed_value_link_puts() {
        let core = crate::app::core::test_support::test_core();
        let mux = core.mux_borrow();
        let globals = mux.globals();
        let formats = core.format_borrow();
        globals
            .global_window_options()
            .borrow_mut()
            .set_default(OptionDef::find(b"pane-scrollbars-style").unwrap(), None);
        let owner = OptionOwner::GlobalWindow;
        let style_links = formats.style_links();
        let default = pane_scrollbar_style(owner, formats.characters(), &core, style_links);
        globals
            .global_window_options()
            .borrow_mut()
            .set_string(b"pane-scrollbars-style", b"link=kept,width=0,bogus", false);
        let style = pane_scrollbar_style(owner, formats.characters(), &core, style_links);
        assert_eq!(style.cell, default.cell);
        assert_eq!(style.width, default.width);
        assert_eq!(style.pad, default.pad);
        {
            use crate::kernel::style::{StyleLinkSnapshot, StyleLinks};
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
        let style = pane_scrollbar_style(owner, formats.characters(), &core, style_links);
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
