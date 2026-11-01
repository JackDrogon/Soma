use std::fmt;
use std::rc::Rc;

use bstr::BString;
use soma_config::options::option_entry::OptionEntry;
use soma_config::options::option_name::OptionName;
use soma_config::options::option_owner::OptionOwner;
use soma_config::options::schema::OptionFlags;
use soma_kernel::cell::GRID_DEFAULT_CELL;
use soma_kernel::format_marker;
use soma_kernel::style::{Style, StyleLinks};
use soma_language::cmd_list::CmdList;
use soma_platform::log::log_bytes::LogBytes;
use soma_text::c_string::c_string_bytes;

use super::option_views::OptionViews;

/// A short-lived read facade over one option owner and its current inheritance chain.
#[derive(Clone, Copy)]
pub struct OptionView<'a> {
    views: OptionViews<'a>,
    owner: OptionOwner,
}

impl fmt::Debug for OptionView<'_> {
    /// Formats owner identity without borrowing stores or exposing their implementation.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OptionView")
            .field("owner", &self.owner)
            .finish_non_exhaustive()
    }
}

impl<'a> OptionView<'a> {
    /// Begins an inherited option read at `owner` through the borrowed stores.
    pub(super) fn new(views: OptionViews<'a>, owner: OptionOwner) -> Self {
        Self {
            views,
            owner,
        }
    }

    /// Invokes the reader once for a NUL-bounded local name, with `None` when no local entry exists.
    /// Does not search parents; the reader must not re-enter options, the registry, formatting or hooks.
    pub(crate) fn with_local_entry<R>(self, name: &[u8], read: impl FnOnce(Option<&OptionEntry>) -> R) -> R {
        let name = c_string_bytes(name);
        let mut read = Some(read);
        let mut found = None;
        self.views
            .read_option_entry(self.owner, name, &mut |entry| {
                found = Some(read
                    .take()
                    .expect("local option entry reader runs once")(Some(entry)));
            });
        found.unwrap_or_else(|| {
            read.take()
                .expect("local option entry reader runs once")(None)
        })
    }

    /// Reads the nearest entry while holding one store borrow.
    ///
    /// `read` must not re-enter options, the model registry, formatting, or hooks.
    pub fn with_entry<R>(self, name: &[u8], read: impl FnOnce(Option<&OptionEntry>) -> R) -> R {
        let name = c_string_bytes(name);
        let mut owner = self.owner;
        let mut read = Some(read);
        loop {
            let mut found = None;
            self.views
                .read_option_entry(owner, name, &mut |entry| {
                    found = Some(read
                        .take()
                        .expect("option entry reader runs once")(Some(entry)));
                });
            if let Some(value) = found {
                return value;
            }
            let Some(parent) = self
                .views
                .option_parent(owner)
            else {
                return read
                    .take()
                    .expect("option entry reader runs once")(None);
            };
            owner = parent;
        }
    }

    /// Mutates the nearest entry while holding one store borrow.
    ///
    /// `write` must not re-enter options, the model registry, formatting, or hooks.
    pub fn with_entry_mut<R>(self, name: &[u8], write: impl FnOnce(Option<&mut OptionEntry>) -> R) -> R {
        let name = c_string_bytes(name);
        let mut owner = self.owner;
        let mut write = Some(write);
        loop {
            let mut found = None;
            self.views
                .write_option_entry(owner, name, &mut |entry| {
                    found = Some(write
                        .take()
                        .expect("option entry writer runs once")(Some(entry)));
                });
            if let Some(value) = found {
                return value;
            }
            let Some(parent) = self
                .views
                .option_parent(owner)
            else {
                return write
                    .take()
                    .expect("option entry writer runs once")(None);
            };
            owner = parent;
        }
    }

    /// Requires an inherited value, ending the process with tmux's missing-option diagnostic if absent.
    /// The reader executes under the same non-reentrant borrow as `with_entry`.
    fn option_value<R>(self, name: &[u8], read: impl FnOnce(&OptionEntry) -> R) -> R {
        self.with_entry(name, |entry| {
            let Some(entry) = entry else {
                soma_platform::fatalx!("missing option {}", LogBytes::new(c_string_bytes(name)));
            };
            read(entry)
        })
    }

