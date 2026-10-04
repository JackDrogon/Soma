use std::any::Any;
use std::cell::RefCell;
use std::ffi::CStr;
use std::os::fd::OwnedFd;
use std::rc::Rc;
use std::{mem, ptr};

use bstr::BString;

use crate::app::core::{CoreHandle, CoreState, DeferredFree};
use crate::app::driver::{CoreStep, IoContext};
use crate::app::endpoint::{EndpointCloseError, EndpointEvent, NativeEndpoint, begin_close_set, poll_close_set};
use crate::app::file::{ClientFileEvent, ClientFiles};
pub use crate::app::server_client::{Client, ClientTheme, Prompt};
use crate::command::cmd::CmdFlow;
use crate::command::cmd_find::FindFlags;
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_pipe_pane::{
    OwnedPipePaneRequest, cancel_pipe_pane_request, commit_pipe_pane_request, complete_pipe_pane_request,
    fail_pipe_pane_close,
};
use crate::command::cmd_queue::QueueItemId;
use crate::config::options::{OptionOwner, OptionScope, OptionStore, number as option_number};
use crate::mux::layout::{layout_assign_pane, layout_fix_panes, layout_floating_pane, layout_init};
use crate::mux::model::{ClientFileKey, ClientKey, LayoutNodeKey, PaneKey, SessionKey, WinLinkKey, WindowKey};
pub use crate::mux::session::Session;
use crate::mux::spawn::{OwnedRespawnRequest, cancel_respawn_request, commit_respawn_request};
use crate::mux::{PaneId, WindowId};
use crate::runtime::deadline::ModeInstance;
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DueDeadline};
use crate::runtime::flow::ResourceEpoch;
use crate::runtime::io::ModelLink;
pub use crate::terminal::grid::Cell;
pub use crate::terminal::screen::Screen;
use crate::terminal::screen::ScreenMode;
pub use crate::terminal::style::{FormatTree, StyleLine, StyleRange};
use crate::terminal::style::{Style, pane_scrollbar_style};
use crate::terminal::tty::{TtyPaneStyle, TtyViewport};
use crate::terminal::tty_keys::MouseEvent;
use std::collections::{BTreeMap, VecDeque};
use std::ops::Bound;

use crate::command::arguments::Args;
pub use crate::mux::spawn::SpawnEditorState;
use crate::terminal::input::{input_parse_buffer, input_parse_pane};
use crate::terminal::input_keys::input_key_pane;
use crate::terminal::screen_write::screen_write_stop_sync;
pub use crate::ui::menu::MenuState;
use crate::ui::prompt::PromptCallbacks;
use crate::ui::prompt::PromptInput;
pub use crate::ui::prompt::{PromptKeyResult, PromptKind};

use crate::events::{Notification, NotificationData};

use crate::app::log::LogBytes;
use crate::app::tmux::clean_name;
use crate::terminal::colour::{Colour, ColourPalette};
use crate::ui::window_copy::{WINDOW_COPY_MODE, WINDOW_VIEW_MODE};

mod geometry;
mod layout_types;
mod pane;
mod pane_resizes;
use pane_resizes::PaneResizes;
mod selection;
mod state;
mod window_registry;
mod window_registry_mut;
mod windows;
mod winlink;
mod winlinks;
mod winlinks_mut;
pub(crate) use window_registry::WindowRegistry;
pub(crate) use window_registry_mut::WindowRegistryMut;
pub(crate) use windows::Windows;
pub(crate) use winlinks::WinLinks;
pub(crate) use winlinks_mut::WinLinksMut;
mod types;
mod zoom_state;
use zoom_state::ZoomState;

