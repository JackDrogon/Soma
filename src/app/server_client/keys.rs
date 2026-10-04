use super::*;
use jiff::Timestamp;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TtyClientUpdate {
    ThemeColours,
    SessionTheme,
    FocusIn,
    FocusOut,
}

/// Handles or queues one owned key event for a registered client.
pub(crate) fn server_client_handle_key(
    core: &CoreState,
    client_key: ClientKey,
    mut event: KeyEvent,
    after: Option<QueueItemId>,
) -> Option<QueueItemId> {
    let (flags, has_message, ignore_message_keys, has_overlay, has_prompt) = core.with_registry(|registry| {
        let client = registry.client(client_key)?;
        registry.session(client.session_key()?)?;
        if client
            .flags()
            .intersects(ClientFlags::UNATTACHED)
        {
            return None;
        }
        Some((
            client.flags(),
            client
                .message_string()
                .is_some(),
            client.message_ignore_keys(),
            client.has_overlay(),
            client
                .prompt()
                .is_some(),
        ))
    })?;
    if event.key == Key::REPORT_LIGHT_THEME {
        ClientAppearance::new(core, client_key).report_theme(ClientTheme::THEME_LIGHT);
        return None;
    }
    if event.key == Key::REPORT_DARK_THEME {
        ClientAppearance::new(core, client_key).report_theme(ClientTheme::THEME_DARK);
        return None;
    }
    if !flags.intersects(ClientFlags::READ_ONLY) {
        if has_message {
            if ignore_message_keys {
                return None;
            }
            core.with_registry_mut(|registry| {
                registry
                    .client_mut(client_key)
                    .expect("key client is registered")
                    .clear_status_message();
            });
        }
        if has_overlay {
            if PopupState::handle_key(core, client_key, &event) {
                ClientView::new(core, client_key).clear_overlay();
            }
            return None;
        }
        ClientView::new(core, client_key).clear_overlay();

        // Overlay callbacks may have changed the selection; borrow only long enough to snapshot its rules.
        let active_pane = core.with_registry(|registry| {
            let window = registry.client_current_window(client_key)?;
            let pane_key = window.active_key()?;
            let pane = registry.pane(pane_key)?;
            let window = registry.window_storage(pane.window_key()?)?;
            Some((
                pane_key,
                pane.flags(),
                pane.current_mode_id()
                    .is_some(),
                window.modal_key() == Some(pane_key),
            ))
        });
        if let Some((pane_key, pane_flags, has_mode, is_modal)) = active_pane {
            if ClientKeys::handle_dead_key(core, pane_key, event.key) {
                return None;
            }
            if is_modal
                && pane_flags.contains(PaneFlags::CLOSEONCANCEL)
                && (event.key == Key::from_char('\u{1b}')
                    || event.key == Key::from_char('c') | KeyModifiers::CTRL)
            {
                crate::app::server_actions::ServerActions::new(core).kill_pane(pane_key);
                return None;
            }
            if pane_flags.contains(PaneFlags::CAPTUREALLKEYS)
                && !has_mode
                && !event
                    .key
                    .is_mouse()
                && !pane_flags.contains(PaneFlags::EXITED)
            {
                let _ = core
                    .panes()
                    .send_key(
                        pane_key,
                        crate::mux::window::ModeKeyArgs {
                            client: Some(client_key),
                            key: event.key,
                            mouse: Some(&mut event.m),
                        },
                    );
                return None;
            }
        }
        if Client::handle_menu_key(core, client_key, &mut event) {
            return None;
        }
        if has_prompt {
            match core
                .status_line()
                .handle_prompt_key(client_key, event.key, Some(&event.m))
            {
                PromptKeyResult::PROMPT_KEY_HANDLED | PromptKeyResult::PROMPT_KEY_CLOSE => return None,
                _ => {}
            }
        }

        // Prompt callbacks can switch windows. Search the new selection without retaining a borrow for input.
        let prompt_pane = core.with_registry(|registry| {
            let window = registry.client_current_window(client_key)?;
            if let Some(pane_key) = window.active_key() {
                let pane = registry
                    .pane(pane_key)
                    .expect("active pane is registered");
                if pane.has_prompt() {
                    return pane
                        .is_visible(window)
                        .then_some(pane_key);
                }
            }
            for pane_key in window.pane_keys() {
                let pane = registry
                    .pane(pane_key)
                    .expect("window pane is registered");
                if pane.has_prompt() && pane.is_visible(window) {
                    return Some(pane_key);
                }
            }
            None
        });
        if let Some(pane_key) = prompt_pane {
            match PanePrompts::new(core).key(pane_key, Some(client_key), event.key, Some(&event.m)) {
                PromptKeyResult::PROMPT_KEY_HANDLED
                | PromptKeyResult::PROMPT_KEY_CLOSE
                | PromptKeyResult::PROMPT_KEY_MOVE => return None,
                PromptKeyResult::PROMPT_KEY_NOT_HANDLED
                    if event
                        .key
                        .is_mouse() =>
                {
                    return None;
                }
                _ => {}
            }
        }
    }
    if after.is_some() {
        event.client = Some(client_key);
    }
    let item = QueueItemBatch::callback(b"server_client_key_callback", move |item, io| {
        server_client_key_callback(item, event, io)
    });
    let queues = core.command_queues();
    if let Some(after) = after {
        return Some(queues.insert_after(after, item));
    }
    Some(queues.append(Some(client_key), item))
}

