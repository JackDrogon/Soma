use std::any::Any;
use std::cell::RefCell;
use std::ffi::{CStr, c_char, c_void};
use std::os::fd::{AsRawFd, OwnedFd};
use std::ptr::NonNull;
use std::rc::Rc;
use std::{mem, ptr};

use bstr::BString;

use crate::app::core::{CoreState, DeferredFree, current_core};
use crate::app::driver::{CoreStep, IoContext};
use crate::app::endpoint::{
    EndpointCloseError, EndpointEvent, EndpointHandle, NativeEndpoint, begin_close_set, poll_close_set,
};
use crate::app::file::{ClientFileEvent, file_cancel, file_read};
use crate::app::server::{marked_pane_state, server_clients};
use crate::app::server_client::server_client_unref;
pub use crate::app::server_client::{Client, ClientTheme, Prompt};
use crate::app::server_fn::{
    server_destroy_pane, server_kill_pane, server_redraw_window, server_redraw_window_borders,
    server_status_session, server_status_window,
};
use crate::command::cmd::{CmdFlow, cmd_mouse_at};
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_find::{FindFlags, cmd_find_from_pane, cmd_find_from_window};
use crate::command::cmd_pipe_pane::{
    OwnedPipePaneRequest, cancel_pipe_pane_request, commit_pipe_pane_request, complete_pipe_pane_request,
    fail_pipe_pane_close,
};
use crate::command::cmd_queue::QueueItemId;
use crate::config::options::{OptionOwner, OptionScope, OptionStore, number as option_number};
use crate::mux::alerts::alerts_queue;
use crate::mux::layout::{layout_assign_pane, layout_fix_panes, layout_floating_pane, layout_init};
use crate::mux::model::{
    ClientFileKey, ClientKey, LayoutNodeKey, ModelHandle, PaneKey, SessionKey, WinLinkKey, WindowKey,
};
pub use crate::mux::session::Session;
use crate::mux::session::session_has;
use crate::mux::spawn::{
    OwnedRespawnRequest, cancel_respawn_request, commit_respawn_request, spawn_editor_finish,
};
use crate::mux::{PaneId, WindowId};
use crate::platform::compat::strtonum::strtonum;
use crate::runtime::deadline::ModeInstance;
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DueDeadline};
use crate::runtime::flow::ResourceEpoch;
use crate::runtime::io::ModelLink;
use crate::runtime::slots::GenerationalSlots;
pub use crate::terminal::grid::Cell;
use crate::terminal::screen::ScreenMode;
pub use crate::terminal::screen::{CursorStyle, Screen};
pub use crate::terminal::style::{FormatTree, StyleLine, StyleRange};
use crate::terminal::style::{Style, pane_scrollbar_style};
use crate::terminal::tty::{tty_default_colours, tty_update_window_offset};
use crate::terminal::tty_keys::MouseEvent;
pub use crate::ui::status::StatusPromptInputCallback;
use crate::ui::status::status_at_line;
use std::collections::{BTreeMap, VecDeque};
use std::ops::Bound;

use crate::command::arguments::Args;
pub use crate::mux::spawn::SpawnEditorState;
pub use crate::terminal::input::InputParser;
use crate::terminal::input::{input_init, input_parse_buffer, input_parse_pane};
use crate::terminal::input_keys::input_key_pane;
use crate::terminal::screen_write::{screen_write_clear_dirty, screen_write_stop_sync};
pub use crate::ui::menu::MenuState;
use crate::ui::menu::{menu_destroy, menu_resize};
use crate::ui::prompt::PromptCallbacks;
pub use crate::ui::prompt::{PromptCreateOptions, PromptKeyResult, PromptKind};
use crate::ui::prompt::{
    prompt_closed, prompt_create, prompt_incremental_start, prompt_key, prompt_mouse, prompt_set_options,
    prompt_update,
};
use crate::ui::screen_redraw::redraw_invalidate_scene;