pub use appearance::*;
pub(crate) use close::*;
pub(crate) use geometry::*;
pub(crate) use input::*;
pub use io::*;
pub use layout_types::*;
pub use links::*;
pub use mode_context::*;
pub use mode_descriptor::*;
pub(crate) use mode_entry::WindowModeEntry;
pub(crate) use mode_id::*;
pub use mode_state::*;
pub(crate) use modes::Modes;
pub use notifications::*;
pub use pane::*;
pub use prompt::*;
pub(crate) use selection::*;
pub use state::*;
use theme::ColourComponent;
pub use types::*;
pub use winlink::*;

mod appearance;
mod close;
mod dispatch;
mod input;
mod io;
mod links;
mod mode_context;
mod mode_descriptor;
mod mode_entry;
mod mode_id;
mod mode_state;
mod modes;
mod notifications;
mod pane_records_mut;
use pane_records_mut::PaneRecordsMut;
mod pane_records;
use pane_records::PaneRecords;
mod panes;
pub(crate) use panes::Panes;
mod prompt;
mod respawn;
mod theme;

pub use crate::config::key_string::Key;
use crate::config::key_string::KeyType;
use crate::platform::fnmatch;

#[cfg(test)]
pub(crate) mod test_support {
    pub(crate) use super::state::test_support::window_empty;
    use super::*;

    /// An unregistered window with production deadline orders and no inherited-option reads or callbacks.
    pub(crate) fn window(core: &CoreState, size: crate::geometry::Size) -> Window {
        Window::create(
            size,
            crate::geometry::Size::default(),
            (core.new_deadline_order(), core.new_deadline_order(), core.new_deadline_order()),
            Box::new(OptionStore::new(Some(OptionScope::WINDOW))),
            Default::default(),
        )
    }

    /// A pane with production identity, model and deadline ownership in a one-pane window.
    pub(crate) fn pane(core: &CoreState, size: crate::geometry::Size) -> PaneKey {
        let owner = Box::new(window(core, size));
        core.with_registry_mut(|registry| {
            let window = WindowRegistryMut::new(registry).create_window(owner);
            let pane = Box::new(Pane::new(core, window, size.width, size.height));
            let key = PaneRecordsMut::new(registry).create_pane(pane);
            let window = registry
                .window_mut(window)
                .unwrap();
            window.insert_pane_at(0, 0, key);
            window.set_active_key(Some(key));
            key
        })
    }

