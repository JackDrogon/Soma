use crate::app::core::{CoreHandle, CoreState};
use crate::app::tmux::c_bytes;
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_find::{
    FindFlags, cmd_find_clear_state, cmd_find_copy_state, cmd_find_empty_state, cmd_find_from_nothing,
    cmd_find_from_pane, cmd_find_from_session, cmd_find_from_winlink, cmd_find_from_winlink_pane,
    cmd_find_valid_state,
};
use crate::command::cmd_parse::ParseError;
use crate::command::cmd_queue::{QueueItemId, QueueState, QueueStateFlags, cmdq_add_formats, cmdq_get_command};
use crate::events::payload::{Notification, NotificationData};
use crate::events::{
    EventContext, events_add_hook_event, events_add_sink, events_fire, events_is_hook_event,
    events_out_of_memory, events_own, events_remove_sink,
};
use crate::platform::bytes::build_c_string_or_fatal;
use bstr::BString;
use std::cell::Cell as ValueCell;
use std::ptr::{self, NonNull};
use std::rc::{Rc, Weak};

pub use crate::format::FormatTree;
pub use crate::mux::session::Session;

use crate::config::options::{
    OPTIONS_TABLE, OptionDef, OptionEntry, OptionFlags, OptionOwner, OptionScope, OptionStore,
};

pub use crate::events::EventSink;
pub use crate::events::monitor::{MonitorChange, MonitorTargetKind};
use crate::events::monitor::{
    monitor_add, monitor_create_session, monitor_destroy, monitor_get_fire_count, monitor_get_fire_time,
};
use crate::mux::model::{ClientKey, MonitorKey};

use crate::app::log::{LogBytes, log_get_level};
use crate::command::cmd::CmdList;
use crate::platform::xmalloc::xmemdup;

struct HookData {
    core: CoreHandle,
    name: BString,
    target: FindState,
    client: Option<ClientKey>,
    expand: bool,
}

type HookAction = Result<Rc<CmdList>, BString>;

#[derive(Clone, Copy)]
enum HookOptionTarget {
    Global(OptionScope),
    Local(OptionScope),
    #[cfg(test)]
    Test(NonNull<OptionStore>),
}

/// State shared by an owned hook monitor, its callback, and its event sink.
struct HookMonitorState {
    core: CoreHandle,
    options: HookOptionTarget,
    monitor: ValueCell<Option<MonitorKey>>,
    sink: ValueCell<Option<NonNull<EventSink>>>,
    target: FindState,
    r#type: MonitorTargetKind,
    id: i32,
    format: BString,
}

/// A hook monitor owned by its option entry.
pub(crate) struct HookMonitor {
    state: Rc<HookMonitorState>,
}

impl Drop for HookMonitor {
    fn drop(&mut self) {
        if let Some(sink) = ValueCell::take(
            &self
                .state
                .sink,
        ) {
            // SAFETY: this monitor registered `sink` and takes it exactly once.
            unsafe { events_remove_sink(sink.as_ptr()) };
        }
        if let Some(key) = ValueCell::take(
            &self
                .state
                .monitor,
        ) {
            // SAFETY: this monitor registered `key` and takes it exactly once.
            unsafe {
                monitor_destroy(
                    self.state
                        .core,
                    key,
                )
            };
        }
    }
}

pub const FORMAT_NOJOBS: i32 = 0x4;
pub const FORMAT_NONE: i32 = 0;
unsafe fn hooks_insert_one(
    item: Option<QueueItemId>,
    data: &HookData,
    command_list: &Rc<CmdList>,
    state: &Rc<QueueState>,
) -> QueueItemId {
    if log_get_level() != 0 {
        let printed = command_list.print(0);
        crate::log_debug!(
            "hooks_insert_one: hook {} is: {}",
            LogBytes::new(&data.name),
            LogBytes::new(&printed),
        );
    }
    let new_item = cmdq_get_command(Rc::clone(command_list), Some(Rc::clone(state)));
    if let Some(item) = item {
        return data
            .core
            .state()
            .insert_after(item, new_item);
    }
    data.core
        .state()
        .append(ptr::null_mut(), new_item)
}

