use crate::command::CommandBorrow;
use crate::ui::mode::ModeCtx;
use crate::ui::mode::descriptor::{ModeCommandArgs, ModeInitArgs, ModeKeyArgs, ModeProbe};

/// Stack-only initializer selected by the command layer, never stored in UI state.
pub(crate) type ModeInitCallback =
    for<'root, 'args> fn(CommandBorrow<'_>, &mut ModeCtx<'root>, ModeInitArgs<'args>) -> bool;

/// Command handler whose argument borrow is independent of the mode's root lifetime.
pub(crate) type ModeCommandCallback =
    for<'root, 'args> fn(CommandBorrow<'_>, &mut ModeCtx<'root>, ModeCommandArgs<'args>);
/// Key handler whose mouse-event borrow lasts only for the current dispatch.
pub(crate) type ModeKeyCallback =
    for<'root, 'args> fn(CommandBorrow<'_>, &mut ModeCtx<'root>, ModeKeyArgs<'args>);

mod selection {
    use super::*;
    use crate::command::interaction::mode::{buffer, client, clock, panes, switch, tree};
    use crate::ui::mode::ModeKind;

    /// Selects the initializer before entering UI-owned stack storage.
    pub(crate) fn init_callback(kind: ModeKind) -> ModeInitCallback {
        match kind {
            ModeKind::Copy => crate::command::interaction::mode::copy::mode::window_copy_init,
            ModeKind::View => {
                |_, context, args| crate::ui::mode::copy::mode::window_copy_view_init(context, args)
            }
            ModeKind::Tree => tree::window_tree_init,
            ModeKind::Client => client::window_client_init,
            ModeKind::Buffer => buffer::window_buffer_init,
            ModeKind::Customize => crate::command::interaction::mode::customize::window_customize_init,
            ModeKind::Switch => switch::window_switch_init,
            ModeKind::Clock => clock::window_clock_init,
            ModeKind::Panes => panes::window_panes_init,
            ModeKind::Probe(_) => |_, _, _| unreachable!("fixture initialization is supplied by the witness"),
        }
    }

    /// Selects input behavior independently of the UI-owned presentation callbacks.
    pub(crate) fn key_callback(kind: ModeKind) -> Option<ModeKeyCallback> {
        use crate::command::interaction::mode::customize;
        match kind {
            ModeKind::Copy | ModeKind::View => None,
            ModeKind::Tree => Some(tree::window_tree_mode_key),
            ModeKind::Client => Some(client::window_client_mode_key),
            ModeKind::Buffer => Some(buffer::window_buffer_mode_key),
            ModeKind::Customize => Some(customize::window_customize_mode_key),
            ModeKind::Switch => Some(switch::window_switch_mode_key),
            ModeKind::Clock => Some(clock::window_clock_key),
            ModeKind::Panes => Some(panes::window_panes_mode_key),
            ModeKind::Probe(probe) => probe_key::key(probe),
        }
    }

    /// Only copy/view modes accept the `send-keys -X` command language.
    pub(crate) fn command_callback(kind: ModeKind) -> Option<ModeCommandCallback> {
        match kind {
            ModeKind::Copy | ModeKind::View => {
                Some(crate::command::interaction::mode::copy::commands::window_copy_mode_command)
            }
            ModeKind::Tree
            | ModeKind::Client
            | ModeKind::Buffer
            | ModeKind::Customize
            | ModeKind::Switch
            | ModeKind::Clock
            | ModeKind::Panes
            | ModeKind::Probe(_) => None,
        }
    }
}

pub(crate) use selection::{command_callback, init_callback, key_callback};

/// Runs the optional key handler without retaining an entry-store borrow.
pub(crate) fn key(command: CommandBorrow<'_>, context: &mut ModeCtx<'_>, arguments: ModeKeyArgs<'_>) {
    if let Some(callback) = key_callback(context.kind()) {
        callback(command, context, arguments);
    }
}

/// Runs the optional mode command handler without retaining an entry-store borrow.
pub(crate) fn command(command: CommandBorrow<'_>, context: &mut ModeCtx<'_>, arguments: ModeCommandArgs<'_>) {
    if let Some(callback) = command_callback(context.kind()) {
        callback(command, context, arguments);
    }
}

/// Outside command's test build no fixture key handler is dispatched. The probe itself may still be inhabited (ui's
/// test support can be on in the same build), so it is not destructured.
#[cfg(not(any(test, feature = "test-support")))]
mod probe_key {
    use super::{ModeKeyCallback, ModeProbe};

    /// No fixture key handler outside the test build.
    pub(super) fn key(_: ModeProbe) -> Option<ModeKeyCallback> {
        None
    }
}

/// Test fixtures carry their own key handler, stored type-erased by ui.
#[cfg(any(test, feature = "test-support"))]
mod probe_key {
    use super::{ModeKeyCallback, ModeProbe};

    /// The fixture's key handler, if it set one.
    ///
    /// # Panics
    /// Panics if the fixture's key is not a [`ModeKeyCallback`]: dispatching nothing would silently drop the test's
    /// observation.
    pub(super) fn key(probe: ModeProbe) -> Option<ModeKeyCallback> {
        let key = probe
            .fixture()
            .key()?;
        let Some(callback) = key.downcast_ref::<ModeKeyCallback>() else {
            panic!("mode fixture key without a command key handler");
        };
        Some(*callback)
    }
}

#[cfg(test)]
mod tests {
    use super::{command_callback, key_callback};
    use crate::command::interaction::mode::entry::ModeEntry;
    use crate::command::test_support::CommandFixture;
    use crate::emulator::screen::Screen;
    use crate::format::test_support::format_tree;
    use crate::kernel::geometry::Size;
    use crate::kernel::key::Key;
    use crate::kernel::mux_id::WindowId;
    use crate::kernel::owners::WindowUsage;
    use crate::mux::test_support;
    use crate::mux::test_support::{model_registry, pane, pane_records_mut, window};
    use crate::server::layout_fix::resize_pane;
    use crate::ui::mode::copy::{WINDOW_COPY_MODE, WINDOW_VIEW_MODE};
    use crate::ui::mode::descriptor::ModeKeyArgs;
    use crate::ui::mode::descriptor::probe::ModeFixture;
    use crate::ui::mode::id::ModeId;
    use crate::ui::mode::panes::WindowPanesFlags;
    use crate::ui::mode::test_support::test_mode_free;
    use crate::ui::mode::{ModeCtx, ModeKind, Modes};
    use crate::ui::test_support as U;
    use crate::ui::test_support::mode_state::ModeStateScreen;
    use std::cell::RefCell;
    use std::rc::Rc;

    struct ReentrantMode {
        // VIEW callbacks have no root; this witness retains only its own test environment.
        core: std::rc::Weak<CommandFixture>,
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
        let state = context.state::<ReentrantMode>();
        let root = state
            .borrow()
            .core
            .clone();
        let core = root
            .upgrade()
            .unwrap();
        {
            let state = context.state::<ReentrantMode>();
            let mut state = state.borrow_mut();
            state.nested_updates += 1;
            state.record("update-start");
        }
        resize_pane(
            core.server_borrow(),
            context.pane_key(),
            Size {
                width: 81,
                height: 25,
            },
        );
        let state = context.state::<ReentrantMode>();
        let mut state = state.borrow_mut();
        state.nested_updates += 1;
        state.record("update-end");
    }

    fn reentrant_mode_key(
        command: crate::command::CommandBorrow<'_>,
        context: &mut ModeCtx<'_>,
        _arguments: ModeKeyArgs<'_>,
    ) {
        {
            let state = context.state::<ReentrantMode>();
            let mut state = state.borrow_mut();
            state.nested_updates += 1;
            state.record("key-start");
        }
        crate::server::pane_mode::reset_pane(command.server(), context.pane_key());
        let state = context.state::<ReentrantMode>();
        let mut state = state.borrow_mut();
        state.nested_updates += 1;
        state.record("key-end");
        assert_eq!(state.nested_updates, 6);
    }

    static REENTRANT_MODE_KEY: crate::command::interaction::mode::dispatch::ModeKeyCallback = reentrant_mode_key;

    static REENTRANT_MODE_DESCRIPTOR: ModeFixture = {
        let mut mode = ModeFixture::new(
            &REENTRANT_MODE_DESCRIPTOR,
            "reentrant-test-mode",
            WindowPanesFlags::empty(),
            reentrant_mode_free,
        );
        mode.set_resize(Some(reentrant_mode_resize));
        mode.set_update(Some(reentrant_mode_update));
        mode.set_key(&REENTRANT_MODE_KEY);
        mode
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

    static NEXT_MODE_DESCRIPTOR: ModeFixture = {
        let mut mode =
            ModeFixture::new(&NEXT_MODE_DESCRIPTOR, "next-test-mode", WindowPanesFlags::empty(), test_mode_free);
        mode.set_resize(Some(next_mode_resize));
        mode
    };

    /// Marks a hand-inserted mode as initialized, as `Modes::set_pane` does after init.
    fn mark_mode_initialized(core: &CommandFixture, id: ModeId) {
        core.ui_borrow()
            .with_pane_ui_mut(id.pane(), |pane| {
                let entry = U::pane_ui::mode_entry_mut(pane, id).expect("test mode entry disappeared");
                U::mode_entry::finish_initialization(entry);
            })
            .unwrap();
    }

    #[test]
    fn self_removing_mode_keeps_nested_dispatch_and_teardown_order() {
        let core = crate::command::test_support::test_core();
        let ui = core.ui_borrow();
        let mux = core.mux_borrow();
        let window_owner = test_support::window(mux, Size::default());
        let window_key = mux.with_registry_mut(|registry| {
            let key = model_registry::insert_window(registry, window_owner);
            window::bind(
                registry
                    .window_mut(key)
                    .expect("registered window disappeared"),
                WindowId::new(80),
                key,
            );
            assert_eq!(model_registry::pin_window(registry, key), Ok(1));
            key
        });
        // Pane and mode screens are initialised, as in a real pane, because the
        // nested resize reaches them; initialising reads `extended-keys`.
        let extended_keys =
            crate::config::options::OptionDef::find(b"extended-keys").expect("extended-keys is a known option");
        let globals = mux.globals();
        globals
            .global_options()
            .borrow_mut()
            .set_default(extended_keys, None);
        let settings = crate::mux::emulator_settings::default_emulator_settings().window_defaults;
        let (pane_owner, mut screens, resize_order, _) = pane::new(mux, window_key, 80, 24, settings);
        screens
            .base_mut()
            .init(ui.screen_resources(), 80, 24, 0);
        let pane_key = mux.with_registry_and_pane_process_and_screens_mut(|registry, processes, records| {
            let key = pane_records_mut::create_pane(registry, pane_owner);
            records
                .register(key, screens)
                .unwrap();
            use crate::process::PaneProcessRecord;
            let mut record = PaneProcessRecord::default();
            record
                .io_mut()
                .set_resize_deadline_order(resize_order);
            processes
                .register(key, record)
                .unwrap();
            key
        });
        let pane_uis = ui.panes();
        pane_uis.register(pane_key);
        let events = Rc::new(RefCell::new(Vec::new()));

        {
            mux.with_registry_mut(|registry| {
                crate::mux::test_support::pane_records_mut::insert_pane_order(
                    registry,
                    window_key,
                    pane_key,
                    None,
                    Default::default(),
                );
                window::set_active_key(
                    registry
                        .window_mut(window_key)
                        .unwrap(),
                    Some(pane_key),
                );
            });
            // Real modes draw on an initialised screen; a pane resize reaches it.
            let mut next_screen = Screen::default();
            next_screen.init(ui.screen_resources(), 80, 24, 0);
            let next_instance = U::ui_borrow::new_mode_instance(ui);
            let entry = mux.with_registry(|registry| {
                let pane = registry
                    .pane(pane_key)
                    .unwrap();
                U::mode_entry::new(pane, None, NEXT_MODE_DESCRIPTOR.descriptor(), next_instance)
            });
            let next_id = ui
                .with_pane_ui_mut(pane_key, |ui| U::pane_ui::insert_mode_entry(ui, 0, entry))
                .unwrap();
            let next_state = NextMode {
                screen: Some(Box::new(next_screen)),
                events: Rc::clone(&events),
            };
            let next_state = Modes::new(ui)
                .with_mode(next_id, |context| context.install_state(next_state, false))
                .expect("next mode disappeared during state installation");
            drop(next_state);
            mark_mode_initialized(&core, next_id);
            let mut current_screen = Screen::default();
            current_screen.init(ui.screen_resources(), 80, 24, 0);
            let current_instance = U::ui_borrow::new_mode_instance(ui);
            let entry = mux.with_registry(|registry| {
                let pane = registry
                    .pane(pane_key)
                    .unwrap();
                U::mode_entry::new(pane, None, REENTRANT_MODE_DESCRIPTOR.descriptor(), current_instance)
            });
            let current_id = ui
                .with_pane_ui_mut(pane_key, |ui| U::pane_ui::insert_mode_entry(ui, 0, entry))
                .unwrap();
            let current_state = ReentrantMode {
                core: std::rc::Rc::downgrade(&core.shared_state()),
                screen: Some(Box::new(current_screen)),
                events: Rc::clone(&events),
                nested_updates: 0,
            };
            let current_state = Modes::new(ui)
                .with_mode(current_id, |context| context.install_state(current_state, false))
                .expect("current mode disappeared during state installation");
            drop(current_state);
            mark_mode_initialized(&core, current_id);
            assert!(
                ui.with_pane_ui(current_id.pane(), |ui| U::pane_ui::find_mode_entry(ui, current_id).is_some())
                    .unwrap()
            );
            Modes::new(ui).with_mode(current_id, |mode| mode.update());
            Modes::new(ui).with_mode(current_id, |mode| {
                crate::command::interaction::mode::dispatch::key(
                    core.command_borrow(),
                    mode,
                    ModeKeyArgs {
                        client: None,
                        key: Key::NONE,
                        mouse: None,
                    },
                )
            });

            assert_eq!(
                ui.with_pane_ui(pane_key, |ui| ui.current_mode_id())
                    .unwrap(),
                Some(next_id)
            );
            assert!(
                !ui.with_pane_ui(current_id.pane(), |ui| U::pane_ui::find_mode_entry(ui, current_id).is_some())
                    .unwrap()
            );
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

            crate::server::pane_mode::reset_pane(core.server_borrow(), pane_key);
        }

        assert_eq!(
            mux.with_registry(|registry| registry.window_usage(window_key)),
            Some(WindowUsage {
                links: 0,
                pins: 1,
            }),
        );
    }

    /// Input capabilities remain optional; copy/view presentation dispatch still uses live state and options.
    #[test]
    fn dispatch_preserves_optional_mode_capabilities() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        for kind in [
            ModeKind::Copy,
            ModeKind::View,
            ModeKind::Tree,
            ModeKind::Client,
            ModeKind::Buffer,
            ModeKind::Customize,
            ModeKind::Switch,
            ModeKind::Clock,
            ModeKind::Panes,
        ] {
            let copy_or_view = matches!(kind, ModeKind::Copy | ModeKind::View);
            assert_eq!(key_callback(kind).is_some(), !copy_or_view);
            assert_eq!(command_callback(kind).is_some(), copy_or_view);
        }

        for descriptor in [&WINDOW_COPY_MODE, &WINDOW_VIEW_MODE] {
            use crate::format::{FormatTag, FormatTree};
            use crate::language::Args;

            let core = crate::command::test_support::test_core();
            crate::config::test_support::install_non_command_defaults(
                core.mux_borrow()
                    .globals(),
            );
            let (window, pane, _) = crate::command::test_support::root::split_window(&core, 80, 24);
            let mut arguments = Args::default();
            assert!(ModeEntry::new(core.command_borrow()).set_pane(
                pane,
                Some(pane),
                descriptor,
                None,
                None,
                Some(&mut arguments)
            ));
            for (keys, expected) in [(0, "copy-mode"), (1, "copy-mode-vi")] {
                core.mux_borrow()
                    .with_registry_mut(|registry| {
                        let window = registry
                            .window_mut(window)
                            .unwrap();
                        window
                            .options_mut()
                            .set_number(b"mode-keys", keys);
                    });
                Modes::new(core.ui_borrow())
                    .with_current(pane, |context| {
                        assert_eq!(context.key_table(), Some(expected));
                        context.resize(80, 24);
                        context.update();
                        context.style_changed();
                        let mut tree = FormatTree::new(
                            core.format_borrow(),
                            None,
                            None,
                            FormatTag::None,
                            Default::default(),
                        );
                        format_tree::add_pane_mode_defaults(&mut tree, context.pane_key());
                        assert_eq!(tree.expand(b"#{copy_cursor_x}"), b"0".as_slice());
                    })
                    .unwrap();
            }
            crate::server::pane_mode::reset_all(core.server_borrow(), pane);
        }
    }
}
