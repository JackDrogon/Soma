use soma_kernel::cell::{Cell, GRID_DEFAULT_CELL};
use soma_kernel::style::{Style, StyleOptionRead, style_add};
use soma_mux::options::option_view::OptionView;

use crate::format_tree::FormatTree;

/// Expands style options without holding an option borrow across format callbacks.
/// A supplied tree keeps its caller's job policy; an owned fallback tree never runs jobs.
pub(crate) struct OptionStyleReader<'options, 'tree, 'core> {
    options: OptionView<'options>,
    formats: Option<&'tree mut FormatTree<'core>>,
    own_formats: Option<Box<FormatTree<'options>>>,
}

impl<'options, 'tree, 'core> OptionStyleReader<'options, 'tree, 'core> {
    /// Calls the fallback factory immediately only without a supplied tree, even for cached or invalid options.
    pub(crate) fn new(
        options: OptionView<'options>,
        formats: Option<&'tree mut FormatTree<'core>>,
        fallback: impl FnOnce() -> Box<FormatTree<'options>>,
    ) -> Self {
        let own_formats = if formats.is_none() { Some(fallback()) } else { None };
        Self {
            options,
            formats,
            own_formats,
        }
    }

    /// Takes an already prepared tree; its owner drops this reader at the original expansion boundary.
    pub(crate) fn with_owned(options: OptionView<'options>, formats: Box<FormatTree<'options>>) -> Self {
        Self {
            options,
            formats: None,
            own_formats: Some(formats),
        }
    }

    /// Keeps supplied and owned tree lifetimes independent at the shared style-read boundary.
    fn read_from_tree(options: OptionView<'_>, name: &[u8], tree: &mut FormatTree<'_>) -> Option<Style> {
        let links = tree.style_links();
        options.style(name, links, |text| tree.expand(&text))
    }
}

impl StyleOptionRead for OptionStyleReader<'_, '_, '_> {
    fn read_style(&mut self, name: &[u8]) -> Option<Style> {
        match self
            .formats
            .as_deref_mut()
        {
            Some(tree) => Self::read_from_tree(self.options, name, tree),
            None => {
                let tree = self
                    .own_formats
                    .as_deref_mut()
                    .expect("style reader has a supplied or owned tree");
                Self::read_from_tree(self.options, name, tree)
            }
        }
    }
}

/// Resets the cell, then reads and merges the named style, releasing any owned tree before return.
pub fn apply_style<'options, 'tree, 'core>(
    cell: &mut Cell,
    options: OptionView<'options>,
    name: &[u8],
    formats: Option<&'tree mut FormatTree<'core>>,
    fallback: impl FnOnce() -> Box<FormatTree<'options>>,
) {
    *cell = GRID_DEFAULT_CELL;
    let mut reader = OptionStyleReader::new(options, formats, fallback);
    style_add(cell, &mut reader, name);
}

#[cfg(test)]
mod tests {
    use soma_config::options::option_def::OptionDef;
    use soma_config::options::option_owner::OptionOwner;
    use soma_kernel::attributes::CellAttributes;
    use soma_kernel::colour::colour::{AnsiColour, Colour};

    use super::*;
    use crate::format_tree::FormatFlags;
    use crate::jobs::cache_identity::FormatTag;
    use crate::test_fixtures::FormatFixture;

    mod option_application {
        use super::*;

        /// Given a style option, when added, then default colours preserve the source and attributes merge.
        #[test]
        fn adding_preserves_default_colours_and_merges_attributes() {
            // Given
            let fixture = FormatFixture::new();
            let globals = fixture
                .mux()
                .globals();
            globals
                .global_window_options()
                .borrow_mut()
                .set_default(OptionDef::find(b"window-style").unwrap(), None);
            globals
                .global_window_options()
                .borrow_mut()
                .set_string(b"window-style", b"fg=red,bg=default,bright", false);
            let mut cell = Cell {
                background: Colour::Basic(AnsiColour::Blue),
                attributes: CellAttributes::ITALICS,
                ..GRID_DEFAULT_CELL
            };
            // When
            style_add(
                &mut cell,
                &mut OptionStyleReader::new(
                    fixture
                        .borrow()
                        .options(OptionOwner::GlobalWindow),
                    None,
                    || {
                        FormatTree::new_no_jobs(
                            fixture.borrow(),
                            None,
                            None,
                            FormatTag::None,
                            FormatFlags::NO_JOBS,
                        )
                    },
                ),
                b"window-style",
            );
            // Then
            assert_eq!(cell.foreground, Colour::Basic(AnsiColour::Red));
            assert_eq!(cell.background, Colour::Basic(AnsiColour::Blue));
            assert_eq!(cell.attributes, CellAttributes::ITALICS | CellAttributes::BRIGHT);
        }

        /// Given an invalid style, when applied, then it falls back to the default style over a fresh cell.
        #[test]
        fn invalid_style_uses_default_cell_and_style() {
            // Given
            let fixture = FormatFixture::new();
            let globals = fixture
                .mux()
                .globals();
            globals
                .global_window_options()
                .borrow_mut()
                .set_default(OptionDef::find(b"window-style").unwrap(), None);
            globals
                .global_window_options()
                .borrow_mut()
                .set_string(b"window-style", b"not-a-style", false);
            let mut cell = Cell::ZEROED;
            // When
            apply_style(
                &mut cell,
                fixture
                    .borrow()
                    .options(OptionOwner::GlobalWindow),
                b"window-style",
                None,
                || FormatTree::new_no_jobs(fixture.borrow(), None, None, FormatTag::None, FormatFlags::NO_JOBS),
            );
            // Then
            assert_eq!(
                cell.character
                    .as_bytes(),
                b" "
            );
            assert_eq!(cell.foreground, Colour::Default);
            assert_eq!(cell.background, Colour::Default);
            assert!(
                cell.attributes
                    .is_empty(),
                "attributes {:?}",
                cell.attributes
            );
        }
    }