    /// Installs an initialized field-screen mode without running UI callbacks.
    pub(crate) fn install_mode_screen(core: &CoreState, pane: PaneKey, screen: Screen) -> ModeId {
        let instance = core.new_mode_instance();
        core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane)
                .expect("test pane disappeared");
            let mut entry = WindowModeEntry::new(pane, None, &tests::TEST_MODE_DESCRIPTOR, instance);
            let (state, _) = ModeState::new(
                tests::TestMode {
                    screen: Some(Box::new(screen)),
                },
                false,
            );
            entry.install_state(state);
            entry.finish_initialization();
            pane.insert_mode_entry(0, entry)
        })
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    pub(super) struct TestMode {
        pub(super) screen: Option<Box<Screen>>,
    }

    impl ModeStateScreen for TestMode {
        fn read_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R {
            read(
                self.screen
                    .as_deref()
                    .expect("mode screen is with its writer"),
            )
        }

        fn with_screen_slot<R>(&mut self, access: impl FnOnce(&mut Option<Box<Screen>>) -> R) -> R {
            access(&mut self.screen)
        }
    }

    fn test_mode_init(_context: &mut ModeCtx<'_>, _arguments: ModeInitArgs<'_>) -> bool {
        unreachable!("test mode entries install their state directly")
    }

    fn test_mode_free(_context: &mut ModeCtx<'_>, _args: ()) {}

    pub(super) static TEST_MODE_DESCRIPTOR: WindowModeDescriptor = WindowModeDescriptor::native(
        c"test-mode",
        None,
        crate::ui::window_panes::WindowPanesFlags::empty(),
        test_mode_init,
        test_mode_free,
    );

    struct FormatQueryingMode {
        screen: Option<Box<Screen>>,
        formats_seen: bool,
    }

    impl ModeStateScreen for FormatQueryingMode {
        fn read_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R {
            read(
                self.screen
                    .as_deref()
                    .expect("mode screen is with its writer"),
            )
        }

        fn with_screen_slot<R>(&mut self, access: impl FnOnce(&mut Option<Box<Screen>>) -> R) -> R {
            access(&mut self.screen)
        }
    }

    fn format_querying_mode_init(context: &mut ModeCtx<'_>, _arguments: ModeInitArgs<'_>) -> bool {
        let pane = context
            .id()
            .pane;
        drop(context.install_state(
            FormatQueryingMode {
                screen: Some(Box::default()),
                formats_seen: false,
            },
            false,
        ));

        let _tree =
            crate::format::FormatTree::new_with_defaults(context.core(), None, None, None, None, Some(pane));
        true
    }

    fn format_querying_mode_formats(context: &mut ModeCtx<'_>, _tree: &mut FormatTree) {
        let state = context.state::<FormatQueryingMode>();
        state
            .borrow_mut()
            .formats_seen = true;
    }

    static FORMAT_QUERYING_MODE_DESCRIPTOR: WindowModeDescriptor = {
        let mut descriptor = WindowModeDescriptor::native(
            c"format-querying-test-mode",
            None,
            crate::ui::window_panes::WindowPanesFlags::empty(),
            format_querying_mode_init,
            test_mode_free,
        );
        descriptor.formats = Some(format_querying_mode_formats);
        descriptor
    };

    struct ReentrantMode {
        screen: Option<Box<Screen>>,
        events: Rc<RefCell<Vec<&'static str>>>,
        nested_updates: usize,
    }

    impl ReentrantMode {
        fn record(&self, event: &'static str) {
            self.events
                .borrow_mut()
                .push(event);
        }
    }

    impl ModeStateScreen for ReentrantMode {
        fn read_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R {
            read(
                self.screen
                    .as_deref()
                    .expect("mode screen is with its writer"),
            )
        }

        fn with_screen_slot<R>(&mut self, access: impl FnOnce(&mut Option<Box<Screen>>) -> R) -> R {
            access(&mut self.screen)
        }
    }

    impl Drop for ReentrantMode {
        fn drop(&mut self) {
            self.record("removed-drop");
        }
    }

    fn reentrant_mode_free(context: &mut ModeCtx<'_>, _args: ()) {
        let state = context.state::<ReentrantMode>();
        let mut state = state.borrow_mut();
        state.nested_updates += 1;
        state.record("free");
    }

    fn reentrant_mode_resize(context: &mut ModeCtx<'_>, (_width, _height): (u32, u32)) {
        let state = context.state::<ReentrantMode>();
        let mut state = state.borrow_mut();
        state.nested_updates += 1;
        state.record("nested-resize");
    }

    fn reentrant_mode_update(context: &mut ModeCtx<'_>, _args: ()) {
        {
            let state = context.state::<ReentrantMode>();
            let mut state = state.borrow_mut();
            state.nested_updates += 1;
            state.record("update-start");
        }
        window_pane_resize(
            context.core(),
            context.pane_key(),
            crate::geometry::Size {
                width: 81,
                height: 25,
            },
        );
        let state = context.state::<ReentrantMode>();
        let mut state = state.borrow_mut();
        state.nested_updates += 1;
        state.record("update-end");
    }

    fn reentrant_mode_key(context: &mut ModeCtx<'_>, _arguments: ModeKeyArgs<'_>) {
        {
            let state = context.state::<ReentrantMode>();
            let mut state = state.borrow_mut();
            state.nested_updates += 1;
            state.record("key-start");
        }
        context
            .core()
            .modes()
            .reset_pane(context.pane_key());
        let state = context.state::<ReentrantMode>();
        let mut state = state.borrow_mut();
        state.nested_updates += 1;
        state.record("key-end");
        assert_eq!(state.nested_updates, 6);
    }

    static REENTRANT_MODE_DESCRIPTOR: WindowModeDescriptor = {
        let mut descriptor = WindowModeDescriptor::native(
            c"reentrant-test-mode",
            None,
            crate::ui::window_panes::WindowPanesFlags::empty(),
            test_mode_init,
            reentrant_mode_free,
        );
        descriptor.resize = Some(reentrant_mode_resize);
        descriptor.update = Some(reentrant_mode_update);
        descriptor.key = Some(reentrant_mode_key);
        descriptor
    };

    struct NextMode {
        screen: Option<Box<Screen>>,
        events: Rc<RefCell<Vec<&'static str>>>,
    }

    impl ModeStateScreen for NextMode {
        fn read_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R {
            read(
                self.screen
                    .as_deref()
                    .expect("mode screen is with its writer"),
            )
        }

        fn with_screen_slot<R>(&mut self, access: impl FnOnce(&mut Option<Box<Screen>>) -> R) -> R {
            access(&mut self.screen)
        }
    }

    fn next_mode_resize(context: &mut ModeCtx<'_>, (_width, _height): (u32, u32)) {
        let state = context.state::<NextMode>();
        let state = state.borrow();
        state
            .events
            .borrow_mut()
            .push("next-resize");
    }

    static NEXT_MODE_DESCRIPTOR: WindowModeDescriptor = {
        let mut descriptor = WindowModeDescriptor::native(
            c"next-test-mode",
            None,
            crate::ui::window_panes::WindowPanesFlags::empty(),
            test_mode_init,
            test_mode_free,
        );
        descriptor.resize = Some(next_mode_resize);
        descriptor
    };

    fn pane_with_size(width: u32, height: u32) -> Pane {
        let core = crate::app::core::test_support::test_core();
        let key = test_support::pane(
            &core,
            crate::geometry::Size {
                width,
                height,
            },
        );
        core.with_registry_mut(|registry| {
            registry
                .unpin_pane(key)
                .unwrap();
            *registry
                .remove_pane(key)
                .unwrap()
        })
    }

    /// Marks a hand-inserted mode as initialized, as `Modes::set_pane` does after init.
    fn mark_mode_initialized(pane: &mut Pane, id: ModeId) {
        let entry = pane
            .mode_entry_mut(id)
            .expect("test mode entry disappeared");
        entry.finish_initialization();
    }

    pub(super) fn mode_init_installs_state_before_reentrant_format_query() {
        let core = crate::app::core::test_support::test_core();
        let window_owner = Box::new(test_support::window(&core, crate::geometry::Size::default()));
        let window_key = core.with_registry_mut(|registry| {
            let key = registry.insert_window(window_owner);
            registry
                .window_mut(key)
                .unwrap()
                .bind(WindowId::new(79), key);
            key
        });
        let pane_owner = Box::new(Pane::new(&core, window_key, 80, 24));
        let pane_key = core.with_registry_mut(|registry| {
            let key = PaneRecordsMut::new(registry).create_pane(pane_owner);
            let window = registry
                .window_mut(window_key)
                .unwrap();
            window.insert_pane_at(0, 0, key);
            window.set_active_key(Some(key));
            key
        });
        let instance = core.new_mode_instance();
        let id = core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane_key)
                .unwrap();
            let entry = WindowModeEntry::new(pane, None, &FORMAT_QUERYING_MODE_DESCRIPTOR, instance);
            pane.insert_mode_entry(0, entry)
        });
        let initialized = Modes::new(&core)
            .with_mode(id, |context| {
                (FORMAT_QUERYING_MODE_DESCRIPTOR.init)(
                    context,
                    ModeInitArgs {
                        item: None,
                        target: None,
                        arguments: None,
                    },
                )
            })
            .expect("initializing mode disappeared");
        assert!(initialized);
        let formats_seen = Modes::new(&core)
            .with_mode(id, |context| {
                let state = context.state::<FormatQueryingMode>();
                state
                    .borrow()
                    .formats_seen
            })
            .expect("initialized mode disappeared");
        assert!(formats_seen);

        core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane_key)
                .unwrap();
            assert_eq!(pane.remove_mode_from_stack(0), id);
            drop(pane.take_mode_entry(id));
        });
    }

    pub(super) fn self_removing_mode_keeps_nested_dispatch_and_teardown_order() {
        let core = crate::app::core::test_support::test_core();
        let window_owner = Box::new(test_support::window(&core, crate::geometry::Size::default()));
        let window_key = core.with_registry_mut(|registry| {
            let key = registry.insert_window(window_owner);
            registry
                .window_mut(key)
                .expect("registered window disappeared")
                .bind(WindowId::new(80), key);
            assert_eq!(registry.pin_window(key), Ok(1));
            key
        });
        // Pane and mode screens are initialised, as in a real pane, because the
        // nested resize reaches them; initialising reads `extended-keys`.
        let extended_keys =
            crate::config::options::OptionDef::find(b"extended-keys").expect("extended-keys is a known option");
        core.global_options()
            .borrow_mut()
            .set_default(&core, extended_keys);
        let mut pane_owner = Box::new(Pane::new(&core, window_key, 80, 24));
        pane_owner
            .base_mut()
            .init(&core, 80, 24, 0);
        let pane_key = core.with_registry_mut(|registry| PaneRecordsMut::new(registry).create_pane(pane_owner));
        let events = Rc::new(RefCell::new(Vec::new()));

        {
            core.with_registry_mut(|registry| {
                PaneRecordsMut::new(registry).insert_pane_order(window_key, pane_key, None, Default::default());
                registry
                    .window_mut(window_key)
                    .unwrap()
                    .set_active_key(Some(pane_key));
            });
            // Real modes draw on an initialised screen; a pane resize reaches it.
            let mut next_screen = Screen::default();
            next_screen.init(&core, 80, 24, 0);
            let next_instance = core.new_mode_instance();
            let next_id = core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(pane_key)
                    .unwrap();
                let entry = WindowModeEntry::new(pane, None, &NEXT_MODE_DESCRIPTOR, next_instance);
                pane.insert_mode_entry(0, entry)
            });
            let next_state = NextMode {
                screen: Some(Box::new(next_screen)),
                events: Rc::clone(&events),
            };
            let next_state = Modes::new(&core)
                .with_mode(next_id, |context| context.install_state(next_state, false))
                .expect("next mode disappeared during state installation");
            drop(next_state);
            core.with_registry_mut(|registry| {
                mark_mode_initialized(
                    registry
                        .pane_mut(pane_key)
                        .unwrap(),
                    next_id,
                )
            });
            let mut current_screen = Screen::default();
            current_screen.init(&core, 80, 24, 0);
            let current_instance = core.new_mode_instance();
            let current_id = core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(pane_key)
                    .unwrap();
                let entry = WindowModeEntry::new(pane, None, &REENTRANT_MODE_DESCRIPTOR, current_instance);
                pane.insert_mode_entry(0, entry)
            });
            let current_state = ReentrantMode {
                screen: Some(Box::new(current_screen)),
                events: Rc::clone(&events),
                nested_updates: 0,
            };
            let current_state = Modes::new(&core)
                .with_mode(current_id, |context| context.install_state(current_state, false))
                .expect("current mode disappeared during state installation");
            drop(current_state);
            core.with_registry_mut(|registry| {
                mark_mode_initialized(
                    registry
                        .pane_mut(pane_key)
                        .unwrap(),
                    current_id,
                )
            });
            assert!(core.with_registry(|registry| {
                registry
                    .pane(current_id.pane)
                    .expect("mode pane disappeared")
                    .find_mode_entry(current_id)
                    .is_some()
            }));
            Modes::new(&core).with_mode(current_id, |mode| mode.update());
            Modes::new(&core).with_mode(current_id, |mode| {
                mode.key(ModeKeyArgs {
                    client: None,
                    key: Key::NONE,
                    mouse: None,
                })
            });

            assert_eq!(
                core.with_registry(|registry| registry
                    .pane(pane_key)
                    .unwrap()
                    .current_mode_id()),
                Some(next_id)
            );
            assert!(!core.with_registry(|registry| {
                registry
                    .pane(current_id.pane)
                    .expect("mode pane disappeared")
                    .find_mode_entry(current_id)
                    .is_some()
            }));
            assert_eq!(
                events
                    .borrow()
                    .as_slice(),
                [
                    "update-start",
                    "nested-resize",
                    "update-end",
                    "key-start",
                    "free",
                    "next-resize",
                    "key-end",
                    "removed-drop",
                ],
            );

            core.modes()
                .reset_pane(pane_key);
        }

        assert_eq!(
            core.with_registry(|registry| registry.window_usage(window_key)),
            Some(crate::mux::model::WindowUsage {
                links: 0,
                pins: 1,
            }),
        );
    }

    #[test]
    fn public_indexes_keep_id_order_and_detach_before_storage() {
        let core = crate::app::core::test_support::test_core();
        core.with_registry_mut(|registry| {
            let first = Box::new(test_support::window(&core, crate::geometry::Size::default()));
            let first = registry.insert_window(first);
            registry
                .window_mut(first)
                .unwrap()
                .bind(WindowId::new(4), first);
            let second = Box::new(test_support::window(&core, crate::geometry::Size::default()));
            let second = registry.insert_window(second);
            registry
                .window_mut(second)
                .unwrap()
                .bind(WindowId::new(9), second);

            assert_eq!(registry.index_window(first), None);
            assert_eq!(registry.index_window(second), None);
            assert_eq!(registry.first_window_key(), Some(first));
            assert_eq!(registry.next_window_key(WindowId::new(4)), Some(second));
            assert_eq!(registry.window_key_by_id(WindowId::new(4)), Some(first));
            registry.detach_window_index(first);
            assert_eq!(registry.window_key_by_id(WindowId::new(4)), None);
            assert!(
                registry
                    .window_storage(first)
                    .is_some()
            );

            let pane = Box::new(Pane::new(&core, first, 0, 0));
            let pane = registry.insert_pane(pane);
            registry
                .pane_mut(pane)
                .unwrap()
                .bind(PaneId::new(7), pane);
            assert_eq!(registry.index_pane(pane), None);
            assert_eq!(registry.pane_key_by_id(PaneId::new(7)), Some(pane));
            registry.detach_pane_index(pane);
            assert_eq!(registry.pane_key_by_id(PaneId::new(7)), None);
            assert!(
                registry
                    .pane(pane)
                    .is_some()
            );
        });
    }

    /// Given a mode stack, only initialized entries replace the base screen in stack order.
    pub(super) fn pane_screen_uses_only_initialized_modes_in_stack_order() {
        // Given
        let owner = crate::app::core::test_support::test_core();
        let pane_key = test_support::pane(&owner, crate::geometry::Size::default());
        let insert_mode = || {
            let instance = owner.new_mode_instance();
            owner.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(pane_key)
                    .unwrap();
                let entry = WindowModeEntry::new(pane, None, &TEST_MODE_DESCRIPTOR, instance);
                pane.insert_mode_entry(0, entry)
            })
        };
        owner.with_registry(|registry| {
            let pane = registry
                .pane(pane_key)
                .unwrap();
            assert!(
                pane.with_screen(|screen| ptr::eq(screen, pane.base())),
                "an empty stack shows the base screen"
            );
        });

        // When: the previous mode finishes initialization.
        let previous_id = insert_mode();
        let previous_state = TestMode {
            screen: Some(Box::default()),
        };
        let previous_state = Modes::new(&owner)
            .with_mode(previous_id, |context| context.install_state(previous_state, false))
            .expect("previous mode disappeared during state installation");
        let previous_screen = ptr::from_ref(
            previous_state
                .borrow()
                .screen
                .as_deref()
                .unwrap(),
        );
        drop(previous_state);
        owner.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane_key)
                .unwrap();
            mark_mode_initialized(pane, previous_id);
            assert!(
                pane.with_screen(|screen| ptr::eq(screen, previous_screen)),
                "the initialized mode is visible"
            );
        });

        // When: a new top mode starts initialization, then finishes and is popped.
        let initializing_id = insert_mode();
        let initializing_state = TestMode {
            screen: Some(Box::default()),
        };
        let initializing_state = Modes::new(&owner)
            .with_mode(initializing_id, |context| context.install_state(initializing_state, false))
            .expect("initializing mode disappeared during state installation");
        let initializing_screen = ptr::from_ref(
            initializing_state
                .borrow()
                .screen
                .as_deref()
                .unwrap(),
        );
        drop(initializing_state);
        owner.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane_key)
                .unwrap();
            assert!(
                pane.with_screen(|screen| ptr::eq(screen, previous_screen)),
                "initialization keeps the previous screen visible"
            );
            mark_mode_initialized(pane, initializing_id);
            assert!(
                pane.with_screen(|screen| ptr::eq(screen, initializing_screen)),
                "the top initialized mode is visible"
            );

            let removed_initializing_id = pane.remove_mode_from_stack(0);
            assert_eq!(removed_initializing_id, initializing_id);
            assert!(
                pane.with_screen(|screen| ptr::eq(screen, previous_screen)),
                "popping the top mode restores the previous screen"
            );
            drop(pane.take_mode_entry(removed_initializing_id));

            let removed_previous_id = pane.remove_mode_from_stack(0);
            assert_eq!(removed_previous_id, previous_id);
            assert!(
                pane.with_screen(|screen| ptr::eq(screen, pane.base())),
                "popping the last mode restores the base screen"
            );
            drop(pane.take_mode_entry(removed_previous_id));
        });
        let pane = owner.with_registry_mut(|registry| {
            registry
                .unpin_pane(pane_key)
                .expect("failed to release test pane pin");
            registry
                .remove_pane(pane_key)
                .expect("pane removal failed")
        });
        drop(pane);
    }

    pub(super) fn pending_pane_keeps_destroyed_window_storage_but_not_identity() {
        // Given: an unlinked window retained by one detached pane.
        let owner = Box::new(crate::app::core::CoreState::new());
        let mut root = Box::new(test_support::window(&owner, crate::geometry::Size::default()));
        // The fixture tree has no parent to copy the definition from, so add it from the table.
        let definition = crate::config::options::OptionDef::find(b"pane-base-index")
            .expect("pane-base-index is a known option");
        root.options_mut()
            .set_default(&owner, definition);
        root.options_mut()
            .set_number(b"pane-base-index", 7);
        let window_pointer = ptr::from_ref(root.as_ref());
        let window_key = owner.with_registry_mut(|registry| {
            let key = registry.insert_window(root);
            registry
                .window_mut(key)
                .unwrap()
                .bind(WindowId::new(0), key);
            key
        });
        let pane = Box::new(Pane::new(&owner, window_key, 0, 0));
        let pane_key = owner.with_registry_mut(|registry| PaneRecordsMut::new(registry).create_pane(pane));
        let selection = |window: &Window| {
            [window.active_key(), window.modal_key(), window.modal_last_key(), window.was_zoomed_key()]
        };
        owner.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window_key)
                .unwrap();
            window.set_active_key(Some(pane_key));
            window.begin_modal(pane_key);
            window.push_zoom_target(true, true, Some(pane_key));
            assert_eq!(selection(window), [Some(pane_key); 4]);
            window.mark_destroyed();
        });

        // When / Then: identity disappears, but storage and inherited options remain usable.
        let retained =
            owner.with_registry_mut(|registry| registry.take_destroyed_window_if_orphaned(window_key));
        assert!(matches!(retained, Ok(None)));
        owner.with_registry(|registry| {
            assert!(
                registry
                    .window(window_key)
                    .is_none()
            );
            let retained = registry
                .window_storage(window_key)
                .unwrap();
            assert_eq!(ptr::from_ref(retained), window_pointer);
            assert_eq!(
                registry
                    .pane(pane_key)
                    .unwrap()
                    .window_key(),
                Some(window_key)
            );
        });
        assert_eq!(option_number(&owner, OptionOwner::Pane(pane_key), b"pane-base-index"), 7);
        owner.with_registry_mut(|registry| {
            let window = registry
                .window_storage_mut(window_key)
                .unwrap();
            // Selection survives independently of pane-list membership during teardown.
            assert_eq!(selection(window), [Some(pane_key); 4]);
            window.set_active_key(None);
            window.forget_pane(pane_key);
            assert_eq!(selection(window), [None; 4]);
        });

        // When / Then: releasing the final pane makes the destroyed window reclaimable.
        let pane = owner.with_registry_mut(|registry| {
            registry
                .unpin_pane(pane_key)
                .expect("failed to release test pane pin");
            registry
                .remove_pane(pane_key)
                .unwrap()
        });
        drop(pane);
        let removed = owner.with_registry_mut(|registry| registry.take_destroyed_window_if_orphaned(window_key));
        drop(
            removed
                .expect("window storage removal failed")
                .expect("window must be orphaned"),
        );
        assert!(owner.with_registry(|registry| {
            registry
                .window_storage(window_key)
                .is_none()
        }));
    }

    pub(super) fn pending_resizes_keep_fifo_order_and_handle_empty_and_single_queues() {
        let mut pane = pane_with_size(80, 24);
        assert_eq!(pane.take_pending_resize(), None);

        let only = pane.queue_resize(90, 30);
        assert_eq!(only.old_size(), (80, 24));
        assert_eq!(only.size(), (90, 30));
        assert_eq!(pane.take_pending_resize(), Some((only, false)));
        assert!(!pane.has_pending_resizes());

        let first = pane.queue_resize(100, 35);
        let second = pane.queue_resize(110, 40);
        assert_eq!(first.old_size(), (90, 30));
        assert_eq!(second.old_size(), (100, 35));
        let queued = pane
            .pending_resizes()
            .copied()
            .collect::<Vec<_>>();
        assert_eq!(queued, vec![first, second]);
        pane.clear_pending_resizes();
        assert!(!pane.has_pending_resizes());
    }

    pub(super) fn pending_resizes_coalesce_to_the_latest_different_size() {
        let mut pane = pane_with_size(80, 24);
        pane.queue_resize(100, 30);
        let latest = pane.queue_resize(120, 40);

        assert_eq!(pane.take_pending_resize(), Some((latest, false)));
        assert!(!pane.has_pending_resizes());
    }

    pub(super) fn pending_resizes_keep_the_final_resize_after_returning_to_the_start() {
        let mut pane = pane_with_size(80, 24);
        let intermediate = pane.queue_resize(100, 30);
        let final_resize = pane.queue_resize(80, 24);

        assert_eq!(pane.take_pending_resize(), Some((intermediate, true)));
        assert_eq!(
            pane.pending_resizes()
                .copied()
                .collect::<Vec<_>>(),
            vec![final_resize]
        );
        assert_eq!(pane.take_pending_resize(), Some((final_resize, false)));
        assert!(!pane.has_pending_resizes());
    }
}