fn server_client_key_callback(
    item: QueueItemId,
    mut event: KeyEvent,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let core = io.core();
    let client_key = match event.client {
        Some(client_key) => Some(client_key),
        None => core
            .command_queues()
            .item(item)
            .client_key(),
    };
    let Some((client_key, session, flags)) = core.with_registry(|registry| {
        let client_key = client_key?;
        let client = registry.client(client_key)?;
        let session = client
            .session_key()
            .filter(|session| {
                registry
                    .session(*session)
                    .is_some()
            });
        Some((client_key, session, client.flags()))
    }) else {
        return Ok(CmdFlow::Normal);
    };
    let client = ClientView::new(core, client_key);
    let mut key = event.key;
    let mut target = FindState::default();
    '_out: {
        if let Some(session) = session.filter(|_| !flags.intersects(ClientFlags::UNATTACHED)) {
            let session_owner = OptionOwner::Session(session);
            let activity = Timestamp::now();
            client.update(|client| client.record_key_activity(activity));
            core.sessions()
                .update_activity(session, Some(activity));
            event
                .m
                .valid = false;
            if key == Key::MOUSE || key == Key::DOUBLECLICK {
                if flags.intersects(ClientFlags::READ_ONLY) {
                    break '_out;
                }
                key = server_client_check_mouse(core, client_key, &mut event);
                if key == Key::UNKNOWN {
                    break '_out;
                }
                event
                    .m
                    .valid = true;
                event
                    .m
                    .key = key;
                if key.base() == Key::DRAGGING {
                    client.dispatch_mouse_drag(&mut event.m, DragCallback::Update);
                    break '_out;
                }
                event.key = key;
            }
            if !key.is_mouse() || !target.fill_from_mouse(core, &event.m, FindFlags::empty()) {
                target.fill_from_client(core, Some(client_key), FindFlags::empty());
            }
            // Key-table and paste effects can re-enter the registry; retain only the pane's values.
            let pane = core.with_registry(|registry| {
                target
                    .pane_in(registry)
                    .map(|pane| (pane.model_key(), pane.id(), pane.flags(), pane.current_mode_id()))
            });
            let pane_key = pane.map(|(key, ..)| key);
            '_forward_key: {
                let assume_paste_time = option_number(core, session_owner, b"assume-paste-time");
                if !(key.is_mouse() && option_number(core, session_owner, b"mouse") == 0)
                    && !client.update(|client| client.is_bracket_paste(core, key))
                    && !(!key.is_mouse()
                        && key != Key::FOCUS_IN
                        && key != Key::FOCUS_OUT
                        && !key.has(KeyModifiers::SENT)
                        && client.update(|client| client.is_assume_paste(core, assume_paste_time)))
                {
                    if (pane.is_some_and(|(_, _, flags, mode_id)| {
                        flags.contains(PaneFlags::CAPTUREALLKEYS)
                            && !flags.contains(PaneFlags::EXITED)
                            && mode_id.is_none()
                    }) && !key.is_mouse())
                        || key == Key::FOCUS_IN
                        || key == Key::FOCUS_OUT
                    {
                        break '_forward_key;
                    } else {
                        // Options are stable until binding dispatch and must be read outside client borrows.
                        let default_table = client.default_key_table();
                        let repeat_time = option_number(core, session_owner, b"repeat-time") as u32;
                        let initial_repeat_time =
                            option_number(core, session_owner, b"initial-repeat-time") as u32;
                        let prefix = Key::from(option_number(core, session_owner, b"prefix") as u64);
                        let prefix2 = Key::from(option_number(core, session_owner, b"prefix2") as u64);
                        let prefix_delay = option_number(core, OptionOwner::Global, b"prefix-timeout") as u64;
                        let client_table = client
                            .read(Client::key_table_ref)
                            .expect("active client has a key table");
                        let mut table;
                        if client_table
                            .table()
                            .name()
                            == default_table.as_slice()
                            && let Some((_, _, _, Some(mode_id))) = pane
                        {
                            let mode_table = core
                                .modes()
                                .with_mode(mode_id, |mode| mode.key_table())
                                .flatten();
                            if let Some(name) = mode_table {
                                table = Some(
                                    KeyTableRef::lookup(core, name.to_bytes(), true)
                                        .expect("created mode key table should exist"),
                                );
                            } else {
                                table = Some(client_table);
                            }
                        } else {
                            table = Some(client_table);
                        }
                        let mut first = table.clone();
                        loop {
                            let selected_table = table
                                .as_ref()
                                .expect("key table was selected");
                            let key_table = selected_table.table();
                            let mut key0 = key.base_with_modifiers();
                            if (key0 == prefix.base_with_modifiers() || key0 == prefix2.base_with_modifiers())
                                && key_table.name() != b"prefix"
                            {
                                client.update(|client| {
                                    client.use_key_table(core, b"prefix");
                                    client.request_status_redraw();
                                });
                                break '_out;
                            }
                            let flags = client.read(Client::flags);
                            loop {
                                if let Some((_, id, _, _)) = pane {
                                    crate::log_debug!(
                                        "key table {} (pane %{})",
                                        LogBytes(key_table.name()),
                                        id.get(),
                                    );
                                } else {
                                    crate::log_debug!("key table {} (no pane)", LogBytes(key_table.name()));
                                }
                                if flags.intersects(ClientFlags::REPEAT) {
                                    crate::log_debug!("currently repeating");
                                }
                                let binding = key_table.binding_cloned(key0);
                                if prefix_delay > 0
                                    && key_table.name() == b"prefix"
                                    && client.read(Client::key_table_activity_diff) > prefix_delay
                                {
                                    if binding.is_some()
                                        && flags.intersects(ClientFlags::REPEAT)
                                        && binding
                                            .as_ref()
                                            .expect("binding was checked above")
                                            .repeat()
                                    {
                                        crate::log_debug!("prefix timeout ignored, repeat is active");
                                    } else {
                                        crate::log_debug!("prefix timeout exceeded");
                                        table = client.update(|client| {
                                            client.use_key_table(core, &default_table);
                                            client.request_status_redraw();
                                            client.key_table_ref()
                                        });
                                        first = table.clone();
                                        break;
                                    }
                                }
                                if let Some(binding) = binding.as_ref() {
                                    if flags.intersects(ClientFlags::REPEAT) && !binding.repeat() {
                                        crate::log_debug!(
                                            "found in key table {} (not repeating)",
                                            LogBytes(key_table.name()),
                                        );
                                        table = client.update(|client| {
                                            client.use_key_table(core, &default_table);
                                            client.set_repeating(false);
                                            client.request_status_redraw();
                                            client.key_table_ref()
                                        });
                                        first = table.clone();
                                        break;
                                    }
                                    crate::log_debug!("found in key table {}", LogBytes(key_table.name()));
                                    let (repeat, repeat_order) = client.update(|client| {
                                        let repeat =
                                            client.repeat_time(binding, repeat_time, initial_repeat_time);
                                        if repeat != 0 {
                                            client.set_repeating(true);
                                            client.record_key_binding(binding.key());
                                        } else {
                                            client.set_repeating(false);
                                            client.use_key_table(core, &default_table);
                                        }
                                        (repeat, client.repeat_deadline_order())
                                    });
                                    if repeat != 0 {
                                        core.arm(
                                            DeadlineOwner::Client(client_key),
                                            DeadlineKind::ClientKeyRepeat,
                                            repeat_order.expect("client missing repeat deadline order"),
                                            Instant::now() + Duration::from_millis(u64::from(repeat)),
                                        );
                                    }
                                    client.update(Client::request_status_redraw);
                                    key_bindings_dispatch(
                                        core,
                                        binding,
                                        Some(item),
                                        Some(client_key),
                                        Some(&event),
                                        Some(&target),
                                    );
                                    break '_out;
                                } else if key0 != Key::ANY {
                                    key0 = Key::ANY;
                                } else {
                                    if key == Key::MOUSEMOVE_PANE
                                        || key == Key::MOUSEMOVE_STATUS
                                        || key == Key::MOUSEMOVE_STATUS_LEFT
                                        || key == Key::MOUSEMOVE_STATUS_RIGHT
                                        || key == Key::MOUSEMOVE_STATUS_DEFAULT
                                        || key == Key::MOUSEMOVE_BORDER
                                    {
                                        break '_forward_key;
                                    }
                                    crate::log_debug!("not found in key table {}", LogBytes(key_table.name()));
                                    let repeating = flags.intersects(ClientFlags::REPEAT);
                                    if key_table.name() != default_table.as_slice() || repeating {
                                        crate::log_debug!("trying in root table");
                                        table = client.update(|client| {
                                            client.use_key_table(core, &default_table);
                                            client.set_repeating(false);
                                            client.request_status_redraw();
                                            client.key_table_ref()
                                        });
                                        if repeating {
                                            first = table.clone();
                                        }
                                        break;
                                    }
                                    if !(!first
                                        .as_ref()
                                        .expect("first key table was selected")
                                        .ptr_eq(selected_table)
                                        && !flags.intersects(ClientFlags::REPEAT))
                                    {
                                        break '_forward_key;
                                    }
                                    client.update(|client| {
                                        client.use_key_table(core, &default_table);
                                        client.request_status_redraw();
                                    });
                                    break '_out;
                                }
                            }
                        }
                    }
                }
                if client.read(|client| {
                    client
                        .flags()
                        .intersects(ClientFlags::READ_ONLY)
                }) {
                    break '_out;
                }
                if !event
                    .bytes
                    .is_empty()
                {
                    let paste_pane = pane_key.expect("paste target pane is live");
                    core.panes()
                        .paste(paste_pane, key, &event.bytes);
                }
                key = Key::NONE;
                break '_out;
            }
            let handled_dead_key = pane_key.is_some_and(|pane| ClientKeys::handle_dead_key(core, pane, key));
            if !handled_dead_key
                && !client.read(|client| {
                    client
                        .flags()
                        .intersects(ClientFlags::READ_ONLY)
                })
                && let Some(pane) = pane_key
            {
                let _ = core
                    .panes()
                    .send_key(
                        pane,
                        crate::mux::window::ModeKeyArgs {
                            client: Some(client_key),
                            key,
                            mouse: Some(&mut event.m),
                        },
                    );
            }
        }
    }
    if session.is_some() && key != Key::FOCUS_OUT {
        Client::update_latest(core, client_key);
    }
    Ok(CmdFlow::Normal)
}

