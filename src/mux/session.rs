use crate::app::core::{CoreHandle, DeferredFree};
use crate::app::log::LogBytes;
use crate::app::server::marked_pane_state;
use crate::app::server::server_clear_marked;
use crate::app::server_fn::server_lock_session;
use crate::app::tmux::global_options;
use crate::command::arguments::parse_number;
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_find::{FindFlags, cmd_find_from_session, cmd_find_from_winlink};
use crate::config::options::{OptionStore, options_free};
use crate::environment::Environment;
use crate::events::payload::{event_payload_create, event_payload_set_target};
use crate::events::{events_fire, events_fire_session, events_fire_winlink};
use crate::mux::SessionId;
use crate::mux::model::{SessionGroupKey, SessionKey, WinLinkKey};
use crate::mux::resize::recalculate_sizes;
use crate::mux::window::{window, winlink, winlink_stack, winlinks};
use crate::mux::window::{
    window_reference_count, window_update_activity, window_update_focus, winlink_add, winlink_clear_flags,
    winlink_find_by_index, winlink_find_by_window, winlink_find_by_window_id, winlink_next, winlink_pointer,
    winlink_previous, winlink_remove, winlink_set_window, winlink_stack_push, winlink_stack_remove,
    winlinks_empty, winlinks_first, winlinks_first_in, winlinks_last, winlinks_move, winlinks_next,
    winlinks_next_in,
};
use crate::platform::cstr_key::CStrKey;
use crate::platform::libc_bindings::{gettimeofday, strcmp};
pub use crate::platform::libc_bindings::{termios, timeval};
use crate::platform::xmalloc::xasprintf;
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DueDeadline};
use crate::terminal::grid::grid_collect_history;
use crate::terminal::tty::tty_update_window_offset;
use crate::ui::sort::{sort_criteria, sort_get_sessions};
use crate::ui::status::status_update_cache;
use std::collections::BTreeMap;
use std::ffi::{CStr, CString, c_char};
use std::ops::Bound;
use std::ptr;
use std::time::Duration;
use tokio::time::Instant;
macro_rules! c_bytes {
    ($value:expr) => {
        CStr::from_ptr($value).to_bytes()
    };
}
/// Wall-clock time retains microseconds for activity and creation ordering.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct SessionTime {
    pub tv_sec: i64,
    pub tv_usec: i64,
}

impl From<timeval> for SessionTime {
    fn from(time: timeval) -> Self {
        Self {
            tv_sec: time.tv_sec,
            tv_usec: time.tv_usec,
        }
    }
}

pub struct session {
    pub id: SessionId,
    pub(crate) model: Option<CoreHandle>,
    pub(crate) key: Option<SessionKey>,
    pub name: CString,
    pub cwd: Option<CString>,
    pub creation_time: SessionTime,
    pub last_attached_time: SessionTime,
    pub activity_time: SessionTime,
    pub last_activity_time: SessionTime,
    pub(crate) lock_deadline_order: Option<DeadlineDispatchOrder>,
    pub curw: Option<WinLinkKey>,
    pub lastw: winlink_stack,
    pub windows: winlinks,
    pub statusat: i32,
    pub statuslines: u32,
    pub options: *mut OptionStore,
    pub flags: SessionFlags,
    pub attached: u32,
    pub tio: Option<Box<termios>>,
    pub environ: Box<Environment>,
    references: i32,
}

bitflags::bitflags! {
    /// Session alert state, matching the fixed tmux session flag bits.
    #[derive(Clone, Copy, Default, PartialEq, Eq)]
    pub struct SessionFlags: i32 {
        const ALERTED = 0x1;
    }
}

impl session {
    /// Borrows the optional session cwd at C-string call boundaries.
    #[inline]
    pub fn cwd_ptr(&self) -> *const c_char {
        match &self.cwd {
            Some(cwd) => cwd.as_ptr(),
            None => ptr::null(),
        }
    }

    /// Records the attach time at the same point as the former gettimeofday call.
    pub fn set_attached_time(&mut self) {
        let mut time = timeval {
            tv_sec: 0,
            tv_usec: 0,
        };
        // SAFETY: `time` is a valid out-parameter and a null timezone is accepted.
        unsafe { gettimeofday(&raw mut time, NULL) };
        self.last_attached_time = time.into();
    }

    /// Returns the current winlink without changing session history.
    #[inline]
    pub fn current(&self) -> *mut winlink {
        let Some(key) = self.curw else {
            return ptr::null_mut();
        };
        self.winlink(key)
    }

    /// Assigns the current winlink without selection side effects.
    #[inline]
    pub fn assign_current(&mut self, winlink: Option<&winlink>) {
        self.curw = winlink.and_then(|winlink| winlink.key);
    }

    /// The most recently selected previous link, if any.
    pub fn last_link(&self) -> *mut winlink {
        let Some(&key) = self
            .lastw
            .first()
        else {
            return ptr::null_mut();
        };
        self.winlink(key)
    }

    fn winlink(&self, key: WinLinkKey) -> *mut winlink {
        let model = self
            .model
            .expect("registered session must have a model");
        // SAFETY: a registered session's handle names the live core, which owns every linked winlink.
        unsafe { winlink_pointer(model, key) }
    }
}

// Test fixtures build sessions in partially initialised storage, so these stay raw place accesses.
#[cfg(test)]
pub(crate) unsafe fn session_test_reference_count(session_pointer: *mut session) -> i32 {
    (*session_pointer).references
}

#[cfg(test)]
pub(crate) unsafe fn session_test_initialize_references(session_pointer: *mut session, count: i32) {
    (*session_pointer).references = count;
}

