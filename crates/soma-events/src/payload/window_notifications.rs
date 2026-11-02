use bstr::BString;
use soma_cell::geometry::Size;
use soma_emulator::input_notifications::{InputCommandFacts, PaneCommandNotification};
use soma_id::model_key::{PaneKey, SessionKey, WinLinkKey, WindowKey};
use soma_id::resolved_target::ResolvedTarget;
use soma_mux::alerts::AlertKind;
use soma_mux::mux_borrow::MuxBorrow;
use soma_mux::target_navigator::SessionChoice;
use soma_mux::window::panes::PaneResizeFacts;

use super::notification::Notification;
use super::notification_data::NotificationData;

/// Already resolved creation target and flags; command and path bytes are sampled after target pins.
pub struct SpawnPaneCreatedFacts {
    /// Session receiving the created or respawned pane.
    pub session: SessionKey,
    /// Live session-window link used to sample the notification's window index.
    pub winlink: WinLinkKey,
    /// Live pane whose process command and working directory are sampled.
    pub pane: PaneKey,
    /// Resolved target captured by the spawn caller for hook expansion.
    pub target: ResolvedTarget,
    /// Whether the spawn requested an empty pane without a running command.
    pub empty: bool,
    /// Whether this creation reused an existing pane through respawn.
    pub respawn: bool,
}

/// Pins the accepted title's resolved target, then reads its window and copies the title bytes.
pub fn prepare_input_title_changed(
    core: MuxBorrow<'_>,
    pane: PaneKey,
    target: ResolvedTarget,
    title: &[u8],
) -> Notification {
    let mut payload = NotificationData::new();
    payload.set_target_keys(core, target);
    payload.set_pane_key(core, b"pane", pane);
    let window = core.with_registry(|registry| {
        let pane = registry
            .pane(pane)
            .expect("titled pane is registered");
        pane.window_key()
            .expect("titled pane has a window")
    });
    payload.set_window_key(core, b"window", window);
    payload.set(b"new_title", title);
    Notification::PaneTitleChanged(payload)
}

/// Pins the sampled command target before metadata and the original late duration-clock read.
pub fn prepare_input_command(
    core: MuxBorrow<'_>,
    kind: PaneCommandNotification,
    facts: InputCommandFacts,
    target: ResolvedTarget,
    now: impl FnOnce() -> i64,
) -> Notification {
    let mut payload = NotificationData::new();
    payload.set_target_keys(core, target);
    if let Some(session) = target.session {
        payload.set_session_key(core, b"session", session);
    }
    let window_index = core.with_registry(|registry| {
        target
            .winlink
            .and_then(|key| registry.winlink(key))
            .map(|winlink| winlink.index())
    });
    if let Some(index) = window_index {
        payload.set_int(b"window_index", index);
    }
    payload.set_window_key(core, b"window", facts.window);
    payload.set_pane_key(core, b"pane", facts.pane);
    if let Some(status) = facts.status {
        payload.set_int(b"command_status", i32::from(status));
    }
    if facts.start_time != 0 {
        payload.set_time(b"command_start_time", facts.start_time);
    }
    if facts.end_time != 0 {
        payload.set_time(b"command_end_time", facts.end_time);
    }
    if facts.start_time != 0 {
        // A running command lasts until now; a clock that went back counts as 0.
        let until = if facts.running { now() } else { facts.end_time };
        let duration = until.max(facts.start_time) - facts.start_time;
        // C reports the duration in a u_int: the low 32 bits.
        payload.set_uint(b"command_duration", duration as u32);
    }
    match kind {
        PaneCommandNotification::Started => Notification::PaneCommandStarted(payload),
        PaneCommandNotification::Finished => Notification::PaneCommandFinished(payload),
    }
}

/// Captures the pane after the prompt time is committed and the screen borrow is released.
pub fn prepare_input_shell_prompt(core: MuxBorrow<'_>, pane: PaneKey) -> Notification {
    Notification::PaneShellPrompt(NotificationData::for_pane_key(core, pane))
}

/// Captures the pane before bell delivery; alert lookup and queueing remain after that delivery.
pub fn prepare_input_bell(core: MuxBorrow<'_>, pane: PaneKey) -> Notification {
    Notification::PaneBell(NotificationData::for_pane_key(core, pane))
}

/// Captures the pane after selection output and writer drop, before the paste buffer mutation.
pub fn prepare_input_set_clipboard(core: MuxBorrow<'_>, pane: PaneKey) -> Notification {
    Notification::PaneSetClipboard(NotificationData::for_pane_key(core, pane))
}

