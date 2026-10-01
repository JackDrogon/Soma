use crate::app::core::CoreState;
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_find::{FindFlags, cmd_find_clear_state, cmd_find_copy_state, cmd_find_empty_state};
use crate::command::cmd_parse::ParseError;
use crate::command::cmd_queue::{QueueItemId, QueueState, QueueStateFlags, cmdq_get_command};
use crate::events::hook_actions::{HookAction, HookActions};
use crate::events::payload::{Notification, NotificationData};
use crate::events::{EventContext, EventSinkKey, Events, events_out_of_memory, events_own};
use crate::platform::bytes::build_c_string_or_fatal;
use bstr::BString;
use std::cell::{Cell as ValueCell, RefCell};
use std::mem;
use std::rc::{Rc, Weak};

pub use crate::format::FormatTree;

use crate::config::options::{OptionDef, OptionEntry, OptionFlags, OptionOwner, OptionScope, OptionStore};

pub use crate::events::monitor::{MonitorChange, MonitorTargetKind};
use crate::events::monitor::{
    monitor_add, monitor_create_session, monitor_destroy, monitor_get_fire_count, monitor_get_fire_time,
};
use crate::mux::model::{ClientKey, MonitorKey, SessionKey};

use crate::app::log::{LogBytes, log_get_level};
use crate::command::cmd::CmdList;

struct HookData<'a> {
    core: &'a CoreState,
    name: &'a [u8],
    target: FindState,
    client: Option<ClientKey>,
    expand: bool,
}

#[derive(Clone, Copy)]
enum HookOptionTarget {
    Global(OptionScope),
    Local(OptionScope),
}

/// State shared by an owned hook monitor, its callback, and its event sink.
pub(super) struct HookMonitorState {
    cleanup: std::sync::Weak<CoreState>,
    options: HookOptionTarget,
    monitor: ValueCell<Option<MonitorKey>>,
    sink: ValueCell<Option<EventSinkKey>>,
    target: FindState,
    r#type: MonitorTargetKind,
    id: i32,
    format: BString,
}

/// A hook monitor owned by its option entry.
pub(crate) struct HookMonitor {
    state: Rc<HookMonitorState>,
}

impl HookMonitor {
    /// Serializes the monitored hook target and its raw format using the public option spelling.
    pub(crate) fn to_bytes(&self, name: &[u8]) -> Option<BString> {
        let monitor = &self.state;
        match monitor.r#type {
            MonitorTargetKind::MONITOR_SESSION
            | MonitorTargetKind::MONITOR_PANE
            | MonitorTargetKind::MONITOR_ALL_PANES
            | MonitorTargetKind::MONITOR_WINDOW
            | MonitorTargetKind::MONITOR_ALL_WINDOWS => {}
            _ => return None,
        }
        let value = build_c_string_or_fatal(|out| {
            out.bytes(name);
            match monitor.r#type {
                MonitorTargetKind::MONITOR_SESSION => out.bytes(b"::"),
                MonitorTargetKind::MONITOR_PANE => write!(out, ":%{}:", monitor.id),
                MonitorTargetKind::MONITOR_ALL_PANES => out.bytes(b":%*:"),
                MonitorTargetKind::MONITOR_WINDOW => write!(out, ":@{}:", monitor.id),
                MonitorTargetKind::MONITOR_ALL_WINDOWS => out.bytes(b":@*:"),
                _ => unreachable!(),
            }
            out.bytes(&monitor.format);
        });
        Some(BString::from(value.into_bytes()))
    }
}

/// Independent cleanup records also cover monitors held by local option stores.
#[derive(Default)]
pub(crate) struct HookMonitorCleanups {
    states: RefCell<Vec<Weak<HookMonitorState>>>,
}

impl HookMonitorCleanups {
    fn register(&self, state: &Rc<HookMonitorState>) {
        let mut states = self
            .states
            .borrow_mut();
        states.retain(|state| state.strong_count() != 0);
        states
            .try_reserve(1)
            .unwrap_or_else(|_| events_out_of_memory(size_of::<Weak<HookMonitorState>>()));
        states.push(Rc::downgrade(state));
    }

    pub(crate) fn release(&self, core: &CoreState) {
        let states = mem::take(
            &mut *self
                .states
                .borrow_mut(),
        );
        for state in states {
            if let Some(state) = state.upgrade() {
                state.release(core);
            }
        }
    }
}

impl HookMonitorState {
    fn release(&self, core: &CoreState) {
        let sink = self
            .sink
            .take();
        let monitor = self
            .monitor
            .take();
        if let Some(sink) = sink {
            Events::new(core).remove_sink(sink);
        }
        if let Some(key) = monitor {
            monitor_destroy(core, key);
        }
    }
}

impl Drop for HookMonitor {
    fn drop(&mut self) {
        let Some(core) = self
            .state
            .cleanup
            .upgrade()
        else {
            return;
        };
        self.state
            .release(&core);
    }
}

pub const FORMAT_NOJOBS: i32 = 0x4;
pub const FORMAT_NONE: i32 = 0;
fn hooks_insert_one(
    item: Option<QueueItemId>,
    data: &HookData,
    command_list: Rc<CmdList>,
    state: &Rc<QueueState>,
) -> QueueItemId {
    if log_get_level() != 0 {
        let printed = command_list.print(0);
        crate::log_debug!("hooks_insert_one: hook {} is: {}", LogBytes::new(data.name), LogBytes::new(&printed),);
    }
    let new_item = cmdq_get_command(command_list, Some(Rc::clone(state)));
    if let Some(item) = item {
        return data
            .core
            .command_queues()
            .insert_after(item, new_item);
    }
    data.core
        .command_queues()
        .append(None, new_item)
}