fn new_session(environment: Box<Environment>) -> session {
    session {
        id: SessionId::new(0),
        model: None,
        key: None,
        name: CString::default(),
        cwd: None,
        creation_time: SessionTime::default(),
        last_attached_time: SessionTime::default(),
        activity_time: SessionTime::default(),
        last_activity_time: SessionTime::default(),
        lock_deadline_order: None,
        curw: None,
        lastw: winlink_stack::new(),
        windows: winlinks::new(),
        statusat: 0,
        statuslines: 0,
        options: ptr::null_mut(),
        flags: SessionFlags::empty(),
        attached: 0,
        tio: None,
        environ: environment,
        references: 0,
    }
}
/// The registry owns groups; the pointer API remains a bridge for existing callers.
pub struct SessionGroup {
    pub name: CString,
    pub sessions: Vec<SessionKey>,
    model: CoreHandle,
    key: Option<SessionGroupKey>,
}
pub use crate::platform::libc_bindings::NULL;
pub use crate::platform::libc_bindings::UINT_MAX;
pub use SessionGroup as session_group;
pub const WINLINK_BELL: i32 = 0x1;
pub const WINLINK_ACTIVITY: i32 = 0x2;
pub const WINLINK_SILENCE: i32 = 0x4;
pub const WINLINK_ALERTFLAGS: i32 = WINLINK_BELL | WINLINK_ACTIVITY | WINLINK_SILENCE;
pub const WINLINK_VISITED: i32 = 0x8;
pub static mut next_session_id: u32 = 0;

static mut SESSIONS: BTreeMap<CStrKey, *mut session> = BTreeMap::new();

pub unsafe fn sessions_empty() -> i32 {
    (*(&raw mut SESSIONS)).is_empty() as i32
}

pub unsafe fn sessions_clear() {
    (*(&raw mut SESSIONS)).clear();
}

pub unsafe fn session_cmp(first_session: *mut session, second_session: *mut session) -> i32 {
    return strcmp(
        (*first_session)
            .name
            .as_ptr(),
        (*second_session)
            .name
            .as_ptr(),
    );
}
pub unsafe fn sessions_insert(session_pointer: *mut session) -> *mut session {
    match (*(&raw mut SESSIONS)).entry(CStrKey(
        (*session_pointer)
            .name
            .as_ptr(),
    )) {
        std::collections::btree_map::Entry::Occupied(occupied) => return *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(session_pointer);
        }
    }
    ptr::null_mut()
}
pub unsafe fn sessions_find(session_pointer: *mut session) -> *mut session {
    (*(&raw mut SESSIONS))
        .get(&CStrKey(
            (*session_pointer)
                .name
                .as_ptr(),
        ))
        .copied()
        .unwrap_or(ptr::null_mut())
}
pub unsafe fn sessions_remove(session_pointer: *mut session) -> *mut session {
    let _ = (*(&raw mut SESSIONS)).remove(&CStrKey(
        (*session_pointer)
            .name
            .as_ptr(),
    ));
    session_pointer
}
pub unsafe fn sessions_next(session_pointer: *mut session) -> *mut session {
    (*(&raw mut SESSIONS))
        .range((
            Bound::Excluded(CStrKey(
                (*session_pointer)
                    .name
                    .as_ptr(),
            )),
            Bound::Unbounded,
        ))
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(ptr::null_mut())
}
pub unsafe fn sessions_first() -> *mut session {
    let ptr = (*(&raw mut SESSIONS))
        .values()
        .next();
    ptr.copied()
        .unwrap_or(ptr::null_mut())
}
pub unsafe fn session_group_member(group: *mut session_group, index: usize) -> *mut session {
    let Some(&key) = (&(*group).sessions).get(index) else {
        return ptr::null_mut();
    };
    (*group)
        .model
        .with_registry(|registry| {
            registry
                .session(key)
                .map_or(ptr::null_mut(), |member| member as *const session as *mut session)
        })
}

pub unsafe fn session_group_next_member(group: *mut session_group, member: *mut session) -> *mut session {
    let key = (*member)
        .key
        .expect("group member must be registered");
    let index = (*group)
        .sessions
        .iter()
        .position(|&candidate| candidate == key)
        .expect("group member missing");
    session_group_member(group, index + 1)
}

pub unsafe fn session_groups_next(group: *mut session_group) -> *mut session_group {
    (*group)
        .model
        .with_registry(|registry| {
            let Some(key) = registry.next_group(
                (*group)
                    .name
                    .as_c_str(),
            ) else {
                return ptr::null_mut();
            };
            registry
                .group(key)
                .expect("indexed group disappeared") as *const session_group as *mut session_group
        })
}