    /// Returns a number after resolving the owner's current inheritance chain.
    /// Missing entries or nonnumeric schema kinds are fatal internal contract violations.
    pub fn number(self, name: &[u8]) -> i64 {
        self.option_value(name, |entry| entry.required_number(name))
    }

    /// Clones a string after resolving the owner's current inheritance chain.
    /// Missing entries or nonstring schema kinds are fatal internal contract violations.
    pub fn string(self, name: &[u8]) -> BString {
        self.option_value(name, |entry| BString::from(entry.required_string(name)))
    }

    /// Reads a string in place after resolving the inheritance chain; `read` must not
    /// re-enter the option stores.
    pub fn with_string<R>(self, name: &[u8], read: impl FnOnce(&[u8]) -> R) -> R {
        self.option_value(name, |entry| read(entry.required_string(name)))
    }

    /// Clones a command list after resolving the owner's current inheritance chain.
    /// Missing entries or wrong kinds are fatal; an uninitialized command value returns `None`.
    pub fn command(self, name: &[u8]) -> Option<Rc<CmdList>> {
        self.option_value(name, |entry| entry.required_command(name))
    }

    /// Parses the nearest inherited style without holding an option borrow across expansion.
    /// Port of `options_string_to_style()`; returns `None` for missing, nonstring or invalid style values.
    /// Only uncached format-bearing text invokes `expand`, after the store borrow ends, and is never cached.
    /// Literal parsed styles are cached; parsing can register hyperlinks through `links`.
    pub fn style(
        self,
        name: &[u8],
        links: &impl StyleLinks,
        expand: impl FnOnce(BString) -> BString,
    ) -> Option<Style> {
        // Cached styles need no owned text; uncached text must outlive the store borrow.
        /// A cached style or owned source text that can cross the option-borrow boundary safely.
        enum StyleSource {
            Cached(Style),
            Text {
                value: BString,
                colour_only: bool,
            },
        }

        let name = c_string_bytes(name);
        let source = self.with_entry(name, |option| {
            let option = option?;
            if !option.is_string() {
                return None;
            }
            if let Some(style) = option.cached_style() {
                return Some(StyleSource::Cached(style));
            }
            let colour_only = option
                .definition()
                .is_some_and(|definition| {
                    definition
                        .flags
                        .contains(OptionFlags::COLOUR)
                });
            Some(StyleSource::Text {
                value: BString::from(option.required_string(name)),
                colour_only,
            })
        })?;
        let (value, colour_only) = match source {
            StyleSource::Cached(style) => return Some(style),
            StyleSource::Text {
                value,
                colour_only,
            } => (value, colour_only),
        };

        soma_platform::log_debug!(
            "options_string_to_style: {} is '{}'",
            LogBytes::new(name),
            LogBytes::new(&value)
        );
        let cacheable = !format_marker::has_format(&value);
        let expanded = if cacheable { value } else { expand(value) };
        let mut style = Style::from(GRID_DEFAULT_CELL);
        if style
            .parse_option(links, &expanded, colour_only)
            .is_err()
        {
            return None;
        }
        if cacheable {
            self.with_entry_mut(name, |option| {
                let option = option.expect("the parsed option remains present");
                option.cache_style(style);
            });
        }
        Some(style)
    }

    /// Finds parsed option text and lends the matching entry only during `read`.
    /// Invalid names or missing entries call `read(None)`; `only` suppresses parent lookup.
    /// The reader must obey the non-reentrant store-borrow contract of `with_entry`.
    pub fn find_text<R>(
        self,
        text: &[u8],
        only: bool,
        read: impl FnOnce(Option<(&OptionEntry, Option<BString>)>) -> R,
    ) -> R {
        let Some(name) = OptionName::parse(text) else {
            return read(None);
        };
        self.find_option_name(name, only, read)
    }