fn hooks_parse(
    data: &HookData,
    target: &FindState,
    formats: &FormatTree,
    value: &[u8],
) -> Result<Rc<CmdList>, ParseError> {
    if !data.expand {
        return CmdList::parse(data.core, value, None);
    }
    let core = data.core;
    // The expansion client is a target, not the job-cache owner, when no queue item is supplied.
    let mut tree = FormatTree::new_for_keys(core, crate::format::FormatContext::Jobs, None, None, 0, 0);
    tree.defaults_by_key(data.client, target.session_key(), target.winlink_key(), target.pane_key());
    tree.merge(formats);
    let expanded = tree.expand(value);
    CmdList::parse(core, &expanded, None)
}

/// Hook option selection over one role root; collected actions outlive every store borrow.
#[derive(Clone, Copy)]
pub(crate) struct Hooks<'a> {
    core: &'a CoreState,
}

impl<'a> Hooks<'a> {
    /// Borrows the role root for hook selection.
    pub(crate) fn new(core: &'a CoreState) -> Self {
        Self {
            core,
        }
    }

    fn collect_hook_actions_from(&self, owner: OptionOwner, data: &HookData) -> Option<Vec<HookAction>> {
        self.core
            .options(owner)
            .with_entry_mut(data.name, |option| {
                option.map(|option| HookActions::new(option).collect(self.core, data.name, data.expand))
            })
    }

    fn collect_selected_hook_actions(
        &self,
        data: &HookData,
        target: &FindState,
        selected: Option<HookOptionTarget>,
    ) -> Option<Vec<HookAction>> {
        if let Some(selected) = selected {
            return hooks_with_monitor_options(self.core, target, selected, |options| {
                Some(HookActions::from_store(options, data.name)?.collect(self.core, data.name, data.expand))
            });
        }

        let session_owner = self
            .core
            .with_registry(|registry| {
                let session = registry.session(target.session_key()?)?;
                Some(session.option_owner())
            });
        let mut actions = if let Some(owner) = session_owner {
            self.collect_hook_actions_from(owner, data)
        } else {
            self.collect_hook_actions_from(OptionOwner::GlobalSession, data)
        };
        let pane_owner = self
            .core
            .with_registry(|registry| {
                let pane = registry.pane(target.pane_key()?)?;
                Some(OptionOwner::Pane(pane.model_key()))
            });
        if actions.is_none()
            && let Some(owner) = pane_owner
        {
            actions = self.collect_hook_actions_from(owner, data);
        }
        let window_owner = self
            .core
            .with_registry(|registry| {
                let winlink = registry.winlink(target.winlink_key()?)?;
                Some(OptionOwner::Window(winlink.window_key()?))
            });
        if actions.is_none()
            && let Some(owner) = window_owner
        {
            actions = self.collect_hook_actions_from(owner, data);
        }
        actions
    }
}