unsafe fn hooks_parse(
    data: &HookData,
    target: &FindState,
    formats: &FormatTree,
    value: &[u8],
) -> Result<Rc<CmdList>, ParseError> {
    if !data.expand {
        return CmdList::parse(value, None);
    }
    let core = data.core;
    let client = match data.client {
        Some(key) => core.with_registry(|registry| match registry.client(key) {
            Some(client) => ptr::from_ref(client).cast_mut(),
            None => ptr::null_mut(),
        }),
        None => ptr::null_mut(),
    };
    let mut tree =
        FormatTree::new_with_defaults(core, None, client, target.session(), target.winlink(), target.pane());
    tree.merge(formats);
    let expanded = tree.expand(value);
    CmdList::parse(&expanded, None)
}

fn hooks_collect_entry(option: &mut OptionEntry, data: &HookData) -> Vec<HookAction> {
    let name = &data.name[..];
    let expand = data.expand;
    option.hook_fired();
    if name.first() == Some(&b'@') {
        return vec![Err(option.to_bytes(None, false))];
    }

    let mut actions = Vec::new();
    for option_item in option.array_items() {
        if expand {
            actions.push(Err(option_item.string()));
        } else if let Some(command) = option_item.command() {
            actions.push(Ok(command));
        }
    }
    actions
}

fn hooks_collect_only(options: &mut OptionStore, data: &HookData) -> Option<Vec<HookAction>> {
    let option = options.get_only_mut(&data.name)?;
    Some(hooks_collect_entry(option, data))
}

fn hooks_collect_view(core: &CoreState, owner: OptionOwner, data: &HookData) -> Option<Vec<HookAction>> {
    core.options(owner)
        .with_entry_mut(&data.name, |option| option.map(|option| hooks_collect_entry(option, data)))
}

unsafe fn hooks_collect_selected(
    data: &HookData,
    target: &FindState,
    selected: Option<HookOptionTarget>,
) -> Option<Vec<HookAction>> {
    let core = data.core;
    if let Some(selected) = selected {
        return hooks_with_monitor_options(core, target, selected, |options| hooks_collect_only(options, data));
    }

    let state = core.state();
    let session_pointer = target.session();
    let mut actions = if let Some(session) = session_pointer.as_ref() {
        hooks_collect_view(state, session.option_owner(), data)
    } else {
        hooks_collect_view(state, OptionOwner::GlobalSession, data)
    };
    let pane_pointer = target.pane();
    if actions.is_none()
        && let Some(pane) = pane_pointer.as_ref()
    {
        actions = hooks_collect_view(state, OptionOwner::Pane(pane.model_key()), data);
    }
    let winlink_pointer = target.winlink();
    if actions.is_none()
        && let Some(winlink) = winlink_pointer.as_ref()
    {
        let window = &*winlink.window();
        actions = hooks_collect_view(state, window.option_owner(), data);
    }
    actions
}

