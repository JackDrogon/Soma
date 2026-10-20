use crate::emulator::hyperlinks::{Hyperlink, HyperlinkStore, Hyperlinks};
use crate::kernel::link::LinkId;
use crate::kernel::style::StyleLinks;
use crate::platform::log::LogBytes;
use std::cell::RefCell;
use std::rc::Rc;

/// Owns the role-local `link=` registry, created on first use in the shared store.
/// Mirrors tmux's `style_hyperlinks`; styles carry IDs, not registry ownership,
/// and retained link snapshots can outlive a store mutation or this handle.
pub struct StyleHyperlinkStore {
    hyperlinks: RefCell<Option<Hyperlinks>>,
    store: Rc<RefCell<HyperlinkStore>>,
}

impl StyleHyperlinkStore {
    /// Creates the style registry within a role's shared hyperlink store.
    pub fn with_store(store: Rc<RefCell<HyperlinkStore>>) -> Self {
        Self {
            hyperlinks: RefCell::new(None),
            store,
        }
    }
}

impl StyleLinks for StyleHyperlinkStore {
    type Snapshot = Rc<Hyperlink>;

    /// Stores or reuses the URI as both target and internal ID, creating the registry
    /// lazily. Returns `None` for an oversized escaped URI; a put may evict the
    /// role's oldest link and is not undone when subsequent style parsing fails.
    fn put(&self, uri: &[u8]) -> Option<LinkId> {
        let mut hyperlinks = self
            .hyperlinks
            .borrow_mut();
        hyperlinks
            .get_or_insert_with(|| Hyperlinks::new(Rc::clone(&self.store)))
            .put(uri, Some(uri))
    }

    /// Shares the link snapshot, or returns `None` before registry creation or
    /// after the ID is evicted. The `Rc` outlives store changes without a borrow.
    fn resolve(&self, link: LinkId) -> Option<Self::Snapshot> {
        self.hyperlinks
            .borrow()
            .as_ref()?
            .get(link)
    }

    fn trace_parse(&self, text: &[u8]) {
        crate::log_debug!("style_parse: {}", LogBytes::new(text));
    }
}

#[cfg(test)]
mod tests {
    use super::StyleHyperlinkStore;
    use crate::emulator::hyperlinks::{HyperlinkStore, Hyperlinks};
    use crate::kernel::cell::{Cell, GRID_DEFAULT_CELL};
    use crate::kernel::colour::Colour;
    use crate::kernel::style::Style;
    use crate::kernel::style::StyleLinks;
    use std::cell::RefCell;
    use std::rc::Rc;

    fn style_links() -> StyleHyperlinkStore {
        StyleHyperlinkStore::with_store(Rc::new(RefCell::new(HyperlinkStore::new(Rc::default()))))
    }

    fn plain_cell() -> Cell {
        Cell {
            foreground: Colour::Default,
            background: Colour::Default,
            underline_colour: Colour::Default,
            ..Cell::ZEROED
        }
    }

    /// Given isolated stores, when raw URI styles are parsed, then each store renders its own escaped target.
    #[test]
    fn isolated_stores_keep_raw_link_bytes() {
        // Given
        let first = style_links();
        let second = style_links();
        let mut first_style = Style::default();
        let mut second_style = Style::default();

        // When
        first_style
            .parse(&first, GRID_DEFAULT_CELL, b"link=first-\xff")
            .unwrap();
        second_style
            .parse(&second, GRID_DEFAULT_CELL, b"link=second-\xfe")
            .unwrap();

        // Then
        assert_eq!(first_style.to_bytes(&first), b"us=black,link=first-\\377");
        assert_eq!(second_style.to_bytes(&second), b"us=black,link=second-\\376");
    }

    #[test]
    fn hyperlink_directives_use_the_role_store() {
        let core = crate::app::core::test_support::test_core();
        let mut style = Style::from(plain_cell());
        let style_links = core
            .format_borrow()
            .style_links();
        style
            .parse(style_links, plain_cell(), b"link=https://example.invalid/")
            .expect("valid hyperlink style");

        assert!(
            style
                .link
                .is_some()
        );
        let text = style.to_bytes(style_links);
        assert_eq!(text, b"link=https://example.invalid/");
    }

    #[test]
    fn hyperlink_directives_keep_one_registry_and_put_order() {
        let core = crate::app::core::test_support::test_core();
        let mut first = Style::from(plain_cell());
        let mut second = Style::from(plain_cell());
        let mut repeated = Style::from(plain_cell());

        let style_links = core
            .format_borrow()
            .style_links();
        first
            .parse(style_links, plain_cell(), b"link=https://one.invalid/")
            .unwrap();
        second
            .parse(style_links, plain_cell(), b"link=https://two.invalid/")
            .unwrap();
        repeated
            .parse(style_links, plain_cell(), b"link=https://one.invalid/")
            .unwrap();

        assert_eq!(
            first
                .link
                .map(u32::from),
            Some(1)
        );
        assert_eq!(
            second
                .link
                .map(u32::from),
            Some(2)
        );
        assert_eq!(repeated.link, first.link);
    }

    #[test]
    fn style_and_screen_links_share_eviction_and_keep_snapshots() {
        let store = Rc::new(RefCell::new(HyperlinkStore::new(Rc::default())));
        let styles = StyleHyperlinkStore::with_store(Rc::clone(&store));
        let screen = Hyperlinks::new(store);
        let mut style = Style::from(plain_cell());
        style
            .parse(&styles, plain_cell(), b"link=old-style")
            .unwrap();
        let style_target = style
            .hyperlink(&styles)
            .unwrap();
        let screen_id = screen
            .put(b"old-screen", None)
            .unwrap();
        let screen_target = screen
            .get(screen_id)
            .unwrap();

        // The screen's put that reaches the role-wide limit evicts the older style link.
        for _ in 2..4999 {
            screen
                .put(b"screen", None)
                .unwrap();
        }
        assert!(
            style
                .hyperlink(&styles)
                .is_some()
        );
        screen
            .put(b"newest-screen", None)
            .unwrap();
        assert!(
            style
                .hyperlink(&styles)
                .is_none()
        );
        assert_eq!(style.to_bytes(&styles), b"default");
        assert_eq!(style_target.uri(), b"old-style");

        // A failed style parse keeps its put and eviction of the oldest screen link.
        let saved = style;
        assert!(
            style
                .parse(&styles, plain_cell(), b"link=new-style,bogus")
                .is_err()
        );
        assert_eq!(style.link, saved.link);
        assert!(
            screen
                .get(screen_id)
                .is_none()
        );
        let new_id = styles
            .put(b"new-style")
            .unwrap();
        assert_eq!(u32::from(new_id), 2);
        assert_eq!(
            styles
                .resolve(new_id)
                .unwrap()
                .uri(),
            b"new-style"
        );
        drop(screen);
        drop(styles);
        assert_eq!(style_target.uri(), b"old-style");
        assert_eq!(screen_target.uri(), b"old-screen");
    }
}
