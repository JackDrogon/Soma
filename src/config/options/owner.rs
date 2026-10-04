use super::entry::OptionEntry;
use super::name::OptionName;
use crate::app::core::CoreState;
use crate::app::log::LogBytes;
use crate::command::cmd::CmdList;
use crate::config::options::OptionFlags;
use crate::format::FormatTree;
use crate::mux::model::{PaneKey, SessionKey, WindowKey};
use crate::platform::bytes::c_string_bytes;
use crate::terminal::grid::GRID_DEFAULT_CELL;
use crate::terminal::style::Style;
use bstr::BString;
use std::fmt;
use std::rc::Rc;

/// The object whose option tree begins a lookup.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OptionOwner {
    Global,
    GlobalSession,
    GlobalWindow,
    Session(SessionKey),
    Window(WindowKey),
    Pane(PaneKey),
}

impl OptionOwner {
    fn read_entry<R>(
        self,
        core: &CoreState,
        name: &[u8],
        read: &mut impl FnMut(&OptionEntry) -> R,
    ) -> Option<R> {
        match self {
            Self::Global => core
                .global_options()
                .borrow()
                .get_only(name)
                .map(read),
            Self::GlobalSession => core
                .global_session_options()
                .borrow()
                .get_only(name)
                .map(read),
            Self::GlobalWindow => core
                .global_window_options()
                .borrow()
                .get_only(name)
                .map(read),
            Self::Session(session) => core.with_registry(|registry| {
                let session = registry
                    .session(session)
                    .expect("session options outlive their session");
                session
                    .options()
                    .get_only(name)
                    .map(read)
            }),
            Self::Window(window) => core.with_registry(|registry| {
                let window = registry
                    .window_storage(window)
                    .expect("window options outlive their window");
                window
                    .options()
                    .get_only(name)
                    .map(read)
            }),
            Self::Pane(pane) => core.with_registry(|registry| {
                let pane = registry
                    .pane(pane)
                    .expect("pane options outlive their pane");
                pane.options()
                    .get_only(name)
                    .map(read)
            }),
        }
    }

    fn parent(self, core: &CoreState) -> Option<Self> {
        match self {
            Self::Global | Self::GlobalSession | Self::GlobalWindow => None,
            Self::Session(_) => Some(Self::GlobalSession),
            Self::Window(_) => Some(Self::GlobalWindow),
            Self::Pane(pane) => {
                let window = core.with_registry(|registry| {
                    registry
                        .pane(pane)
                        .expect("pane options outlive their pane")
                        .window_key()
                        .expect("a registered pane has a parent window")
                });
                Some(Self::Window(window))
            }
        }
    }

    fn write_entry<R>(
        self,
        core: &CoreState,
        name: &[u8],
        write: &mut impl FnMut(&mut OptionEntry) -> R,
    ) -> Option<R> {
        match self {
            Self::Global => core
                .global_options()
                .borrow_mut()
                .get_only_mut(name)
                .map(write),
            Self::GlobalSession => core
                .global_session_options()
                .borrow_mut()
                .get_only_mut(name)
                .map(write),
            Self::GlobalWindow => core
                .global_window_options()
                .borrow_mut()
                .get_only_mut(name)
                .map(write),
            Self::Session(session) => core.with_registry_mut(|registry| {
                let session = registry
                    .session_mut(session)
                    .expect("session options outlive their session");
                session
                    .options_mut()
                    .get_only_mut(name)
                    .map(write)
            }),
            Self::Window(window) => core.with_registry_mut(|registry| {
                let window = registry
                    .window_mut(window)
                    .expect("window options outlive their window");
                window
                    .options_mut()
                    .get_only_mut(name)
                    .map(write)
            }),
            Self::Pane(pane) => core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(pane)
                    .expect("pane options outlive their pane");
                pane.options_mut()
                    .get_only_mut(name)
                    .map(write)
            }),
        }
    }
}

/// A short-lived read facade over one option owner and its current inheritance chain.
#[derive(Clone, Copy)]
pub(crate) struct OptionView<'a> {
    core: &'a CoreState,
    owner: OptionOwner,
}

impl fmt::Debug for OptionView<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OptionView")
            .field("owner", &self.owner)
            .finish_non_exhaustive()
    }
}

impl CoreState {
    /// Begins an inherited option read at `owner`.
    pub(crate) fn options(&self, owner: OptionOwner) -> OptionView<'_> {
        OptionView {
            core: self,
            owner,
        }
    }
}

