use super::*;

pub unsafe fn server_client_check_nested(client: *mut Client) -> bool {
    let environment = &(*client).environ;
    let Some(entry) = environment.find(b"TMUX") else {
        return false;
    };
    let Some(value) = entry.value() else {
        return false;
    };
    if value.is_empty() {
        return false;
    }
    let mut pane = window_pane_tree_first();
    while !pane.is_null() {
        if (*pane).tty.as_slice() == (*client).tty_name() {
            return true;
        }
        pane = window_pane_tree_next(pane);
    }
    false
}

pub(crate) unsafe fn server_client_create(
    fd: i32,
    driver: &mut crate::app::driver::RoleDriver,
) -> *mut Client {
    setblocking(fd, 0);
    let core_handle = driver.io_context().core_handle();
    server_client_create_inner(core_handle, |client_key| {
        let dispatch = PeerDispatch::ServerClient(core_handle, client_key);
        proc_add_peer(server_proc(), fd, dispatch, driver)
    })
}

pub(crate) unsafe fn server_client_create_connection(
    connection: crate::ipc::owned::AcceptedConnection,
    driver: &mut crate::app::driver::RoleDriver,
) -> *mut Client {
    let core_handle = driver.io_context().core_handle();
    server_client_create_inner(core_handle, |client_key| {
        let dispatch = PeerDispatch::ServerClient(core_handle, client_key);
        proc_add_peer_connection(server_proc(), connection, dispatch, driver)
    })
}

unsafe fn server_client_create_inner(
    core_handle: CoreHandle,
    add_peer: impl FnOnce(ClientKey) -> PeerId,
) -> *mut Client {
    let mut client_owner = Box::new(Client::empty());
    let client = client_owner.as_mut() as *mut Client;
    let client_key = core_handle
        .with_registry(|registry| registry.try_insert_client(client_owner))
        .unwrap_or_else(|_| crate::fatalx!("out of memory"));
    let [repeat_order, click_order, exit_order, overlay_order] = [(); 4].map(|()| {
        core_handle
            .allocate_deadline_order()
            .unwrap_or_else(|_| crate::fatalx!("client deadline order allocation failed"))
    });
    let [status_order, message_order, format_cycle_order] = [(); 3].map(|()| {
        core_handle
            .allocate_deadline_order()
            .unwrap_or_else(|_| crate::fatalx!("client deadline order allocation failed"))
    });
    (&mut *client).set_registry_identity(core_handle, client_key);
    (*client).repeat_deadline_order = Some(repeat_order);
    (*client).click_deadline_order = Some(click_order);
    (*client).exit_deadline_order = Some(exit_order);
    (*client).overlay_deadline_order = Some(overlay_order);
    (*client).status_deadline_order = Some(status_order);
    (*client).message_deadline_order = Some(message_order);
    (*client).format_cycle_deadline_order = Some(format_cycle_order);
    let peer = add_peer(client_key);
    (*client).peer = Some(peer);
    if gettimeofday(&raw mut (*client).creation_time, NULL) != 0 {
        crate::fatal!(nix::errno::Errno::last(), "gettimeofday failed");
    }
    (*client).activity_time = (*client).creation_time;
    (*client).fd = -1;
    (*client).theme_colours = [Colour::Default; ThemeColour::COUNT];
    (*client).theme = ClientTheme::THEME_UNKNOWN;
    status_init(client);
    (*client).flags.insert(ClientFlags::FOCUSED);
    let key_table = KeyTableRef::lookup(b"root", true).expect("root key table should exist");
    (&mut *client).set_key_table(key_table);
    crate::log_debug!("new client {client:p}");
    client
}

/// Opens the client's terminal, preserving tmux's raw-byte failure text.
pub unsafe fn server_client_open(client: *mut Client) -> Result<(), BString> {
    let mut system_tty_name: *const ::core::ffi::c_char = _PATH_TTY.as_ptr();
    if (*client).flags.intersects(ClientFlags::CONTROL) {
        return Ok(());
    }
    let tty_name = (*client).tty_name();
    if tty_name == c_bytes!(system_tty_name)
        || (isatty(STDIN_FILENO) != 0
            && {
                system_tty_name = ttyname(STDIN_FILENO);
                !system_tty_name.is_null()
            }
            && tty_name == c_bytes!(system_tty_name)
            || isatty(STDOUT_FILENO) != 0
                && {
                    system_tty_name = ttyname(STDOUT_FILENO);
                    !system_tty_name.is_null()
                }
                && tty_name == c_bytes!(system_tty_name)
            || isatty(STDERR_FILENO) != 0
                && {
                    system_tty_name = ttyname(STDERR_FILENO);
                    !system_tty_name.is_null()
                }
                && tty_name == c_bytes!(system_tty_name))
    {
        let mut message = BString::from("can't use ");
        message.extend_from_slice(tty_name);
        return Err(message);
    }
    if !(*client).flags.intersects(ClientFlags::TERMINAL) {
        return Err(BString::from("not a terminal"));
    }
    let mut cause = ptr::null_mut();
    if tty_open(&raw mut (*client).tty, &raw mut cause) != 0 {
        let message = BString::from(c_bytes!(cause));
        free(cause.cast());
        return Err(message);
    }
    Ok(())
}

pub unsafe fn server_client_lost(client_pointer: *mut Client) {
    let client = &*client_pointer;
    let terminal_is_open = if !client.flags.intersects(ClientFlags::TERMINAL) {
        false
    } else {
        let native_tty = &*client.tty.native;
        native_tty.lifecycle != crate::terminal::tty::TtyNativeLifecycle::Closed
    };
    if terminal_is_open {
        (*client_pointer).flags.insert(ClientFlags::DEAD);
        tty_free(&raw mut (*client_pointer).tty);
        return;
    }
    server_client_lost_finish(client_pointer);
}

