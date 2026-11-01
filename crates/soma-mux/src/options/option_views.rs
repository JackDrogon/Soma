use soma_config::config_globals::ConfigGlobals;
use soma_config::options::option_entry::OptionEntry;
use soma_config::options::option_owner::OptionOwner;
use soma_config::options::option_store::OptionStore;

use super::option_view::OptionView;
use crate::mux_state::MuxState;

/// Live option stores and owner navigation, without retaining a root or an inheritance snapshot.
#[derive(Clone, Copy)]
pub struct OptionViews<'a> {
    mux: &'a MuxState,
    globals: &'a ConfigGlobals,
}

impl<'a> OptionViews<'a> {
    /// Borrows model-owned local options and independently borrowed global defaults.
    pub fn new(mux: &'a MuxState, globals: &'a ConfigGlobals) -> Self {
        Self {
            mux,
            globals,
        }
    }

    /// Begins a read at `owner`; each access resolves its current inheritance chain.
    pub fn at(self, owner: OptionOwner) -> OptionView<'a> {
        OptionView::new(self, owner)
    }

    /// Calls the reader only for a local entry, under one non-reentrant store borrow.
    pub(super) fn read_option_entry(self, owner: OptionOwner, name: &[u8], read: &mut impl FnMut(&OptionEntry)) {
        match owner {
            OptionOwner::Global => {
                let options = self
                    .globals
                    .global_options()
                    .borrow();
                if let Some(entry) = options.get_only(name) {
                    read(entry);
                }
            }
            OptionOwner::GlobalSession => {
                let options = self
                    .globals
                    .global_session_options()
                    .borrow();
                if let Some(entry) = options.get_only(name) {
                    read(entry);
                }
            }
            OptionOwner::GlobalWindow => {
                let options = self
                    .globals
                    .global_window_options()
                    .borrow();
                if let Some(entry) = options.get_only(name) {
                    read(entry);
                }
            }
            OptionOwner::Session(session) => {
                let registry = self
                    .mux
                    .borrow_registry();
                let session = registry
                    .session(session)
                    .expect("session options outlive their session");
                if let Some(entry) = session
                    .options()
                    .get_only(name)
                {
                    read(entry);
                }
            }
            OptionOwner::Window(window) => {
                let registry = self
                    .mux
                    .borrow_registry();
                let window = registry
                    .window_storage(window)
                    .expect("window options outlive their window");
                if let Some(entry) = window
                    .options()
                    .get_only(name)
                {
                    read(entry);
                }
            }
            OptionOwner::Pane(pane) => {
                let registry = self
                    .mux
                    .borrow_registry();
                let pane = registry
                    .pane(pane)
                    .expect("pane options outlive their pane");
                if let Some(entry) = pane
                    .options()
                    .get_only(name)
                {
                    read(entry);
                }
            }
        }
    }

    /// Calls the writer only for a local entry, under one exclusive store borrow.
    pub(super) fn write_option_entry(
        self,
        owner: OptionOwner,
        name: &[u8],
        write: &mut impl FnMut(&mut OptionEntry),
    ) {
        let mut write_local = |options: &mut OptionStore| {
            if let Some(entry) = options.get_only_mut(name) {
                write(entry);
            }
        };
        match owner {
            OptionOwner::Global => write_local(
                &mut self
                    .globals
                    .global_options()
                    .borrow_mut(),
            ),
            OptionOwner::GlobalSession => write_local(
                &mut self
                    .globals
                    .global_session_options()
                    .borrow_mut(),
            ),
            OptionOwner::GlobalWindow => write_local(
                &mut self
                    .globals
                    .global_window_options()
                    .borrow_mut(),
            ),
            OptionOwner::Session(session) => {
                let mut registry = self
                    .mux
                    .registry()
                    .borrow_mut();
                let session = registry
                    .session_mut(session)
                    .expect("session options outlive their session");
                write_local(session.options_mut());
            }
            OptionOwner::Window(window) => {
                let mut registry = self
                    .mux
                    .registry()
                    .borrow_mut();
                let window = registry
                    .window_mut(window)
                    .expect("window options outlive their window");
                write_local(window.options_mut());
            }
            OptionOwner::Pane(pane) => {
                let mut registry = self
                    .mux
                    .registry()
                    .borrow_mut();
                let pane = registry
                    .pane_mut(pane)
                    .expect("pane options outlive their pane");
                write_local(pane.options_mut());
            }
        }
    }

    /// Resolves the next owner now, so moving a pane immediately changes inherited reads.
    pub(super) fn option_parent(self, owner: OptionOwner) -> Option<OptionOwner> {
        match owner {
            OptionOwner::Global | OptionOwner::GlobalSession | OptionOwner::GlobalWindow => None,
            OptionOwner::Session(_) => Some(OptionOwner::GlobalSession),
            OptionOwner::Window(_) => Some(OptionOwner::GlobalWindow),
            OptionOwner::Pane(pane) => {
                let window = {
                    let registry = self
                        .mux
                        .borrow_registry();
                    let pane = registry
                        .pane(pane)
                        .expect("pane options outlive their pane");
                    pane.window_key()
                        .expect("a registered pane has a parent window")
                };
                Some(OptionOwner::Window(window))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use super::*;
    use crate::test_fixtures::{MuxFixture, register_session, window_empty};
    use crate::window::pane::Pane;

    #[test]
    fn live_stores_call_readers_and_writers_only_for_local_entries() {
        let fixture = MuxFixture::bare();
        let mux = fixture.mux();
        for store in [
            mux.globals()
                .global_options(),
            mux.globals()
                .global_session_options(),
            mux.globals()
                .global_window_options(),
        ] {
            store
                .borrow_mut()
                .set_string(b"@value", b"before-\xff", false);
        }
        let session = register_session(mux, 0, b"options", 0);
        let window = mux.with_registry_mut(|registry| {
            let session = registry
                .session_mut(session)
                .unwrap();
            session
                .options_mut()
                .set_string(b"@value", b"before-\xff", false);
            let mut window = window_empty();
            window
                .options_mut()
                .set_string(b"@value", b"before-\xff", false);
            registry.insert_window(window)
        });
        let pane = mux.with_registry_mut(|registry| {
            let mut pane = Pane::empty();
            pane.move_to_window(window);
            pane.options_mut()
                .set_string(b"@value", b"before-\xff", false);
            registry.insert_pane(pane)
        });
        let views = fixture.option_views();
        let owners = [
            (OptionOwner::Global, None),
            (OptionOwner::GlobalSession, None),
            (OptionOwner::GlobalWindow, None),
            (OptionOwner::Session(session), Some(OptionOwner::GlobalSession)),
            (OptionOwner::Window(window), Some(OptionOwner::GlobalWindow)),
            (OptionOwner::Pane(pane), Some(OptionOwner::Window(window))),
        ];
        for (owner, parent) in owners {
            let mut read_calls = 0;
            let mut result: Option<Option<i64>> = None;
            views.read_option_entry(owner, b"@value", &mut |entry| {
                read_calls += 1;
                assert_eq!(
                    entry.to_bytes(
                        fixture
                            .emulator()
                            .characters(),
                        None,
                        false
                    ),
                    b"before-\xff"
                );
                result = Some(None);
            });
            assert_eq!(read_calls, 1);
            assert_eq!(result, Some(None), "an entry with an absent result is still found");
            views.read_option_entry(owner, b"@missing", &mut |_| read_calls += 1);
            assert_eq!(read_calls, 1, "local reads must not invoke the reader on a miss");

            let mut write_calls = 0;
            views.write_option_entry(owner, b"@value", &mut |entry| {
                write_calls += 1;
                entry.hook_fired(42);
            });
            views.write_option_entry(owner, b"@missing", &mut |_| write_calls += 1);
            assert_eq!(write_calls, 1);
            views.read_option_entry(owner, b"@value", &mut |entry| {
                assert_eq!(entry.fire_count(), 1);
                assert_eq!(entry.fire_time(), 42);
            });
            assert_eq!(views.option_parent(owner), parent);
        }
        let registry = mux
            .mux()
            .borrow_registry();
        for owner in [OptionOwner::Session(session), OptionOwner::Window(window), OptionOwner::Pane(pane)] {
            let result = catch_unwind(AssertUnwindSafe(|| {
                views
                    .at(owner)
                    .string(b"@value")
            }));
            assert_eq!(result.is_err(), cfg!(debug_assertions), "nested option reads match root borrows");
        }
        drop(registry);
    }
}