unsafe fn hooks_insert(
    mut item: Option<QueueItemId>,
    data: &HookData,
    formats: &mut FormatTree,
    selected: Option<HookOptionTarget>,
) {
    let mut target = FindState::default();
    crate::log_debug!("hooks_insert: inserting hook {}", LogBytes::new(&data.name));
    cmd_find_clear_state(&mut target, FindFlags::empty());
    if cmd_find_empty_state(&data.target) != 0 || cmd_find_valid_state(&data.target) == 0 {
        cmd_find_from_nothing(&mut target, FindFlags::empty());
    } else {
        cmd_find_copy_state(&mut target, &data.target);
    }
    let Some(actions) = hooks_collect_selected(data, &target, selected) else {
        crate::log_debug!("hooks_insert: hook {} not found", LogBytes::new(&data.name));
        return;
    };
    let event = item.and_then(|item| {
        data.core
            .state()
            .queue_item(item)
            .event()
            .as_ref()
    });
    let state = Rc::new(QueueState::new(Some(&target), event, QueueStateFlags::NO_HOOKS));
    cmdq_add_formats(&state, formats);
    for action in actions {
        match action {
            Ok(command) => item = Some(hooks_insert_one(item, data, &command, &state)),
            Err(value) => match hooks_parse(data, &target, formats, &value) {
                Ok(command) => item = Some(hooks_insert_one(item, data, &command, &state)),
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
                            LogBytes::new(&data.name),
                            LogBytes::new(error),
                        );
                    } else {
                        match item {
                            Some(item) => data
                                .core
                                .state()
                                .queue_item(item)
                                .error_fmt(|message| message.bytes(error)),
                            None => data
                                .core
                                .state()
                                .report_queue_error(|message| message.bytes(error)),
                        }
                    }
                }
            },
        }
    }
}
unsafe fn hooks_insert_event(
    core: CoreHandle,
    item: Option<QueueItemId>,
    notification: &Notification,
    selected: Option<HookOptionTarget>,
    expand: bool,
) {
    if item.is_some_and(|item| {
        core.state()
            .queue_item(item)
            .flags()
            .contains(QueueStateFlags::NO_HOOKS)
    }) {
        return;
    }
    let payload = notification.data();
    let client = payload
        .client(b"client")
        .unwrap_or(ptr::null_mut());
    let mut ft = match item {
        Some(item) => FormatTree::new(core, client, item, FORMAT_NONE, FORMAT_NOJOBS),
        None => FormatTree::new_no_jobs(core, client, None, FORMAT_NONE, FORMAT_NOJOBS),
    };
    payload.add_formats(ptr::from_mut(&mut *ft), b"hook_");
    let tree = &mut *ft;
    let name = events_own(notification.name());
    tree.add(b"hook", |message| message.bytes(&name));
    tree.log_debug(b"hooks_insert_event");
    let mut target = FindState::default();
    cmd_find_clear_state(&mut target, FindFlags::empty());
    payload.get_target(&mut target);
    let client = client
        .as_ref()
        .and_then(|client| client.model_key);
    let data = HookData {
        core,
        name,
        target,
        client,
        expand,
    };
    hooks_insert(item, &data, tree, selected);
}
unsafe fn hooks_event_cb(context: &EventContext<'_>) {
    let notification = &**context;
    let payload = notification.data();
    if payload
        .pointer::<HookMonitor>(b"_hooks_monitor")
        .is_some()
    {
        return;
    }
    let core = context
        .core()
        .handle();
    if let Some(item) = payload.queue_item() {
        hooks_insert_event(core, Some(item), notification, None, false);
        return;
    }
    let item = core
        .state()
        .running(ptr::null_mut());
    if item.is_none_or(|item| {
        !core
            .state()
            .queue_item(item)
            .flags()
            .contains(QueueStateFlags::NO_HOOKS)
    }) {
        hooks_insert_event(core, None, notification, None, false);
    }
}
/// Makes `name` a hook event, so firing it inserts whatever commands the
/// matching option holds.
///
/// tmux recorded the name in a list of its own beside the sink it registered.
/// The sink is that record now, so this keeps the list's one rule: a name
/// already known stays as it is, with nothing added a second time.
pub(crate) unsafe fn hooks_add_event(name: *const ::core::ffi::c_char) {
    events_add_hook_event(name, |notification| hooks_event_cb(notification));
}
pub(crate) unsafe fn hooks_is_event(name: *const ::core::ffi::c_char) -> i32 {
    events_is_hook_event(name) as i32
}
pub unsafe fn hooks_valid_event_name(name: *const ::core::ffi::c_char) -> i32 {
    if *name as i32 == '@' as i32 {
        return 1 as i32;
    }
    OptionDef::find(c_bytes!(name)).is_some_and(|definition| {
        definition
            .flags
            .contains(OptionFlags::HOOK)
    }) as i32
}
pub(crate) unsafe fn hooks_build_events() {
    for oe in OPTIONS_TABLE {
        if OptionFlags::contains(&oe.flags, OptionFlags::HOOK) {
            let name = build_c_string_or_fatal(|value| {
                value.bytes(
                    oe.name
                        .as_bytes(),
                )
            });
            hooks_add_event(name.as_ptr());
        }
    }
}
pub(crate) unsafe fn hooks_run(core: CoreHandle, item_id: QueueItemId, name: &[u8]) {
    let target = core
        .state()
        .queue_item(item_id)
        .target();
    let mut hook_target = FindState::default();
    cmd_find_copy_state(&mut hook_target, &target);
    let client = core
        .state()
        .queue_item(item_id)
        .client()
        .as_ref()
        .and_then(|client| client.model_key);
    let data = HookData {
        core,
        name: events_own(name),
        target: hook_target,
        client,
        expand: false,
    };
    let mut formats = FormatTree::new_no_jobs(core, ptr::null_mut(), None, 0, FORMAT_NOJOBS);
    let tree = &mut *formats;
    tree.add(b"hook", |message| message.bytes(&data.name));
    tree.log_debug(b"hooks_run");
    hooks_insert(Some(item_id), &data, tree, None);
}
pub(crate) fn hooks_monitor_remove(options: &mut OptionStore, name: &[u8]) {
    let Some(option) = options.get_only_mut(name) else {
        return;
    };
    let monitor = option.take_monitor();
    drop(monitor);
}