use crate::control::control_write_output;
use crate::events::{Notification, NotificationData, events_fire};

use crate::app::log::LogBytes;
use crate::app::server::{server_check_marked, server_clear_marked};
use crate::app::tmux::clean_name;
use crate::platform::xmalloc::xstrdup;
use crate::terminal::colour::{AnsiColour, Colour, ColourPalette};
use crate::ui::prompt::prompt_type_string;
use crate::ui::window_copy::{window_copy_mode, window_view_mode};

mod focus;
mod geometry;
mod layout_types;
mod order;
mod pane;
mod selection;
mod state;
mod types;
mod zoom;

pub use appearance::*;
pub(crate) use close::*;
pub(crate) use dispatch::*;
pub use focus::*;
pub use geometry::*;
pub use input::*;
pub use io::*;
pub use layout_types::*;
pub use lifecycle::*;
pub use links::*;
pub use mode::*;
pub(crate) use mode_dispatch::*;
pub use mode_stack::*;
pub use mode_state::*;
pub use notifications::*;
pub use order::*;
pub use pane::*;
pub use pane_lifecycle::*;
pub use prompt::*;
pub(crate) use respawn::*;
pub use scrollbar::*;
pub use search::*;
pub use selection::*;
pub use state::*;
pub use theme::*;
pub use types::*;
pub use zoom::*;

fn allocate_owner_deadline_order(model: ModelHandle) -> DeadlineDispatchOrder {
    // SAFETY: a model handle is only used while its owning core is live on the role thread.
    unsafe {
        model
            .allocate_deadline_order()
            .unwrap_or_else(|_| crate::fatalx!("out of memory"))
    }
}

macro_rules! c_string_slice {
    ($value:expr) => {
        CStr::from_ptr($value).to_bytes()
    };
}
mod appearance;
mod close;
mod dispatch;
mod input;
mod io;
mod lifecycle;
mod links;
mod mode;
mod mode_dispatch;
mod mode_stack;
mod mode_state;
mod notifications;
mod pane_lifecycle;
mod prompt;
mod respawn;
mod scrollbar;
mod search;
mod theme;

pub use crate::config::key_string::Key;
use crate::config::key_string::KeyType;
use crate::platform::fnmatch;
pub use crate::platform::libc_bindings::{
    FIONREAD, INT_MAX, REG_EXTENDED, REG_ICASE, TIOCSWINSZ, UINT_MAX, regex_t, timeval, winsize,
};
use crate::platform::libc_bindings::{gethostname, gettimeofday, ioctl, regcomp, regexec, regfree, strcasecmp};