fn hooks_insert(
    mut item: Option<QueueItemId>,
    data: &HookData,
    formats: &mut FormatTree,
    selected: Option<HookOptionTarget>,
) {
    let mut target = FindState::default();
    crate::log_debug!("hooks_insert: inserting hook {}", LogBytes::new(data.name));
    cmd_find_clear_state(&mut target, FindFlags::empty());
    if cmd_find_empty_state(&data.target) != 0
        || !data
            .target
            .is_valid(data.core)
    {
        target.fill_from_nothing(data.core, FindFlags::empty());
    } else {
        cmd_find_copy_state(&mut target, &data.target);
    }
    let Some(actions) = Hooks::new(data.core).collect_selected_hook_actions(data, &target, selected) else {
        crate::log_debug!("hooks_insert: hook {} not found", LogBytes::new(data.name));
        return;
    };
    let event = item.map(|item| {
        data.core
            .command_queues()
            .item(item)
            .key_event()
    });
    let state = Rc::new(QueueState::new(data.core, Some(&target), event.as_ref(), QueueStateFlags::NO_HOOKS));
    state.add_formats(formats);
    for action in actions {
        match action {
            Ok(command) => item = Some(hooks_insert_one(item, data, command, &state)),
            Err(value) => match hooks_parse(data, &target, formats, &value) {
                Ok(command) => item = Some(hooks_insert_one(item, data, command, &state)),
                Err(error) => {
                    let error = error.message();
                    let error = error.to_bytes();
                    if data
                        .name
                        .first()
                        == Some(&b'@')
                    {
                        crate::log_debug!(
                            "hooks_insert: can't parse hook {}: {}",
                            LogBytes::new(data.name),
                            LogBytes::new(error),
                        );
                    } else {
                        match item {
                            Some(item) => data
                                .core
                                .command_queues()
                                .item(item)
                                .error_fmt(|message| message.bytes(error)),
                            None => data
                                .core
                                .command_queues()
                                .report_queue_error(|message| message.bytes(error)),
                        }
                    }
                }
            },
        }
    }
}
fn hooks_insert_event(
    core: &CoreState,
    item: Option<QueueItemId>,
    notification: &Notification,
    selected: Option<HookOptionTarget>,
    expand: bool,
) {
    if item.is_some_and(|item| {
        core.command_queues()
            .item(item)
            .flags()
            .contains(QueueStateFlags::NO_HOOKS)
    }) {
        return;
    }
    let payload = notification.data();
    let client_key = payload.client_key(b"client");
    let context = if item.is_some() {
        crate::format::FormatContext::Jobs
    } else {
        crate::format::FormatContext::NoJobs
    };
    let mut formats = FormatTree::new_for_keys(core, context, client_key, item, FORMAT_NONE, FORMAT_NOJOBS);
    payload.add_formats(&mut formats, b"hook_");
    let name = notification.name();
    formats.add(b"hook", |message| message.bytes(name));
    formats.log_debug(b"hooks_insert_event");
    let mut target = FindState::default();
    cmd_find_clear_state(&mut target, FindFlags::empty());
    payload.get_target(core, &mut target);
    let data = HookData {
        core,
        name,
        target,
        client: client_key,
        expand,
    };
    hooks_insert(item, &data, &mut formats, selected);
}
pub(super) fn hooks_event_cb(context: &EventContext<'_>) {
    let notification = &**context;
    let payload = notification.data();
    if payload
        .hook_monitor()
        .is_some()
    {
        return;
    }
    let core = context.core();
    if let Some(item) = payload.queue_item() {
        hooks_insert_event(core, Some(item), notification, None, false);
        return;
    }
    let item = core
        .command_queues()
        .running(None);
    if item.is_none_or(|item| {
        !core
            .command_queues()
            .item(item)
            .flags()
            .contains(QueueStateFlags::NO_HOOKS)
    }) {
        hooks_insert_event(core, None, notification, None, false);
    }
}
pub fn hooks_valid_event_name(name: &[u8]) -> bool {
    let name = crate::platform::bytes::c_string_bytes(name);
    if name.first() == Some(&b'@') {
        return true;
    }
    OptionDef::find(name).is_some_and(|definition| {
        definition
            .flags
            .contains(OptionFlags::HOOK)
    })
}
pub(crate) fn hooks_run(core: &CoreState, item_id: QueueItemId, name: &[u8]) {
    let item = core
        .command_queues()
        .item(item_id);
    let target = item.target();
    let mut hook_target = FindState::default();
    cmd_find_copy_state(&mut hook_target, &target);
    let client = item.client_key();
    let data = HookData {
        core,
        name: crate::platform::bytes::c_string_bytes(name),
        target: hook_target,
        client,
        expand: false,
    };
    let mut formats =
        FormatTree::new_for_keys(core, crate::format::FormatContext::NoJobs, None, None, 0, FORMAT_NOJOBS);
    let tree = &mut *formats;
    tree.add(b"hook", |message| message.bytes(data.name));
    tree.log_debug(b"hooks_run");
    hooks_insert(Some(item_id), &data, tree, None);
}
fn hooks_with_monitor_options<R>(
    core: &CoreState,
    target: &FindState,
    selected: HookOptionTarget,
    use_options: impl FnOnce(&mut OptionStore) -> R,
) -> R {
    match selected {
        HookOptionTarget::Global(scope) => {
            let cell = match scope {
                OptionScope::SERVER => core.global_options(),
                OptionScope::SESSION => core.global_session_options(),
                _ => core.global_window_options(),
            };
            let mut options = cell.borrow_mut();
            use_options(options.as_mut())
        }
        HookOptionTarget::Local(scope) => core.with_registry_mut(|registry| {
            let options = match scope {
                OptionScope::SESSION => target
                    .session_key()
                    .and_then(|key| registry.session_mut(key))
                    .map(|session| &mut session.options),
                OptionScope::PANE => target
                    .pane_key()
                    .and_then(|key| registry.pane_mut(key))
                    .map(|pane| &mut pane.options),
                _ => target
                    .window_key()
                    .and_then(|key| registry.window_mut(key))
                    .map(|window| &mut window.options),
            }
            .expect("hook monitor target is no longer live");
            use_options(options)
        }),
    }
}
fn hooks_monitor_hook_cb(context: &EventContext<'_>, monitor: &Rc<HookMonitorState>) {
    let notification = &**context;
    let core = context.core();
    let payload = notification.data();
    if payload
        .hook_monitor()
        .is_some_and(|source| Rc::ptr_eq(source, monitor))
    {
        hooks_insert_event(
            core,
            core.command_queues()
                .running(None),
            notification,
            Some(monitor.options),
            true,
        );
    }
}
fn hooks_monitor_cb(core: &CoreState, change: &MonitorChange, monitor: &Rc<HookMonitorState>) {
    let event = {
        let (client, session, winlink, pane, link_target, pane_window) = core.with_registry(|registry| {
            let link_target = change
                .winlink_key()
                .and_then(|key| {
                    let winlink = registry.winlink(key)?;
                    Some((winlink.session_key()?, winlink.window_key()?, winlink.idx))
                });
            let pane_window = change
                .pane_key()
                .and_then(|key| {
                    registry
                        .pane(key)?
                        .window_key()
                });
            (
                change
                    .client_key()
                    .filter(|&key| {
                        registry
                            .client(key)
                            .is_some()
                    }),
                change
                    .session_key()
                    .filter(|&key| {
                        registry
                            .session(key)
                            .is_some()
                    }),
                change
                    .winlink_key()
                    .filter(|&key| {
                        registry
                            .winlink(key)
                            .is_some()
                    }),
                change
                    .pane_key()
                    .filter(|&key| {
                        registry
                            .pane(key)
                            .is_some()
                    }),
                link_target,
                pane_window,
            )
        });
        let mut target = FindState::default();
        let mut event = NotificationData::new();
        let payload = &mut *event;
        payload.reserve_items(8);
        payload.set_hook_monitor(monitor);
        cmd_find_clear_state(&mut target, FindFlags::empty());
        let same_window = link_target.is_some_and(|(_, window, _)| pane_window == Some(window));
        if let (Some(winlink), Some(pane)) = (winlink, pane)
            && same_window
        {
            target.fill_from_winlink_pane(core, winlink, pane, FindFlags::empty());
        } else if let Some(winlink) = winlink {
            target.fill_from_winlink(core, winlink, FindFlags::empty());
        } else if let Some(pane) = pane {
            target.fill_from_pane(core, pane, FindFlags::empty());
        } else if let Some(session) = session {
            target.fill_from_session(core, session, FindFlags::empty());
        } else {
            cmd_find_copy_state(&mut target, &monitor.target);
        }
        payload.set_target_keys(core, &target);
        // A change reports an absent value as the empty string, not as a missing item.
        payload.set(b"value", change.value());
        match change.last() {
            Some(last) => payload.set(b"last", last),
            None => payload.set(b"last", b""),
        }
        if let Some(client) = client {
            payload.set_client_key(core, b"client", client);
        }
        if let Some(session) = session {
            payload.set_session_key(core, b"session", session);
        }
        // The payload retains sessions, windows and panes; the winlink itself is only read.
        if let Some((linked_session, window, window_index)) = link_target {
            if session.is_none() {
                payload.set_session_key(core, b"session", linked_session);
            }
            payload.set_window_key(core, b"window", window);
            payload.set_int(b"window_index", window_index);
        }
        if let Some(pane) = pane {
            payload.set_pane_key(core, b"pane", pane);
            if link_target.is_none() {
                payload.set_window_key(core, b"window", pane_window.expect("event pane has a window"));
            }
        }
        event
    };
    Events::new(core).fire(Notification::custom(change.name(), event));
}
fn hooks_monitor_add_selected(
    core: &CoreState,
    name: &[u8],
    r#type: MonitorTargetKind,
    id: i32,
    format: &[u8],
    flags: i32,
    target: &FindState,
    session: Option<SessionKey>,
    option_target: HookOptionTarget,
) {
    let mut state = FindState::default();
    cmd_find_copy_state(&mut state, target);
    let previous_monitor = hooks_with_monitor_options(core, target, option_target, |options| {
        if options
            .get_only(name)
            .is_none()
        {
            options.set_string(name, b"", false);
        }
        options
            .get_only_mut(name)
            .expect("the hook option exists")
            .take_monitor()
    });
    drop(previous_monitor);
    let monitor = Rc::try_new(HookMonitorState {
        cleanup: core.cleanup_token(),
        options: option_target,
        monitor: ValueCell::new(None),
        sink: ValueCell::new(None),
        target: state,
        r#type,
        id,
        format: events_own(format),
    })
    .unwrap_or_else(|_| events_out_of_memory(size_of::<HookMonitorState>()));
    core.hook_monitor_cleanups()
        .register(&monitor);

    let callback: Weak<HookMonitorState> = Rc::downgrade(&monitor);
    let key = monitor_create_session(core, session, move |core, change| {
        if let Some(monitor) = callback.upgrade() {
            hooks_monitor_cb(core, change, &monitor);
        }
    });
    ValueCell::set(&monitor.monitor, Some(key));

    let callback = Rc::downgrade(&monitor);
    let sink = Events::new(core).add_sink(name, move |notification| {
        if let Some(monitor) = callback.upgrade() {
            hooks_monitor_hook_cb(notification, &monitor);
        }
    });
    ValueCell::set(&monitor.sink, Some(sink));
    hooks_with_monitor_options(core, target, option_target, |options| {
        if options
            .get_only(name)
            .is_none()
        {
            options.set_string(name, b"", false);
        }
        options
            .get_only_mut(name)
            .expect("the hook option exists")
            .set_monitor(HookMonitor {
                state: monitor,
            });
    });
    monitor_add(core, key, name, r#type, id, format, flags);
}

pub(crate) fn hooks_monitor_add(
    core: &CoreState,
    name: &[u8],
    r#type: MonitorTargetKind,
    id: i32,
    format: &[u8],
    flags: i32,
    target: &FindState,
    session: Option<SessionKey>,
    scope: OptionScope,
    global: bool,
) {
    hooks_monitor_add_selected(
        core,
        name,
        r#type,
        id,
        format,
        flags,
        target,
        session,
        if global {
            HookOptionTarget::Global(scope)
        } else {
            HookOptionTarget::Local(scope)
        },
    );
}
/// Borrows a monitor's type, target id, and raw format bytes from its option.
pub(crate) fn hooks_monitor_get(option: &OptionEntry) -> Option<(MonitorTargetKind, i32, &[u8])> {
    let monitor = &option
        .monitor()?
        .state;
    Some((monitor.r#type, monitor.id, &monitor.format))
}

fn hooks_monitor_state(option: &OptionEntry) -> Option<(MonitorKey, &[u8])> {
    let monitor = &option
        .monitor()?
        .state;
    let key = ValueCell::get(&monitor.monitor)?;
    Some((key, option.name()))
}

pub(crate) fn hooks_monitor_get_fire_count(core: &CoreState, option: &OptionEntry) -> u32 {
    let Some((key, name)) = hooks_monitor_state(option) else {
        return 0;
    };
    monitor_get_fire_count(core, key, name)
}
pub(crate) fn hooks_monitor_get_fire_time(core: &CoreState, option: &OptionEntry) -> i64 {
    let Some((key, name)) = hooks_monitor_state(option) else {
        return 0;
    };
    monitor_get_fire_time(core, key, name)
}
#[cfg(test)]
mod tests {
    use super::*;

    mod argument_formats {
        use super::*;

        /// Given public and internal payload items, when a hook argument expands,
        /// then the public prefix preserves raw bytes and empty values only.
        #[test]
        fn hook_arguments_keep_raw_bytes_and_hide_internal_values() {
            // Given
            let core = crate::app::core::test_core();
            let mut payload = NotificationData::new();
            payload.set(b"value", b"raw-\xff");
            payload.set(b"last", b"");
            payload.set_int(b"window_index", 7);
            payload.set(b"_private", b"hidden");
            let mut formats = FormatTree::new_no_jobs(&core, None, None, 0, FORMAT_NOJOBS);
            payload.add_formats(&mut formats, b"hook_");
            formats.add(b"hook", |out| out.bytes(b"@argument-test"));

            // When
            let arguments =
                formats.expand(b"#{hook}|#{hook_value}|#{hook_last}|#{hook_window_index}|#{hook__private}");

            // Then
            assert_eq!(arguments, b"@argument-test|raw-\xff||7|", "{arguments:?}");
        }
    }

    mod cleanup {
        use super::*;

        /// A global hook monitor with a live subscription and event sink.
        fn add_monitor(core: &CoreState) -> Rc<HookMonitorState> {
            hooks_monitor_add_selected(
                core,
                b"@cleanup",
                MonitorTargetKind::MONITOR_SESSION,
                -1,
                b"value",
                0,
                &FindState::default(),
                None,
                HookOptionTarget::Global(OptionScope::SESSION),
            );
            let options = core
                .global_session_options()
                .borrow();
            Rc::clone(
                &options
                    .get_only(b"@cleanup")
                    .unwrap()
                    .monitor()
                    .unwrap()
                    .state,
            )
        }

        /// Given a monitor held beyond its root, when released late, then no dead root is borrowed.
        #[test]
        fn late_monitor_cleanup_is_inert_after_the_last_strong_owner() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let core = CoreState::shared();
            let state = add_monitor(&core);
            let monitor = core
                .global_session_options()
                .borrow_mut()
                .get_only_mut(b"@cleanup")
                .unwrap()
                .take_monitor()
                .unwrap();
            let cleanup = core.cleanup_token();

            // When
            drop(core);

            // Then
            assert!(
                cleanup
                    .upgrade()
                    .is_none(),
                "monitor kept its root alive"
            );
            assert!(
                state
                    .monitor
                    .get()
                    .is_some(),
                "fixture lost its late cleanup work"
            );
            drop(monitor);
        }

        /// Given a live hook monitor, when shutdown runs, then its sink, set and deadline are drained.
        #[test]
        fn shutdown_drains_monitors_before_releasing_the_root() {
            crate::app::driver::run_role(|| async {
                // Given
                let mut driver = crate::app::driver::RoleDriver::start(crate::app::core::test_core()).unwrap();
                let state = add_monitor(
                    driver
                        .io_context()
                        .core(),
                );
                let key = state
                    .monitor
                    .get()
                    .unwrap();

                // When
                driver
                    .shutdown()
                    .await
                    .unwrap();

                // Then
                assert_eq!(
                    state
                        .sink
                        .get(),
                    None
                );
                assert_eq!(
                    state
                        .monitor
                        .get(),
                    None
                );
                let io = driver.io_context();
                assert!(
                    io.core()
                        .with_registry_mut(|registry| registry
                            .monitor_mut(key)
                            .is_none())
                );
                assert!(
                    !io.core()
                        .is_armed(
                            crate::runtime::deadline::DeadlineOwner::Monitor(key),
                            crate::runtime::deadline::DeadlineKind::MonitorSubscriptions
                        )
                );
            })
            .unwrap();
        }
    }

    #[test]
    fn notification_owns_and_releases_its_hook_monitor_marker() {
        let core = crate::app::core::test_core();
        let monitor = Rc::new(HookMonitorState {
            cleanup: core.cleanup_token(),
            options: HookOptionTarget::Global(OptionScope::SESSION),
            monitor: ValueCell::new(None),
            sink: ValueCell::new(None),
            target: FindState::default(),
            r#type: MonitorTargetKind::MONITOR_SESSION,
            id: -1,
            format: BString::default(),
        });
        let other = Rc::new(HookMonitorState {
            cleanup: core.cleanup_token(),
            options: monitor.options,
            monitor: ValueCell::new(None),
            sink: ValueCell::new(None),
            target: FindState::default(),
            r#type: monitor.r#type,
            id: monitor.id,
            format: BString::default(),
        });
        let mut payload = NotificationData::new();
        payload.set_hook_monitor(&monitor);
        assert_eq!(Rc::strong_count(&monitor), 2);
        assert!(Rc::ptr_eq(
            payload
                .hook_monitor()
                .unwrap(),
            &monitor
        ));
        assert_eq!(payload.log_bytes(&core), format!("_hooks_monitor={:p}", Rc::as_ptr(&monitor)).as_bytes());
        let mut visible = 0;
        payload.visit_public(&core, |_, _| visible += 1);
        assert_eq!(visible, 0);
        payload.set_hook_monitor(&other);
        assert_eq!(Rc::strong_count(&monitor), 1);
        assert_eq!(Rc::strong_count(&other), 2);
        drop(payload);
        assert_eq!(Rc::strong_count(&other), 1);
    }

    mod reentrant_hook {
        use std::ffi::CStr;

        use crate::app::driver::{RoleDriver, run_role};
        use crate::command::cmd::CmdFlow;
        use crate::command::cmd_queue::{QueueItemBatch, cmdq_next};
        use crate::mux::PaneId;
        use crate::mux::window::{Pane, window_pane_remove_ref};

        use super::super::*;

        const EVENT: &CStr = c"pane-killing-hook-test";

        #[test]
        fn pane_killing_hook_keeps_dispatch_and_followup_order() {
            run_role(|| async {
                let mut driver =
                    RoleDriver::start(crate::app::core::test_core()).expect("failed to start hook test driver");
                let model = driver
                    .io_context()
                    .core()
                    .handle();
                let mut pane_owner = Box::new(Pane::empty());
                pane_owner.id = PaneId::new(81);
                pane_owner.model = Some(model);
                let pane_key = driver
                    .io_context()
                    .core()
                    .with_registry_mut(|registry| {
                        let key = registry
                            .try_insert_pane(pane_owner)
                            .unwrap_or_else(|_| panic!("pane fixture registration failed"));
                        registry
                            .pane_mut(key)
                            .expect("registered pane disappeared")
                            .key = Some(key);
                        // Insertion already holds the pane's own reference.
                        assert_eq!(registry.pin_pane(key), Ok(2));
                        assert_eq!(registry.index_pane(key), None);
                        key
                    });
                let log = Rc::new(RefCell::new(Vec::new()));
                let before = Events::new(
                    driver
                        .io_context()
                        .core(),
                )
                .add_sink(EVENT.to_bytes(), {
                    let log = Rc::clone(&log);
                    move |notification| {
                        let payload = notification.data();
                        assert_eq!(payload.pane_key(b"pane"), Some(pane_key));
                        assert_eq!(
                            notification
                                .core()
                                .with_registry(|registry| registry.pane_key_by_id(PaneId::new(81))),
                            Some(pane_key)
                        );
                        log.borrow_mut()
                            .push("notification-before");
                    }
                });
                Events::new(
                    driver
                        .io_context()
                        .core(),
                )
                .add_hook_event(EVENT.to_bytes(), {
                    let log = Rc::clone(&log);
                    move |context| {
                        log.borrow_mut()
                            .push("hook-enqueued");
                        let kill = QueueItemBatch::callback(b"kill-trigger-pane", {
                            let log = Rc::clone(&log);
                            move |_, io| {
                                log.borrow_mut()
                                    .push("hook-kill");
                                io.core()
                                    .with_registry_mut(|registry| registry.detach_pane_index(pane_key));
                                window_pane_remove_ref(io.core(), pane_key, b"pane-killing hook test");
                                Ok(CmdFlow::Normal)
                            }
                        });
                        context
                            .core()
                            .command_queues()
                            .append(None, kill);
                        let followup = QueueItemBatch::callback(b"after-kill-trigger-pane", {
                            let log = Rc::clone(&log);
                            move |_, io| {
                                assert_eq!(
                                    io.core()
                                        .with_registry(|registry| registry.pane_key_by_id(PaneId::new(81))),
                                    None,
                                );
                                log.borrow_mut()
                                    .push("hook-followup");
                                Ok(CmdFlow::Normal)
                            }
                        });
                        context
                            .core()
                            .command_queues()
                            .append(None, followup);
                    }
                });
                let after = Events::new(
                    driver
                        .io_context()
                        .core(),
                )
                .add_sink(EVENT.to_bytes(), {
                    let log = Rc::clone(&log);
                    move |notification| {
                        let payload = notification.data();
                        assert_eq!(payload.pane_key(b"pane"), Some(pane_key));
                        log.borrow_mut()
                            .push("notification-after");
                    }
                });

                let mut payload = NotificationData::new();
                payload.set_pane_key(
                    driver
                        .io_context()
                        .core(),
                    b"pane",
                    pane_key,
                );
                Events::new(
                    driver
                        .io_context()
                        .core(),
                )
                .fire(Notification::custom(EVENT.to_bytes(), payload));
                log.borrow_mut()
                    .push("caller-after-fire");
                assert_eq!(cmdq_next(None, &mut driver.io_context()), 2);
                log.borrow_mut()
                    .push("caller-after-queue");

                Events::new(
                    driver
                        .io_context()
                        .core(),
                )
                .remove_sink(after);
                Events::new(
                    driver
                        .io_context()
                        .core(),
                )
                .remove_sink(before);

                assert_eq!(
                    *log.borrow(),
                    [
                        "notification-before",
                        "hook-enqueued",
                        "notification-after",
                        "caller-after-fire",
                        "hook-kill",
                        "hook-followup",
                        "caller-after-queue",
                    ],
                );
                assert_eq!(
                    driver
                        .io_context()
                        .core()
                        .with_registry(|registry| registry.pane_key_by_id(PaneId::new(81))),
                    None,
                );

                driver
                    .shutdown()
                    .await
                    .expect("hook test driver shutdown failed");
            })
            .expect("failed to create hook test runtime");
        }
    }

    mod hooks_monitor {
        //! What a hook option owns while it monitors, and hands back when it stops.
        //!
        //! A hook's monitor set is named by a key, so replacing or removing the hook
        //! has to destroy the set the old `hooks_monitor` named exactly once: the key
        //! is taken when the set goes, and a stale one would otherwise name whatever
        //! the registry hands out next.

        use std::ffi::{CStr, CString};

        use crate::app::core::CoreState;
        use crate::runtime::deadline::{DeadlineKind, DeadlineOwner};

        use super::super::*;

        const HOOK_NAME: &CStr = c"@monitor-test";

        /// Reads the hook entry while the root retains its option store.
        fn with_hook_option<R>(core: &CoreState, read: impl FnOnce(&OptionEntry) -> R) -> R {
            core.options(OptionOwner::Global)
                .with_entry(HOOK_NAME.to_bytes(), |option| {
                    read(option.expect("the hook option was created by the monitor"))
                })
        }

        /// The set the hook option currently monitors through.
        fn hook_monitor(core: &CoreState) -> Option<MonitorKey> {
            with_hook_option(core, |option| {
                option
                    .monitor()?
                    .state
                    .monitor
                    .get()
            })
        }

        fn add_hook_monitor_with_format(core: &CoreState, format: &CStr) {
            let mut target = FindState::default();
            cmd_find_clear_state(&mut target, FindFlags::empty());
            hooks_monitor_add_selected(
                core,
                HOOK_NAME.to_bytes(),
                MonitorTargetKind::MONITOR_SESSION,
                -1,
                format.to_bytes(),
                0,
                &target,
                None,
                HookOptionTarget::Global(OptionScope::SERVER),
            );
        }

        fn add_hook_monitor(core: &CoreState) {
            add_hook_monitor_with_format(core, c"#{session_name}");
        }

        fn remove_hook_monitor(core: &CoreState) {
            let mut options = core
                .global_options()
                .borrow_mut();
            let entry = options
                .get_only_mut(HOOK_NAME.to_bytes())
                .expect("hook option exists");
            let monitor = entry.take_monitor();
            drop(options);
            drop(monitor);
        }

        /// Drops the populated store after ending its borrow so monitor cleanup can re-enter the root.
        fn drop_hook_options(core: &CoreState) {
            let options = core
                .global_options()
                .replace(Box::new(OptionStore::new(None)));
            drop(options);
        }

        #[test]
        fn replacing_and_removing_a_hook_monitor_releases_exactly_one_set_each_time() {
            let _options = crate::app::server::tests::message::global_options_guard();
            let _events = crate::events::tests::registry_turn();
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .expect("hook monitor runtime");
            let _entered = runtime.enter();
            let core = CoreState::shared();

            add_hook_monitor(&core);
            let first = hook_monitor(&core).expect("the hook monitors through a set");

            add_hook_monitor(&core);
            let second = hook_monitor(&core).expect("the replacement monitors too");

            assert_ne!(first, second, "the replacement got its own set, so the old key must not still name one",);
            let armed = |key| core.is_armed(DeadlineOwner::Monitor(key), DeadlineKind::MonitorSubscriptions);
            assert!(!armed(first), "the replaced set released its check");
            assert!(armed(second), "the current set is the one being checked");

            remove_hook_monitor(&core);

            assert!(!armed(second), "removing the hook released the set it was monitoring through",);
            assert!(
                with_hook_option(&core, |option| option
                    .monitor()
                    .is_none()),
                "the option keeps no freed hook monitor",
            );

            remove_hook_monitor(&core);

            // Freeing the options while a hook is still monitoring reaches the same
            // teardown through the option entry's own destructor.
            add_hook_monitor(&core);
            let third = hook_monitor(&core).expect("the hook monitors again");
            drop_hook_options(&core);
            assert!(!armed(third), "freeing the option released the set it was monitoring through",);
        }

        /// What readers see of a format the hook monitor owns: the same raw bytes for
        /// as long as that hook is the option's, and nothing once it is not.
        #[test]
        fn a_hook_reports_its_own_format_until_it_is_replaced_or_removed() {
            let _options = crate::app::server::tests::message::global_options_guard();
            let _events = crate::events::tests::registry_turn();
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .expect("hook monitor format runtime");
            let _entered = runtime.enter();
            let core = CoreState::shared();

            // An embedded NUL cannot reach here: the format arrives as a C string.
            const FIRST: &CStr = c"#{session_name}";
            const SECOND: &CStr = c"#{pane_dead}";

            add_hook_monitor_with_format(&core, FIRST);
            assert_eq!(
                read_format(&core),
                Some(BString::from(FIRST.to_bytes())),
                "the hook reports the format it was given, byte for byte",
            );
            assert_eq!(
                read_to_string(&core),
                Some(BString::from(b"@monitor-test::#{session_name}")),
                "a session monitor prints as name::format",
            );

            add_hook_monitor_with_format(&core, SECOND);
            assert_eq!(
                read_format(&core),
                Some(BString::from(SECOND.to_bytes())),
                "the replacement reports its own format, not the freed one",
            );

            remove_hook_monitor(&core);
            assert_eq!(read_format(&core), None, "a removed hook reports no subscription",);
            assert_eq!(read_to_string(&core), None, "a removed hook has no value to print",);

            drop_hook_options(&core);
        }

        /// The format `hooks_monitor_get` hands back, copied while the hook owns it.
        fn read_format(core: &CoreState) -> Option<BString> {
            with_hook_option(core, |option| {
                let (r#type, id, format) = hooks_monitor_get(option)?;
                assert!(
                    r#type == MonitorTargetKind::MONITOR_SESSION,
                    "the hook reports the type it was added with",
                );
                assert_eq!(id, -1, "the hook's id");
                Some(BString::from(format))
            })
        }

        /// The printed value, which the caller owns and frees as it always did.
        fn read_to_string(core: &CoreState) -> Option<BString> {
            with_hook_option(core, |option| {
                option
                    .monitor()?
                    .to_bytes(option.name())
            })
        }

        mod hooks_monitor_allocation {
            //! Exit behaviour of a hook monitor's own allocations when one is refused.
            //!
            //! A hook monitor used to be `xcalloc`ed with an `xstrdup`ed format, each of
            //! which ended the process under its own diagnostic rather than leaving a
            //! half-built subscription behind. Owning both natively keeps that policy, so
            //! there are still exactly two allocations to keep it for.
            //!
            //! That is a process-level fact, so each case re-runs this test binary as a
            //! child under the shared allocation interposer, which refuses exactly the one
            //! reservation under test.

            use std::mem::size_of;
            use std::path::Path;
            use std::process::Output;

            use crate::app::log::{log_add_level, log_open};
            use crate::platform::alloc_failure_harness::{
                arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root, run_child,
            };

            use super::*;

            /// Length of the format a refused copy is asked to take. It is odd and unusual
            /// so no unrelated allocation in the child matches it, and far from the size of
            /// the hook monitor itself.
            const FORMAT_SIZE: usize = 4093;

            const CHILD_ENV: &str = "SOMA_EVENTS_HOOKS_MONITOR_ALLOC_FAILURE_CHILD";
            const LOG_PREFIX: &str = "tmux-events-hooks-monitor-allocation-";
            const PROCEEDED: &str = "proceeded";

            #[repr(C)]
            struct RcAllocation<T> {
                _strong: usize,
                _weak: usize,
                _value: T,
            }

            #[derive(Clone, Copy)]
            enum Site {
                /// The hook monitor's own copy of the format, the old `xstrdup`.
                Format,
                /// The hook monitor itself, the old `xcalloc(1, sizeof *hm)`.
                Parent,
            }

            const SITES: [Site; 2] = [Site::Format, Site::Parent];

            impl Site {
                fn case(self) -> &'static str {
                    match self {
                        Self::Format => "format",
                        Self::Parent => "parent",
                    }
                }

                fn child_test(self) -> &'static str {
                    match self {
                        Self::Format => concat!(
                            "events::hooks::tests::hooks_monitor::hooks_monitor_allocation::",
                            "format_child"
                        ),
                        Self::Parent => concat!(
                            "events::hooks::tests::hooks_monitor::hooks_monitor_allocation::",
                            "parent_child"
                        ),
                    }
                }

                /// Byte count the interposer refuses. Both sites reserve exactly what they
                /// need, so this is also the size the diagnostic accounts for.
                fn fail_size(self) -> usize {
                    match self {
                        Self::Format => FORMAT_SIZE,
                        Self::Parent => size_of::<RcAllocation<HookMonitorState>>(),
                    }
                }

                /// Text the refused reservation is fatal under, kept from the allocator C
                /// used at that step.
                fn expected_fatal(self) -> String {
                    match self {
                        Self::Format => "fatal: Cannot allocate memory: xstrdup".to_owned(),
                        Self::Parent => format!(
                            "fatal: Cannot allocate memory: xcalloc: allocating {} bytes",
                            size_of::<HookMonitorState>()
                        ),
                    }
                }
            }

            #[test]
            fn hook_monitor_format_allocation_failure_exits_like_fatal() {
                prove_fatal(Site::Format);
            }

            #[test]
            fn hook_monitor_allocation_failure_exits_like_fatal() {
                prove_fatal(Site::Parent);
            }

            /// Negative control: the same children adding the same hook monitor with only
            /// the interposer removed. Each path then finishes and records it, so the fatal
            /// exits above are attributable to the injected failure rather than to the hook
            /// monitor or the child harness.
            #[test]
            fn hook_monitor_allocation_paths_proceed_without_the_injected_failure() {
                for site in SITES {
                    let run_root = new_run_root(&format!("events-hooks-monitor-control-{}", site.case()));

                    let output = spawn(&run_root, site, None);
                    let log = child_log(&run_root, LOG_PREFIX);

                    assert_eq!(
                        output
                            .status
                            .code(),
                        Some(0),
                        "{} control child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                        site.case(),
                        output.status,
                        String::from_utf8_lossy(&output.stdout),
                        String::from_utf8_lossy(&output.stderr),
                    );
                    assert!(
                        !log.contains("fatal:"),
                        "{} control child reported a fatal without an injected failure:\n{log}",
                        site.case(),
                    );
                    assert!(
                        run_root
                            .join(PROCEEDED)
                            .is_file(),
                        "{} control child never reached the end of the production path",
                        site.case(),
                    );

                    std::fs::remove_dir_all(&run_root)
                        .expect("failed to clean the hook monitor control directory");
                }
            }

            fn prove_fatal(site: Site) {
                let run_root = new_run_root(&format!("events-hooks-monitor-{}", site.case()));
                let preload = compile_interposer(&run_root);

                let output = spawn(&run_root, site, Some(&preload));
                let log = child_log(&run_root, LOG_PREFIX);

                assert_eq!(
                    output
                        .status
                        .code(),
                    Some(1),
                    "{} refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                    site.case(),
                    output.status,
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr),
                );
                let stderr = String::from_utf8_lossy(&output.stderr);
                assert!(
                    !stderr.contains("memory allocation of"),
                    "{} aborted in the allocator instead of exiting like fatal:\n{stderr}",
                    site.case(),
                );
                assert_timestamped_fatal(&log, &site.expected_fatal());
                assert!(
                    !run_root
                        .join(PROCEEDED)
                        .exists(),
                    "{} recorded progress after a refused allocation",
                    site.case(),
                );

                std::fs::remove_dir_all(&run_root).expect("failed to clean the hook monitor failure directory");
            }

            fn spawn(run_root: &Path, site: Site, preload: Option<&Path>) -> Output {
                run_child(run_root, CHILD_ENV, site.child_test(), site.fail_size(), preload)
            }

            /// Adds one hook monitor in the child with the interposer already armed.
            ///
            /// The option entry and every other allocation the first add needs are made
            /// before arming, and the long format is built with spare capacity, so the only
            /// reservations the armed add still makes are the format copy and the hook
            /// monitor itself.
            fn run_armed_add() {
                if std::env::var_os(CHILD_ENV).is_none() {
                    return;
                }
                let _options = crate::app::server::tests::message::global_options_guard();
                let _events = crate::events::tests::registry_turn();
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_time()
                    .build()
                    .expect("hook monitor allocation runtime");
                let _entered = runtime.enter();
                let core = CoreState::shared();

                let mut format = Vec::with_capacity(2 * FORMAT_SIZE);
                format.resize(FORMAT_SIZE, b'f');
                let format = CString::new(format).expect("the long format has no NUL");

                log_add_level();
                log_open(b"events-hooks-monitor-allocation");
                add_hook_monitor_with_format(&core, format.as_c_str());
                remove_hook_monitor(&core);

                arm_interposer();
                add_hook_monitor_with_format(&core, format.as_c_str());

                std::fs::write(PROCEEDED, b"1").expect("failed to record hook monitor progress");
                remove_hook_monitor(&core);
                drop_hook_options(&core);
            }

            /// The two children run the same path; which reservation is refused is the
            /// size the parent armed the interposer with.
            #[test]
            fn format_child() {
                run_armed_add();
            }

            #[test]
            fn parent_child() {
                run_armed_add();
            }
        }
    }
}