unsafe fn hooks_with_monitor_options<R>(
    core: CoreHandle,
    target: &FindState,
    selected: HookOptionTarget,
    use_options: impl FnOnce(&mut OptionStore) -> R,
) -> R {
    match selected {
        HookOptionTarget::Global(scope) => {
            let state = core.state();
            let cell = match scope {
                OptionScope::SERVER => state.global_options(),
                OptionScope::SESSION => state.global_session_options(),
                _ => state.global_window_options(),
            };
            let mut options = cell.borrow_mut();
            use_options(options.as_mut())
        }
        HookOptionTarget::Local(scope) => {
            let options = match scope {
                OptionScope::SESSION => target
                    .session()
                    .as_ref()
                    .map(Session::options),
                OptionScope::PANE => target
                    .pane()
                    .as_ref()
                    .map(|pane| pane.options()),
                _ => target
                    .window()
                    .as_ref()
                    .map(|window| window.options()),
            }
            .expect("hook monitor target is no longer live");
            use_options(&mut *options)
        }
        #[cfg(test)]
        HookOptionTarget::Test(options) => use_options(&mut *options.as_ptr()),
    }
}
unsafe fn hooks_monitor_hook_cb(notification: &Notification, monitor: &Rc<HookMonitorState>) {
    let payload = notification.data();
    if payload.pointer::<HookMonitorState>(b"_hooks_monitor") == Some(Rc::as_ptr(monitor).cast_mut()) {
        hooks_insert_event(
            monitor.core,
            monitor
                .core
                .state()
                .running(ptr::null_mut()),
            notification,
            Some(monitor.options),
            true,
        );
    }
}
unsafe fn hooks_monitor_cb(core: &CoreState, change: &MonitorChange, monitor: &Rc<HookMonitorState>) {
    let event = {
        let (client_pointer, session_pointer, winlink_pointer, pane_pointer) = core.with_registry(|registry| {
            (
                change
                    .client_key()
                    .and_then(|key| registry.client(key))
                    .map_or(ptr::null_mut(), |client| ptr::from_ref(client).cast_mut()),
                change
                    .session_key()
                    .and_then(|key| registry.session(key))
                    .map_or(ptr::null_mut(), |session| ptr::from_ref(session).cast_mut()),
                change
                    .winlink_key()
                    .and_then(|key| registry.winlink(key))
                    .map_or(ptr::null_mut(), |winlink| ptr::from_ref(winlink).cast_mut()),
                change
                    .pane_key()
                    .and_then(|key| registry.pane(key))
                    .map_or(ptr::null_mut(), |pane| ptr::from_ref(pane).cast_mut()),
            )
        });
        let mut target = FindState::default();
        let mut event = NotificationData::new();
        let payload = &mut *event;
        let marker = Rc::clone(monitor);
        payload.set_pointer(
            b"_hooks_monitor",
            Rc::as_ptr(monitor).cast_mut(),
            Some(Box::new(move || drop(marker))),
        );
        cmd_find_clear_state(&mut target, FindFlags::empty());
        if let (Some(winlink), Some(pane)) = (winlink_pointer.as_ref(), pane_pointer.as_ref())
            && pane.window() == winlink.window()
        {
            cmd_find_from_winlink_pane(&mut target, winlink_pointer, pane_pointer, FindFlags::empty());
        } else if !winlink_pointer.is_null() {
            cmd_find_from_winlink(&mut target, winlink_pointer, FindFlags::empty());
        } else if !pane_pointer.is_null() {
            cmd_find_from_pane(&mut target, pane_pointer, FindFlags::empty());
        } else if !session_pointer.is_null() {
            cmd_find_from_session(&mut target, session_pointer, FindFlags::empty());
        } else {
            cmd_find_copy_state(&mut target, &monitor.target);
        }
        payload.set_target(&target);
        // A change reports an absent value as the empty string, not as a missing item.
        payload.set(b"value", change.value());
        match change.last() {
            Some(last) => payload.set(b"last", last),
            None => payload.set(b"last", b""),
        }
        if let Some(client) = client_pointer.as_mut() {
            payload.set_client(b"client", client);
        }
        if let Some(session) = session_pointer.as_ref() {
            payload.set_session(b"session", session);
        }
        // The payload retains sessions, windows and panes; the winlink itself is only read.
        if let Some(winlink) = winlink_pointer.as_ref() {
            if session_pointer.is_null() {
                payload.set_session(b"session", &*winlink.session());
            }
            payload.set_window(b"window", &*winlink.window());
            payload.set_int(b"window_index", winlink.idx);
        }
        if let Some(pane) = pane_pointer.as_mut() {
            payload.set_pane(b"pane", pane);
            if winlink_pointer.is_null() {
                payload.set_window(b"window", &*pane.window());
            }
        }
        event
    };
    events_fire(Notification::custom(change.name(), event));
}
unsafe fn hooks_monitor_add_selected(
    core: CoreHandle,
    name: &[u8],
    r#type: MonitorTargetKind,
    id: i32,
    format: &[u8],
    flags: i32,
    target: &FindState,
    session: *mut Session,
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
        core,
        options: option_target,
        monitor: ValueCell::new(None),
        sink: ValueCell::new(None),
        target: state,
        r#type,
        id,
        format: events_own(format),
    })
    .unwrap_or_else(|_| events_out_of_memory(size_of::<HookMonitorState>()));

    let callback: Weak<HookMonitorState> = Rc::downgrade(&monitor);
    let key = monitor_create_session(session, core, move |core, change| {
        if let Some(monitor) = callback.upgrade() {
            hooks_monitor_cb(core, change, &monitor);
        }
    });
    ValueCell::set(&monitor.monitor, Some(key));

    let callback = Rc::downgrade(&monitor);
    let name_string = build_c_string_or_fatal(|output| output.bytes(name));
    let sink = events_add_sink(name_string.as_ptr(), move |notification| {
        if let Some(monitor) = callback.upgrade() {
            hooks_monitor_hook_cb(notification, &monitor);
        }
    });
    ValueCell::set(&monitor.sink, NonNull::new(sink));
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

