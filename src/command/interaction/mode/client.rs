use super::list::{TreeInput, run_command, zoom_tree};
use crate::client::DetachMode;
use crate::command::CommandBorrow;
use crate::format::pane_presentation_access::WINDOW_CLIENT_DEFAULT_FORMAT;
use crate::kernel::key::Key;
use crate::server::ServerActions;
use crate::server::pane_mode::reset_pane;
use crate::ui::mode::ModeCtx;
use crate::ui::mode::client::ClientModeItem;
use crate::ui::mode::client::client_mode_state::{
    ClientModeState, WINDOW_CLIENT_DEFAULT_COMMAND, WINDOW_CLIENT_DEFAULT_KEY_FORMAT, WINDOW_CLIENT_MENU_ITEMS,
};
use crate::ui::mode::descriptor::{ModeInitArgs, ModeKeyArgs};
use crate::ui::mode::list::ModeTree;
use bstr::BString;
use std::rc::Rc;

/// Installs choose-client state, selects the info/preview view, applies zoom and builds/draws rows.
/// Port of `window_client_init()`; returns true after installing the mode state.
pub(crate) fn window_client_init(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    init: ModeInitArgs<'_>,
) -> bool {
    // Step 1: interpret the command arguments into the initial state.
    let arguments = init
        .arguments
        .as_deref();
    let tree = ModeTree::for_mode::<ClientModeState>(context, arguments, &WINDOW_CLIENT_MENU_ITEMS);
    let mut state = ClientModeState::new(
        tree.clone(),
        Vec::new(),
        BString::default(),
        BString::default(),
        BString::default(),
        false,
        false,
    );
    state.set_hide_preview_this_pane(arguments.is_some_and(|arguments| arguments.flag_count(b'h') != 0));
    state.set_preview_is_info(arguments.is_some_and(|arguments| arguments.flag_count(b'i') != 0));
    state.set_format(match arguments {
        Some(arguments) if arguments.flag_count(b'F') != 0 => BString::new(
            arguments
                .get(b'F')
                .expect("-F has a value")
                .to_vec(),
        ),
        _ => BString::from(WINDOW_CLIENT_DEFAULT_FORMAT),
    });
    state.set_key_format(match arguments {
        Some(arguments) if arguments.flag_count(b'K') != 0 => BString::new(
            arguments
                .get(b'K')
                .expect("-K has a value")
                .to_vec(),
        ),
        _ => BString::from(WINDOW_CLIENT_DEFAULT_KEY_FORMAT),
    });
    state.set_command(match arguments {
        Some(arguments) if arguments.count() != 0 => BString::new(
            arguments
                .string(0)
                .expect("first argument exists")
                .to_vec(),
        ),
        _ => BString::from(WINDOW_CLIENT_DEFAULT_COMMAND),
    });
    // Step 2: install before zoom and the first build, whose callbacks reenter the state.
    let preview_is_info = state.preview_is_info();
    context.install_state(state, false);
    zoom_tree(command, &tree, arguments);
    if preview_is_info {
        tree.set_view_name(b"info");
    } else {
        tree.set_view_name(b"preview");
    }
    tree.rebuild(command.ui());
    tree.draw(command.ui());
    true
}

/// Applies shared tree input before detach/suspend, info toggling and chosen-client command submission.
pub(crate) fn window_client_mode_key(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    arguments: ModeKeyArgs<'_>,
) {
    // Step 1: retain formats and the facade, not a mode-state borrow, across tree callbacks.
    let mut key = arguments.key;
    let state = context.state::<ClientModeState>();
    let (tree, command_template) = {
        let state = state.borrow();
        (
            state
                .tree()
                .clone(),
            state
                .command()
                .clone(),
        )
    };
    // Step 2: shared navigation rewrites shortcuts before client actions consume them.
    let mut finished =
        TreeInput::new(&tree).handle_key(command, arguments.client, &mut key, arguments.mouse, None, None);
    match u64::from(key) {
        100 | 120 | 122 => {
            let item = tree
                .current_item()
                .client();
            window_client_detach(command, &tree, &item, key);
            tree.rebuild(command.ui());
        }
        68 | 88 | 90 => {
            tree.each_tagged(|item| window_client_detach(command, &tree, &item.client(), key), false);
            tree.rebuild(command.ui());
        }
        105 => {
            let preview_is_info = {
                let mut state = state.borrow_mut();
                let preview_is_info = !state.preview_is_info();
                state.set_preview_is_info(preview_is_info);
                preview_is_info
            };
            if preview_is_info {
                tree.set_view_name(b"info");
            } else {
                tree.set_view_name(b"preview");
            }
            tree.rebuild(command.ui());
        }
        13 => {
            let item = tree
                .current_item()
                .client();
            let name = command
                .clients()
                .with_clients(|clients| {
                    let client = clients
                        .client(item.client_key())
                        .expect("pinned client");
                    BString::from(client.tty_name())
                });
            run_command(command, arguments.client, None, &command_template, &name);
            finished = true;
        }
        _ => {}
    }
    // Step 3: query attachment after the action before deciding whether to close or redraw.
    if finished || ServerActions::new(command.server()).attached_client_count() == 0 {
        reset_pane(command.server(), context.pane_key());
    } else {
        tree.draw(command.ui());
        tree.mark_redraw(command.ui());
    }
}