/// Captures the pane after its output generation and activity commit, before parser acquisition.
pub fn prepare_input_activity(core: MuxBorrow<'_>, pane: PaneKey) -> Notification {
    Notification::PaneActivity(NotificationData::for_pane_key(core, pane))
}

/// Retains the pane target before selecting the focus event; the caller commits focus only after fire.
pub fn prepare_pane_focus(core: MuxBorrow<'_>, pane: PaneKey, window: WindowKey, focused: bool) -> Notification {
    let payload = pane_notification_data(core, pane, window);
    if focused {
        Notification::PaneFocusIn(payload)
    } else {
        Notification::PaneFocusOut(payload)
    }
}

/// Pins the original pane/window target before adding the already captured resize dimensions.
pub fn prepare_pane_resized(core: MuxBorrow<'_>, facts: PaneResizeFacts) -> Notification {
    let mut payload = pane_notification_data(core, facts.pane, facts.window);
    payload.set_uint(
        b"width",
        facts
            .size
            .width,
    );
    payload.set_uint(
        b"height",
        facts
            .size
            .height,
    );
    payload.set_uint(
        b"old_width",
        facts
            .old_size
            .width,
    );
    payload.set_uint(
        b"old_height",
        facts
            .old_size
            .height,
    );
    Notification::PaneResized(payload)
}

/// Retains the resolved final-link target before releasing that link's window ownership.
pub fn prepare_window_link_closed(
    core: MuxBorrow<'_>,
    window: WindowKey,
    target: ResolvedTarget,
) -> Notification {
    let mut payload = NotificationData::new();
    payload.set_target_keys(core, target);
    payload.set_window_key(core, b"window", window);
    Notification::WindowClosed(payload)
}

/// Retains the window and current target while its last temporary pin still owns storage.
pub fn prepare_window_closed(core: MuxBorrow<'_>, window: WindowKey) -> Notification {
    Notification::WindowClosed(NotificationData::for_window(core, window))
}

/// Pins the committed rename target before copying the old name and reading the new name.
pub fn prepare_window_renamed(
    core: MuxBorrow<'_>,
    window: WindowKey,
    target: ResolvedTarget,
    previous_name: &[u8],
) -> Notification {
    let mut payload = NotificationData::new();
    payload.set_target_keys(core, target);
    payload.set_window_key(core, b"window", window);
    payload.set(b"old_name", previous_name);
    core.with_registry(|registry| {
        let window = registry
            .window(window)
            .expect("renamed window disappeared");
        payload.set(b"new_name", window.name());
    });
    Notification::WindowRenamed(payload)
}

/// Retains the committed zoom state; the following layout payload must wait for dispatch to return.
pub fn prepare_window_zoomed(core: MuxBorrow<'_>, window: WindowKey) -> Notification {
    Notification::WindowZoomed(NotificationData::for_window(core, window))
}

/// Retains the restored zoom state before the separate layout notification is prepared.
pub fn prepare_window_unzoomed(core: MuxBorrow<'_>, window: WindowKey) -> Notification {
    Notification::WindowUnzoomed(NotificationData::for_window(core, window))
}

/// Samples the layout target only after the preceding zoom or unzoom notification has returned.
pub fn prepare_window_layout_changed(core: MuxBorrow<'_>, window: WindowKey) -> Notification {
    Notification::WindowLayoutChanged(NotificationData::for_window(core, window))
}

/// Retains creation target/session before metadata, then window/index/pane and the two creation flags.
pub fn prepare_spawn_pane_created(
    core: MuxBorrow<'_>,
    facts: SpawnPaneCreatedFacts,
    stringify_command: impl FnOnce(&[BString]) -> BString,
) -> Notification {
    let mut payload = NotificationData::new();
    payload.set_target_keys(core, facts.target);
    payload.set_session_key(core, b"session", facts.session);
    let (window, index) = core.with_registry_and_pane_process(|registry, processes| {
        let pane = registry
            .pane(facts.pane)
            .expect("created pane must be live");
        let winlink = registry
            .winlink(facts.winlink)
            .expect("spawn link must be live");
        let process = processes
            .processes()
            .get(facts.pane)
            .expect("created pane process must be live");
        // Formatting stays with the caller's command API, after pins and in this same short borrow.
        let command = stringify_command(process.argv());
        if !command.is_empty() {
            payload.set(b"pane_command", &command);
        } else if let Some(shell) = process.shell() {
            payload.set(b"pane_command", shell);
        }
        if let Some(cwd) = process.cwd() {
            payload.set(b"pane_current_path", cwd);
        }
        (
            pane.window_key()
                .expect("created pane must have a window"),
            winlink.index(),
        )
    });
    payload.set_window_key(core, b"window", window);
    payload.set_int(b"window_index", index);
    payload.set_pane_key(core, b"pane", facts.pane);
    payload.set_int(b"created_empty", i32::from(facts.empty));
    payload.set_int(b"created_respawn", i32::from(facts.respawn));
    Notification::PaneCreated(payload)
}