    /// Resolves a parsed name locally or through parents and supplies its optional owned array key.
    /// Calls the reader once, including on a missing entry, without validating that an array item exists.
    fn find_option_name<R>(
        self,
        name: OptionName,
        only: bool,
        read: impl FnOnce(Option<(&OptionEntry, Option<BString>)>) -> R,
    ) -> R {
        let (name, key) = name.into_parts();
        if only {
            self.with_local_entry(&name, |entry| read(entry.map(|entry| (entry, key))))
        } else {
            self.with_entry(&name, |entry| read(entry.map(|entry| (entry, key))))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use soma_config::options::option_def::OptionDef;
    use soma_config::options::schema::OptionKind;
    use soma_kernel::geometry::Size;
    use soma_kernel::model_key::{PaneKey, WindowKey};
    use soma_kernel::mux_id;
    use soma_kernel::pane_id::PaneId;

    use super::*;
    use crate::mux_borrow::MuxBorrow;
    use crate::test_fixtures;
    use crate::test_fixtures::MuxFixture;
    use crate::window::pane::Pane;
    use crate::window::window_registry_mut::WindowRegistryMut;

    #[test]
    fn live_views_keep_nul_bounded_local_and_inherited_readers_once() {
        let fixture = MuxFixture::bare();
        let globals = fixture
            .mux()
            .globals();
        globals
            .global_window_options()
            .borrow_mut()
            .set_string(b"@inherited", b"parent-\xff", false);
        let mut window = test_fixtures::window_empty();
        window
            .options_mut()
            .set_string(b"@local", b"local-\xfe", false);
        let window = fixture
            .mux()
            .with_registry_mut(|registry| registry.insert_window(window));
        let owner = OptionOwner::Window(window);
        let options = fixture.options(owner);

        for (name, only, expected) in [
            (b"@local\0ignored".as_slice(), true, Some(b"local-\xfe".as_slice())),
            (b"@inherited\0ignored", true, None),
            (b"@inherited\0ignored", false, Some(b"parent-\xff")),
            (b"@missing\0ignored", false, None),
        ] {
            let mut calls = 0;
            let value = options.find_text(name, only, |entry| {
                calls += 1;
                entry.map(|(entry, _)| BString::from(entry.required_string(name)))
            });
            assert_eq!(value, expected.map(BString::from));
            assert_eq!(calls, 1, "each found or missing entry invokes its reader once");
        }
        assert_eq!(options.string(b"@inherited\0ignored"), b"parent-\xff");
    }

    #[test]
    fn styles_without_uncached_formats_do_not_invoke_expansion() {
        use soma_config::options::option_def::OptionDef;
        use soma_kernel::colour::colour::{AnsiColour, Colour};

        let fixture = MuxFixture::bare();
        {
            let globals = fixture
                .mux()
                .globals();
            let mut store = globals
                .global_window_options()
                .borrow_mut();
            store.set_string(b"@literal", b"fg=red", false);
            store.set_string(b"@invalid", b"not-a-style", false);
            store.set_default(OptionDef::find(b"pane-border-status").unwrap(), None);
        }
        let options = fixture.options(OptionOwner::GlobalWindow);
        let links = fixture
            .emulator()
            .style_links();
        for _ in 0..2 {
            let style = options
                .style(b"@literal", links, |_| panic!("literal styles must not expand"))
                .unwrap();
            assert_eq!(
                style
                    .cell
                    .foreground,
                Colour::Basic(AnsiColour::Red)
            );
            options.with_entry(b"@literal", |entry| {
                assert!(
                    entry
                        .unwrap()
                        .cached_style()
                        .is_some()
                )
            });
        }
        for name in [b"@missing".as_slice(), b"pane-border-status", b"@invalid"] {
            assert!(
                options
                    .style(name, links, |_| panic!("non-format styles must not expand"))
                    .is_none()
            );
        }
        options.with_entry(b"@invalid", |entry| {
            assert!(
                entry
                    .unwrap()
                    .cached_style()
                    .is_none()
            )
        });
    }

    #[test]
    fn format_styles_expand_once_per_read_outside_the_option_borrow_and_never_cache() {
        use soma_kernel::colour::colour::{AnsiColour, Colour};

        let fixture = MuxFixture::bare();
        let globals = fixture
            .mux()
            .globals();
        globals
            .global_window_options()
            .borrow_mut()
            .set_string(b"@style", b"fg=#{colour}", false);
        let options = fixture.options(OptionOwner::GlobalWindow);
        let mut expansions = 0;
        for (text, colour) in [(b"fg=red".as_slice(), AnsiColour::Red), (b"fg=blue", AnsiColour::Blue)] {
            let style = options
                .style(
                    b"@style",
                    fixture
                        .emulator()
                        .style_links(),
                    |source| {
                        expansions += 1;
                        assert_eq!(source, b"fg=#{colour}");
                        globals
                            .global_window_options()
                            .borrow_mut()
                            .set_string(b"@visited", b"yes", false);
                        BString::from(text)
                    },
                )
                .unwrap();
            assert_eq!(
                style
                    .cell
                    .foreground,
                Colour::Basic(colour)
            );
            options.with_entry(b"@style", |entry| {
                assert!(
                    entry
                        .unwrap()
                        .cached_style()
                        .is_none()
                )
            });
        }
        assert_eq!(expansions, 2);
        assert_eq!(options.string(b"@visited"), b"yes");
    }

    #[test]
    fn identity_expansion_keeps_format_text_and_failed_parsing_keeps_link_put_order() {
        let fixture = MuxFixture::bare();
        let globals = fixture
            .mux()
            .globals();
        globals
            .global_window_options()
            .borrow_mut()
            .set_string(b"@style", b"link=#{literal}", false);
        let options = fixture.options(OptionOwner::GlobalWindow);
        let links = fixture
            .emulator()
            .style_links();
        let style = options
            .style(b"@style", links, |text| text)
            .unwrap();
        assert_eq!(style.to_bytes(links), b"link=#{literal}");
        assert_eq!(
            style
                .link
                .map(u32::from),
            Some(1)
        );
        options.with_entry(b"@style", |entry| {
            assert!(
                entry
                    .unwrap()
                    .cached_style()
                    .is_none()
            )
        });

        assert!(
            options
                .style(b"@style", links, |_| {
                    assert_eq!(
                        links
                            .put(b"during-expansion")
                            .map(u32::from),
                        Some(2)
                    );
                    BString::from(b"link=failed-parse,bogus")
                })
                .is_none()
        );
        assert_eq!(
            links
                .put(b"failed-parse")
                .map(u32::from),
            Some(3)
        );
        assert_eq!(
            links
                .put(b"after-parse")
                .map(u32::from),
            Some(4)
        );
        options.with_entry(b"@style", |entry| {
            assert!(
                entry
                    .unwrap()
                    .cached_style()
                    .is_none()
            )
        });
    }

    /// C options.c:1161,1177 caches a failed literal; Rust instead retries without undoing the link put.
    #[test]
    fn failed_literal_styles_remain_uncached_and_keep_their_registered_link() {
        let fixture = MuxFixture::bare();
        let globals = fixture
            .mux()
            .globals();
        globals
            .global_window_options()
            .borrow_mut()
            .set_string(b"@failed-style", b"link=failed-literal,bogus", false);
        let options = fixture.options(OptionOwner::GlobalWindow);
        let links = fixture
            .emulator()
            .style_links();

        for _ in 0..2 {
            assert!(
                options
                    .style(b"@failed-style", links, |_| panic!("literal styles do not expand"))
                    .is_none()
            );
            options.with_entry(b"@failed-style", |entry| {
                assert!(
                    entry
                        .unwrap()
                        .cached_style()
                        .is_none()
                );
            });
            assert_eq!(
                links
                    .put(b"failed-literal")
                    .map(u32::from),
                Some(1)
            );
        }
        assert_eq!(
            links
                .put(b"after-failure")
                .map(u32::from),
            Some(2)
        );
    }

    #[test]
    fn command_inheritance_shares_the_nearest_list_and_restores_parent_after_unset() {
        use soma_config::options::option_def::OptionDef;
        use soma_config::options::schema::OptionKind;
        use soma_language::cmd_list::CmdList;
        use soma_language::list_group_issuer;

        let fixture = MuxFixture::bare();
        let mux = fixture.mux();
        let definition = Box::leak(Box::new(OptionDef {
            name: "test-command",
            kind: OptionKind::Command,
            default_string: Some(""),
            ..OptionDef::UNSPECIFIED
        }));
        let parent = Rc::new(CmdList::new(&list_group_issuer::ListGroupIssuer::new(), mux.widths()));
        {
            let globals = mux.globals();
            let mut options = globals
                .global_window_options()
                .borrow_mut();
            options
                .set_default(definition, None)
                .array_clear();
            options.set_command(b"test-command", parent.clone());
        }
        let parent: Rc<CmdList> = parent;
        let mut window = test_fixtures::window_empty();
        let local = Rc::new(CmdList::new(&list_group_issuer::ListGroupIssuer::new(), mux.widths()));
        window
            .options_mut()
            .set_default(definition, None)
            .array_clear();
        window
            .options_mut()
            .set_command(b"test-command", local.clone());
        let local: Rc<CmdList> = local;
        let window = mux.with_registry_mut(|registry| registry.insert_window(window));
        let mut pane = Pane::empty();
        pane.move_to_window(window);
        let pane = mux.with_registry_mut(|registry| registry.insert_pane(pane));
        let view = fixture.options(OptionOwner::Pane(pane));
        let inherited: Rc<CmdList> = view
            .command(b"test-command")
            .unwrap();
        assert!(Rc::ptr_eq(&inherited, &local), "nearest inherited list was copied");
        drop(inherited);
        mux.with_registry_mut(|registry| {
            registry
                .window_mut(window)
                .unwrap()
                .options_mut()
                .remove(b"test-command")
        });
        let inherited: Rc<CmdList> = view
            .command(b"test-command")
            .unwrap();
        assert!(Rc::ptr_eq(&inherited, &parent), "unset did not restore the parent allocation");
        assert_eq!(Rc::strong_count(&local), 1, "the removed override was retained");
        assert_eq!(Rc::strong_count(&parent), 3, "a read takes exactly one share");
    }

    mod pane_inheritance {
        use super::*;

        /// Given a pane-local byte option, when mutated and then removed, then reads use the current parent.
        #[test]
        fn local_mutation_and_unset_keep_raw_bytes_and_parent_fallback() {
            // Given
            let fixture = MuxFixture::bare();
            let mux = fixture.mux();
            let mut window = test_fixtures::window(mux, Size::default());
            window
                .options_mut()
                .set_string(b"@value", b"parent-\xff", false);
            let window =
                mux.with_registry_mut(|registry| WindowRegistryMut::new(registry).create_window(window));
            let mut pane = Pane::empty();
            pane.move_to_window(window);
            pane.options_mut()
                .set_string(b"@value", b"local-\xfe", false);
            let pane = mux.with_registry_mut(|registry| {
                let key = registry.insert_pane(pane);
                registry
                    .pane_mut(key)
                    .unwrap()
                    .bind(PaneId::new(9), key);
                key
            });
            let options = fixture.options(OptionOwner::Pane(pane));

            // When / Then
            assert_eq!(options.string(b"@value"), b"local-\xfe");
            assert_eq!(
                fixture
                    .options(OptionOwner::Pane(pane))
                    .string(b"@value"),
                options.string(b"@value")
            );
            mux.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(pane)
                    .unwrap();
                pane.options_mut()
                    .set_string(b"@value", b"changed-\xfd", false);
            });
            assert_eq!(options.string(b"@value"), b"changed-\xfd");
            mux.with_registry_mut(|registry| {
                registry
                    .pane_mut(pane)
                    .unwrap()
                    .options_mut()
                    .remove(b"@value");
            });
            assert_eq!(options.string(b"@value"), b"parent-\xff");
            assert_eq!(
                fixture
                    .options(OptionOwner::Pane(pane))
                    .string(b"@value"),
                options.string(b"@value")
            );
            let next_window = mux.with_registry_mut(|registry| {
                let mut next = test_fixtures::window_empty();
                next.options_mut()
                    .set_string(b"@value", b"new-parent-\xfc", false);
                let next = registry.insert_window(next);
                registry
                    .pane_mut(pane)
                    .unwrap()
                    .move_to_window(next);
                next
            });
            assert_eq!(
                options.string(b"@value"),
                b"new-parent-\xfc",
                "a retained view follows the current window"
            );
            mux.with_registry_mut(|registry| {
                let window = registry
                    .window_mut(next_window)
                    .unwrap();
                window
                    .options_mut()
                    .remove(b"@value");
            });
            let globals = mux.globals();
            globals
                .global_window_options()
                .borrow_mut()
                .set_string(b"@value", b"global-parent", false);
            assert_eq!(options.string(b"@value"), b"global-parent");
        }
    }