/// Moves selection before detaching or suspending the client retained by the mode state.
fn window_client_detach(command: CommandBorrow<'_>, tree: &ModeTree, item: &Rc<ClientModeItem>, key: Key) {
    if Rc::ptr_eq(
        item,
        &tree
            .current_item()
            .client(),
    ) {
        tree.down(false);
    }
    let actions = ServerActions::new(command.server());
    if key == Key::from_char('d') || key == Key::from_char('D') {
        actions.detach_client(item.client_key(), DetachMode::Detach);
    } else if key == Key::from_char('x') || key == Key::from_char('X') {
        actions.detach_client(item.client_key(), DetachMode::KillParent);
    } else if key == Key::from_char('z') || key == Key::from_char('Z') {
        actions.suspend_client(item.client_key());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::ClientView;
    use crate::command::test_support::CommandFixture;
    use crate::command::test_support::root::clients::{register_test_client_with_flags_and_session, session};
    use crate::command::test_support::root::pane;
    use crate::config::test_support::install_non_command_defaults;
    use crate::kernel::DeferredFree;
    use crate::kernel::client_flags::ClientFlags;
    use crate::kernel::geometry::Size;
    use crate::kernel::model_key::PaneKey;
    use crate::kernel::sort::{SortCriteria, SortOrder};
    use crate::ui::mode::Modes;
    use crate::ui::mode::client::client_mode_state::WINDOW_CLIENT_MODE;
    use crate::ui::mode::list::test_support;
    use crate::ui::test_support as U;
    use crate::ui::test_support::client_mode::teardown as window_client_mode_teardown;
    use bstr::BStr;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::Arc;
    use std::task::{Context, Wake, Waker};

    /// Installs a real client mode with a retained window but no process or terminal requirements.
    fn client_mode(core: &CommandFixture) -> (PaneKey, ModeTree) {
        install_non_command_defaults(
            core.mux_borrow()
                .globals(),
        );
        let pane = pane(
            core,
            Size {
                width: 80,
                height: 24,
            },
        );
        core.mux_borrow()
            .with_registry_and_screens_mut(|registry, screens| {
                let pane = registry
                    .pane_mut(pane)
                    .unwrap();
                screens
                    .get_mut(pane.model_key())
                    .unwrap()
                    .base_mut()
                    .init(
                        core.ui_borrow()
                            .with_mode(|input| input.screen_resources()),
                        80,
                        24,
                        0,
                    );
                let window = pane
                    .window_key()
                    .unwrap();
                // The fixture has no session link; retain its window across mode notifications.
                crate::mux::test_support::model_registry::pin_window(registry, window).unwrap();
            });
        assert!(crate::command::interaction::mode::entry::ModeEntry::new(core.command_borrow()).set_pane(
            pane,
            None,
            &WINDOW_CLIENT_MODE,
            None,
            None,
            None
        ));
        let tree = Modes::new(core.ui_borrow())
            .with_current(pane, |context| {
                let state = context.state::<ClientModeState>();
                state
                    .borrow()
                    .tree()
                    .clone()
            })
            .unwrap();
        (pane, tree)
    }

    /// Filtering owns every attached candidate until the next build or teardown, not the last snapshot.
    #[test]
    fn filtered_rebuild_pins_all_attached_candidates_independently_of_snapshots() {
        let core = crate::command::test_support::test_core();
        let clients = core.client_borrow();
        let session = session(&core, b"row-filter");
        let keys = [b"first".as_slice(), b"second"].map(|name| {
            register_test_client_with_flags_and_session(&core, name, ClientFlags::ATTACHED, Some(session))
        });
        let unattached =
            register_test_client_with_flags_and_session(&core, b"unattached", ClientFlags::EXIT, Some(session));
        let sessionless =
            register_test_client_with_flags_and_session(&core, b"sessionless", ClientFlags::ATTACHED, None);
        let (pane, tree) = client_mode(&core);
        let snapshot = tree.current_item();
        let last_snapshot = snapshot.clone();
        let filtered = test_support::tree();
        Modes::new(core.ui_borrow())
            .with_current(pane, |context| {
                let mut sort = SortCriteria::new(SortOrder::SORT_NAME, 0, &[]);
                U::client_mode::build_rows(context, &filtered, &mut sort, Some(BStr::new(b"0")));
                assert_eq!(
                    U::client_mode::rows(
                        &context
                            .state::<ClientModeState>()
                            .borrow()
                    )
                    .len(),
                    keys.len()
                );
            })
            .unwrap();
        assert!(test_support::row_names(&filtered).is_empty());
        for key in keys {
            assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(2));
        }
        for key in [unattached, sessionless] {
            assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(1));
        }

        crate::server::pane_mode::reset_pane(core.server_borrow(), pane);
        assert!(
            test_support::lifetime(&tree)
                .get()
                .is_none()
        );
        for key in keys {
            assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(1));
        }
        drop(tree);
        drop(snapshot);
        drop(last_snapshot);
        for key in keys {
            assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(1));
        }
        assert_eq!(core.deferred_free_turn_cutoff(10), 0);
    }

    /// Stops exactly at the deferred-free wake, before the caller can perform its next stage.
    struct HaltOnWake;

    impl Wake for HaltOnWake {
        fn wake(self: Arc<Self>) {
            panic!("observed deferred-free wake");
        }
    }

    /// A final-pin wake interrupts the old round before any candidate in the new round is retained.
    #[test]
    fn previous_round_is_released_before_new_candidates_are_retained() {
        let core = crate::command::test_support::test_core();
        let clients = core.client_borrow();
        let session = session(&core, b"replace-rows");
        let old =
            register_test_client_with_flags_and_session(&core, b"old", ClientFlags::ATTACHED, Some(session));
        let (pane, tree) = client_mode(&core);
        let new =
            register_test_client_with_flags_and_session(&core, b"new", ClientFlags::ATTACHED, Some(session));
        assert!(clients.with_clients_mut(|clients| clients.detach_client(old)));
        ClientView::new(clients, old).release();
        let deferred = clients
            .mux()
            .deferred_frees();
        let waker = Waker::from(Arc::new(HaltOnWake));
        clients
            .mux()
            .pending_work()
            .register(&Context::from_waker(&waker));
        Modes::new(core.ui_borrow())
            .with_current(pane, |context| {
                let mut interrupted = U::mode_ctx::mode_ctx(core.ui_borrow(), context.input(), context.id());
                let mut sort = SortCriteria::new(SortOrder::SORT_NAME, 0, &[]);
                let result = catch_unwind(AssertUnwindSafe(|| {
                    U::client_mode::build_rows(&mut interrupted, &tree, &mut sort, None);
                }));
                assert!(result.is_err());
                assert!(
                    U::client_mode::rows(
                        &context
                            .state::<ClientModeState>()
                            .borrow()
                    )
                    .is_empty()
                );
            })
            .unwrap();
        assert_eq!(clients.with_clients(|clients| clients.client_pins(old)), Some(0));
        assert_eq!(clients.with_clients(|clients| clients.client_pins(new)), Some(1));
        let mut remaining = deferred.turn_cutoff(10);
        assert_eq!(deferred.pop(&mut remaining), Some(DeferredFree::Client(old)));
        assert_eq!(deferred.pop(&mut remaining), None);
        crate::server::pane_mode::reset_pane(core.server_borrow(), pane);
    }

    /// The final-pin wake cannot occur until routing, tree rows and screen storage have closed.
    #[test]
    fn teardown_closes_tree_before_releasing_pins_exactly_once() {
        let core = crate::command::test_support::test_core();
        let clients = core.client_borrow();
        let session = session(&core, b"close-rows");
        let key = register_test_client_with_flags_and_session(
            &core,
            b"last-row",
            ClientFlags::ATTACHED,
            Some(session),
        );
        let (pane, tree) = client_mode(&core);
        let snapshot = tree
            .current_item()
            .client();
        assert!(clients.with_clients_mut(|clients| clients.detach_client(key)));
        ClientView::new(clients, key).release();
        let deferred = clients
            .mux()
            .deferred_frees();
        let waker = Waker::from(Arc::new(HaltOnWake));
        clients
            .mux()
            .pending_work()
            .register(&Context::from_waker(&waker));
        Modes::new(core.ui_borrow())
            .with_current(pane, |context| {
                let mut interrupted = U::mode_ctx::mode_ctx(core.ui_borrow(), context.input(), context.id());
                let result = catch_unwind(AssertUnwindSafe(|| window_client_mode_teardown(&mut interrupted)));
                assert!(result.is_err());
                assert!(
                    U::client_mode::rows(
                        &context
                            .state::<ClientModeState>()
                            .borrow()
                    )
                    .is_empty()
                );
            })
            .unwrap();
        assert!(
            test_support::lifetime(&tree)
                .get()
                .is_none()
        );
        assert_eq!(Rc::strong_count(&snapshot), 1, "tree rows were not closed before unpin");
        assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(0));
        drop(snapshot);
        let mut remaining = deferred.turn_cutoff(10);
        assert_eq!(deferred.pop(&mut remaining), Some(DeferredFree::Client(key)));
        assert_eq!(deferred.pop(&mut remaining), None);
        crate::server::pane_mode::reset_pane(core.server_borrow(), pane);
        assert_eq!(core.deferred_free_turn_cutoff(10), 0);
    }

    /// Detach and suspend keys resolve row clients synchronously, including tagged snapshots.
    #[test]
    fn detach_and_suspend_keys_read_clients_within_the_same_call() {
        use crate::client::{DetachMode, ExitReply};
        use crate::command::interaction::mode::client::window_client_mode_key;
        use crate::kernel::key::KeyModifiers;
        use crate::ui::mode::descriptor::ModeKeyArgs;

        for key in ['d', 'D', 'x', 'X', 'z', 'Z'] {
            let core = crate::command::test_support::test_core();
            let session = session(&core, b"key-rows");
            let keys = [b"first".as_slice(), b"second"].map(|name| {
                register_test_client_with_flags_and_session(&core, name, ClientFlags::ATTACHED, Some(session))
            });
            let (pane, tree) = client_mode(&core);
            let selected = tree
                .current_item()
                .client()
                .client_key();
            Modes::new(core.ui_borrow())
                .with_current(pane, |context| {
                    if key.is_ascii_uppercase() {
                        window_client_mode_key(
                            core.command_borrow(),
                            context,
                            ModeKeyArgs {
                                client: None,
                                key: Key::from_char('t') | KeyModifiers::CTRL,
                                mouse: None,
                            },
                        );
                        assert_eq!(tree.tagged_count(), keys.len() as u32);
                    }
                    window_client_mode_key(
                        core.command_borrow(),
                        context,
                        ModeKeyArgs {
                            client: None,
                            key: Key::from_char(key),
                            mouse: None,
                        },
                    );
                    for client_key in keys {
                        let targeted = key.is_ascii_uppercase() || client_key == selected;
                        core.client_borrow()
                            .with_clients(|clients| {
                                let client = clients
                                    .client(client_key)
                                    .expect("same-call row client");
                                if targeted && !matches!(key, 'z' | 'Z') {
                                    let mode = if matches!(key, 'd' | 'D') {
                                        DetachMode::Detach
                                    } else {
                                        DetachMode::KillParent
                                    };
                                    assert!(
                                        client
                                            .flags()
                                            .contains(ClientFlags::EXIT)
                                    );
                                    assert_eq!(
                                        client.exit_reply(),
                                        &ExitReply::Detach {
                                            mode,
                                            session: BString::from(b"key-rows")
                                        }
                                    );
                                } else {
                                    assert!(
                                        !client
                                            .flags()
                                            .contains(ClientFlags::EXIT)
                                    );
                                }
                            });
                    }
                })
                .unwrap();
            crate::server::pane_mode::reset_pane(core.server_borrow(), pane);
            for client_key in keys {
                assert_eq!(
                    core.client_borrow()
                        .with_clients(|clients| clients.client_pins(client_key)),
                    Some(1)
                );
            }
        }
    }
}