impl<'core> OptionView<'core> {
    /// Returns the root whose option inheritance chain this view reads.
    pub(crate) fn core(&self) -> &'core CoreState {
        self.core
    }

    pub(super) fn with_local_entry<R>(self, name: &[u8], read: impl FnOnce(Option<&OptionEntry>) -> R) -> R {
        let name = c_string_bytes(name);
        let mut read = Some(read);
        let found = self
            .owner
            .read_entry(self.core, name, &mut |entry| {
                read.take()
                    .expect("local option entry reader runs once")(Some(entry))
            });
        found.unwrap_or_else(|| {
            read.take()
                .expect("local option entry reader runs once")(None)
        })
    }

    /// Reads the nearest entry while holding one store borrow.
    ///
    /// `read` must not re-enter options, the model registry, formatting, or hooks.
    pub(crate) fn with_entry<R>(self, name: &[u8], read: impl FnOnce(Option<&OptionEntry>) -> R) -> R {
        let name = c_string_bytes(name);
        let mut owner = self.owner;
        let mut read = Some(read);
        loop {
            let found = owner.read_entry(self.core, name, &mut |entry| {
                read.take()
                    .expect("option entry reader runs once")(Some(entry))
            });
            if let Some(value) = found {
                return value;
            }
            let Some(parent) = owner.parent(self.core) else {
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
    pub(crate) fn with_entry_mut<R>(self, name: &[u8], write: impl FnOnce(Option<&mut OptionEntry>) -> R) -> R {
        let name = c_string_bytes(name);
        let mut owner = self.owner;
        let mut write = Some(write);
        loop {
            let found = owner.write_entry(self.core, name, &mut |entry| {
                write
                    .take()
                    .expect("option entry writer runs once")(Some(entry))
            });
            if let Some(value) = found {
                return value;
            }
            let Some(parent) = owner.parent(self.core) else {
                return write
                    .take()
                    .expect("option entry writer runs once")(None);
            };
            owner = parent;
        }
    }

    fn option_value<R>(self, name: &[u8], read: impl FnOnce(&OptionEntry) -> R) -> R {
        self.with_entry(name, |entry| {
            let Some(entry) = entry else {
                crate::fatalx!("missing option {}", LogBytes(c_string_bytes(name)));
            };
            read(entry)
        })
    }

    /// Returns a number after resolving the owner's current inheritance chain.
    pub(crate) fn number(self, name: &[u8]) -> i64 {
        self.option_value(name, |entry| entry.required_number(name))
    }

    /// Clones a string after resolving the owner's current inheritance chain.
    pub(crate) fn string(self, name: &[u8]) -> BString {
        self.option_value(name, |entry| BString::from(entry.required_string(name)))
    }

    /// Reads a string in place after resolving the inheritance chain; `read` must not
    /// re-enter the option stores.
    pub(crate) fn with_string<R>(self, name: &[u8], read: impl FnOnce(&[u8]) -> R) -> R {
        self.option_value(name, |entry| read(entry.required_string(name)))
    }

    /// Clones a command list after resolving the owner's current inheritance chain.
    pub(crate) fn command(self, name: &[u8]) -> Option<Rc<CmdList>> {
        self.option_value(name, |entry| entry.required_command(name))
    }

    /// Parses the nearest inherited style without holding an option borrow across expansion.
    pub(crate) fn style(self, name: &[u8], tree: Option<&mut FormatTree>) -> Option<Style> {
        // Cached styles need no owned text; uncached text must outlive the store borrow.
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

        crate::log_debug!("options_string_to_style: {} is '{}'", LogBytes(name), LogBytes(&value));
        let cacheable = !crate::format::has_format(&value);
        let expanded = match tree {
            Some(tree) if !cacheable => tree.expand(&value),
            _ => value,
        };
        let mut style = Style::from(GRID_DEFAULT_CELL);
        if self
            .core()
            .with_style_hyperlinks(|links| style.parse_option(links, &expanded, colour_only))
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
    pub(crate) fn find_text<R>(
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

/// Returns a number after resolving the owner's current inheritance chain.
pub(crate) fn number(core: &CoreState, owner: OptionOwner, name: &[u8]) -> i64 {
    core.options(owner)
        .number(name)
}

/// Clones a string after resolving the owner's current inheritance chain.
pub(crate) fn string(core: &CoreState, owner: OptionOwner, name: &[u8]) -> BString {
    core.options(owner)
        .string(name)
}

/// Clones a command list after resolving the owner's current inheritance chain.
pub(crate) fn command(core: &CoreState, owner: OptionOwner, name: &[u8]) -> Option<Rc<CmdList>> {
    core.options(owner)
        .command(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Size;
    use crate::mux::PaneId;
    use crate::mux::window::{Pane, WindowRegistryMut, test_support};

    mod pane_inheritance {
        use super::*;

        /// Given a pane-local byte option, when mutated and then removed, then reads use the current parent.
        #[test]
        fn local_mutation_and_unset_keep_raw_bytes_and_parent_fallback() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut window = test_support::window(&core, Size::default());
            window
                .options_mut()
                .set_string(b"@value", b"parent-\xff", false);
            let window = core
                .with_registry_mut(|registry| WindowRegistryMut::new(registry).create_window(Box::new(window)));
            let mut pane = Pane::empty();
            pane.move_to_window(window);
            pane.options_mut()
                .set_string(b"@value", b"local-\xfe", false);
            let pane = core.with_registry_mut(|registry| {
                let key = registry.insert_pane(Box::new(pane));
                registry
                    .pane_mut(key)
                    .unwrap()
                    .bind(PaneId::new(9), key);
                key
            });
            let options = core.options(OptionOwner::Pane(pane));

            // When / Then
            assert_eq!(options.string(b"@value"), b"local-\xfe");
            options.with_entry_mut(b"@value", |entry| {
                entry
                    .unwrap()
                    .set_string(b"@value", BString::from(b"changed-\xfd"));
            });
            assert_eq!(options.string(b"@value"), b"changed-\xfd");
            core.with_registry_mut(|registry| {
                registry
                    .pane_mut(pane)
                    .unwrap()
                    .options_mut()
                    .remove(b"@value");
            });
            assert_eq!(options.string(b"@value"), b"parent-\xff");
        }
    }
}