pub(super) unsafe fn server_client_lost_finish(client: *mut Client) {
    if (*client).teardown_started {
        return;
    }
    (*client).teardown_started = true;
    let (core, client_key) = server_client_core(&*client);
    if core.state().cfg_client() == Some(client_key) {
        core.state().set_cfg_client(None);
    }
    (*client).flags.insert(ClientFlags::DEAD);
    core.remove_deadline_owner(DeadlineOwner::Client(client_key));
    server_client_clear_overlay(client);
    core.state().clear_status_prompt(client_key);
    status_message_clear(client);
    let scope = FileScope::Client(client_key);
    for file in file_keys(core, scope) {
        file_fire_done(core, file, Err(nix::errno::Errno::EINTR));
    }
    assert!(
        core.with_registry(|registry| registry.detach_client(client_key)),
        "lost client missing from active order"
    );
    crate::log_debug!("lost client {client:p}");
    if (*client).flags.intersects(ClientFlags::ATTACHED) {
        server_client_attached_lost(client);
        events_fire(Notification::ClientDetached(NotificationData::for_client(&mut *client)));
    }
    if (*client).name.is_some()
        && (*client)
            .flags
            .intersects(ClientFlags::CONTROL | ClientFlags::TERMINAL)
    {
        events_fire(Notification::ClientClosed(NotificationData::for_client(&mut *client)));
    }
    if (*client).flags.intersects(ClientFlags::CONTROL) {
        core.state().control(client_key).stop();
    }
    if (*client).flags.intersects(ClientFlags::TERMINAL) {
        tty_free(&raw mut (*client).tty);
    }
    (*client).ttyname = None;
    (*client).clipboard_panes = Vec::new();
    (*client).term_name = None;
    (*client).term_type = None;
    (*client).term_caps = Vec::new();
    status_free(client);
    input_cancel_requests(core.state(), client_key);
    (*client).title = None;
    (*client).path = None;
    (*client).cwd = None;
    (*client).exit_session = BString::default();
    (*client).exit_message = None;
    (&mut *client).clear_key_table();
    // `status_message_clear` above already released any message still being
    // shown; this releases one left by a path that did not go through it, so
    // the client never reaches its own drop still owning a message.
    (*client).message_string = None;
    format_lost_client(core, client);
    (*client).environ = Environment::default();
    let peer_id = (*client).peer.take().expect("live client is missing its peer");
    proc_remove_peer(&mut *server_proc(), peer_id);
    // A control client that got as far as `ControlCtx::start` hands the rest of
    // teardown to the endpoint close barrier, which ends in `control_finalize`
    // releasing this reference through `server_client_control_closed`. A
    // client that died before that -- an identification cut short, say -- has
    // no barrier to wait for and still owns whatever it was given, so it
    // finishes here.
    if (*client).control_state.is_some() {
        recalculate_sizes();
        server_check_unattached();
        server_update_socket();
        return;
    }
    let identified = client_identified(client);
    identified.stdin = None;
    identified.stdout = None;
    server_client_unref(client);
    recalculate_sizes();
    server_check_unattached();
    server_update_socket();
}

/// Release the active-list owner's client reference after the control endpoint
/// join set and terminal fences have completed. The model registration remains
/// valid until the final reference queues its typed deferred free.
pub(crate) unsafe fn server_client_control_closed(client: *mut Client) {
    assert!((*client).flags.contains(ClientFlags::CONTROL));
    assert!((*client).teardown_started);
    assert!((*client).control_state.is_none());
    assert!(client_identified(client).stdin.is_none());
    assert!(client_identified(client).stdout.is_none());
    server_client_unref(client);
}

pub fn server_client_add_ref(client: &Client) {
    with_client_registry!(client, |registry: &mut ModelRegistry, key| registry.pin_client(key))
        .unwrap_or_else(|_| crate::fatalx!("failed to pin client"));
}

pub(crate) fn server_client_reference_count(client: &Client) -> usize {
    let references =
        with_client_registry!(client, |registry: &mut ModelRegistry, key| registry.client_pins(key));
    references.expect("client model registration missing")
}

pub unsafe fn server_client_unref(client: *mut Client) {
    let (core, client_key) = server_client_core(&*client);
    let references = server_client_reference_count(&*client);
    crate::log_debug!("unref client {client:p} ({references} references)");
    let remaining = core
        .with_registry(|registry| registry.unpin_client(client_key))
        .unwrap_or_else(|_| crate::fatalx!("failed to unpin client"));
    if remaining == 0 {
        core.try_defer_free(DeferredFree::Client(client_key))
            .unwrap_or_else(|_| crate::fatalx!("client deferred free queue is full"));
    }
}

pub(crate) unsafe fn server_client_free_deferred(client: *mut Client) {
    let (core, client_key) = server_client_core(&*client);
    let references = server_client_reference_count(&*client);
    crate::log_debug!("free client {client:p} ({references} references)");
    (*client).redraw_scene = None;
    core.state()
        .with_command_state(|state| state.remove_client_queue(client_key));
    let owner = core.with_registry(|registry| registry.remove_client(client_key));
    if let Some(mut owner) = owner {
        assert_eq!(owner.as_mut() as *mut Client, client, "client model registration changed");
        owner.core_handle = None;
        owner.model_key = None;
        drop(owner);
    }
}