/// Retains the new window after pane creation and session selection.
pub fn prepare_spawn_window_created(core: MuxBorrow<'_>, window: WindowKey) -> Notification {
    Notification::WindowCreated(NotificationData::for_window(core, window))
}

/// Retains the new link only after the preceding window-created event returns.
pub fn prepare_spawn_window_linked(core: MuxBorrow<'_>, winlink: WinLinkKey) -> Notification {
    Notification::WindowLinked(NotificationData::for_winlink_key(core, winlink))
}

/// Retains the replaced link before spawn removes history or unlinks its window.
pub fn prepare_spawn_window_unlinked(core: MuxBorrow<'_>, winlink: WinLinkKey) -> Notification {
    Notification::WindowUnlinked(NotificationData::for_winlink_key(core, winlink))
}

/// Retains the committed window only after pane-created and active-pane selection.
pub fn prepare_spawn_layout_changed(core: MuxBorrow<'_>, window: WindowKey) -> Notification {
    Notification::WindowLayoutChanged(NotificationData::for_window(core, window))
}

/// The detached session has no current target; retain only the session item before group and link teardown.
pub fn prepare_session_closed(core: MuxBorrow<'_>, session: SessionKey) -> Notification {
    let mut payload = NotificationData::new();
    payload.set_session_key(core, b"session", session);
    Notification::SessionClosed(payload)
}

/// Retains the committed link before session group synchronization.
pub fn prepare_session_window_linked(core: MuxBorrow<'_>, winlink: WinLinkKey) -> Notification {
    Notification::WindowLinked(NotificationData::for_winlink_key(core, winlink))
}

/// Retains the old link before session history and relationship removal.
pub fn prepare_session_window_unlinked(core: MuxBorrow<'_>, winlink: WinLinkKey) -> Notification {
    Notification::WindowUnlinked(NotificationData::for_winlink_key(core, winlink))
}

/// Pins the supplied target and session before reading old/new link fields, preserving their item order.
pub fn prepare_session_window_changed(
    core: MuxBorrow<'_>,
    session: SessionKey,
    target: ResolvedTarget,
    winlink: WinLinkKey,
    previous: Option<WinLinkKey>,
) -> Notification {
    let mut event_payload = NotificationData::new();
    event_payload.set_target_keys(core, target);
    event_payload.set_session_key(core, b"session", session);
    let (window, index, old) = core.with_registry(|registry| {
        let winlink = registry
            .winlink(winlink)
            .expect("selected link disappeared");
        let window = winlink
            .window_key()
            .expect("event window key");
        let old = previous.map(|key| {
            let winlink = registry
                .winlink(key)
                .expect("previous link disappeared");
            (
                winlink
                    .window_key()
                    .expect("event window key"),
                winlink.index(),
            )
        });
        (window, winlink.index(), old)
    });
    event_payload.set_window_key(core, b"window", window);
    event_payload.set_window_key(core, b"new_window", window);
    event_payload.set_int(b"window_index", index);
    event_payload.set_int(b"new_window_index", index);
    if let Some((window, index)) = old {
        event_payload.set_window_key(core, b"old_window", window);
        event_payload.set_int(b"old_window_index", index);
    }
    Notification::SessionWindowChanged(event_payload)
}

/// Membership event kind; both variants use the same pre-dispatch group snapshot.
pub enum SessionGroupNotification {
    /// Publishes `session-added-to-group` for the sampled membership.
    Added,
    /// Publishes `session-removed-from-group` using the membership snapshot before removal.
    Removed,
}

/// Already sampled membership bytes and target; owns no registry or group service.
pub struct GroupMembershipFacts {
    session: SessionKey,
    target: Option<ResolvedTarget>,
    group_name: BString,
    group_size: u32,
}

impl GroupMembershipFacts {
    /// Takes ownership of the name sampled while the original membership still exists.
    pub fn new(
        session: SessionKey,
        target: Option<ResolvedTarget>,
        group_name: BString,
        group_size: u32,
    ) -> Self {
        Self {
            session,
            target,
            group_name,
            group_size,
        }
    }

