use bstr::BStr;
use soma_control::control_clients::ControlClients;
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::model_key::{ClientKey, PaneKey, SessionKey};
use soma_kernel::queue_item::QueueItemId;
use soma_server::pane_mode;
use soma_ui::mode::copy::mode::{WINDOW_VIEW_MODE, window_copy_add, window_copy_view_init};
use soma_ui::mode::descriptor::ModeInitArgs;
use soma_ui::mode::modes::Modes;

use crate::command_borrow::CommandBorrow;
use crate::queue::queues::CommandQueues;

/// Sends a literal cause on the control client's own config-error channel.
/// Port of the control output branch in `cfg_print_causes()` and `cfg_show_causes()`.
fn cfg_notify_cause(command: CommandBorrow<'_>, client: ClientKey, cause: &BStr) {
    ControlClients::new(
        command
            .server()
            .control(),
    )
    .context(client)
    .notify_fmt(|line| {
        line.bytes(b"%config-error ");
        line.bytes(cause);
    });
}

/// Port of `cfg_print_causes()`: drains diagnostics to a live queue item's client in encounter order.
/// Control clients receive `%config-error` notifications; other origins use command output.
pub(crate) fn cfg_print_causes_by_id(command: CommandBorrow<'_>, item: QueueItemId) {
    // Step 1: route by the item's client, not the first active client.
    let clients = command.clients();
    let queues = CommandQueues::new(command);
    let client = queues
        .item(item)
        .client_key();
    let control_client = clients.with_clients(|clients| {
        let key = client?;
        let client = clients.client(key)?;
        client
            .flags()
            .contains(ClientFlags::CONTROL)
            .then_some(key)
    });
    // Step 2: drain once and preserve cause order and literal bytes.
    let causes = clients
        .config()
        .take_causes();
    for cause in causes {
        if let Some(client) = control_client {
            cfg_notify_cause(command, client, cause.as_ref());
        } else {
            queues
                .item(item)
                .print_data(cause.as_ref());
        }
    }
}

/// Shows the waiting causes to the first client: as notifications for a
/// control client, otherwise in a view mode pane of an attached session.
/// Port of `cfg_show_causes()`; retains causes if the selected session is not attached.
pub fn cfg_show_causes(command: CommandBorrow<'_>, session: Option<SessionKey>) {
    // Step 1: empty causes need no target; the first control client overrides session selection.
    let clients = command.clients();
    if !clients
        .config()
        .has_causes()
    {
        return;
    }
    let first = clients.with_clients(|clients| {
        let client = clients.first_client()?;
        Some((
            client
                .key()
                .expect("config client is registered"),
            client.session_key(),
            client
                .flags()
                .contains(ClientFlags::CONTROL),
        ))
    });
    if let Some((client, _, true)) = first {
        let causes = clients
            .config()
            .take_causes();
        for cause in causes {
            cfg_notify_cause(command, client, cause.as_ref());
        }
        return;
    }

    // Step 2: select before draining; an unattached selection keeps causes for a later attach.
    let client_session = first.and_then(|(_, session, _)| session);
    let Some(pane) = cause_pane(command, session.or(client_session)) else {
        return;
    };
    if !Modes::new(command.ui()).is_current(pane, &WINDOW_VIEW_MODE) {
        // View mode needs no command input, so it enters through the server the way client output does.
        pane_mode::enter(
            command.server(),
            pane,
            None,
            &WINDOW_VIEW_MODE,
            window_copy_view_init,
            ModeInitArgs {
                item: None,
                target: None,
                arguments: None,
            },
            false,
        );
    }

    // Step 3: mode initialization may reenter, so take causes only after entering view mode.
    let causes = clients
        .config()
        .take_causes();
    for cause in causes {
        window_copy_add(command.ui(), pane, false, |line| line.bytes(&cause));
    }
}

