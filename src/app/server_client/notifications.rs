use super::*;

pub(super) unsafe fn server_client_fire_session_changed(client: *mut Client, old_session: *mut Session) {
    let mut target = FindState::default();
    let mut event = NotificationData::new();
    cmd_find_from_client(&mut target, client, FindFlags::empty());
    event.set_target(&target);
    let payload = &mut *event;
    payload.set_client(b"client", &mut *client);
    let session = target.session();
    if !session.is_null() {
        payload.set_session(b"session", &*session);
        payload.set_session(b"new_session", &*session);
    }
    if !old_session.is_null() {
        payload.set_session(b"old_session", &*old_session);
    }
    let window = target.window();
    if !window.is_null() {
        payload.set_window(b"window", &*window);
    }
    let winlink = target.winlink();
    if !winlink.is_null() {
        payload.set_int(b"window_index", (*winlink).idx);
    } else if target.index != -1 {
        payload.set_int(b"window_index", target.index);
    }
    let pane = target.pane();
    if !pane.is_null() {
        payload.set_pane(b"pane", &mut *pane);
    }
    events_fire(Notification::ClientSessionChanged(event));
}
pub(super) unsafe fn server_client_fire_resized(client: *mut Client, old_width: u32, old_height: u32) {
    let mut target = FindState::default();
    let mut event = NotificationData::new();
    cmd_find_from_client(&mut target, client, FindFlags::empty());
    event.set_target(&target);
    let payload = &mut *event;
    payload.set_client(b"client", &mut *client);
    let session = target.session();
    if !session.is_null() {
        payload.set_session(b"session", &*session);
    }
    let window = target.window();
    if !window.is_null() {
        payload.set_window(b"window", &*window);
    }
    let winlink = target.winlink();
    if !winlink.is_null() {
        payload.set_int(b"window_index", (*winlink).idx);
    } else if target.index != -1 {
        payload.set_int(b"window_index", target.index);
    }
    let pane = target.pane();
    if !pane.is_null() {
        payload.set_pane(b"pane", &mut *pane);
    }
    payload.set_uint(
        b"width",
        (*client)
            .tty
            .width,
    );
    payload.set_uint(
        b"height",
        (*client)
            .tty
            .height,
    );
    payload.set_uint(b"old_width", old_width);
    payload.set_uint(b"old_height", old_height);
    events_fire(Notification::ClientResized(event));
}