pub unsafe fn session_groups_first(model: CoreHandle) -> *mut session_group {
    model.with_registry(|registry| {
        let Some(key) = registry.first_group() else {
            return ptr::null_mut();
        };
        registry
            .group(key)
            .expect("indexed group disappeared") as *const session_group as *mut session_group
    })
}
pub unsafe fn session_alive(session_pointer: *mut session) -> i32 {
    let mut candidate = sessions_first();
    while !candidate.is_null() {
        if candidate == session_pointer {
            return 1;
        }
        candidate = sessions_next(candidate);
    }
    0
}
pub unsafe fn session_find(name: *const c_char) -> *mut session {
    (*(&raw mut SESSIONS))
        .get(&CStrKey(name))
        .copied()
        .unwrap_or(ptr::null_mut())
}
pub unsafe fn session_find_by_id_str(id_text: *const c_char) -> *mut session {
    if *id_text as i32 != '$' as i32 {
        return ptr::null_mut();
    }
    let Ok(id) = parse_number(c_bytes!(id_text.add(1)), 0, UINT_MAX as i64) else {
        return ptr::null_mut();
    };
    session_find_by_id(SessionId::new(id as u32))
}
pub unsafe fn session_find_by_id(id: SessionId) -> *mut session {
    let mut candidate = sessions_first();
    while !candidate.is_null() {
        if (*candidate).id == id {
            return candidate;
        }
        candidate = sessions_next(candidate);
    }
    ptr::null_mut()
}
pub unsafe fn session_create(
    model: CoreHandle,
    prefix: *const c_char,
    name: *const c_char,
    cwd: *const c_char,
    environment: *mut Environment,
    options: *mut OptionStore,
    termios: *mut termios,
) -> *mut session {
    let mut owner = Box::new(new_session(Box::from_raw(environment)));
    owner.model = Some(model);
    owner.lock_deadline_order = Some(
        model
            .allocate_deadline_order()
            .unwrap_or_else(|_| crate::fatalx!("session deadline order exhausted")),
    );
    let session_pointer = owner.as_mut() as *mut session;
    (*session_pointer).cwd = if cwd.is_null() {
        None
    } else {
        Some(CStr::from_ptr(cwd).to_owned())
    };
    (*session_pointer).options = options;
    status_update_cache(session_pointer);
    if !termios.is_null() {
        (*session_pointer).tio = Some(Box::new(ptr::read(termios)));
    }
    if !name.is_null() {
        (*session_pointer).name = CStr::from_ptr(name).to_owned();
        let id = next_session_id;
        // Wraps like C: session ids are a `u32` counter.
        next_session_id = next_session_id.wrapping_add(1);
        (*session_pointer).id = SessionId::new(id);
    } else {
        loop {
            let id = next_session_id;
            // Wraps like C: session ids are a `u32` counter.
            next_session_id = next_session_id.wrapping_add(1);
            (*session_pointer).id = SessionId::new(id);
            let generated = if prefix.is_null() {
                (*session_pointer)
                    .id
                    .get()
                    .to_string()
                    .into_bytes()
            } else {
                let mut generated = CStr::from_ptr(prefix)
                    .to_bytes()
                    .to_vec();
                generated.extend_from_slice(format!("-{}", (*session_pointer).id.get()).as_bytes());
                generated
            };
            (*session_pointer).name = CString::new(generated).expect("generated session name contains NUL");
            if sessions_find(session_pointer).is_null() {
                break;
            }
        }
    }
    (*session_pointer).references = 1;
    let key = model.with_registry(|registry| {
        let key = registry
            .try_insert_session(owner)
            .unwrap_or_else(|_| crate::fatalx!("session registry full"));
        registry
            .session_mut(key)
            .expect("newly registered session disappeared")
            .key = Some(key);
        key
    });
    debug_assert_eq!((*session_pointer).key, Some(key));

    sessions_insert(session_pointer);
    crate::log_debug!(
        "new session {} ${}",
        LogBytes(
            (*session_pointer)
                .name
                .to_bytes()
        ),
        (*session_pointer)
            .id
            .get(),
    );
    let mut creation_time = timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    if gettimeofday(&raw mut creation_time, NULL) != 0 {
        crate::fatal!(nix::errno::Errno::last(), "gettimeofday failed");
    }
    (*session_pointer).creation_time = creation_time.into();
    session_update_activity(session_pointer, &raw mut creation_time);
    session_pointer
}
pub unsafe fn session_add_ref(session_pointer: *mut session, source: *const c_char) {
    (*session_pointer).references += 1;
    crate::log_debug!(
        "session_add_ref: {} {}, now {}",
        LogBytes(
            (*session_pointer)
                .name
                .to_bytes()
        ),
        LogBytes::new(c_bytes!(source)),
        (*session_pointer).references,
    );
}
pub unsafe fn session_remove_ref(session_pointer: *mut session, source: *const c_char) {
    (*session_pointer).references -= 1;
    crate::log_debug!(
        "session_remove_ref: {} {}, now {}",
        LogBytes(
            (*session_pointer)
                .name
                .to_bytes()
        ),
        LogBytes::new(c_bytes!(source)),
        (*session_pointer).references,
    );
    if (*session_pointer).references == 0 {
        let model = (*session_pointer)
            .model
            .expect("registered session has no model handle");
        let key = (*session_pointer)
            .key
            .expect("registered session has no model key");
        model
            .try_defer_free(DeferredFree::Session(key))
            .unwrap_or_else(|_| crate::fatalx!("out of memory"));
    }
}

pub(crate) unsafe fn session_free_deferred(session_pointer: *mut session) {
    crate::log_debug!(
        "session {} freed ({} references)",
        LogBytes(
            (*session_pointer)
                .name
                .to_bytes()
        ),
        (*session_pointer).references,
    );
    if (*session_pointer).references == 0 {
        let model = (*session_pointer)
            .model
            .expect("registered session has no model handle");
        let key = (*session_pointer)
            .key
            .expect("registered session has no model key");
        options_free((*session_pointer).options);
        let owner = model
            .with_registry(|registry| registry.remove_session(key))
            .expect("session registry entry disappeared before final free");
        assert_eq!(owner.as_ref() as *const session, session_pointer as *const session);
        drop(owner);
    }
}

unsafe fn session_remove_deadline_owner(session_pointer: *mut session) {
    let model = (*session_pointer)
        .model
        .expect("registered session has no model handle");
    let key = (*session_pointer)
        .key
        .expect("registered session has no model key");
    model.remove_deadline_owner(DeadlineOwner::Session(key));
}