    /// Given a cached style, when appended or replaced, then the next read parses the new value.
    #[test]
    fn append_and_replace_invalidate_the_style_cache() {
        // Given
        let fixture = MuxFixture::bare();
        let mux = fixture.mux();
        let globals = mux.globals();
        let definition = OptionDef::find(b"window-status-style").unwrap();
        let mut options = globals
            .global_window_options()
            .borrow_mut();
        options.set_default(definition, None);
        options.set_string(b"window-status-style", b"fg=red", false);
        drop(options);
        let view = fixture.options(OptionOwner::GlobalWindow);
        let style_links = fixture
            .emulator()
            .style_links();
        let first = view
            .style(b"window-status-style", style_links, |text| text)
            .unwrap();

        // When
        globals
            .global_window_options()
            .borrow_mut()
            .set_string(b"window-status-style", b"bg=blue", true);
        let appended = view
            .style(b"window-status-style", style_links, |text| text)
            .unwrap();
        globals
            .global_window_options()
            .borrow_mut()
            .set_string(b"window-status-style", b"fg=green", false);
        let replaced = view
            .style(b"window-status-style", style_links, |text| text)
            .unwrap();

        // Then
        assert_ne!(first.to_bytes(style_links), appended.to_bytes(style_links), "append retained the old cache");
        assert_ne!(
            appended.to_bytes(style_links),
            replaced.to_bytes(style_links),
            "replacement retained the old cache"
        );
    }