    /// Transfers the original snapshot to the notification builder without rereading the group.
    fn into_parts(self) -> (SessionKey, Option<ResolvedTarget>, BString, u32) {
        (self.session, self.target, self.group_name, self.group_size)
    }
}

/// Pins the original membership target and installs the already sampled group name and size.
pub fn prepare_group_membership(
    core: MuxBorrow<'_>,
    kind: SessionGroupNotification,
    facts: GroupMembershipFacts,
) -> Notification {
    let (session, target, group_name, group_size) = facts.into_parts();
    let mut payload = NotificationData::new();
    if let Some(target) = target {
        payload.set_target_keys(core, target);
    }
    payload.set_session_key(core, b"session", session);
    payload.set(b"group", &group_name);
    payload.set_uint(b"group_size", group_size);
    match kind {
        SessionGroupNotification::Added => Notification::SessionAddedToGroup(payload),
        SessionGroupNotification::Removed => Notification::SessionRemovedFromGroup(payload),
    }
}

/// Retains the newly linked window before group synchronization copies alert flags.
pub fn prepare_group_window_linked(core: MuxBorrow<'_>, winlink: WinLinkKey) -> Notification {
    Notification::WindowLinked(NotificationData::for_winlink_key(core, winlink))
}

/// Retains the old link's window before group synchronization removes the link.
pub fn prepare_group_window_unlinked(core: MuxBorrow<'_>, winlink: WinLinkKey) -> Notification {
    Notification::WindowUnlinked(NotificationData::for_winlink_key(core, winlink))
}

/// Builds the selected alert with the original link payload and its pins, without dispatching.
pub fn prepare_alert(core: MuxBorrow<'_>, kind: AlertKind, winlink: WinLinkKey) -> Notification {
    let payload = NotificationData::for_winlink_key(core, winlink);
    match kind {
        AlertKind::Bell => Notification::AlertBell(payload),
        AlertKind::Activity => Notification::AlertActivity(payload),
        AlertKind::Silence => Notification::AlertSilence(payload),
    }
}

/// Retains the caller's already resolved layout target and window without firing the event.
pub fn prepare_layout_changed(core: MuxBorrow<'_>, window: WindowKey, target: ResolvedTarget) -> Notification {
    let mut payload = NotificationData::new();
    payload.set_target_keys(core, target);
    payload.set_window_key(core, b"window", window);
    Notification::WindowLayoutChanged(payload)
}

/// Pins the resize target before sampling current dimensions; the caller supplies the original old size.
pub fn prepare_window_resized(
    core: MuxBorrow<'_>,
    window: WindowKey,
    target: ResolvedTarget,
    old_size: Size,
) -> Notification {
    let mut payload = NotificationData::new();
    payload.set_target_keys(core, target);
    payload.set_window_key(core, b"window", window);
    let size = core.with_registry(|registry| {
        registry
            .window(window)
            .expect("resized window must be live")
            .size()
    });
    payload.set_uint(b"width", size.width);
    payload.set_uint(b"height", size.height);
    payload.set_uint(b"old_width", old_size.width);
    payload.set_uint(b"old_height", old_size.height);
    Notification::WindowResized(payload)
}

/// Builds the common pane-event payload from a registered pane and supplied registered window.
/// Retains target and object keys before returning; does not dispatch the notification itself.
/// Mirrors the pane payload construction in tmux's `events_fire_pane()`.
pub(crate) fn pane_notification_data(
    core: MuxBorrow<'_>,
    pane: PaneKey,
    window: WindowKey,
) -> Box<NotificationData> {
    let target = core
        .with_registry(|registry| {
            registry
                .targets()
                .pane_target(pane, SessionChoice::MostRecent)
        })
        .unwrap_or(ResolvedTarget::EMPTY);
    let mut payload = NotificationData::new();
    payload.set_target_keys(core, target);
    payload.set_pane_key(core, b"pane", pane);
    payload.set_window_key(core, b"window", window);
    payload
}

/// Prepares `window_fire_pane_changed()`'s committed active-pane change with old/new pane keys.
/// All supplied objects must remain registered until pinned; dispatch is separate from construction.
pub fn window_fire_pane_changed(
    core: MuxBorrow<'_>,
    window: WindowKey,
    pane: PaneKey,
    last_pane: Option<PaneKey>,
) -> Notification {
    let target = core
        .with_registry(|registry| {
            registry
                .targets()
                .pane_target(pane, SessionChoice::MostRecent)
        })
        .unwrap_or(ResolvedTarget::EMPTY);
    let mut payload = NotificationData::new();
    payload.set_target_keys(core, target);
    payload.set_window_key(core, b"window", window);
    payload.set_pane_key(core, b"pane", pane);
    payload.set_pane_key(core, b"new_pane", pane);
    if let Some(last_pane) = last_pane {
        payload.set_pane_key(core, b"old_pane", last_pane);
    }
    Notification::WindowPaneChanged(payload)
}