pub unsafe fn session_destroy(session_pointer: *mut session, notify: i32, source: *const c_char) {
    let session = &mut *session_pointer;
    crate::log_debug!(
        "session {} destroyed ({})",
        LogBytes(
            session
                .name
                .to_bytes()
        ),
        LogBytes::new(c_bytes!(source)),
    );
    if session
        .current()
        .is_null()
    {
        return;
    }
    session_remove_deadline_owner(session_pointer);
    {
        let session = &mut *session_pointer;
        session.assign_current(None);
    }
    sessions_remove(session_pointer);
    if notify != 0 {
        events_fire_session(b"session-closed\0".as_ptr() as *const c_char, session_pointer);
    }
    session_group_remove(session_pointer);
    let session = &mut *session_pointer;
    while let Some(&link) = session
        .lastw
        .first()
    {
        let link = winlink_pointer(
            session
                .model
                .expect("registered session must have a model"),
            link,
        );
        winlink_stack_remove(&raw mut session.lastw, link);
    }
    while {
        let session = &mut *session_pointer;
        winlinks_empty(&raw mut session.windows) == 0
    } {
        let winlink = {
            let session = &mut *session_pointer;
            winlinks_first(&raw mut session.windows)
        };
        events_fire_winlink(b"window-unlinked\0".as_ptr() as *const c_char, winlink);
        let session = &mut *session_pointer;
        winlink_remove(&raw mut session.windows, winlink);
    }
    session_remove_ref(session_pointer, b"session_destroy\0".as_ptr() as *const c_char);
}
pub(crate) unsafe fn session_handle_deadline(session_pointer: *mut session, due: DueDeadline) {
    let Some(key) = (*session_pointer).key else {
        return;
    };
    if due.owner != DeadlineOwner::Session(key) || due.kind != DeadlineKind::SessionLock {
        return;
    }
    if (*session_pointer).attached == 0 {
        return;
    }
    crate::log_debug!(
        "session {} locked, activity time {}",
        LogBytes(
            (*session_pointer)
                .name
                .to_bytes()
        ),
        (*session_pointer)
            .activity_time
            .tv_sec,
    );
    server_lock_session(session_pointer);
    recalculate_sizes();
}
unsafe fn session_sync_lock_deadline(session_pointer: *mut session, lock_after_seconds: u64) {
    let model = (*session_pointer)
        .model
        .expect("registered session has no model handle");
    let key = (*session_pointer)
        .key
        .expect("registered session has no model key");
    let owner = DeadlineOwner::Session(key);
    model.disarm(owner, DeadlineKind::SessionLock);
    if (*session_pointer).attached == 0 || lock_after_seconds == 0 {
        return;
    }
    let order = (*session_pointer)
        .lock_deadline_order
        .expect("registered session has no deadline order");
    model
        .try_arm(
            owner,
            DeadlineKind::SessionLock,
            order,
            Instant::now() + Duration::from_secs(lock_after_seconds),
        )
        .unwrap_or_else(|_| crate::fatalx!("out of memory"));
}
pub unsafe fn session_update_activity(session_pointer: *mut session, source_time: *mut timeval) {
    if source_time.is_null() {
        let mut time = timeval {
            tv_sec: 0,
            tv_usec: 0,
        };
        gettimeofday(&raw mut time, NULL);
        (*session_pointer).activity_time = time.into();
    } else {
        (*session_pointer).activity_time = (*source_time).into();
    }
    crate::log_debug!(
        "session ${} {} activity {}.{:06}",
        (*session_pointer)
            .id
            .get(),
        LogBytes(
            (*session_pointer)
                .name
                .to_bytes()
        ),
        (*session_pointer)
            .activity_time
            .tv_sec,
        (*session_pointer)
            .activity_time
            .tv_usec,
    );
    // SAFETY: the registered session owns its option store while its lock deadline is updated.
    let options = &mut *(*session_pointer).options;
    let lock_after_seconds = options.number(b"lock-after-time") as u64;
    session_sync_lock_deadline(session_pointer, lock_after_seconds);
}
pub unsafe fn session_next_session(session_pointer: *mut session, criteria: *mut sort_criteria) -> *mut session {
    if sessions_empty() != 0 || session_alive(session_pointer) == 0 {
        return ptr::null_mut();
    }
    let sessions = sort_get_sessions(criteria);
    let Some(i) = sessions
        .iter()
        .position(|&candidate| candidate == session_pointer)
    else {
        crate::fatalx!(
            "session {} not found in sorted list",
            LogBytes(
                (*session_pointer)
                    .name
                    .to_bytes()
            ),
        );
    };
    sessions[(i + 1) % sessions.len()]
}
pub unsafe fn session_previous_session(
    session_pointer: *mut session,
    criteria: *mut sort_criteria,
) -> *mut session {
    if sessions_empty() != 0 || session_alive(session_pointer) == 0 {
        return ptr::null_mut();
    }
    let sessions = sort_get_sessions(criteria);
    let Some(i) = sessions
        .iter()
        .position(|&candidate| candidate == session_pointer)
    else {
        crate::fatalx!(
            "session {} not found in sorted list",
            LogBytes(
                (*session_pointer)
                    .name
                    .to_bytes()
            ),
        );
    };
    let previous = if i == 0 { sessions.len() - 1 } else { i - 1 };
    sessions[previous]
}
pub unsafe fn session_attach(
    session_pointer: *mut session,
    window: *mut window,
    index: i32,
    cause: *mut *mut c_char,
) -> *mut winlink {
    let session = &mut *session_pointer;
    let winlink_pointer = winlink_add(&raw mut session.windows, index);
    if winlink_pointer.is_null() {
        xasprintf(cause, b"index in use: %d\0".as_ptr() as *const c_char, index);
        return ptr::null_mut();
    }
    let winlink = &mut *winlink_pointer;
    winlink.set_session(session);
    winlink_set_window(winlink_pointer, window);
    events_fire_winlink(b"window-linked\0".as_ptr() as *const c_char, winlink_pointer);
    session_group_synchronize_from(session_pointer);
    winlink_pointer
}
pub unsafe fn session_detach(session_pointer: *mut session, winlink: *mut winlink) -> i32 {
    let current = {
        let session = &*session_pointer;
        session.current()
    };
    if current == winlink && session_last(session_pointer) != 0 && session_previous(session_pointer, 0) != 0 {
        session_next(session_pointer, 0);
    }
    (*winlink).flags &= !WINLINK_ALERTFLAGS;
    events_fire_winlink(b"window-unlinked\0".as_ptr() as *const c_char, winlink);
    let session = &mut *session_pointer;
    winlink_stack_remove(&raw mut session.lastw, winlink);
    winlink_remove(&raw mut session.windows, winlink);
    session_group_synchronize_from(session_pointer);
    let session = &mut *session_pointer;
    if winlinks_empty(&raw mut session.windows) != 0 {
        return 1;
    }
    0
}
pub unsafe fn session_has(session_pointer: *mut session, window: *mut window) -> i32 {
    let mut winlink_pointer = crate::mux::window::window_winlinks_first(window);
    while !winlink_pointer.is_null() {
        let winlink = &*winlink_pointer;
        if winlink.session() == session_pointer {
            return 1;
        }
        winlink_pointer = crate::mux::window::window_winlinks_next(window, winlink_pointer);
    }
    0
}
pub unsafe fn session_is_linked(session_pointer: *mut session, window: *mut window) -> i32 {
    let group = session_group_contains(session_pointer);
    if !group.is_null() {
        return (window_reference_count(window) != session_group_count(group) as usize) as i32;
    }
    (window_reference_count(window) != 1) as i32
}
unsafe fn session_next_alert(mut winlink: *mut winlink) -> *mut winlink {
    while !winlink.is_null() {
        if (*winlink).flags & WINLINK_ALERTFLAGS != 0 {
            break;
        }
        winlink = winlink_next(winlink);
    }
    winlink
}
pub unsafe fn session_next(session_pointer: *mut session, alert: i32) -> i32 {
    let session = &mut *session_pointer;
    let current = session.current();
    if current.is_null() {
        return -1;
    }
    let mut winlink = winlink_next(current);
    if alert != 0 {
        winlink = session_next_alert(winlink);
    }
    if winlink.is_null() {
        winlink = winlinks_first(&raw mut session.windows);
        if alert != 0 && {
            winlink = session_next_alert(winlink);
            winlink.is_null()
        } {
            return -1;
        }
    }
    session_set_current(session_pointer, winlink)
}
unsafe fn session_previous_alert(mut winlink: *mut winlink) -> *mut winlink {
    while !winlink.is_null() {
        if (*winlink).flags & WINLINK_ALERTFLAGS != 0 {
            break;
        }
        winlink = winlink_previous(winlink);
    }
    winlink
}
pub unsafe fn session_previous(session_pointer: *mut session, alert: i32) -> i32 {
    let session = &mut *session_pointer;
    let current = session.current();
    if current.is_null() {
        return -1;
    }
    let mut winlink = winlink_previous(current);
    if alert != 0 {
        winlink = session_previous_alert(winlink);
    }
    if winlink.is_null() {
        winlink = winlinks_last(&raw mut session.windows);
        if alert != 0 && {
            winlink = session_previous_alert(winlink);
            winlink.is_null()
        } {
            return -1;
        }
    }
    session_set_current(session_pointer, winlink)
}
pub unsafe fn session_select(session_pointer: *mut session, index: i32) -> i32 {
    let winlink = winlink_find_by_index(&raw mut (*session_pointer).windows, index);
    session_set_current(session_pointer, winlink)
}
pub unsafe fn session_last(session_pointer: *mut session) -> i32 {
    let session = &*session_pointer;
    let winlink = session.last_link();
    if winlink.is_null() {
        return -1;
    }
    if winlink == session.current() {
        return 1;
    }
    session_set_current(session_pointer, winlink)
}
unsafe fn session_fire_window_changed(
    session_pointer: *mut session,
    winlink_pointer: *mut winlink,
    old_winlink_pointer: *mut winlink,
) {
    let event_payload = event_payload_create();
    let mut target = cmd_find_state::default();
    cmd_find_from_winlink(&mut target, winlink_pointer, FindFlags::empty());
    event_payload_set_target(event_payload, &target);
    // SAFETY: the newly created payload is uniquely owned until it is passed to events_fire.
    let payload = &mut *event_payload;
    payload.set_session(b"session", &*session_pointer);
    let winlink = &*winlink_pointer;
    let window = winlink.window();
    payload.set_window(b"window", &*window);
    payload.set_window(b"new_window", &*window);
    payload.set_int(b"window_index", winlink.idx);
    payload.set_int(b"new_window_index", winlink.idx);
    if !old_winlink_pointer.is_null() {
        let old_winlink = &*old_winlink_pointer;
        payload.set_window(b"old_window", &*old_winlink.window());
        payload.set_int(b"old_window_index", old_winlink.idx);
    }
    events_fire(c"session-window-changed".as_ptr(), event_payload);
}
pub unsafe fn session_set_current(session_pointer: *mut session, winlink_pointer: *mut winlink) -> i32 {
    let session = &mut *session_pointer;
    let old_winlink = session.current();
    if winlink_pointer.is_null() {
        return -1;
    }
    if winlink_pointer == old_winlink {
        return 1;
    }
    winlink_stack_remove(&raw mut session.lastw, winlink_pointer);
    winlink_stack_push(&raw mut session.lastw, old_winlink);
    session.assign_current(winlink_pointer.as_ref());
    let focus_window = {
        let winlink = &*winlink_pointer;
        winlink.window()
    };
    // SAFETY: the server role owns the global option store during selection.
    let options = &mut *global_options;
    if options.number(b"focus-events") != 0 {
        if !old_winlink.is_null() {
            let previous_winlink = &*old_winlink;
            window_update_focus(previous_winlink.window());
        }
        window_update_focus(focus_window);
    }
    winlink_clear_flags(winlink_pointer);
    let activity_window = {
        let winlink = &*winlink_pointer;
        winlink.window()
    };
    window_update_activity(activity_window);
    let offset_window = {
        let winlink = &*winlink_pointer;
        winlink.window()
    };
    tty_update_window_offset(offset_window);
    session_fire_window_changed(session_pointer, winlink_pointer, old_winlink);
    0
}
pub unsafe fn session_group_contains(target_session: *mut session) -> *mut session_group {
    let model = (*target_session)
        .model
        .expect("registered session must have a model");
    let key = (*target_session)
        .key
        .expect("registered session must have a key");
    model.with_registry(|registry| {
        let mut group = registry.first_group();
        while let Some(group_key) = group {
            let current = registry
                .group(group_key)
                .expect("indexed group disappeared");
            if current
                .sessions
                .contains(&key)
            {
                return current as *const session_group as *mut session_group;
            }
            group = registry.next_group(
                current
                    .name
                    .as_c_str(),
            );
        }
        ptr::null_mut()
    })
}
pub unsafe fn session_group_find(model: CoreHandle, name: *const c_char) -> *mut session_group {
    model.with_registry(|registry| {
        let Some(key) = registry.group_key(CStr::from_ptr(name)) else {
            return ptr::null_mut();
        };
        registry
            .group(key)
            .expect("indexed group disappeared") as *const session_group as *mut session_group
    })
}
pub unsafe fn session_group_new(model: CoreHandle, name: *const c_char) -> *mut session_group {
    let existing = session_group_find(model, name);
    if !existing.is_null() {
        return existing;
    }
    let group = Box::new(session_group {
        name: CStr::from_ptr(name).to_owned(),
        sessions: Vec::new(),
        model,
        key: None,
    });
    model.with_registry(|registry| {
        let key = registry.insert_group(group);
        let group = registry
            .group_mut(key)
            .expect("inserted group disappeared");
        group.key = Some(key);
        group as *mut session_group
    })
}
unsafe fn session_group_fire(
    event_name: *const c_char,
    group: *mut session_group,
    session_pointer: *mut session,
) {
    let event_payload = event_payload_create();
    let mut target = cmd_find_state::default();
    if session_alive(session_pointer) != 0 {
        cmd_find_from_session(&mut target, session_pointer, FindFlags::empty());
        event_payload_set_target(event_payload, &target);
    }
    // SAFETY: the newly created payload is uniquely owned until it is passed to events_fire.
    let payload = &mut *event_payload;
    payload.set_session(b"session", &*session_pointer);
    let group_name = &(*group).name;
    payload.set(b"group", group_name.to_bytes());
    payload.set_uint(b"group_size", session_group_count(group));
    events_fire(event_name, event_payload);
}
pub unsafe fn session_group_add(group: *mut session_group, session_pointer: *mut session) {
    if session_group_contains(session_pointer).is_null() {
        (*group)
            .sessions
            .push(
                (*session_pointer)
                    .key
                    .expect("group member must be registered"),
            );
        session_group_fire(c"session-added-to-group".as_ptr(), group, session_pointer);
    }
}
unsafe fn session_group_remove(session_pointer: *mut session) {
    let group = session_group_contains(session_pointer);
    if group.is_null() {
        return;
    }
    session_group_fire(c"session-removed-from-group".as_ptr(), group, session_pointer);
    let key = (*session_pointer)
        .key
        .expect("group member must be registered");
    (*group)
        .sessions
        .retain(|&member| member != key);
    if (*group)
        .sessions
        .is_empty()
    {
        let owner = (*group)
            .model
            .with_registry(|registry| {
                registry.remove_group(
                    (*group)
                        .key
                        .expect("registered group must have a key"),
                )
            });
        drop(owner);
    }
}
pub unsafe fn session_group_count(group: *mut session_group) -> u32 {
    (*group)
        .sessions
        .len() as u32
}
pub unsafe fn session_group_attached_count(group: *mut session_group) -> u32 {
    let mut attached_count = 0;
    for index in 0..(*group)
        .sessions
        .len()
    {
        attached_count += (*session_group_member(group, index)).attached;
    }
    attached_count
}
pub unsafe fn session_group_synchronize_to(session_pointer: *mut session) {
    let group = session_group_contains(session_pointer);
    if group.is_null() {
        return;
    }
    let mut target_session = session_group_member(group, 0);
    while !target_session.is_null() {
        if target_session != session_pointer {
            break;
        }
        target_session = session_group_next_member(group, target_session);
    }
    if !target_session.is_null() {
        session_group_synchronize1(target_session, session_pointer);
    }
}
pub unsafe fn session_group_synchronize_from(target_session: *mut session) {
    let group = session_group_contains(target_session);
    if group.is_null() {
        return;
    }
    let mut session_pointer = session_group_member(group, 0);
    while !session_pointer.is_null() {
        if session_pointer != target_session {
            session_group_synchronize1(target_session, session_pointer);
        }
        session_pointer = session_group_next_member(group, session_pointer);
    }
}
unsafe fn session_group_synchronize1(target_session_pointer: *mut session, session_pointer: *mut session) {
    let mut old_windows = winlinks::new();
    let target_session = &mut *target_session_pointer;
    let target_windows = &raw mut target_session.windows;
    if winlinks_empty(target_windows) != 0 {
        return;
    }
    let current = {
        let session = &*session_pointer;
        session.current()
    };
    let current_index = if current.is_null() {
        None
    } else {
        let current_winlink = &*current;
        Some(current_winlink.idx)
    };
    let current_missing = match current_index {
        Some(index) => winlink_find_by_index(target_windows, index).is_null(),
        None => false,
    };
    if current_missing && session_last(session_pointer) != 0 && session_previous(session_pointer, 0) != 0 {
        session_next(session_pointer, 0);
    }
    {
        let session = &mut *session_pointer;
        winlinks_move(&raw mut old_windows, &raw mut session.windows);
    }
    let mut target_winlink = winlinks_first(target_windows);
    while !target_winlink.is_null() {
        let winlink = &*target_winlink;
        let window = winlink.window();
        let index = winlink.idx;
        let new_winlink_pointer = {
            let session = &mut *session_pointer;
            let new_winlink_pointer = winlink_add(&raw mut session.windows, index);
            let new_winlink = &mut *new_winlink_pointer;
            new_winlink.set_session(session);
            new_winlink_pointer
        };
        winlink_set_window(new_winlink_pointer, window);
        events_fire_winlink(c"window-linked".as_ptr(), new_winlink_pointer);
        let winlink = &*target_winlink;
        let new_winlink = &mut *new_winlink_pointer;
        new_winlink.flags |= winlink.flags & WINLINK_ALERTFLAGS;
        target_winlink = winlinks_next(target_winlink);
    }
    let session = &mut *session_pointer;
    let current = session.current();
    if !current.is_null() {
        let current_winlink = &*current;
        let replacement = winlink_find_by_index(&raw mut session.windows, current_winlink.idx);
        session.assign_current(replacement.as_ref());
    } else {
        let target_session = &*target_session_pointer;
        let target_current = target_session.current();
        if !target_current.is_null() {
            let target_winlink = &*target_current;
            let replacement = winlink_find_by_index(&raw mut session.windows, target_winlink.idx);
            session.assign_current(replacement.as_ref());
        }
    }
    if session
        .current()
        .is_null()
    {
        let first = winlinks_first(&raw mut session.windows);
        session.assign_current(first.as_ref());
    }
    let old_lastw = std::mem::take(&mut session.lastw);
    let model = session
        .model
        .expect("registered session must have a model");
    for key in old_lastw {
        let old_winlink_pointer = winlink_pointer(model, key);
        let old_winlink = &*old_winlink_pointer;
        let new_winlink_pointer = winlink_find_by_index(&raw mut session.windows, old_winlink.idx);
        if !new_winlink_pointer.is_null() {
            let new_winlink = &mut *new_winlink_pointer;
            session
                .lastw
                .push(
                    new_winlink
                        .key
                        .expect("registered winlink must have a key"),
                );
            new_winlink.flags |= WINLINK_VISITED;
        }
    }
    while winlinks_empty(&raw mut old_windows) == 0 {
        let old_winlink_pointer = winlinks_first_in(&raw mut old_windows, model);
        let winlink = &*old_winlink_pointer;
        let window = &*winlink.window();
        let matching_winlink = {
            let session = &mut *session_pointer;
            winlink_find_by_window_id(&raw mut session.windows, window.id)
        };
        if matching_winlink.is_null() {
            events_fire_winlink(c"window-unlinked".as_ptr(), old_winlink_pointer);
        }
        winlink_remove(&raw mut old_windows, old_winlink_pointer);
    }
}
pub unsafe fn session_renumber_windows(session_pointer: *mut session) {
    let mut old_wins = winlinks::new();
    let mut marked_index = -1;
    let session = &mut *session_pointer;
    winlinks_move(&raw mut old_wins, &raw mut session.windows);
    // SAFETY: the registered session owns its option store during renumbering.
    let options = &mut *session.options;
    let mut new_index = options.number(b"base-index") as i32;
    let mut new_current_index = 0;
    let model = session
        .model
        .expect("registered session must have a model");
    let mut old_winlink_pointer = winlinks_first_in(&raw mut old_wins, model);
    while !old_winlink_pointer.is_null() {
        let old_winlink = &*old_winlink_pointer;
        let window = old_winlink.window();
        let alert_flags = old_winlink.flags & WINLINK_ALERTFLAGS;
        let new_winlink_pointer = winlink_add(&raw mut session.windows, new_index);
        {
            let new_winlink = &mut *new_winlink_pointer;
            new_winlink.set_session(session);
        }
        winlink_set_window(new_winlink_pointer, window);
        let new_winlink = &mut *new_winlink_pointer;
        new_winlink.flags |= alert_flags;
        if old_winlink_pointer == marked_pane_state().winlink() {
            marked_index = new_winlink.idx;
        }
        if old_winlink_pointer == session.current() {
            new_current_index = new_winlink.idx;
        }
        new_index += 1;
        old_winlink_pointer = winlinks_next_in(&raw mut old_wins, old_winlink_pointer);
    }
    let old_lastw = std::mem::take(&mut session.lastw);
    for key in old_lastw {
        let old_winlink_pointer = winlink_pointer(model, key);
        let old_winlink = &mut *old_winlink_pointer;
        old_winlink.flags &= !WINLINK_VISITED;
        let window = old_winlink.window();
        let new_winlink_pointer = winlink_find_by_window(&raw mut session.windows, window);
        if !new_winlink_pointer.is_null() {
            let new_winlink = &mut *new_winlink_pointer;
            session
                .lastw
                .push(
                    new_winlink
                        .key
                        .expect("registered winlink must have a key"),
                );
            new_winlink.flags |= WINLINK_VISITED;
        }
    }
    if marked_index != -1 {
        let marked_winlink = winlink_find_by_index(&raw mut session.windows, marked_index);
        marked_pane_state().set_winlink(marked_winlink.as_ref());
        if marked_winlink.is_null() {
            server_clear_marked();
        }
    }
    let current = winlink_find_by_index(&raw mut session.windows, new_current_index);
    session.assign_current(current.as_ref());
    let mut old_winlink_pointer = winlinks_first_in(&raw mut old_wins, model);
    while !old_winlink_pointer.is_null() {
        let next_winlink = winlinks_next_in(&raw mut old_wins, old_winlink_pointer);
        winlink_remove(&raw mut old_wins, old_winlink_pointer);
        old_winlink_pointer = next_winlink;
    }
}
pub unsafe fn session_theme_changed(session_pointer: *mut session) {
    if !session_pointer.is_null() {
        let session = &mut *session_pointer;
        let mut winlink_pointer = winlinks_first(&raw mut session.windows);
        while !winlink_pointer.is_null() {
            let winlink = &*winlink_pointer;
            let window = winlink.window();
            let mut pane = crate::mux::window::window_pane_first(window);
            while !pane.is_null() {
                (*pane)
                    .flags
                    .insert(crate::mux::window::PaneFlags::THEMECHANGED);
                pane = crate::mux::window::window_pane_next(window, pane);
            }
            winlink_pointer = winlinks_next(winlink_pointer);
        }
    }
}
pub unsafe fn session_update_history(session_pointer: *mut session) {
    let session = &mut *session_pointer;
    // SAFETY: the registered session owns its option store during this update.
    let options = &mut *session.options;
    let history_limit = options.number(b"history-limit") as u32;
    let mut winlink_pointer = winlinks_first(&raw mut session.windows);
    while !winlink_pointer.is_null() {
        let winlink = &*winlink_pointer;
        let window = winlink.window();
        let mut pane = crate::mux::window::window_pane_first(window);
        while !pane.is_null() {
            let grid = (*pane)
                .base
                .grid;
            let old_history_size = (*grid).history_size;
            (*grid).history_limit = history_limit;
            grid_collect_history(grid, 1);
            if (*grid).history_size != old_history_size {
                crate::log_debug!(
                    "session_update_history: %{} {} -> {}",
                    (*pane)
                        .id
                        .get(),
                    old_history_size,
                    (*grid).history_size,
                );
            }
            pane = crate::mux::window::window_pane_next(window, pane);
        }
        winlink_pointer = winlinks_next(winlink_pointer);
    }
}

