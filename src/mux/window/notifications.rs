use super::*;

pub(super) unsafe fn window_fire_renamed(window: *mut Window, old_name: &[u8]) {
    let mut target = FindState::default();
    let mut payload_pointer = NotificationData::new();
    cmd_find_from_window(&mut target, window, FindFlags::empty());
    payload_pointer.set_target(&target);
    let payload = &mut *payload_pointer;
    payload.set_window(b"window", &*window);
    payload.set(b"old_name", old_name);
    payload.set(b"new_name", &(*window).name);
    events_fire(Notification::WindowRenamed(payload_pointer));
}

pub(super) unsafe fn window_fire_pane_changed(window: *mut Window, pane: *mut Pane, last_pane: *mut Pane) {
    let mut target = FindState::default();
    let mut payload_pointer = NotificationData::new();
    cmd_find_from_pane(&mut target, pane, FindFlags::empty());
    payload_pointer.set_target(&target);
    let payload = &mut *payload_pointer;
    payload.set_window(b"window", &*window);
    payload.set_pane(b"pane", &mut *pane);
    payload.set_pane(b"new_pane", &mut *pane);
    if !last_pane.is_null() {
        payload.set_pane(b"old_pane", &mut *last_pane);
    }
    events_fire(Notification::WindowPaneChanged(payload_pointer));
}

pub unsafe fn window_fire_pane_moved(
    pane: *mut Pane,
    old_window: *mut Window,
    old_index: i32,
    new_window: *mut Window,
    new_index: i32,
) {
    let mut target = FindState::default();
    let mut payload_pointer = NotificationData::new();
    cmd_find_from_pane(&mut target, pane, FindFlags::empty());
    payload_pointer.set_target(&target);
    let payload = &mut *payload_pointer;
    payload.set_pane(b"pane", &mut *pane);
    payload.set_window(b"window", &*new_window);
    payload.set_window(b"old_window", &*old_window);
    payload.set_window(b"new_window", &*new_window);
    if old_index != -1 {
        payload.set_int(b"old_window_index", old_index);
    }
    if new_index != -1 {
        payload.set_int(b"window_index", new_index);
        payload.set_int(b"new_window_index", new_index);
    }
    events_fire(Notification::PaneMoved(payload_pointer));
}

pub(super) enum PaneModeNotification {
    Changed,
    Entered,
    Exited,
}

pub(super) unsafe fn window_fire_pane_mode_changed(
    kind: PaneModeNotification,
    pane: *mut Pane,
    previous: *const c_char,
    current: *const c_char,
    entered: i32,
) {
    let mut target = FindState::default();
    let mut payload_pointer = NotificationData::new();
    cmd_find_from_pane(&mut target, pane, FindFlags::empty());
    payload_pointer.set_target(&target);
    let payload = &mut *payload_pointer;
    payload.set_pane(b"pane", &mut *pane);
    payload.set_window(b"window", &*(&*pane).window());
    if !current.is_null() {
        payload.set(b"current_mode", c_string_slice!(current));
    }
    if !previous.is_null() {
        payload.set(b"previous_mode", c_string_slice!(previous));
    }
    payload.set_int(b"mode_entered", entered);
    let notification = match kind {
        PaneModeNotification::Changed => Notification::PaneModeChanged(payload_pointer),
        PaneModeNotification::Entered => Notification::PaneModeEntered(payload_pointer),
        PaneModeNotification::Exited => Notification::PaneModeExited(payload_pointer),
    };
    events_fire(notification);
}

pub(super) enum PanePromptNotification {
    Opened,
    Closed,
}

pub(super) unsafe fn window_fire_pane_prompt(
    notification: PanePromptNotification,
    pane: *mut Pane,
    kind: PromptKind,
) {
    let mut target = FindState::default();
    let mut payload_pointer = NotificationData::new();
    cmd_find_from_pane(&mut target, pane, FindFlags::empty());
    payload_pointer.set_target(&target);
    let payload = &mut *payload_pointer;
    payload.set_pane(b"pane", &mut *pane);
    payload.set_window(b"window", &*(&*pane).window());
    payload.set(b"prompt_type", c_string_slice!(prompt_type_string(kind)));
    let notification = match notification {
        PanePromptNotification::Opened => Notification::PanePromptOpened(payload_pointer),
        PanePromptNotification::Closed => Notification::PanePromptClosed(payload_pointer),
    };
    events_fire(notification);
}