#[cfg(test)]
pub(super) mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    struct TestMode {
        screen: Screen,
    }

    impl ModeStateScreen for TestMode {
        fn mode_screen(&mut self) -> NonNull<Screen> {
            NonNull::from(&mut self.screen)
        }
    }

    fn test_mode_init(_context: &mut ModeCtx<'_>, _arguments: ModeInitArgs<'_>) -> bool {
        unreachable!("test mode entries install their state directly")
    }

    fn test_mode_free(_context: &mut ModeCtx<'_>, _args: ()) {}

    static TEST_MODE_DESCRIPTOR: WindowModeDescriptor =
        WindowModeDescriptor::native(c"test-mode", None, 0, test_mode_init, test_mode_free);

    struct FormatQueryingMode {
        screen: Screen,
        formats_seen: bool,
    }

    impl ModeStateScreen for FormatQueryingMode {
        fn mode_screen(&mut self) -> NonNull<Screen> {
            NonNull::from(&mut self.screen)
        }
    }

    unsafe fn format_querying_mode_init(context: &mut ModeCtx<'_>, _arguments: ModeInitArgs<'_>) -> bool {
        let pane = context.pane();
        drop(context.install_state(
            FormatQueryingMode {
                screen: Screen::default(),
                formats_seen: false,
            },
            false,
        ));

        let model = (*pane).model();
        let _tree = crate::format::FormatTree::new_with_defaults(
            model,
            None,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            pane,
        );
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
            0,
            format_querying_mode_init,
            test_mode_free,
        );
        descriptor.formats = Some(format_querying_mode_formats);
        descriptor
    };

    struct ReentrantMode {
        screen: Screen,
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
        fn mode_screen(&mut self) -> NonNull<Screen> {
            NonNull::from(&mut self.screen)
        }
    }

    impl Drop for ReentrantMode {
        fn drop(&mut self) {
            self.record("removed-drop");
        }
    }

    unsafe fn reentrant_mode_free(context: &mut ModeCtx<'_>, _args: ()) {
        let state = context.state::<ReentrantMode>();
        let mut state = state.borrow_mut();
        state.nested_updates += 1;
        state.record("free");
    }

    unsafe fn reentrant_mode_resize(context: &mut ModeCtx<'_>, (_width, _height): (u32, u32)) {
        let state = context.state::<ReentrantMode>();
        let mut state = state.borrow_mut();
        state.nested_updates += 1;
        state.record("nested-resize");
    }

    unsafe fn reentrant_mode_update(context: &mut ModeCtx<'_>, _args: ()) {
        {
            let state = context.state::<ReentrantMode>();
            let mut state = state.borrow_mut();
            state.nested_updates += 1;
            state.record("update-start");
        }
        window_pane_resize(context.pane(), 81, 25);
        let state = context.state::<ReentrantMode>();
        let mut state = state.borrow_mut();
        state.nested_updates += 1;
        state.record("update-end");
    }

    unsafe fn reentrant_mode_key(context: &mut ModeCtx<'_>, _arguments: ModeKeyArgs<'_>) {
        {
            let state = context.state::<ReentrantMode>();
            let mut state = state.borrow_mut();
            state.nested_updates += 1;
            state.record("key-start");
        }
        window_pane_reset_mode(context.pane());
        let state = context.state::<ReentrantMode>();
        let mut state = state.borrow_mut();
        state.nested_updates += 1;
        state.record("key-end");
        assert_eq!(state.nested_updates, 6);
    }

    static REENTRANT_MODE_DESCRIPTOR: WindowModeDescriptor = {
        let mut descriptor =
            WindowModeDescriptor::native(c"reentrant-test-mode", None, 0, test_mode_init, reentrant_mode_free);
        descriptor.resize = Some(reentrant_mode_resize);
        descriptor.update = Some(reentrant_mode_update);
        descriptor.key = Some(reentrant_mode_key);
        descriptor
    };

    struct NextMode {
        screen: Screen,
        events: Rc<RefCell<Vec<&'static str>>>,
    }

    impl ModeStateScreen for NextMode {
        fn mode_screen(&mut self) -> NonNull<Screen> {
            NonNull::from(&mut self.screen)
        }
    }

    unsafe fn next_mode_resize(context: &mut ModeCtx<'_>, (_width, _height): (u32, u32)) {
        let state = context.state::<NextMode>();
        let state = state.borrow();
        state
            .events
            .borrow_mut()
            .push("next-resize");
    }

    static NEXT_MODE_DESCRIPTOR: WindowModeDescriptor = {
        let mut descriptor =
            WindowModeDescriptor::native(c"next-test-mode", None, 0, test_mode_init, test_mode_free);
        descriptor.resize = Some(next_mode_resize);
        descriptor
    };

    fn pane_with_size(width: u32, height: u32) -> Pane {
        let mut pane = Pane::empty();
        pane.sx = width;
        pane.sy = height;
        pane
    }

    /// Marks a hand-inserted mode as initialized, as `window_pane_set_mode` does after init.
    fn mark_mode_initialized(pane: &mut Pane, id: ModeId) {
        let entry = pane
            .mode_entries
            .get_mut(&id)
            .expect("test mode entry disappeared");
        entry.initialized = true;
    }

    pub(super) fn mode_init_installs_state_before_reentrant_format_query() {
        let core = crate::app::core::test_core();
        let model = core.handle();
        let mut window_owner = Box::new(window_empty());
        window_owner.model = Some(model);
        window_owner
            .layout
            .model = Some(model);
        window_owner.id = WindowId::new(79);
        let window_pointer = ptr::from_mut(window_owner.as_mut());
        let mut pane_owner = Box::new(pane_with_size(80, 24));
        pane_owner.model = Some(model);
        pane_owner.id = PaneId::new(79);
        let pane_pointer = ptr::from_mut(pane_owner.as_mut());

        unsafe {
            let window_key = model.with_registry(|registry| {
                registry
                    .try_insert_window(window_owner)
                    .unwrap_or_else(|_| panic!("window fixture registration failed"))
            });
            (*window_pointer).key = Some(window_key);
            (*pane_pointer).set_window(&*window_pointer);
            let pane_key = model.with_registry(|registry| {
                registry
                    .try_insert_pane(pane_owner)
                    .unwrap_or_else(|_| panic!("pane fixture registration failed"))
            });
            (*pane_pointer).key = Some(pane_key);
            (*window_pointer)
                .panes
                .push(pane_key);
            (*window_pointer).set_active(Some(&*pane_pointer));

            let id = (*pane_pointer).insert_mode_entry(
                0,
                new_mode_entry(
                    &*pane_pointer,
                    None,
                    &FORMAT_QUERYING_MODE_DESCRIPTOR,
                    model
                        .allocate_mode_instance()
                        .expect("test mode identity exhausted"),
                ),
            );
            let initialized = core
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
            let formats_seen = core
                .with_mode(id, |context| {
                    let state = context.state::<FormatQueryingMode>();
                    let formats_seen = state
                        .borrow()
                        .formats_seen;
                    formats_seen
                })
                .expect("initialized mode disappeared");
            assert!(formats_seen);

            assert_eq!((*pane_pointer).remove_mode_from_stack(0), id);
            drop((*pane_pointer).take_mode_entry(id));
        }
    }

    pub(super) fn self_removing_mode_keeps_nested_dispatch_and_teardown_order() {
        let core = crate::app::core::test_core();
        let model = core.handle();
        let mut window_owner = Box::new(window_empty());
        window_owner.model = Some(model);
        window_owner
            .layout
            .model = Some(model);
        window_owner.id = WindowId::new(80);
        let window_pointer = window_owner.as_mut() as *mut Window;
        let window_key = core.with_registry_mut(|registry| {
            let key = registry
                .try_insert_window(window_owner)
                .unwrap_or_else(|_| panic!("window fixture registration failed"));
            registry
                .window_mut(key)
                .expect("registered window disappeared")
                .key = Some(key);
            assert_eq!(registry.pin_window(key), Ok(1));
            key
        });
        // Pane and mode screens are initialised, as in a real pane, because the
        // nested resize reaches them; initialising reads `extended-keys`.
        let extended_keys =
            crate::config::options::OptionDef::find(b"extended-keys").expect("extended-keys is a known option");
        let state = unsafe { model.state() };
        state
            .global_options()
            .borrow_mut()
            .set_default(extended_keys);
        let mut pane_owner = Box::new(pane_with_size(80, 24));
        pane_owner
            .base
            .init(80, 24, 0);
        pane_owner.model = Some(model);
        pane_owner.id = PaneId::new(80);
        unsafe { pane_owner.set_window(&*window_pointer) };
        let pane_pointer = pane_owner.as_mut() as *mut Pane;
        let pane_key = core.with_registry_mut(|registry| {
            let key = registry
                .try_insert_pane(pane_owner)
                .unwrap_or_else(|_| panic!("pane fixture registration failed"));
            registry
                .pane_mut(key)
                .expect("registered pane disappeared")
                .key = Some(key);
            key
        });
        let events = Rc::new(RefCell::new(Vec::new()));

        unsafe {
            let window = &mut *window_pointer;
            window
                .panes
                .push(pane_key);
            window.set_active(Some(&*pane_pointer));

            // Real modes draw on an initialised screen; a pane resize reaches it.
            let mut next_screen = Screen::default();
            next_screen.init(80, 24, 0);
            let next_id = (*pane_pointer).insert_mode_entry(
                0,
                new_mode_entry(
                    &*pane_pointer,
                    None,
                    &NEXT_MODE_DESCRIPTOR,
                    model
                        .allocate_mode_instance()
                        .expect("test mode identity exhausted"),
                ),
            );
            let next_state = NextMode {
                screen: next_screen,
                events: Rc::clone(&events),
            };
            let next_state = core
                .with_mode(next_id, |context| context.install_state(next_state, false))
                .expect("next mode disappeared during state installation");
            drop(next_state);
            mark_mode_initialized(&mut *pane_pointer, next_id);
            let mut current_screen = Screen::default();
            current_screen.init(80, 24, 0);
            let current_id = (*pane_pointer).insert_mode_entry(
                0,
                new_mode_entry(
                    &*pane_pointer,
                    None,
                    &REENTRANT_MODE_DESCRIPTOR,
                    model
                        .allocate_mode_instance()
                        .expect("test mode identity exhausted"),
                ),
            );
            let current_state = ReentrantMode {
                screen: current_screen,
                events: Rc::clone(&events),
                nested_updates: 0,
            };
            let current_state = core
                .with_mode(current_id, |context| context.install_state(current_state, false))
                .expect("current mode disappeared during state installation");
            drop(current_state);
            mark_mode_initialized(&mut *pane_pointer, current_id);
            assert!(core.with_registry(|registry| {
                registry
                    .pane(current_id.pane)
                    .expect("mode pane disappeared")
                    .mode_entries
                    .contains_key(&current_id)
            }));
            model
                .state()
                .with_mode(current_id, |mode| mode.update());
            model
                .state()
                .with_mode(current_id, |mode| {
                    mode.key(ModeKeyArgs {
                        client: None,
                        session: None,
                        winlink: None,
                        key: Key::NONE,
                        mouse: None,
                    })
                });

            assert_eq!((*pane_pointer).current_mode_id(), Some(next_id));
            assert!(!core.with_registry(|registry| {
                registry
                    .pane(current_id.pane)
                    .expect("mode pane disappeared")
                    .mode_entries
                    .contains_key(&current_id)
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

            window_pane_reset_mode(pane_pointer);
        }

        assert_eq!(
            unsafe { model.with_registry(|registry| registry.window_usage(window_key)) },
            Some(crate::mux::model::WindowUsage {
                links: 0,
                pins: 1,
            }),
        );
    }

    pub(super) fn public_indexes_keep_id_order_and_detach_before_storage() {
        let core = crate::app::core::test_core();
        let model = core.handle();
        let mut first = Box::new(window_empty());
        first.model = Some(model);
        first.id = WindowId::new(4);
        let first_pointer = first.as_mut() as *mut Window;
        let first_key = unsafe {
            model.with_registry(|registry| {
                registry
                    .try_insert_window(first)
                    .unwrap_or_else(|_| panic!("first window registration failed"))
            })
        };
        let mut second = Box::new(window_empty());
        second.model = Some(model);
        second.id = WindowId::new(9);
        let second_pointer = second.as_mut() as *mut Window;
        let second_key = unsafe {
            model.with_registry(|registry| {
                registry
                    .try_insert_window(second)
                    .unwrap_or_else(|_| panic!("second window registration failed"))
            })
        };

        unsafe {
            (*first_pointer).key = Some(first_key);
            (*second_pointer).key = Some(second_key);
            assert!(windows_insert(first_pointer).is_null());
            assert!(windows_insert(second_pointer).is_null());
            assert_eq!(windows_first(), first_pointer);
            assert_eq!(windows_next(first_pointer), second_pointer);
            assert_eq!(window_find_by_id(&core, WindowId::new(4)), first_pointer);

            windows_remove(first_pointer);
            assert!(window_find_by_id(&core, WindowId::new(4)).is_null());
            assert!(model.with_registry(|registry| {
                registry
                    .window_storage(first_key)
                    .is_some()
            }));
        }

        let mut pane = Box::new(Pane::empty());
        pane.model = Some(model);
        pane.id = PaneId::new(7);
        let pane_pointer = pane.as_mut() as *mut Pane;
        let pane_key = unsafe {
            model.with_registry(|registry| {
                registry
                    .try_insert_pane(pane)
                    .unwrap_or_else(|_| panic!("pane registration failed"))
            })
        };
        unsafe {
            (*pane_pointer).key = Some(pane_key);
            assert!(window_pane_tree_insert(pane_pointer).is_null());
            assert_eq!(window_pane_find_by_id(&core, PaneId::new(7)), pane_pointer);
            window_pane_tree_remove(pane_pointer);
            assert!(window_pane_find_by_id(&core, PaneId::new(7)).is_null());
            assert!(model.with_registry(|registry| {
                registry
                    .pane(pane_key)
                    .is_some()
            }));
        }
    }

    pub(super) fn pane_screen_uses_only_initialized_modes_in_stack_order() {
        let owner = Box::new(crate::app::core::CoreState::new());
        let model = owner.handle();
        let mut pane = Box::new(Pane::empty());
        pane.model = Some(model);
        let pane_pointer = Box::as_mut(&mut pane) as *mut Pane;
        let pane_key = unsafe {
            model.with_registry(|registry| {
                registry
                    .try_insert_pane(pane)
                    .unwrap_or_else(|_| panic!("pane fixture insertion failed"))
            })
        };

        unsafe {
            (*pane_pointer).key = Some(pane_key);
            let base_screen = ptr::from_ref(&(*pane_pointer).base).cast_mut();
            assert_eq!((*pane_pointer).screen(), base_screen);

            let previous_id = (*pane_pointer).insert_mode_entry(
                0,
                new_mode_entry(
                    &*pane_pointer,
                    None,
                    &TEST_MODE_DESCRIPTOR,
                    model
                        .allocate_mode_instance()
                        .expect("test mode identity exhausted"),
                ),
            );
            let previous_state = TestMode {
                screen: Screen::default(),
            };
            let previous_state = owner
                .with_mode(previous_id, |context| context.install_state(previous_state, false))
                .expect("previous mode disappeared during state installation");
            let previous_screen = ptr::from_mut(&mut (*previous_state.as_ptr()).screen);
            drop(previous_state);
            mark_mode_initialized(&mut *pane_pointer, previous_id);
            assert_eq!((*pane_pointer).screen(), previous_screen);

            let initializing_id = (*pane_pointer).insert_mode_entry(
                0,
                new_mode_entry(
                    &*pane_pointer,
                    None,
                    &TEST_MODE_DESCRIPTOR,
                    model
                        .allocate_mode_instance()
                        .expect("test mode identity exhausted"),
                ),
            );
            let initializing_state = TestMode {
                screen: Screen::default(),
            };
            let initializing_state = owner
                .with_mode(initializing_id, |context| context.install_state(initializing_state, false))
                .expect("initializing mode disappeared during state installation");
            let initializing_screen = ptr::from_mut(&mut (*initializing_state.as_ptr()).screen);
            drop(initializing_state);
            assert_eq!((*pane_pointer).screen(), previous_screen);

            mark_mode_initialized(&mut *pane_pointer, initializing_id);
            assert_eq!((*pane_pointer).screen(), initializing_screen);

            let removed_initializing_id = (*pane_pointer).remove_mode_from_stack(0);
            assert_eq!(removed_initializing_id, initializing_id);
            assert_eq!((*pane_pointer).screen(), previous_screen);
            drop((*pane_pointer).take_mode_entry(removed_initializing_id));

            let removed_previous_id = (*pane_pointer).remove_mode_from_stack(0);
            assert_eq!(removed_previous_id, previous_id);
            assert_eq!((*pane_pointer).screen(), base_screen);
            drop((*pane_pointer).take_mode_entry(removed_previous_id));
            let pane = model.with_registry(|registry| {
                registry
                    .unpin_pane(pane_key)
                    .expect("failed to release test pane pin");
                registry
                    .remove_pane(pane_key)
                    .expect("pane removal failed")
            });
            drop(pane);
        }
    }

    pub(super) fn pending_pane_keeps_destroyed_window_storage_but_not_identity() {
        let owner = Box::new(crate::app::core::CoreState::new());
        let model = owner.handle();
        let mut root = Box::new(window_empty());
        unsafe {
            root.model = Some(model);
            root.layout
                .model = Some(model);
            // The fixture tree has no parent to copy the definition from, so add it from the table.
            let definition = crate::config::options::OptionDef::find(b"pane-base-index")
                .expect("pane-base-index is a known option");
            root.options
                .set_default(definition);
            root.options
                .set_number(b"pane-base-index", 7);
            let window_ptr = Box::as_mut(&mut root) as *mut Window;
            let window_key = model.with_registry(|registry| {
                registry
                    .try_insert_window(root)
                    .unwrap_or_else(|_| panic!("window fixture insertion failed"))
            });
            (*window_ptr).key = Some(window_key);

            let mut pane = Box::new(Pane::empty());
            pane.model = Some(model);
            pane.set_window(&*window_ptr);
            let pane_ptr = Box::as_mut(&mut pane) as *mut Pane;
            let pane_key = model.with_registry(|registry| {
                registry
                    .try_insert_pane(pane)
                    .unwrap_or_else(|_| panic!("pane fixture insertion failed"))
            });
            (*pane_ptr).key = Some(pane_key);
            (*pane_ptr).options = Box::new(OptionStore::new(Some(OptionScope::WINDOW)));
            let selection =
                |window: &Window| [window.active(), window.modal(), window.modal_last(), window.was_zoomed()];

            {
                let window = &mut *window_ptr;
                let pane = &*pane_ptr;
                window.set_active(Some(pane));
                window.set_modal(Some(pane));
                window.set_modal_last(Some(pane));
                window.set_was_zoomed(Some(pane));
                assert_eq!(selection(window), [pane_ptr; 4]);
                window.destroyed = true;
            }
            let retained =
                model.with_registry(|registry| registry.take_destroyed_window_if_orphaned(window_key));
            assert!(matches!(retained, Ok(None)));
            assert!(model.with_registry(|registry| {
                registry
                    .window(window_key)
                    .is_none()
            }));
            let retained = model.with_registry(|registry| {
                registry
                    .window_storage(window_key)
                    .unwrap() as *const Window
            });
            assert_eq!(retained, window_ptr.cast_const());
            assert_eq!((*pane_ptr).window(), window_ptr);
            assert_eq!(
                option_number(model.state(), OptionOwner::Pane((*pane_ptr).model_key()), b"pane-base-index"),
                7
            );
            {
                let window = &mut *window_ptr;
                // Selection resolves independently of pane-list membership during teardown.
                assert_eq!(selection(window), [pane_ptr; 4]);

                window.set_active(None);
                window.set_modal(None);
                window.set_modal_last(None);
                window.set_was_zoomed(None);
                assert_eq!(selection(window), [ptr::null_mut(); 4]);
            }

            let pane = model.with_registry(|registry| {
                registry
                    .unpin_pane(pane_key)
                    .expect("failed to release test pane pin");
                registry
                    .remove_pane(pane_key)
                    .unwrap()
            });
            drop(pane);
            let removed = model.with_registry(|registry| registry.take_destroyed_window_if_orphaned(window_key));
            drop(
                removed
                    .expect("window storage removal failed")
                    .expect("window must be orphaned"),
            );
            assert!(model.with_registry(|registry| {
                registry
                    .window_storage(window_key)
                    .is_none()
            }));
        }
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