#[cfg(test)]
mod tests {
    use crate::app::core::CoreState;
    use crate::app::server::tests::message::global_options_guard;
    use crate::config::options::options_create;
    use crate::runtime::deadline::{DeadlineKind, DeadlineOwner, Deadlines};
    use crate::runtime::slots::GenerationalKey;

    use super::*;

    struct RegisteredSession {
        _core: Box<CoreState>,
        handle: CoreHandle,
        key: SessionKey,
        pointer: *mut session,
    }

    impl RegisteredSession {
        fn new(attached: u32) -> Self {
            let core = Box::new(CoreState::new());
            let handle = core.handle();
            let (key, pointer) = unsafe { insert_session(handle, attached) };
            Self {
                _core: core,
                handle,
                key,
                pointer,
            }
        }

        fn owner(&self) -> DeadlineOwner {
            DeadlineOwner::Session(self.key)
        }

        fn is_armed(&self) -> bool {
            unsafe {
                self.handle
                    .is_armed(self.owner(), DeadlineKind::SessionLock)
            }
        }
    }

    impl Drop for RegisteredSession {
        fn drop(&mut self) {
            unsafe {
                self.handle
                    .remove_deadline_owner(self.owner());
                let _ = self
                    .handle
                    .with_registry(|registry| registry.remove_session(self.key));
            }
        }
    }

