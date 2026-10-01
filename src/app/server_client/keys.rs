#![allow(unsafe_code)]

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TtyClientUpdate {
    ThemeColours,
    SessionTheme,
    FocusIn,
    FocusOut,
}

/// Applies a client-level consequence of terminal input by stable identity.
///
/// Focus-in rechecks the client after notification dispatch because a hook may
/// have removed it.
pub(crate) fn server_client_update_from_tty(core: &CoreState, client_key: ClientKey, update: TtyClientUpdate) {
    let exists = core.with_registry(|registry| {
        registry
            .client(client_key)
            .is_some()
    });
    if !exists {
        return;
    }
    match update {
        TtyClientUpdate::ThemeColours => server_client_update_theme_colours(core, Some(client_key)),
        TtyClientUpdate::SessionTheme => {
            let session = core.with_registry(|registry| {
                registry
                    .client(client_key)?
                    .session_key()
            });
            if let Some(session) = session {
                core.sessions()
                    .theme_changed(session);
            }
        }
        TtyClientUpdate::FocusIn => {
            core.with_registry_mut(|registry| {
                registry
                    .client_mut(client_key)
                    .expect("focus client disappeared")
                    .flags
                    .insert(ClientFlags::FOCUSED);
            });
            core.events()
                .fire(Notification::ClientFocusIn(client_notification(core, client_key)));
            let window = core.with_registry(|registry| {
                registry
                    .client_current_window(client_key)
                    .and_then(|window| window.key)
            });
            window_update_focus(core, window);
        }
        TtyClientUpdate::FocusOut => {
            let window = core.with_registry_mut(|registry| {
                registry
                    .client_mut(client_key)
                    .expect("focus client disappeared")
                    .flags
                    .remove(ClientFlags::FOCUSED);
                registry
                    .client_current_window(client_key)
                    .and_then(|window| window.key)
            });
            window_update_focus(core, window);
            core.events()
                .fire(Notification::ClientFocusOut(client_notification(core, client_key)));
        }
    }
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
            .flags
            .intersects(ClientFlags::UNATTACHED)
        {
            return None;
        }
        Some((
            client.flags,
            client
                .message_string
                .is_some(),
            client.message_ignore_keys,
            client.has_overlay(),
            client
                .prompt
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
                status_message_clear(
                    registry
                        .client_mut(client_key)
                        .expect("key client is registered"),
                );
            });
        }
        if has_overlay {
            match PopupState::handle_key(core, client_key, &event) {
                0 => return None,
                1 => {
                    server_client_clear_overlay(core, client_key);
                    return None;
                }
                _ => {}
            }
        }
        server_client_clear_overlay(core, client_key);

        // Overlay callbacks may have changed the selection; borrow only long enough to snapshot its rules.
        let active_pane = core.with_registry(|registry| {
            let window = registry.client_current_window(client_key)?;
            let pane_key = window.active_key()?;
            let pane = registry.pane(pane_key)?;
            let window = registry.window_storage(pane.window_key()?)?;
            Some((
                pane_key,
                pane.flags,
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
                let _ = window_pane_key(
                    core,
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
                if window_pane_has_prompt(pane) {
                    return pane
                        .is_visible(window)
                        .then_some(pane_key);
                }
            }
            for pane_key in window.pane_keys() {
                let pane = registry
                    .pane(pane_key)
                    .expect("window pane is registered");
                if window_pane_has_prompt(pane) && pane.is_visible(window) {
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
        // SAFETY: the legacy callback resolves pinned allocations without a registry borrow held by its caller.
        unsafe { server_client_key_callback(item, event, io) }
    });
    let queues = core.command_queues();
    if let Some(after) = after {
        return Some(queues.insert_after(after, item));
    }
    Some(queues.append(Some(client_key), item))
}

unsafe fn server_client_key_callback(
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
    let c = core
        .with_registry_mut(|registry| {
            registry
                .client_mut(client_key?)
                .map(ptr::from_mut)
        })
        .unwrap_or(ptr::null_mut());
    if c.is_null() {
        return Ok(CmdFlow::Normal);
    }
    let mut key = event.key;
    let m = &raw mut event.m;
    let s = (*c).session();
    let mut table: Option<KeyTableRef>;
    let mut first: Option<KeyTableRef>;
    let mut binding: Option<KeyBinding>;
    let mut flags: ClientFlags;
    let mut target = FindState::default();
    '_out: {
        if !(s.is_null()
            || (*c)
                .flags
                .intersects(ClientFlags::UNATTACHED))
        {
            let session_owner = OptionOwner::Session(
                (*c).session_key()
                    .expect("attached client has no session key"),
            );
            (*c).last_activity_time = (*c).activity_time;
            if gettimeofday(&raw mut (*c).activity_time, NULL) != 0 {
                crate::fatal!(nix::errno::Errno::last(), "gettimeofday failed");
            }
            io.core()
                .sessions()
                .update_activity(
                    (*c).session_key()
                        .expect("attached client has no session key"),
                    Some(
                        (*c).activity_time
                            .into(),
                    ),
                );
            (*m).valid = false;
            if key == Key::MOUSE || key == Key::DOUBLECLICK {
                if (*c)
                    .flags
                    .intersects(ClientFlags::READ_ONLY)
                {
                    break '_out;
                }
                key = server_client_check_mouse(
                    io.core(),
                    client_key.expect("mouse client has no key"),
                    &mut event,
                );
                if key == Key::UNKNOWN {
                    break '_out;
                }
                (*m).valid = true;
                (*m).key = key;
                if key.base() == Key::DRAGGING {
                    dispatch_mouse_drag(
                        io.core(),
                        (&*c)
                            .registry_identity()
                            .1,
                        &mut event.m,
                        DragCallback::Update,
                    );
                    break '_out;
                }
                event.key = key;
            }
            if !key.is_mouse() || !target.fill_from_mouse(io.core(), &*m, FindFlags::empty()) {
                let client = &*c;
                target.fill_from_client(io.core(), client.model_key, FindFlags::empty());
            }
            // Key-table and paste effects can re-enter the registry; retain only the pane's values.
            let pane = core.with_registry(|registry| {
                target
                    .pane_in(registry)
                    .map(|pane| (pane.model_key(), pane.id, pane.flags, pane.current_mode_id()))
            });
            let pane_key = pane.map(|(key, ..)| key);
            '_forward_key: {
                if !(key.is_mouse() && option_number(io.core(), session_owner, b"mouse") == 0)
                    && !(&mut *c).is_bracket_paste(io.core(), key)
                    && !(!key.is_mouse()
                        && key != Key::FOCUS_IN
                        && key != Key::FOCUS_OUT
                        && !key.has(KeyModifiers::SENT)
                        && (&mut *c).is_assume_paste(io.core()))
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
                        let client_table = (*c)
                            .key_table_ref()
                            .expect("active client has a key table");
                        if (&*c).is_default_key_table(io.core(), client_table.table())
                            && let Some((_, _, _, Some(mode_id))) = pane
                        {
                            let mode_table = io
                                .core()
                                .modes()
                                .with_mode(mode_id, |mode| mode.key_table())
                                .flatten();
                            if let Some(name) = mode_table {
                                table = Some(
                                    KeyTableRef::lookup(io.core(), name.to_bytes(), true)
                                        .expect("created mode key table should exist"),
                                );
                            } else {
                                table = Some(client_table);
                            }
                        } else {
                            table = Some(client_table);
                        }
                        first = table.clone();
                        loop {
                            let selected_table = table
                                .as_ref()
                                .expect("key table was selected");
                            let key_table = selected_table.table();
                            let prefix = Key::from(option_number(io.core(), session_owner, b"prefix") as u64);
                            let prefix2 = Key::from(option_number(io.core(), session_owner, b"prefix2") as u64);
                            let mut key0 = key.base_with_modifiers();
                            if (key0 == prefix.base_with_modifiers() || key0 == prefix2.base_with_modifiers())
                                && key_table.name() != b"prefix"
                            {
                                (&mut *c).use_key_table(io.core(), Some(b"prefix"));
                                (&mut *c).request_status_redraw();
                                break '_out;
                            }
                            flags = (*c).flags;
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
                                if (*c)
                                    .flags
                                    .intersects(ClientFlags::REPEAT)
                                {
                                    crate::log_debug!("currently repeating");
                                }
                                binding = key_table.binding_cloned(key0);
                                let prefix_delay =
                                    option_number(io.core(), OptionOwner::Global, b"prefix-timeout") as u64;
                                if prefix_delay > 0
                                    && key_table.name() == b"prefix"
                                    && (&*c).key_table_activity_diff() > prefix_delay
                                {
                                    if binding.is_some()
                                        && (*c)
                                            .flags
                                            .intersects(ClientFlags::REPEAT)
                                        && binding
                                            .as_ref()
                                            .expect("binding was checked above")
                                            .repeat()
                                    {
                                        crate::log_debug!("prefix timeout ignored, repeat is active");
                                    } else {
                                        crate::log_debug!("prefix timeout exceeded");
                                        (&mut *c).use_key_table(io.core(), None);
                                        table = (*c).key_table_ref();
                                        first = table.clone();
                                        (&mut *c).request_status_redraw();
                                        break;
                                    }
                                }
                                if let Some(binding) = binding.as_ref() {
                                    if (*c)
                                        .flags
                                        .intersects(ClientFlags::REPEAT)
                                        && !binding.repeat()
                                    {
                                        crate::log_debug!(
                                            "found in key table {} (not repeating)",
                                            LogBytes(key_table.name()),
                                        );
                                        (&mut *c).use_key_table(io.core(), None);
                                        table = (*c).key_table_ref();
                                        first = table.clone();
                                        (*c).flags
                                            .remove(ClientFlags::REPEAT);
                                        (&mut *c).request_status_redraw();
                                        break;
                                    }
                                    crate::log_debug!("found in key table {}", LogBytes(key_table.name()));
                                    let repeat = (&*c).repeat_time(io.core(), binding);
                                    if repeat != 0 {
                                        (*c).flags
                                            .insert(ClientFlags::REPEAT);
                                        (*c).keys
                                            .record_binding(binding.key());
                                        let (_, key) = (&*c).registry_identity();
                                        io.core()
                                            .try_arm(
                                                DeadlineOwner::Client(key),
                                                DeadlineKind::ClientKeyRepeat,
                                                (*c).repeat_deadline_order
                                                    .expect("client missing repeat deadline order"),
                                                Instant::now() + Duration::from_millis(u64::from(repeat)),
                                            )
                                            .unwrap_or_else(|_| {
                                                crate::fatalx!("client repeat deadline registration failed")
                                            });
                                    } else {
                                        (*c).flags
                                            .remove(ClientFlags::REPEAT);
                                        (&mut *c).use_key_table(io.core(), None);
                                    }
                                    (&mut *c).request_status_redraw();
                                    key_bindings_dispatch(
                                        io.core(),
                                        binding,
                                        Some(item),
                                        (*c).model_key,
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
                                    if !(&*c).is_default_key_table(io.core(), key_table)
                                        || (*c)
                                            .flags
                                            .intersects(ClientFlags::REPEAT)
                                    {
                                        crate::log_debug!("trying in root table");
                                        (&mut *c).use_key_table(io.core(), None);
                                        table = (*c).key_table_ref();
                                        if (*c)
                                            .flags
                                            .intersects(ClientFlags::REPEAT)
                                        {
                                            first = table.clone();
                                        }
                                        (*c).flags
                                            .remove(ClientFlags::REPEAT);
                                        (&mut *c).request_status_redraw();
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
                                    (&mut *c).use_key_table(io.core(), None);
                                    (&mut *c).request_status_redraw();
                                    break '_out;
                                }
                            }
                        }
                    }
                }
                if (*c)
                    .flags
                    .intersects(ClientFlags::READ_ONLY)
                {
                    break '_out;
                }
                if !event
                    .bytes
                    .is_empty()
                {
                    let paste_pane = pane_key.expect("paste target pane is live");
                    window_pane_paste(core, paste_pane, key, &event.bytes);
                }
                key = Key::NONE;
                break '_out;
            }
            let handled_dead_key = pane_key.is_some_and(|pane| ClientKeys::handle_dead_key(core, pane, key));
            if !handled_dead_key
                && !(*c)
                    .flags
                    .intersects(ClientFlags::READ_ONLY)
                && let Some(pane) = pane_key
            {
                let client = &*c;
                let _ = window_pane_key(
                    core,
                    pane,
                    crate::mux::window::ModeKeyArgs {
                        client: client.model_key,
                        key,
                        mouse: m.as_mut(),
                    },
                );
            }
        }
    }
    if !s.is_null() && key != Key::FOCUS_OUT {
        Client::update_latest(
            io.core(),
            (*c).registry_identity()
                .1,
        );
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
            let core = crate::app::core::test_core();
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
            let core = crate::app::core::test_core();
            let session = test_support::session(&core, b"keys");
            let client = crate::control::test_support::queued_client(&core);
            core.with_registry_mut(|registry| {
                let client = registry
                    .client_mut(client)
                    .unwrap();
                client.session = Some(session);
                client
                    .flags
                    .insert(ClientFlags::UNATTACHED);
            });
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
            let core = crate::app::core::test_core();
            let session = test_support::session(&core, b"keys");
            let client = crate::control::test_support::queued_client(&core);
            core.with_registry_mut(|registry| {
                registry
                    .client_mut(client)
                    .unwrap()
                    .session = Some(session);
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
            let core = crate::app::core::test_core();
            let session = test_support::session(&core, b"keys");
            let client = crate::control::test_support::queued_client(&core);
            core.with_registry_mut(|registry| {
                let client = registry
                    .client_mut(client)
                    .unwrap();
                client.session = Some(session);
                client.message_string = Some(b"keep".into());
                client.message_ignore_keys = true;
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
                        .message_string
                        .as_ref()
                        .unwrap()
                        .as_slice(),
                    b"keep"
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
            let owner = crate::app::core::test_core();
            let core = owner.shared_state();
            let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
            let session = test_support::session(&core, b"keys");
            let first = crate::control::test_support::queued_client(&core);
            let second = crate::control::test_support::queued_client(&core);
            core.with_registry_mut(|registry| {
                for key in [first, second] {
                    let client = registry
                        .client_mut(key)
                        .unwrap();
                    client.session = Some(session);
                    client
                        .flags
                        .insert(ClientFlags::READ_ONLY);
                    client.message_string = Some(b"keep".into());
                    client.message_ignore_keys = true;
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
                            .message_string
                            .as_ref()
                            .unwrap()
                            .as_slice(),
                        b"keep"
                    );
                }
            });
            // A queued key may outlive attachment; drain through the real callback before dropping its queue.
            core.with_registry_mut(|registry| {
                for key in [first, second] {
                    registry
                        .client_mut(key)
                        .unwrap()
                        .session = None;
                }
            });
            assert_eq!(crate::command::cmd_queue::cmdq_next(Some(first), &mut driver.io_context()), 2);
        }
    }
}