pub(crate) unsafe fn hooks_monitor_add(
    core: CoreHandle,
    name: &[u8],
    r#type: MonitorTargetKind,
    id: i32,
    format: &[u8],
    flags: i32,
    target: &FindState,
    session: *mut Session,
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
pub(crate) unsafe fn hooks_monitor_to_string(o: *mut OptionEntry) -> *mut ::core::ffi::c_char {
    let option = &*o;
    let Some(hm) = option.monitor() else {
        return ptr::null_mut();
    };
    let monitor = &hm.state;
    let name = option.name();
    match monitor.r#type {
        MonitorTargetKind::MONITOR_SESSION
        | MonitorTargetKind::MONITOR_PANE
        | MonitorTargetKind::MONITOR_ALL_PANES
        | MonitorTargetKind::MONITOR_WINDOW
        | MonitorTargetKind::MONITOR_ALL_WINDOWS => {}
        _ => return ptr::null_mut(),
    }
    let value = build_c_string_or_fatal(|out| {
        out.bytes(&name);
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
    xmemdup(
        value
            .as_ptr()
            .cast(),
        value
            .as_bytes()
            .len(),
    )
}
/// Borrows a monitor's type, target id, and raw format bytes from its option.
pub(crate) fn hooks_monitor_get(option: &OptionEntry) -> Option<(MonitorTargetKind, i32, &[u8])> {
    let monitor = &option
        .monitor()?
        .state;
    Some((monitor.r#type, monitor.id, &monitor.format))
}

fn hooks_monitor_state(option: &OptionEntry) -> Option<(CoreHandle, MonitorKey, BString)> {
    let monitor = &option
        .monitor()?
        .state;
    let key = ValueCell::get(&monitor.monitor)?;
    Some((monitor.core, key, BString::from(option.name())))
}

pub(crate) fn hooks_monitor_get_fire_count(option: &OptionEntry) -> u32 {
    let Some((core, key, name)) = hooks_monitor_state(option) else {
        return 0;
    };
    monitor_get_fire_count(core, key, &name)
}
pub(crate) fn hooks_monitor_get_fire_time(option: &OptionEntry) -> i64 {
    let Some((core, key, name)) = hooks_monitor_state(option) else {
        return 0;
    };
    monitor_get_fire_time(core, key, &name)
}
#[cfg(test)]
mod tests {
    mod reentrant_hook {
        use std::ffi::CStr;
        use std::ptr;

        use crate::app::driver::{RoleDriver, run_role};
        use crate::command::cmd::CmdFlow;
        use crate::command::cmd_queue::{cmdq_get_callback, cmdq_next};
        use crate::events::{events_add_hook_event, events_add_sink, events_fire, events_remove_sink};
        use crate::mux::PaneId;
        use crate::mux::window::{Pane, window_pane_remove_ref};

        use super::super::*;

        const EVENT: &CStr = c"pane-killing-hook-test";

        unsafe fn record(log: *mut Vec<&'static str>, event: &'static str) {
            (*log).push(event);
        }

        #[test]
        fn pane_killing_hook_keeps_dispatch_and_followup_order() {
            run_role(|| async {
                let mut driver =
                    RoleDriver::start(crate::app::core::test_core()).expect("failed to start hook test driver");
                let model = driver
                    .io_context()
                    .core_handle();
                let mut pane_owner = Box::new(Pane::empty());
                pane_owner.id = PaneId::new(81);
                pane_owner.model = Some(model);
                let pane_pointer = pane_owner.as_mut() as *mut Pane;
                let pane_key = unsafe {
                    model.with_registry(|registry| {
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
                    })
                };
                let mut log = Vec::new();
                let log_pointer = &raw mut log;

                unsafe {
                    let before = events_add_sink(EVENT.as_ptr(), move |notification| {
                        let payload = notification.data();
                        assert_eq!(payload.pane(b"pane"), Some(pane_pointer));
                        assert_eq!(
                            model.with_registry(|registry| registry.pane_key_by_id(PaneId::new(81))),
                            Some(pane_key)
                        );
                        record(log_pointer, "notification-before");
                    });
                    events_add_hook_event(EVENT.as_ptr(), move |_| {
                        record(log_pointer, "hook-enqueued");
                        let kill = cmdq_get_callback(c"kill-trigger-pane".as_ptr(), move |_, _| {
                            record(log_pointer, "hook-kill");
                            model.with_registry(|registry| registry.detach_pane_index(pane_key));
                            window_pane_remove_ref(pane_pointer, c"pane-killing hook test".as_ptr());
                            Ok(CmdFlow::Normal)
                        });
                        model
                            .state()
                            .append(ptr::null_mut(), kill);
                        let followup = cmdq_get_callback(c"after-kill-trigger-pane".as_ptr(), move |_, _| {
                            assert_eq!(
                                model.with_registry(|registry| registry.pane_key_by_id(PaneId::new(81))),
                                None,
                            );
                            record(log_pointer, "hook-followup");
                            Ok(CmdFlow::Normal)
                        });
                        model
                            .state()
                            .append(ptr::null_mut(), followup);
                    });
                    let after = events_add_sink(EVENT.as_ptr(), move |notification| {
                        let payload = notification.data();
                        assert_eq!(payload.pane(b"pane"), Some(pane_pointer));
                        record(log_pointer, "notification-after");
                    });

                    let mut payload = NotificationData::new();
                    payload.set_pane(b"pane", &mut *pane_pointer);
                    events_fire(Notification::custom(EVENT.to_bytes(), payload));
                    record(log_pointer, "caller-after-fire");
                    assert_eq!(cmdq_next(ptr::null_mut(), &mut driver.io_context()), 2);
                    record(log_pointer, "caller-after-queue");

                    events_remove_sink(after);
                    events_remove_sink(before);
                }

                assert_eq!(
                    log,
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
                    unsafe { model.with_registry(|registry| registry.pane_key_by_id(PaneId::new(81))) },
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
        use crate::platform::libc_bindings::free;
        use crate::runtime::deadline::{DeadlineKind, DeadlineOwner};

        use super::super::*;

        const HOOK_NAME: &CStr = c"@monitor-test";

        unsafe fn hook_option(options: *mut OptionStore) -> *mut OptionEntry {
            // SAFETY: the fixture keeps its option store live for every lookup.
            (&mut *options)
                .get_only_mut(HOOK_NAME.to_bytes())
                .map_or(ptr::null_mut(), ptr::from_mut)
        }

        /// The set the hook option currently monitors through.
        unsafe fn hook_monitor(oo: *mut OptionStore) -> Option<(CoreHandle, MonitorKey)> {
            let o = hook_option(oo);
            assert!(!o.is_null(), "the hook option was created by the monitor");
            let monitor = (&*o).monitor()?;
            monitor
                .state
                .monitor
                .get()
                .map(|key| {
                    (
                        monitor
                            .state
                            .core,
                        key,
                    )
                })
        }

        unsafe fn add_hook_monitor_with_format(core: CoreHandle, oo: *mut OptionStore, format: &CStr) {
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
                ptr::null_mut(),
                HookOptionTarget::Test(NonNull::new(oo).expect("hook option store is null")),
            );
        }

        unsafe fn add_hook_monitor(core: CoreHandle, oo: *mut OptionStore) {
            add_hook_monitor_with_format(core, oo, c"#{session_name}");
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
            let core = Box::new(CoreState::new());
            let handle = core.handle();
            let options = Box::into_raw(Box::new(OptionStore::new(None)));

            unsafe { add_hook_monitor(handle, options) };
            let (_, first) = unsafe { hook_monitor(options) }.expect("the hook monitors through a set");

            unsafe { add_hook_monitor(handle, options) };
            let (_, second) = unsafe { hook_monitor(options) }.expect("the replacement monitors too");

            assert_ne!(first, second, "the replacement got its own set, so the old key must not still name one",);
            let armed = |key| unsafe {
                handle.is_armed(DeadlineOwner::Monitor(key), DeadlineKind::MonitorSubscriptions)
            };
            assert!(!armed(first), "the replaced set released its check");
            assert!(armed(second), "the current set is the one being checked");

            unsafe { hooks_monitor_remove(&mut *options, HOOK_NAME.to_bytes()) };

            assert!(!armed(second), "removing the hook released the set it was monitoring through",);
            let o = unsafe { hook_option(options) };
            assert!(
                unsafe { &*o }
                    .monitor()
                    .is_none(),
                "the option keeps no freed hook monitor",
            );

            unsafe { hooks_monitor_remove(&mut *options, HOOK_NAME.to_bytes()) };

            // Freeing the options while a hook is still monitoring reaches the same
            // teardown through the option entry's own destructor.
            unsafe { add_hook_monitor(handle, options) };
            let (_, third) = unsafe { hook_monitor(options) }.expect("the hook monitors again");
            unsafe { drop(Box::from_raw(options)) };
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
            let core = Box::new(CoreState::new());
            let handle = core.handle();
            let options = Box::into_raw(Box::new(OptionStore::new(None)));

            // An embedded NUL cannot reach here: the format arrives as a C string.
            const FIRST: &CStr = c"#{session_name}";
            const SECOND: &CStr = c"#{pane_dead}";

            unsafe { add_hook_monitor_with_format(handle, options, FIRST) };
            let o = unsafe { hook_option(options) };
            assert_eq!(
                unsafe { read_format(o) },
                Some(BString::from(FIRST.to_bytes())),
                "the hook reports the format it was given, byte for byte",
            );
            assert_eq!(
                unsafe { read_to_string(o) },
                Some(c"@monitor-test::#{session_name}".to_owned()),
                "a session monitor prints as name::format",
            );

            unsafe { add_hook_monitor_with_format(handle, options, SECOND) };
            assert_eq!(
                unsafe { read_format(o) },
                Some(BString::from(SECOND.to_bytes())),
                "the replacement reports its own format, not the freed one",
            );

            unsafe { hooks_monitor_remove(&mut *options, HOOK_NAME.to_bytes()) };
            assert_eq!(unsafe { read_format(o) }, None, "a removed hook reports no subscription",);
            assert_eq!(unsafe { read_to_string(o) }, None, "a removed hook has no value to print",);

            unsafe { drop(Box::from_raw(options)) };
        }

        /// The format `hooks_monitor_get` hands back, copied while the hook owns it.
        unsafe fn read_format(o: *mut OptionEntry) -> Option<BString> {
            let (r#type, id, format) = hooks_monitor_get(&*o)?;
            assert!(r#type == MonitorTargetKind::MONITOR_SESSION, "the hook reports the type it was added with",);
            assert_eq!(id, -1, "the hook's id");
            Some(BString::from(format))
        }

        /// The printed value, which the caller owns and frees as it always did.
        unsafe fn read_to_string(o: *mut OptionEntry) -> Option<CString> {
            let value = hooks_monitor_to_string(o);
            if value.is_null() {
                return None;
            }
            let owned = CStr::from_ptr(value).to_owned();
            free(value as *mut ::core::ffi::c_void);
            Some(owned)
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
                let core = Box::new(CoreState::new());
                let handle = core.handle();

                let mut format = Vec::with_capacity(2 * FORMAT_SIZE);
                format.resize(FORMAT_SIZE, b'f');
                let format = CString::new(format).expect("the long format has no NUL");

                unsafe {
                    log_add_level();
                    log_open(b"events-hooks-monitor-allocation");
                    let options = Box::into_raw(Box::new(OptionStore::new(None)));
                    add_hook_monitor_with_format(handle, options, format.as_c_str());
                    hooks_monitor_remove(&mut *options, HOOK_NAME.to_bytes());

                    arm_interposer();
                    add_hook_monitor_with_format(handle, options, format.as_c_str());

                    std::fs::write(PROCEEDED, b"1").expect("failed to record hook monitor progress");
                    hooks_monitor_remove(&mut *options, HOOK_NAME.to_bytes());
                    drop(Box::from_raw(options));
                }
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