    #[test]
    fn reader_keeps_the_supplied_tree_and_constructs_only_the_fallback() {
        use crate::format_tree::FormatContext;
        let fixture = FormatFixture::new();
        let options = fixture
            .borrow()
            .options(OptionOwner::GlobalWindow);
        let globals = fixture
            .mux()
            .globals();
        globals
            .global_window_options()
            .borrow_mut()
            .set_string(b"@style", b"fg=#{style_colour}", false);
        let mut tree = FormatTree::new(fixture.borrow(), None, None, FormatTag::None, FormatFlags::empty());
        tree.add_owned(b"style_colour", b"red".into());
        {
            let mut reader = OptionStyleReader::new(options, Some(&mut tree), || {
                FormatTree::new_no_jobs(fixture.borrow(), None, None, FormatTag::None, FormatFlags::NO_JOBS)
            });
            assert!(
                reader
                    .own_formats
                    .is_none()
            );
            let style = reader
                .read_style(b"@style")
                .unwrap();
            assert_eq!(
                style
                    .cell
                    .foreground,
                Colour::Basic(AnsiColour::Red)
            );
        }
        assert!(
            !tree
                .flags()
                .contains(FormatFlags::NO_JOBS)
        );
        assert_eq!(tree.expand(b"#{style_colour}"), b"red");

        let mut reader = OptionStyleReader::new(options, None, || {
            FormatTree::new_no_jobs(fixture.borrow(), None, None, FormatTag::None, FormatFlags::NO_JOBS)
        });
        let fallback = reader
            .own_formats
            .as_ref()
            .unwrap();
        assert!(
            fallback
                .flags()
                .contains(FormatFlags::NO_JOBS)
        );
        assert!(matches!(fallback.context(), FormatContext::NoJobs));
        assert!(
            reader
                .read_style(b"missing-style")
                .is_none()
        );
    }

    #[test]
    fn fallback_factory_is_eager_once_and_skipped_for_a_supplied_tree() {
        use std::cell;
        let fixture = FormatFixture::new();
        let options = fixture
            .borrow()
            .options(OptionOwner::GlobalWindow);
        let constructions = cell::Cell::new(0);
        let mut tree = FormatTree::new(fixture.borrow(), None, None, FormatTag::None, FormatFlags::empty());
        {
            let _reader = OptionStyleReader::new(options, Some(&mut tree), || {
                constructions.set(constructions.get() + 1);
                FormatTree::new_no_jobs(fixture.borrow(), None, None, FormatTag::None, FormatFlags::NO_JOBS)
            });
            assert_eq!(constructions.get(), 0);
        }
        assert_eq!(constructions.get(), 0);

        {
            let mut reader = OptionStyleReader::new(options, None, || {
                constructions.set(constructions.get() + 1);
                FormatTree::new_no_jobs(fixture.borrow(), None, None, FormatTag::None, FormatFlags::NO_JOBS)
            });
            assert_eq!(constructions.get(), 1);
            assert!(
                reader
                    .read_style(b"missing-style")
                    .is_none()
            );
            assert!(
                reader
                    .read_style(b"missing-style")
                    .is_none()
            );
            assert_eq!(constructions.get(), 1);
        }
        assert_eq!(constructions.get(), 1);
    }

    #[test]
    fn supplied_and_owned_readers_expand_with_their_trees_style_links() {
        use std::ptr;
        let options_fixture = FormatFixture::new();
        let tree_fixture = FormatFixture::new();
        let globals = options_fixture
            .mux()
            .globals();
        globals
            .global_window_options()
            .borrow_mut()
            .set_string(b"@style", b"link=#{uri}", false);
        let options = options_fixture
            .borrow()
            .options(OptionOwner::GlobalWindow);
        let mut tree =
            FormatTree::new_no_jobs(tree_fixture.borrow(), None, None, FormatTag::None, FormatFlags::NO_JOBS);
        tree.add_owned(b"uri", b"supplied-tree".into());
        let links = tree.style_links();
        assert!(ptr::eq(
            links,
            tree_fixture
                .borrow()
                .style_links()
        ));
        let mut reader = OptionStyleReader::new(options, Some(&mut tree), || panic!("tree was supplied"));
        let supplied = reader
            .read_style(b"@style")
            .unwrap();
        drop(reader);
        assert_eq!(supplied.to_bytes(links), b"link=supplied-tree");
        assert_eq!(
            supplied.to_bytes(
                options_fixture
                    .borrow()
                    .style_links()
            ),
            b"default"
        );

        let mut tree =
            FormatTree::new_no_jobs(tree_fixture.borrow(), None, None, FormatTag::None, FormatFlags::NO_JOBS);
        tree.add_owned(b"uri", b"owned-tree".into());
        let mut reader = OptionStyleReader::with_owned(options, tree);
        let owned = reader
            .read_style(b"@style")
            .unwrap();
        assert_eq!(owned.to_bytes(links), b"link=owned-tree");
        assert_eq!(
            owned
                .link
                .map(u32::from),
            Some(2)
        );
    }
}