    unsafe fn insert_session(handle: CoreHandle, attached: u32) -> (SessionKey, *mut session) {
        let mut owner = Box::new(new_session(Box::default()));
        owner.model = Some(handle);
        owner.attached = attached;
        owner.lock_deadline_order = Some(
            handle
                .allocate_deadline_order()
                .unwrap(),
        );
        let pointer = owner.as_mut() as *mut session;
        let key = handle.with_registry(|registry| {
            let key = registry
                .try_insert_session(owner)
                .unwrap_or_else(|_| panic!("test session registry is full"));
            registry
                .session_mut(key)
                .unwrap()
                .key = Some(key);
            key
        });
        (key, pointer)
    }

    #[test]
    fn name_index_uses_bytes_and_reindexes_before_publishing_a_rename() {
        let mut first = Box::new(new_session(Box::default()));
        first.name = CString::new(b"alpha".to_vec()).unwrap();
        let first_ptr = first.as_mut() as *mut session;
        let mut second = Box::new(new_session(Box::default()));
        second.name = CString::new(vec![b'z', 0xff]).unwrap();
        let second_ptr = second.as_mut() as *mut session;

        unsafe {
            assert!(sessions_insert(first_ptr).is_null());
            assert!(sessions_insert(second_ptr).is_null());
            assert_eq!(sessions_first(), first_ptr);
            assert_eq!(sessions_next(first_ptr), second_ptr);

            sessions_remove(first_ptr);
            first.name = CString::new(vec![b'z', 0xfe]).unwrap();
            assert!(sessions_insert(first_ptr).is_null());
            assert!(session_find(c"alpha".as_ptr()).is_null());
            assert_eq!(
                session_find(
                    first
                        .name
                        .as_ptr()
                ),
                first_ptr
            );
            assert_eq!(sessions_next(first_ptr), second_ptr);
            sessions_remove(first_ptr);
            sessions_remove(second_ptr);
        }
    }