/// Both indices are those of live winlinks (break-pane, join-pane and swap-pane read them from the links), so
/// the payload always carries them; C's `-1` checks never fire.
/// Port of `window_fire_pane_moved()`; captures the pane and both registered windows without dispatching.
/// The find target follows the pane's committed destination, independently of the recorded old index.
pub fn pane_moved_notification(
    core: MuxBorrow<'_>,
    pane: PaneKey,
    old_window: WindowKey,
    old_index: i32,
    new_window: WindowKey,
    new_index: i32,
) -> Notification {
    let mut payload = NotificationData::new();
    let target = core
        .with_registry(|registry| {
            registry
                .targets()
                .pane_target(pane, SessionChoice::MostRecent)
        })
        .unwrap_or(ResolvedTarget::EMPTY);
    payload.set_target_keys(core, target);
    payload.set_pane_key(core, b"pane", pane);
    payload.set_window_key(core, b"window", new_window);
    payload.set_window_key(core, b"old_window", old_window);
    payload.set_window_key(core, b"new_window", new_window);
    payload.set_int(b"old_window_index", old_index);
    payload.set_int(b"window_index", new_index);
    payload.set_int(b"new_window_index", new_index);
    Notification::PaneMoved(payload)
}

/// Typed event choice for a pane mode transition, replacing upstream event-name strings.
/// Carries no mode storage; the publisher separately supplies copied current and previous names.
pub enum PaneModeNotification {
    /// Publishes the resulting current mode after a mode-stack transition.
    Changed,
    /// Publishes entry into a pane mode before the separate mode-changed notification.
    Entered,
    /// Publishes departure from a pane mode with its previous name available.
    Exited,
}

/// Port of `window_fire_pane_mode_changed()`: publishes mode names and entry status for a registered pane.
/// Copies optional NUL-bounded names and the current window and target without dispatching.
pub fn pane_mode_notification(
    core: MuxBorrow<'_>,
    kind: PaneModeNotification,
    pane: PaneKey,
    previous: Option<&[u8]>,
    current: Option<&[u8]>,
    entered: bool,
) -> Notification {
    let target = core
        .with_registry(|registry| {
            registry
                .targets()
                .pane_target(pane, SessionChoice::MostRecent)
        })
        .unwrap_or(ResolvedTarget::EMPTY);
    let window = core.with_registry(|registry| {
        registry
            .pane(pane)
            .expect("mode pane disappeared")
            .window_key()
            .expect("mode pane has no window")
    });
    let mut payload = NotificationData::new();
    payload.set_target_keys(core, target);
    payload.set_pane_key(core, b"pane", pane);
    payload.set_window_key(core, b"window", window);
    if let Some(current) = current {
        payload.set(b"current_mode", current);
    }
    if let Some(previous) = previous {
        payload.set(b"previous_mode", previous);
    }
    payload.set_int(b"mode_entered", i32::from(entered));
    match kind {
        PaneModeNotification::Changed => Notification::PaneModeChanged(payload),
        PaneModeNotification::Entered => Notification::PaneModeEntered(payload),
        PaneModeNotification::Exited => Notification::PaneModeExited(payload),
    }
}

/// Typed opening or closing event for a pane's shell prompt; does not own prompt state.
pub enum PanePromptNotification {
    /// Publishes installation of a pane prompt with its prompt-type bytes.
    Opened,
    /// Publishes removal of a pane prompt with its former prompt-type bytes.
    Closed,
}

/// Port of `window_fire_pane_prompt()`: publishes caller-supplied prompt type bytes with retained pane/window keys.
/// The pane must be registered with a window; the caller dispatches after the lookup borrow ends.
pub fn pane_prompt_notification(
    core: MuxBorrow<'_>,
    notification: PanePromptNotification,
    pane: PaneKey,
    prompt_type: &[u8],
) -> Notification {
    let window = core.with_registry(|registry| {
        registry
            .pane(pane)
            .expect("prompt pane disappeared")
            .window_key()
            .expect("prompt pane has a window")
    });
    let mut payload = pane_notification_data(core, pane, window);
    payload.set(b"prompt_type", prompt_type);
    match notification {
        PanePromptNotification::Opened => Notification::PanePromptOpened(payload),
        PanePromptNotification::Closed => Notification::PanePromptClosed(payload),
    }
}