#[cfg(test)]
mod tests {
    use super::*;

    mod admission {
        use super::*;

        /// Given a registered client without a session, when a key arrives, then it is not queued.
        #[test]
        fn a_client_without_a_session_does_not_queue_keys() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let client = crate::control::test_support::queued_client(&core);
            let event = KeyEvent {
                key: Key::from_char('x'),
                ..KeyEvent::default()
            };

            // When / Then
            assert_eq!(server_client_handle_key(&core, client, event, None), None);
        }

        /// Given an unattached client with a live session, when a key arrives, then it is not queued.
        #[test]
        fn an_unattached_client_does_not_queue_keys() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = test_support::session(&core, b"keys");
            let client = test_support::register_test_client_with_flags_and_session(
                &core,
                b"keys",
                ClientFlags::UNATTACHED,
                Some(session),
            );
            let event = KeyEvent {
                key: Key::from_char('x'),
                ..KeyEvent::default()
            };

            // When / Then
            assert_eq!(server_client_handle_key(&core, client, event, None), None);
        }

        /// Given a client whose session was removed, when a key arrives, then the stale key is rejected.
        #[test]
        fn a_stale_session_does_not_queue_keys() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = test_support::session(&core, b"keys");
            let client = test_support::register_test_client_with_session(&core, b"keys", session);
            core.with_registry_mut(|registry| {
                registry
                    .remove_session(session)
                    .unwrap();
            });
            let event = KeyEvent {
                key: Key::from_char('x'),
                ..KeyEvent::default()
            };

            // When / Then
            assert_eq!(server_client_handle_key(&core, client, event, None), None);
        }

        /// Given an attached client with an ignoring message, when a key arrives, then the message survives.
        #[test]
        fn an_ignoring_message_consumes_the_key_without_clearing() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = test_support::session(&core, b"keys");
            let client = test_support::register_test_client_with_session(&core, b"keys", session);
            core.with_registry_mut(|registry| {
                let client = registry
                    .client_mut(client)
                    .unwrap();
                client.show_message(BString::from(b"keep"), Some(true), false);
            });
            let event = KeyEvent {
                key: Key::from_char('x'),
                ..KeyEvent::default()
            };

            // When
            let queued = server_client_handle_key(&core, client, event, None);

            // Then
            assert_eq!(queued, None);
            core.with_registry(|registry| {
                let client = registry
                    .client(client)
                    .unwrap();
                assert_eq!(
                    client
                        .message_string()
                        .unwrap(),
                    BStr::new(b"keep")
                );
            });
        }
    }

    mod queueing {
        use super::*;

        /// Given read-only clients, when keys append or insert after another client's item, then queue ownership stays intact.
        #[test]
        fn read_only_keys_preserve_messages_and_the_insertion_queue() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
            let session = test_support::session(&core, b"keys");
            let first = test_support::register_test_client_with_flags_and_session(
                &core,
                b"first",
                ClientFlags::READ_ONLY,
                Some(session),
            );
            let second = test_support::register_test_client_with_flags_and_session(
                &core,
                b"second",
                ClientFlags::READ_ONLY,
                Some(session),
            );
            core.with_registry_mut(|registry| {
                for key in [first, second] {
                    let client = registry
                        .client_mut(key)
                        .unwrap();
                    client.show_message(BString::from(b"keep"), Some(true), false);
                }
            });
            let event = KeyEvent {
                key: Key::from_char('x'),
                ..KeyEvent::default()
            };

            // When
            let after = server_client_handle_key(&core, first, event.clone(), None).unwrap();
            let inserted = server_client_handle_key(&core, second, event, Some(after)).unwrap();

            // Then
            assert_ne!(inserted, after, "insertion returned the preceding item");
            assert_eq!(
                core.command_queues()
                    .item(after)
                    .client_key(),
                Some(first)
            );
            assert_eq!(
                core.command_queues()
                    .item(inserted)
                    .client_key(),
                Some(first)
            );
            core.with_registry(|registry| {
                for key in [first, second] {
                    let client = registry
                        .client(key)
                        .unwrap();
                    assert_eq!(
                        client
                            .message_string()
                            .unwrap(),
                        BStr::new(b"keep")
                    );
                }
            });
            // A queued key may outlive attachment; drain through the real callback before dropping its queue.
            core.with_registry_mut(|registry| {
                for key in [first, second] {
                    registry
                        .client_mut(key)
                        .unwrap()
                        .set_session(None);
                }
            });
            assert_eq!(crate::command::cmd_queue::cmdq_next(Some(first), &mut driver.io_context()), 2);
        }
    }
}