    #[test]
    fn wall_clock_order_retains_microseconds() {
        let earlier = SessionTime::from(timeval {
            tv_sec: 123,
            tv_usec: 1,
        });
        let later = SessionTime::from(timeval {
            tv_sec: 123,
            tv_usec: 2,
        });
        assert!(earlier < later);
        assert_eq!((later.tv_sec, later.tv_usec), (123, 2));
    }

    #[test]
    fn detached_current_link_remains_addressable_until_session_teardown() {
        let fixture = RegisteredSession::new(0);
        unsafe {
            let session_pointer = fixture.pointer;
            let session = &mut *session_pointer;
            let link = winlink_add(&raw mut session.windows, 0);
            session.assign_current(link.as_ref());
            winlink_remove(&raw mut session.windows, link);
            assert!(
                session
                    .windows
                    .is_empty()
            );
            assert_eq!(session.current(), link);
            let current = &*session.current();
            assert_eq!(current.idx, 0);

            session.assign_current(None);
            let key = current
                .key
                .expect("registered winlink must have a key");
            let owner = fixture
                .handle
                .with_registry(|registry| registry.remove_winlink(key));
            drop(owner.expect("deferred winlink owner disappeared"));
            assert!(
                session
                    .current()
                    .is_null()
            );
        }
    }

