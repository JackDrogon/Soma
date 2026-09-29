use super::*;

pub unsafe fn server_client_how_many() -> u32 {
    let mut count = 0;
    for client in server_clients!(snapshot) {
        if !(*client)
            .session()
            .is_null()
            && !(*client)
                .flags
                .contains(ClientFlags::UNATTACHED)
        {
            count += 1;
        }
    }
    count
}

pub(super) unsafe fn server_client_attached_lost(lost_client: *mut Client) {
    crate::log_debug!("lost attached client {lost_client:p}");
    let mut window_pointer = windows_first();
    while !window_pointer.is_null() {
        if (*window_pointer).latest == (*lost_client).model_key {
            let mut newest_client: *mut Client = ptr::null_mut();
            for candidate in server_clients!(snapshot) {
                let session_pointer = (*candidate).session();
                let linked_window = if candidate == lost_client || session_pointer.is_null() {
                    ptr::null_mut()
                } else {
                    let session = &*session_pointer;
                    let current_winlink = &*session.current();
                    current_winlink.window()
                };
                if linked_window != window_pointer {
                    continue;
                }
                let candidate_activity = (
                    (*candidate)
                        .activity_time
                        .tv_sec,
                    (*candidate)
                        .activity_time
                        .tv_usec,
                );
                let is_newest = newest_client.is_null()
                    || candidate_activity
                        > (
                            (*newest_client)
                                .activity_time
                                .tv_sec,
                            (*newest_client)
                                .activity_time
                                .tv_usec,
                        );
                if is_newest {
                    newest_client = candidate;
                }
            }
            if !newest_client.is_null() {
                server_client_update_latest(&mut *newest_client);
            }
        }
        window_pointer = windows_next(window_pointer);
    }
}

pub unsafe fn server_client_set_session(client: *mut Client, session: *mut Session) {
    let old_session = (&*client).session();
    if !session.is_null() && !old_session.is_null() && old_session != session {
        (&mut *client).set_last_session(old_session.as_ref());
    } else if session.is_null() {
        (&mut *client).set_last_session(None);
    }
    (&mut *client).set_session(session.as_ref());
    (*client)
        .flags
        .insert(ClientFlags::FOCUSED);
    if !old_session.is_null() {
        let previous_session = &*old_session;
        let old_current = previous_session.current();
        if !old_current.is_null() {
            let old_winlink = &*old_current;
            window_update_focus(old_winlink.window());
        }
    }
    if !session.is_null() {
        let attached_session = &mut *session;
        let current_winlink_pointer = attached_session.current();
        let current_winlink = &mut *current_winlink_pointer;
        let window_pointer = current_winlink.window();
        let window = &mut *window_pointer;
        window.latest = (*client).model_key;
        recalculate_sizes();
        window_update_focus(window_pointer);
        session_update_activity(session, ptr::null_mut());
        session_theme_changed(session);
        let attached_session = &mut *session;
        attached_session.set_attached_time();
        let current_winlink = &mut *attached_session.current();
        current_winlink.flags &= !WINLINK_ALERTFLAGS;
        alerts_check_session(session);
        tty_update_client_offset(client);
        status_timer_start(client);
        server_client_fire_session_changed(client, old_session);
        server_redraw_client(client);
    }
    server_check_unattached();
    server_update_socket();
}
pub unsafe fn server_client_suspend(client: *mut Client) {
    if (*client)
        .session()
        .is_null()
        || (*client)
            .flags
            .intersects(ClientFlags::UNATTACHED)
    {
        return;
    }
    tty_stop_tty(&raw mut (*client).tty);
}
pub unsafe fn server_client_detach(client: *mut Client, message_type: MessageType) {
    let session = (*client).session();
    if session.is_null()
        || (*client)
            .flags
            .intersects(ClientFlags::NO_DETACH)
    {
        return;
    }
    (*client)
        .flags
        .insert(ClientFlags::EXIT);
    (*client).exit_type = ClientExitType::Detach;
    (*client).exit_msgtype = message_type;
    (*client).exit_session = (*session)
        .name
        .clone();
}
pub unsafe fn server_client_exec(client: *mut Client, command: &[u8]) {
    let command = c_string_bytes(command);
    if command.is_empty() {
        return;
    }
    let client_ref = &*client;
    let core = client_ref
        .core_handle
        .expect("client missing core handle");
    let owner = if let Some(session) = client_ref.session_key() {
        OptionOwner::Session(session)
    } else {
        OptionOwner::GlobalSession
    };
    let mut shell = option_string(core.state(), owner, b"default-shell");
    if !checkshell(&shell) {
        shell = c_bytes!(_PATH_BSHELL.as_ptr()).into();
    }
    let mut message = Vec::new();
    message
        .try_reserve_exact(command.len() + shell.len() + 2)
        .unwrap_or_else(|_| crate::fatal!(nix::errno::Errno::ENOMEM, "xmalloc"));
    message.extend_from_slice(command);
    message.push(0);
    message.extend_from_slice(&shell);
    message.push(0);
    let _ = (*client).send(&mut *server_proc(), MessageType::MSG_EXEC, &message);
}
