use crate::command::CommandBorrow;
use crate::command::interaction::mode::entry::ModeEntry;
use crate::command::queue::queues::CommandQueues;
use crate::control::ControlClients;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::model_key::{ClientKey, PaneKey, SessionKey};
use crate::kernel::queue_item::QueueItemId;
use crate::ui::mode::Modes;
use crate::ui::mode::copy::WINDOW_VIEW_MODE;
use crate::ui::mode::copy::mode::window_copy_add;
use bstr::BStr;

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
pub(crate) fn cfg_show_causes(command: CommandBorrow<'_>, session: Option<SessionKey>) {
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
        ModeEntry::new(command).set_pane(pane, None, &WINDOW_VIEW_MODE, None, None, None);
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
    use crate::command::test_support::{
        config_cause_target as cause_target, config_causes as stored_causes, record_config_cause as record_cause,
    };

    /// C cfg.c:246,278 sends literal ordered causes to CONTROL even without a session, then clears them.
    #[test]
    fn control_print_and_show_preserve_raw_causes_without_an_attached_session() {
        crate::command::test_support::run_role(|| async {
            let owner = crate::command::test_support::test_core();
            let root = owner.shared_state();
            let core = root.as_ref();
            crate::command::test_support::initialize_options(owner.mux_borrow());
            let mut driver = crate::command::test_support::IoFixture::start(owner).unwrap();
            let mut io = driver.io_context();
            let client = crate::command::test_support::root::control::queued_client(core);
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
                .append(Some(client), crate::command::test_support::empty_command(core.client_borrow()));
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
                crate::command::test_support::root::control::replies(core, client),
                [
                    b"%config-error first-\xff #{session_name} %s".to_vec(),
                    b"%config-error second-\xfe".to_vec(),
                    b"%config-error shown-\xfd #{pane_id} %s".to_vec(),
                ]
            );
            crate::command::queue::cmdq_next(core.command_borrow(), Some(client), &mut io);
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
        crate::command::test_support::run_role(|| async {
            let owner = crate::command::test_support::test_core();
            let root = owner.shared_state();
            let core = root.as_ref();
            crate::command::test_support::initialize_options(owner.mux_borrow());
            let mut driver = crate::command::test_support::IoFixture::start(owner).unwrap();
            let mut io = driver.io_context();
            let control = crate::command::test_support::root::control::queued_client(core);
            core.client_borrow()
                .with_clients_mut(|clients| {
                    clients
                        .client_mut(control)
                        .unwrap()
                        .apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
                });
            let (session, pane) = cause_target(core.server_borrow(), b"normal-print");
            let client = crate::command::test_support::root::clients::register_test_client_with_session(
                core, b"normal", session,
            );
            let item = core
                .client_borrow()
                .admission()
                .append(Some(client), crate::command::test_support::empty_command(core.client_borrow()));
            for cause in [b"#{session_name} %s".as_slice(), b"second"] {
                record_cause(core.client_borrow(), |line| line.bytes(cause));
            }
            cfg_print_causes_by_id(core.command_borrow(), item);
            assert!(stored_causes(core.client_borrow()).is_empty());
            assert!(crate::command::test_support::root::control::replies(core, control).is_empty());
            for (row, expected) in [(0, b"#{session_name} %s".as_slice()), (1, b"second")] {
                let presentation = core
                    .format_borrow()
                    .presentation();
                let line = presentation
                    .copy_line(pane, row)
                    .unwrap();
                assert_eq!(line.as_slice(), expected);
            }
            crate::command::queue::cmdq_next(core.command_borrow(), Some(client), &mut io);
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
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let core = crate::command::test_support::test_core();
        let unattached = core
            .mux_borrow()
            .with_registry_mut(|registry| {
                crate::command::test_support::insert_session(registry, b"a-unattached", 0, 0)
            });
        let (attached, pane) = cause_target(core.server_borrow(), b"b-attached");
        record_cause(core.client_borrow(), |line| line.bytes(b"kept #{session_name}"));
        cfg_show_causes(core.command_borrow(), None);
        assert_eq!(stored_causes(core.client_borrow()), [b"kept #{session_name}".to_vec()]);
        crate::command::test_support::root::clients::register_test_client_with_session(
            &core,
            b"attached",
            attached,
        );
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
        use crate::ui::mode::copy::CopyModeState;
        use std::rc::Rc;

        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let core = crate::command::test_support::test_core();
        let ui = core.ui_borrow();
        let (selected, pane) = cause_target(core.server_borrow(), b"selected");
        let (other, other_pane) = cause_target(core.server_borrow(), b"client-session");
        crate::command::test_support::root::clients::register_test_client_with_session(&core, b"normal", other);
        assert!(ModeEntry::new(core.command_borrow()).set_pane(pane, None, &WINDOW_VIEW_MODE, None, None, None));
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
        let core = crate::command::test_support::test_core();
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