    #[test]
    fn lock_deadline_rearm_reuses_rank_and_one_registration() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = RegisteredSession::new(1);
        let order = unsafe { (*fixture.pointer).lock_deadline_order };

        unsafe {
            session_sync_lock_deadline(fixture.pointer, 30);
            assert!(fixture.is_armed());
            session_sync_lock_deadline(fixture.pointer, 60);
            assert!(fixture.is_armed());
            assert_eq!((*fixture.pointer).lock_deadline_order, order);
            assert_eq!(
                fixture
                    .handle
                    .remove_deadline_owner(fixture.owner()),
                1
            );
        }
    }

    #[test]
    fn lock_deadline_disarms_when_session_is_detached_or_disabled() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = RegisteredSession::new(1);

        unsafe {
            session_sync_lock_deadline(fixture.pointer, 30);
            (*fixture.pointer).attached = 0;
            session_sync_lock_deadline(fixture.pointer, 30);
            assert!(!fixture.is_armed());

            (*fixture.pointer).attached = 1;
            session_sync_lock_deadline(fixture.pointer, 30);
            session_sync_lock_deadline(fixture.pointer, 0);
            assert!(!fixture.is_armed());
        }
    }

    #[test]
    fn session_owner_removal_drops_armed_lock_deadline() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = RegisteredSession::new(1);

        unsafe {
            session_sync_lock_deadline(fixture.pointer, 30);
            assert!(fixture.is_armed());
            session_remove_deadline_owner(fixture.pointer);
            assert!(!fixture.is_armed());
        }
    }

    #[test]
    fn stale_session_slot_deadline_does_not_resolve_or_dispatch() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = RegisteredSession::new(1);
        let old_key = fixture.key;
        let old_order = unsafe {
            (*fixture.pointer)
                .lock_deadline_order
                .unwrap()
        };
        let now = Instant::now();
        let mut deadlines = Deadlines::default();
        deadlines
            .try_register(DeadlineOwner::Session(old_key), DeadlineKind::SessionLock, old_order, now)
            .unwrap();
        let cutoff = deadlines.revision_cutoff();
        let due = deadlines
            .pop_due(now, cutoff)
            .unwrap();

        let old_owner = unsafe {
            fixture
                .handle
                .with_registry(|registry| registry.remove_session(old_key))
                .unwrap()
        };
        drop(old_owner);
        let (replacement_key, replacement) = unsafe { insert_session(fixture.handle, 1) };
        assert_eq!(replacement_key.slot(), old_key.slot());
        assert_ne!(replacement_key.generation(), old_key.generation());

        let resolved = unsafe {
            fixture
                .handle
                .with_registry(|registry| {
                    registry
                        .session_mut(old_key)
                        .map(|session| session as *mut session)
                })
        };
        assert!(resolved.is_none());
        unsafe { session_handle_deadline(replacement, due) };

        unsafe {
            fixture
                .handle
                .with_registry(|registry| registry.remove_session(replacement_key))
                .unwrap();
        }
    }

    #[test]
    fn deferred_free_rechecks_references_before_removing_registry_owner() {
        let _options = global_options_guard();
        let mut fixture = RegisteredSession::new(0);
        unsafe {
            (*fixture.pointer).name = c"deferred-test".to_owned();
            (*fixture.pointer).options = options_create(None);
            session_add_ref(fixture.pointer, c"test".as_ptr());

            session_free_deferred(fixture.pointer);
            assert!(
                fixture
                    .handle
                    .with_registry(|registry| registry
                        .session(fixture.key)
                        .is_some())
            );

            session_remove_ref(fixture.pointer, c"test".as_ptr());
            session_free_deferred(fixture.pointer);
            assert!(
                fixture
                    .handle
                    .with_registry(|registry| registry
                        .session(fixture.key)
                        .is_none())
            );
        }
        fixture.pointer = ptr::null_mut();
    }
}