    #[test]
    fn owner_lookup_releases_each_store_before_resolving_the_next_owner() {
        let fixture = MuxFixture::bare();
        let mux = fixture.mux();
        let globals = mux.globals();

        globals
            .global_options()
            .borrow_mut()
            .set_string(b"@server", b"global", false);
        globals
            .global_session_options()
            .borrow_mut()
            .set_string(b"@session", b"global-session", false);

        let definition = Box::leak(Box::new(OptionDef {
            name: "owner-number",
            kind: OptionKind::Number,
            ..OptionDef::UNSPECIFIED
        }));
        let command_definition = Box::leak(Box::new(OptionDef {
            name: "owner-command",
            kind: OptionKind::Command,
            ..OptionDef::UNSPECIFIED
        }));
        {
            let mut global_window = globals
                .global_window_options()
                .borrow_mut();
            global_window.entry_or_insert(definition);
            global_window.set_number(b"owner-number", 42);
            global_window.entry_or_insert(command_definition);
        }

        let first_window = register_window(mux, b"first");
        let second_window = register_window(mux, b"second");
        let pane = register_pane(mux, first_window);

        assert_eq!(
            fixture
                .options(OptionOwner::Global)
                .string(b"@server"),
            b"global"
        );
        assert_eq!(
            fixture
                .options(OptionOwner::GlobalSession)
                .string(b"@session"),
            b"global-session"
        );
        assert_eq!(
            fixture
                .options(OptionOwner::Pane(pane))
                .string(b"@window"),
            b"first"
        );
        assert_eq!(
            fixture
                .options(OptionOwner::Pane(pane))
                .number(b"owner-number"),
            42
        );
        assert!(
            fixture
                .options(OptionOwner::Pane(pane))
                .command(b"owner-command")
                .is_none()
        );

        mux.with_registry_mut(|registry| {
            registry
                .pane_mut(pane)
                .expect("registered pane exists")
                .move_to_window(second_window);
        });
        assert_eq!(
            fixture
                .options(OptionOwner::Pane(pane))
                .string(b"@window"),
            b"second"
        );
    }

    fn register_window(mux: MuxBorrow<'_>, value: &[u8]) -> WindowKey {
        let mut window = test_fixtures::window_empty();
        window
            .options_mut()
            .set_string(b"@window", value, false);
        mux.with_registry_mut(|registry| {
            let key = registry.insert_window(window);
            registry
                .window_mut(key)
                .expect("registered window exists")
                .bind(mux_id::WindowId::default(), key);
            key
        })
    }

    fn register_pane(mux: MuxBorrow<'_>, window: WindowKey) -> PaneKey {
        let mut pane = Pane::empty();
        pane.move_to_window(window);
        mux.with_registry_mut(|registry| {
            let key = registry.insert_pane(pane);
            registry
                .pane_mut(key)
                .expect("registered pane exists")
                .bind(PaneId::default(), key);
            key
        })
    }
}