/// Resolves the selected session's active pane without searching past an unattached selection.
/// Port of `cfg_show_causes()`'s session/window/pane selection.
fn cause_pane(command: CommandBorrow<'_>, session: Option<SessionKey>) -> Option<PaneKey> {
    command
        .mux()
        .with_registry(|registry| {
            // Step 1: choose the session once; attachment failure must retain the causes.
            let session = session.or_else(|| registry.first_session_key())?;
            let session = registry.session(session)?;
            if session.attached() == 0 {
                return None;
            }
            // Step 2: follow its current window to the active pane without retaining a model borrow.
            let winlink = registry.winlink(
                session
                    .current_key()
                    .expect("attached session has a window"),
            )?;
            let window = registry.window_storage(
                winlink
                    .window_key()
                    .expect("session link has a window"),
            )?;
            let pane = registry.pane(
                window
                    .active_key()
                    .expect("session window has an active pane"),
            )?;
            Some(pane.model_key())
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::{
        config_cause_target as cause_target, config_causes as stored_causes, record_config_cause as record_cause,
    };

    /// C cfg.c:246,278 sends literal ordered causes to CONTROL even without a session, then clears them.
    #[test]
    fn control_print_and_show_preserve_raw_causes_without_an_attached_session() {
        use soma_test_harness::local_runtime;

        use crate::test_fixtures::root::control;
        use crate::{queue, test_fixtures};
        local_runtime::run_local(|| async {
            let owner = test_fixtures::test_core();
            let root = owner.shared_state();
            let core = root.as_ref();
            test_fixtures::initialize_options(owner.mux_borrow());
            let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
            let mut io = driver.io_context();
            let client = control::queued_client(core);
            core.client_borrow()
                .with_clients_mut(|clients| {
                    clients
                        .client_mut(client)
                        .unwrap()
                        .apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
                });
            let item = core
                .client_borrow()
                .admission()
                .append(Some(client), test_fixtures::empty_command(core.client_borrow()));
            for cause in [b"first-\xff #{session_name} %s\0hidden".as_slice(), b"second-\xfe"] {
                record_cause(core.client_borrow(), |line| line.bytes(cause));
            }
            cfg_print_causes_by_id(core.command_borrow(), item);
            assert!(stored_causes(core.client_borrow()).is_empty());
            record_cause(core.client_borrow(), |line| line.bytes(b"shown-\xfd #{pane_id} %s"));
            cfg_show_causes(core.command_borrow(), None);
            cfg_show_causes(core.command_borrow(), None);
            assert!(stored_causes(core.client_borrow()).is_empty());
            assert_eq!(
                control::replies(core, client),
                [
                    b"%config-error first-\xff #{session_name} %s".to_vec(),
                    b"%config-error second-\xfe".to_vec(),
                    b"%config-error shown-\xfd #{pane_id} %s".to_vec(),
                ]
            );
            queue::queues::cmdq_next(core.command_borrow(), Some(client), &mut io);
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    /// C cfg.c:246–257 uses the item's normal client rather than the first CONTROL client's channel.
    #[test]
    fn normal_print_uses_the_items_pane_and_not_the_first_control_client() {
        use soma_test_harness::local_runtime;

        use crate::test_fixtures::root::{clients, control};
        use crate::{queue, test_fixtures};
        local_runtime::run_local(|| async {
            let owner = test_fixtures::test_core();
            let root = owner.shared_state();
            let core = root.as_ref();
            test_fixtures::initialize_options(owner.mux_borrow());
            let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
            let mut io = driver.io_context();
            let control = control::queued_client(core);
            core.client_borrow()
                .with_clients_mut(|clients| {
                    clients
                        .client_mut(control)
                        .unwrap()
                        .apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
                });
            let (session, pane) = cause_target(core.server_borrow(), b"normal-print");
            let client = clients::register_test_client_with_session(core, b"normal", session);
            let item = core
                .client_borrow()
                .admission()
                .append(Some(client), test_fixtures::empty_command(core.client_borrow()));
            for cause in [b"#{session_name} %s".as_slice(), b"second"] {
                record_cause(core.client_borrow(), |line| line.bytes(cause));
            }
            cfg_print_causes_by_id(core.command_borrow(), item);
            assert!(stored_causes(core.client_borrow()).is_empty());
            assert!(control::replies(core, control).is_empty());
            for (row, expected) in [(0, b"#{session_name} %s".as_slice()), (1, b"second")] {
                let presentation = core
                    .format_borrow()
                    .presentation();
                let line = presentation
                    .copy_line(pane, row)
                    .unwrap();
                assert_eq!(line.as_slice(), expected);
            }
            queue::queues::cmdq_next(core.command_borrow(), Some(client), &mut io);
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    /// C cfg.c:287–294 keeps causes for the chosen unattached session rather than finding another attached one.
    #[test]
    fn an_unattached_selection_keeps_causes_despite_another_attached_session() {
        use soma_runtime::runtime_startup;

        use crate::test_fixtures;
        use crate::test_fixtures::root::clients;
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let core = test_fixtures::test_core();
        let unattached = clients::session(&core, b"a-unattached");
        let (attached, pane) = cause_target(core.server_borrow(), b"b-attached");
        record_cause(core.client_borrow(), |line| line.bytes(b"kept #{session_name}"));
        cfg_show_causes(core.command_borrow(), None);
        assert_eq!(stored_causes(core.client_borrow()), [b"kept #{session_name}".to_vec()]);
        clients::register_test_client_with_session(&core, b"attached", attached);
        cfg_show_causes(core.command_borrow(), Some(unattached));
        assert_eq!(stored_causes(core.client_borrow()), [b"kept #{session_name}".to_vec()]);
        assert!(!Modes::new(core.ui_borrow()).is_current(pane, &WINDOW_VIEW_MODE));
        cfg_show_causes(core.command_borrow(), None);
        assert!(stored_causes(core.client_borrow()).is_empty());
        let presentation = core
            .format_borrow()
            .presentation();
        let line = presentation
            .copy_line(pane, 0)
            .unwrap();
        assert_eq!(line.as_slice(), b"kept #{session_name}");
    }

    /// C cfg.c:287,297–302 prefers the explicit session, reuses its selected view and appends literal bytes.
    #[test]
    fn explicit_session_reuses_its_selected_view_and_appends_literal_causes() {
        use std::rc::Rc;

        use soma_runtime::runtime_startup;
        use soma_ui::mode::copy::copy_mode_state::CopyModeState;

        use crate::test_fixtures;
        use crate::test_fixtures::root::clients;

        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let core = test_fixtures::test_core();
        let ui = core.ui_borrow();
        let (selected, pane) = cause_target(core.server_borrow(), b"selected");
        let (other, other_pane) = cause_target(core.server_borrow(), b"client-session");
        clients::register_test_client_with_session(&core, b"normal", other);
        assert!(pane_mode::enter(
            core.server_borrow(),
            pane,
            None,
            &WINDOW_VIEW_MODE,
            window_copy_view_init,
            ModeInitArgs {
                item: None,
                target: None,
                arguments: None,
            },
            false,
        ));
        window_copy_add(ui, pane, false, |line| line.bytes(b"existing"));
        let (identity, state) = Modes::new(ui)
            .with_current(pane, |context| {
                context.set_prefix(17);
                (context.id(), context.state::<CopyModeState>())
            })
            .unwrap();
        record_cause(core.client_borrow(), |line| line.bytes(b"#[fg=red]#{session_name} %s \\ literal"));
        cfg_show_causes(core.command_borrow(), Some(selected));
        cfg_show_causes(core.command_borrow(), Some(selected));
        assert!(stored_causes(core.client_borrow()).is_empty());
        assert!(!Modes::new(ui).is_current(other_pane, &WINDOW_VIEW_MODE));
        Modes::new(ui)
            .with_current(pane, |context| {
                assert_eq!(context.id(), identity);
                assert_eq!(context.prefix(), 17);
                assert!(Rc::ptr_eq(&state, &context.state::<CopyModeState>()));
            })
            .unwrap();
        let presentation = core
            .format_borrow()
            .presentation();
        assert_eq!(
            presentation
                .copy_line(pane, 0)
                .unwrap()
                .as_slice(),
            b"existing"
        );
        assert_eq!(
            presentation
                .copy_line(pane, 1)
                .unwrap()
                .as_slice(),
            b"#[fg=red]#{session_name} %s \\ literal"
        );
        assert!(
            presentation
                .copy_line(pane, 2)
                .is_none()
        );
    }

    /// Without a client or attached session, causes remain available for a later attach.
    #[test]
    fn no_session_keeps_causes() {
        use crate::test_fixtures;
        let core = test_fixtures::test_core();
        assert!(
            !core
                .client_borrow()
                .with_clients(|clients| clients.has_active_clients()),
            "this case needs a server with no clients"
        );
        record_cause(core.client_borrow(), |cause| cause.bytes(b"kept"));
        cfg_show_causes(core.command_borrow(), None);
        assert_eq!(stored_causes(core.client_borrow()), vec![b"kept".to_vec()]);
    }
}
