use super::*;

pub(super) fn pane_notification_data(
    core: &CoreState,
    pane: PaneKey,
    window: WindowKey,
) -> Box<NotificationData> {
    let mut target = FindState::default();
    target.fill_from_pane(core, pane, FindFlags::empty());
    let mut payload = NotificationData::new();
    payload.set_target_keys(core, &target);
    payload.set_pane_key(core, b"pane", pane);
    payload.set_window_key(core, b"window", window);
    payload
}

pub(super) fn window_fire_pane_changed(
    core: &CoreState,
    window: WindowKey,
    pane: PaneKey,
    last_pane: Option<PaneKey>,
) {
    let mut target = FindState::default();
    target.fill_from_pane(core, pane, FindFlags::empty());
    let mut payload = NotificationData::new();
    payload.set_target_keys(core, &target);
    payload.set_window_key(core, b"window", window);
    payload.set_pane_key(core, b"pane", pane);
    payload.set_pane_key(core, b"new_pane", pane);
    if let Some(last_pane) = last_pane {
        payload.set_pane_key(core, b"old_pane", last_pane);
    }
    core.events()
        .fire(Notification::WindowPaneChanged(payload));
}

/// Both indices are those of live winlinks (break-pane, join-pane and swap-pane read them from the links), so
/// the payload always carries them; C's `-1` checks never fire.
pub fn window_fire_pane_moved(
    core: &CoreState,
    pane: PaneKey,
    old_window: WindowKey,
    old_index: i32,
    new_window: WindowKey,
    new_index: i32,
) {
    let mut target = FindState::default();
    let mut payload = NotificationData::new();
    target.fill_from_pane(core, pane, FindFlags::empty());
    payload.set_target_keys(core, &target);
    payload.set_pane_key(core, b"pane", pane);
    payload.set_window_key(core, b"window", new_window);
    payload.set_window_key(core, b"old_window", old_window);
    payload.set_window_key(core, b"new_window", new_window);
    payload.set_int(b"old_window_index", old_index);
    payload.set_int(b"window_index", new_index);
    payload.set_int(b"new_window_index", new_index);
    core.events()
        .fire(Notification::PaneMoved(payload));
}

pub(super) enum PaneModeNotification {
    Changed,
    Entered,
    Exited,
}

pub(super) fn window_fire_pane_mode_changed(
    core: &CoreState,
    kind: PaneModeNotification,
    pane: PaneKey,
    previous: Option<&[u8]>,
    current: Option<&[u8]>,
    entered: bool,
) {
    let mut target = FindState::default();
    target.fill_from_pane(core, pane, FindFlags::empty());
    let window = core.with_registry(|registry| {
        registry
            .pane(pane)
            .expect("mode pane disappeared")
            .window_key()
            .expect("mode pane has no window")
    });
    let mut payload = NotificationData::new();
    payload.set_target_keys(core, &target);
    payload.set_pane_key(core, b"pane", pane);
    payload.set_window_key(core, b"window", window);
    if let Some(current) = current {
        payload.set(b"current_mode", current);
    }
    if let Some(previous) = previous {
        payload.set(b"previous_mode", previous);
    }
    payload.set_int(b"mode_entered", i32::from(entered));
    let notification = match kind {
        PaneModeNotification::Changed => Notification::PaneModeChanged(payload),
        PaneModeNotification::Entered => Notification::PaneModeEntered(payload),
        PaneModeNotification::Exited => Notification::PaneModeExited(payload),
    };
    core.events()
        .fire(notification);
}

pub(super) enum PanePromptNotification {
    Opened,
    Closed,
}

pub(super) fn window_fire_pane_prompt(
    core: &CoreState,
    notification: PanePromptNotification,
    pane: PaneKey,
    kind: PromptKind,
) {
    let window = core.with_registry(|registry| {
        registry
            .pane(pane)
            .expect("prompt pane disappeared")
            .window_key()
            .expect("prompt pane has a window")
    });
    let mut payload = pane_notification_data(core, pane, window);
    payload.set(
        b"prompt_type",
        kind.name()
            .to_bytes(),
    );
    let notification = match notification {
        PanePromptNotification::Opened => Notification::PanePromptOpened(payload),
        PanePromptNotification::Closed => Notification::PanePromptClosed(payload),
    };
    core.events()
        .fire(notification);
}
