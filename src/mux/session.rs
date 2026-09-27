use crate::app::core::{CoreHandle, DeferredFree};
use crate::app::server::marked_pane_state;
use crate::app::server_fn::server_lock_session;
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_find::{FindFlags, cmd_find_from_session, cmd_find_from_winlink};
use crate::config::options::{OptionStore, options_free, options_get_number};
use crate::environment::Environment;
use crate::mux::SessionId;
use crate::mux::model::{SessionGroupKey, SessionKey, WinLinkKey};
pub use crate::mux::window::{window, window_pane, winlink, winlink_stack, winlinks};
use crate::mux::window::{
    window_reference_count, window_update_activity, window_update_focus, winlink_add, winlink_clear_flags,
    winlink_find_by_index, winlink_find_by_window, winlink_find_by_window_id, winlink_next, winlink_pointer,
    winlink_previous, winlink_remove, winlink_set_window, winlink_stack_push, winlink_stack_remove,
    winlinks_empty, winlinks_first, winlinks_first_in, winlinks_last, winlinks_move, winlinks_next,
    winlinks_next_in,
};
use crate::platform::cstr_key::CStrKey;
use crate::platform::libc_bindings::strtonum;
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DueDeadline};
pub use crate::terminal::grid::Grid;
use crate::terminal::grid::grid_collect_history;
use crate::terminal::tty::tty_update_window_offset;
use crate::ui::sort::{sort_criteria, sort_get_sessions};
use crate::ui::status::status_update_cache;
use std::ptr;

pub use crate::events::payload::event_payload;
use crate::events::payload::{
    event_payload_create, event_payload_set_int, event_payload_set_session, event_payload_set_string,
    event_payload_set_target, event_payload_set_uint, event_payload_set_window,
};
use crate::events::{events_fire, events_fire_session, events_fire_winlink};

use crate::app::log::{fatal, fatalx, log_debug};
use crate::app::server::server_clear_marked;
use crate::app::tmux::global_options;
use crate::mux::resize::recalculate_sizes;
use crate::platform::libc_bindings::{gettimeofday, strcmp};
pub use crate::platform::libc_bindings::{termios, timeval};
use crate::platform::xmalloc::xasprintf;
use std::collections::BTreeMap;
use std::ffi::{CStr, CString, c_char};
use std::ops::Bound;
use std::time::Duration;
use tokio::time::Instant;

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
pub(crate) unsafe fn session_test_reference_count(s: *mut session) -> i32 {
    (*s).references
}

#[cfg(test)]
pub(crate) unsafe fn session_test_initialize_references(s: *mut session, count: i32) {
    (*s).references = count;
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
#[unsafe(no_mangle)]
pub static mut next_session_id: u32 = 0;

static mut SESSIONS: BTreeMap<CStrKey, *mut session> = BTreeMap::new();

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sessions_empty() -> i32 {
    (*(&raw mut SESSIONS)).is_empty() as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sessions_clear() {
    (*(&raw mut SESSIONS)).clear();
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_cmp(mut s1: *mut session, mut s2: *mut session) -> i32 {
    return strcmp(
        (*s1)
            .name
            .as_ptr(),
        (*s2)
            .name
            .as_ptr(),
    );
}
pub unsafe extern "C" fn sessions_insert(mut elm: *mut session) -> *mut session {
    match (*(&raw mut SESSIONS)).entry(CStrKey(
        (*elm)
            .name
            .as_ptr(),
    )) {
        std::collections::btree_map::Entry::Occupied(occupied) => return *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(elm);
        }
    }
    return ptr::null_mut();
}
pub unsafe extern "C" fn sessions_find(mut elm: *mut session) -> *mut session {
    return (*(&raw mut SESSIONS))
        .get(&CStrKey(
            (*elm)
                .name
                .as_ptr(),
        ))
        .copied()
        .unwrap_or(ptr::null_mut());
}
pub unsafe extern "C" fn sessions_remove(mut elm: *mut session) -> *mut session {
    let _ = (*(&raw mut SESSIONS)).remove(&CStrKey(
        (*elm)
            .name
            .as_ptr(),
    ));
    return elm;
}
pub unsafe extern "C" fn sessions_next(mut elm: *mut session) -> *mut session {
    return (*(&raw mut SESSIONS))
        .range((
            Bound::Excluded(CStrKey(
                (*elm)
                    .name
                    .as_ptr(),
            )),
            Bound::Unbounded,
        ))
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(ptr::null_mut());
}
pub unsafe extern "C" fn sessions_first() -> *mut session {
    let ptr = (*(&raw mut SESSIONS))
        .values()
        .next();
    return ptr
        .copied()
        .unwrap_or(ptr::null_mut());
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
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_alive(mut s: *mut session) -> i32 {
    let mut s_loop: *mut session = ptr::null_mut();
    s_loop = sessions_first();
    while !s_loop.is_null() {
        if s_loop == s {
            return 1 as i32;
        }
        s_loop = sessions_next(s_loop);
    }
    return 0 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_find(mut name: *const ::core::ffi::c_char) -> *mut session {
    (*(&raw mut SESSIONS))
        .get(&CStrKey(name))
        .copied()
        .unwrap_or(ptr::null_mut())
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_find_by_id_str(mut s: *const ::core::ffi::c_char) -> *mut session {
    let mut errstr: *const ::core::ffi::c_char = ptr::null();
    let mut id = SessionId::new(0);
    if *s as i32 != '$' as i32 {
        return ptr::null_mut();
    }
    id =
        SessionId::new(strtonum(s.offset(1 as i32 as isize), 0 as i64, UINT_MAX as i64, &raw mut errstr) as u32);
    if !errstr.is_null() {
        return ptr::null_mut();
    }
    return session_find_by_id(id);
}
pub unsafe fn session_find_by_id(id: SessionId) -> *mut session {
    let mut s: *mut session = ptr::null_mut();
    s = sessions_first();
    while !s.is_null() {
        if (*s).id == id {
            return s;
        }
        s = sessions_next(s);
    }
    return ptr::null_mut();
}
pub unsafe fn session_create(
    model: CoreHandle,
    mut prefix: *const ::core::ffi::c_char,
    mut name: *const ::core::ffi::c_char,
    mut cwd: *const ::core::ffi::c_char,
    mut env: *mut Environment,
    mut oo: *mut OptionStore,
    mut tio: *mut termios,
) -> *mut session {
    let mut owner = Box::new(new_session(Box::from_raw(env)));
    owner.model = Some(model);
    owner.lock_deadline_order = Some(
        model
            .allocate_deadline_order()
            .unwrap_or_else(|_| {
                fatalx(
                    b"session deadline order exhausted\0"
                        .as_ptr()
                        .cast(),
                )
            }),
    );
    let s = owner.as_mut() as *mut session;
    (*s).cwd = if cwd.is_null() {
        None
    } else {
        Some(CStr::from_ptr(cwd).to_owned())
    };
    (*s).options = oo;
    status_update_cache(s);
    if !tio.is_null() {
        (*s).tio = Some(Box::new(ptr::read(tio)));
    }
    if !name.is_null() {
        (*s).name = CStr::from_ptr(name).to_owned();
        let c2rust_fresh0 = next_session_id;
        // Wraps like C: session ids are a `u32` counter.
        next_session_id = next_session_id.wrapping_add(1);
        (*s).id = SessionId::new(c2rust_fresh0);
    } else {
        loop {
            let c2rust_fresh1 = next_session_id;
            // Wraps like C: session ids are a `u32` counter.
            next_session_id = next_session_id.wrapping_add(1);
            (*s).id = SessionId::new(c2rust_fresh1);
            let generated = if prefix.is_null() {
                (*s).id
                    .get()
                    .to_string()
                    .into_bytes()
            } else {
                let mut generated = CStr::from_ptr(prefix)
                    .to_bytes()
                    .to_vec();
                generated.extend_from_slice(format!("-{}", (*s).id.get()).as_bytes());
                generated
            };
            (*s).name = CString::new(generated).expect("generated session name contains NUL");
            if sessions_find(s).is_null() {
                break;
            }
        }
    }
    (*s).references = 1;
    let key = model.with_registry(|registry| {
        let key = registry
            .try_insert_session(owner)
            .unwrap_or_else(|_| {
                fatalx(
                    b"session registry full\0"
                        .as_ptr()
                        .cast(),
                )
            });
        registry
            .session_mut(key)
            .expect("newly registered session disappeared")
            .key = Some(key);
        key
    });
    debug_assert_eq!((*s).key, Some(key));

    sessions_insert(s);
    log_debug(
        b"new session %s $%u\0".as_ptr() as *const ::core::ffi::c_char,
        (*s).name
            .as_ptr(),
        (*s).id
            .get(),
    );
    let mut creation_time = timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    if gettimeofday(&raw mut creation_time, NULL) != 0 as i32 {
        fatal(b"gettimeofday failed\0".as_ptr() as *const ::core::ffi::c_char);
    }
    (*s).creation_time = creation_time.into();
    session_update_activity(s, &raw mut creation_time);
    return s;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_add_ref(mut s: *mut session, mut from: *const ::core::ffi::c_char) {
    (*s).references += 1;
    log_debug(
        b"%s: %s %s, now %d\0".as_ptr() as *const ::core::ffi::c_char,
        b"session_add_ref\0".as_ptr() as *const ::core::ffi::c_char,
        (*s).name
            .as_ptr(),
        from,
        (*s).references,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_remove_ref(mut s: *mut session, mut from: *const ::core::ffi::c_char) {
    (*s).references -= 1;
    log_debug(
        b"%s: %s %s, now %d\0".as_ptr() as *const ::core::ffi::c_char,
        b"session_remove_ref\0".as_ptr() as *const ::core::ffi::c_char,
        (*s).name
            .as_ptr(),
        from,
        (*s).references,
    );
    if (*s).references == 0 as i32 {
        let model = (*s)
            .model
            .expect("registered session has no model handle");
        let key = (*s)
            .key
            .expect("registered session has no model key");
        model
            .try_defer_free(DeferredFree::Session(key))
            .unwrap_or_else(|_| {
                fatalx(
                    b"out of memory\0"
                        .as_ptr()
                        .cast(),
                )
            });
    }
}

pub(crate) unsafe fn session_free_deferred(s: *mut session) {
    log_debug(
        b"session %s freed (%d references)\0".as_ptr() as *const ::core::ffi::c_char,
        (*s).name
            .as_ptr(),
        (*s).references,
    );
    if (*s).references == 0 as i32 {
        let model = (*s)
            .model
            .expect("registered session has no model handle");
        let key = (*s)
            .key
            .expect("registered session has no model key");
        options_free((*s).options);
        let owner = model
            .with_registry(|registry| registry.remove_session(key))
            .expect("session registry entry disappeared before final free");
        assert_eq!(owner.as_ref() as *const session, s as *const session);
        drop(owner);
    }
}

unsafe fn session_remove_deadline_owner(s: *mut session) {
    let model = (*s)
        .model
        .expect("registered session has no model handle");
    let key = (*s)
        .key
        .expect("registered session has no model key");
    model.remove_deadline_owner(DeadlineOwner::Session(key));
}

pub unsafe fn session_destroy(s: *mut session, notify: i32, from: *const ::core::ffi::c_char) {
    let mut wl: *mut winlink = ptr::null_mut();
    let session = &mut *s;
    log_debug(
        b"session %s destroyed (%s)\0".as_ptr() as *const ::core::ffi::c_char,
        session
            .name
            .as_ptr(),
        from,
    );
    if session
        .current()
        .is_null()
    {
        return;
    }
    session_remove_deadline_owner(s);
    {
        let session = &mut *s;
        session.assign_current(None);
    }
    sessions_remove(s);
    if notify != 0 {
        events_fire_session(b"session-closed\0".as_ptr() as *const ::core::ffi::c_char, s);
    }
    session_group_remove(s);
    let session = &mut *s;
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
        let session = &mut *s;
        winlinks_empty(&raw mut session.windows) == 0
    } {
        wl = {
            let session = &mut *s;
            winlinks_first(&raw mut session.windows)
        };
        events_fire_winlink(b"window-unlinked\0".as_ptr() as *const ::core::ffi::c_char, wl);
        let session = &mut *s;
        winlink_remove(&raw mut session.windows, wl);
    }
    session_remove_ref(s, b"session_destroy\0".as_ptr() as *const ::core::ffi::c_char);
}
pub(crate) unsafe fn session_handle_deadline(s: *mut session, due: DueDeadline) {
    let Some(key) = (*s).key else {
        return;
    };
    if due.owner != DeadlineOwner::Session(key) || due.kind != DeadlineKind::SessionLock {
        return;
    }
    if (*s).attached == 0 as u32 {
        return;
    }
    log_debug(
        b"session %s locked, activity time %lld\0".as_ptr() as *const ::core::ffi::c_char,
        (*s).name
            .as_ptr(),
        (*s).activity_time
            .tv_sec as i64,
    );
    server_lock_session(s);
    recalculate_sizes();
}

unsafe fn session_sync_lock_deadline(s: *mut session, lock_after_seconds: u64) {
    let model = (*s)
        .model
        .expect("registered session has no model handle");
    let key = (*s)
        .key
        .expect("registered session has no model key");
    let owner = DeadlineOwner::Session(key);

    model.disarm(owner, DeadlineKind::SessionLock);
    if (*s).attached == 0 || lock_after_seconds == 0 {
        return;
    }

    let order = (*s)
        .lock_deadline_order
        .expect("registered session has no deadline order");
    model
        .try_arm(
            owner,
            DeadlineKind::SessionLock,
            order,
            Instant::now() + Duration::from_secs(lock_after_seconds),
        )
        .unwrap_or_else(|_| {
            fatalx(
                b"out of memory\0"
                    .as_ptr()
                    .cast(),
            )
        });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_update_activity(mut s: *mut session, mut from: *mut timeval) {
    if from.is_null() {
        let mut time = timeval {
            tv_sec: 0,
            tv_usec: 0,
        };
        gettimeofday(&raw mut time, NULL);
        (*s).activity_time = time.into();
    } else {
        (*s).activity_time = (*from).into();
    }
    log_debug(
        b"session $%u %s activity %lld.%06d\0".as_ptr() as *const ::core::ffi::c_char,
        (*s).id
            .get(),
        (*s).name
            .as_ptr(),
        (*s).activity_time
            .tv_sec as i64,
        (*s).activity_time
            .tv_usec as i32,
    );
    let lock_after_seconds =
        options_get_number((*s).options, b"lock-after-time\0".as_ptr() as *const ::core::ffi::c_char) as u64;
    session_sync_lock_deadline(s, lock_after_seconds);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_next_session(
    mut s: *mut session,
    mut sort_crit: *mut sort_criteria,
) -> *mut session {
    if sessions_empty() != 0 || session_alive(s) == 0 {
        return ptr::null_mut();
    }
    let sessions = sort_get_sessions(sort_crit);
    let Some(i) = sessions
        .iter()
        .position(|&candidate| candidate == s)
    else {
        fatalx(
            b"session %s not found in sorted list\0".as_ptr() as *const ::core::ffi::c_char,
            (*s).name
                .as_ptr(),
        );
    };
    return sessions[(i + 1) % sessions.len()];
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_previous_session(
    mut s: *mut session,
    mut sort_crit: *mut sort_criteria,
) -> *mut session {
    if sessions_empty() != 0 || session_alive(s) == 0 {
        return ptr::null_mut();
    }
    let sessions = sort_get_sessions(sort_crit);
    let Some(i) = sessions
        .iter()
        .position(|&candidate| candidate == s)
    else {
        fatalx(
            b"session %s not found in sorted list\0".as_ptr() as *const ::core::ffi::c_char,
            (*s).name
                .as_ptr(),
        );
    };
    let previous = if i == 0 { sessions.len() - 1 } else { i - 1 };
    return sessions[previous];
}
pub unsafe fn session_attach(
    s: *mut session,
    w: *mut window,
    idx: i32,
    cause: *mut *mut ::core::ffi::c_char,
) -> *mut winlink {
    let mut wl: *mut winlink = ptr::null_mut();
    let session = &mut *s;
    wl = winlink_add(&raw mut session.windows, idx);
    if wl.is_null() {
        xasprintf(cause, b"index in use: %d\0".as_ptr() as *const ::core::ffi::c_char, idx);
        return ptr::null_mut();
    }
    let winlink = &mut *wl;
    winlink.set_session(session);
    winlink_set_window(wl, w);
    events_fire_winlink(b"window-linked\0".as_ptr() as *const ::core::ffi::c_char, wl);
    session_group_synchronize_from(s);
    return wl;
}
pub unsafe fn session_detach(s: *mut session, wl: *mut winlink) -> i32 {
    let current = {
        let session = &*s;
        session.current()
    };
    if current == wl && session_last(s) != 0 as i32 && session_previous(s, 0 as i32) != 0 as i32 {
        session_next(s, 0 as i32);
    }
    (*wl).flags &= !WINLINK_ALERTFLAGS;
    events_fire_winlink(b"window-unlinked\0".as_ptr() as *const ::core::ffi::c_char, wl);
    let session = &mut *s;
    winlink_stack_remove(&raw mut session.lastw, wl);
    winlink_remove(&raw mut session.windows, wl);
    session_group_synchronize_from(s);
    let session = &mut *s;
    if winlinks_empty(&raw mut session.windows) != 0 {
        return 1 as i32;
    }
    return 0 as i32;
}
pub unsafe fn session_has(s: *mut session, w: *mut window) -> i32 {
    let mut wl: *mut winlink = ptr::null_mut();
    wl = crate::mux::window::window_winlinks_first(w);
    while !wl.is_null() {
        let winlink = &*wl;
        if winlink.session() == s {
            return 1 as i32;
        }
        wl = crate::mux::window::window_winlinks_next(w, wl);
    }
    return 0 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_is_linked(mut s: *mut session, mut w: *mut window) -> i32 {
    let mut sg: *mut session_group = ptr::null_mut();
    sg = session_group_contains(s);
    if !sg.is_null() {
        return (window_reference_count(w) != session_group_count(sg)) as i32;
    }
    return (window_reference_count(w) != 1 as u32) as i32;
}
unsafe fn session_next_alert(mut wl: *mut winlink) -> *mut winlink {
    while !wl.is_null() {
        if (*wl).flags & WINLINK_ALERTFLAGS != 0 {
            break;
        }
        wl = winlink_next(wl);
    }
    return wl;
}
pub unsafe fn session_next(s: *mut session, alert: i32) -> i32 {
    let mut wl: *mut winlink = ptr::null_mut();
    let session = &mut *s;
    let current = session.current();
    if current.is_null() {
        return -1 as i32;
    }
    wl = winlink_next(current);
    if alert != 0 {
        wl = session_next_alert(wl);
    }
    if wl.is_null() {
        wl = winlinks_first(&raw mut session.windows);
        if alert != 0 && {
            wl = session_next_alert(wl);
            wl.is_null()
        } {
            return -1 as i32;
        }
    }
    return session_set_current(s, wl);
}
unsafe fn session_previous_alert(mut wl: *mut winlink) -> *mut winlink {
    while !wl.is_null() {
        if (*wl).flags & WINLINK_ALERTFLAGS != 0 {
            break;
        }
        wl = winlink_previous(wl);
    }
    return wl;
}
pub unsafe fn session_previous(s: *mut session, alert: i32) -> i32 {
    let mut wl: *mut winlink = ptr::null_mut();
    let session = &mut *s;
    let current = session.current();
    if current.is_null() {
        return -1 as i32;
    }
    wl = winlink_previous(current);
    if alert != 0 {
        wl = session_previous_alert(wl);
    }
    if wl.is_null() {
        wl = winlinks_last(&raw mut session.windows);
        if alert != 0 && {
            wl = session_previous_alert(wl);
            wl.is_null()
        } {
            return -1 as i32;
        }
    }
    return session_set_current(s, wl);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_select(mut s: *mut session, mut idx: i32) -> i32 {
    let mut wl: *mut winlink = ptr::null_mut();
    wl = winlink_find_by_index(&raw mut (*s).windows, idx);
    return session_set_current(s, wl);
}
pub unsafe fn session_last(s: *mut session) -> i32 {
    let session = &*s;
    let wl = session.last_link();
    if wl.is_null() {
        return -1 as i32;
    }
    if wl == session.current() {
        return 1 as i32;
    }
    return session_set_current(s, wl);
}
unsafe fn session_fire_window_changed(s: *mut session, wl: *mut winlink, old: *mut winlink) {
    let mut ep: *mut event_payload = ptr::null_mut();
    let mut target = cmd_find_state::default();
    ep = event_payload_create();
    cmd_find_from_winlink(&mut target, wl, FindFlags::empty());
    event_payload_set_target(ep, &target);
    event_payload_set_session(ep, b"session\0".as_ptr() as *const ::core::ffi::c_char, s);
    let winlink = &*wl;
    let window = winlink.window();
    event_payload_set_window(ep, b"window\0".as_ptr() as *const ::core::ffi::c_char, window);
    event_payload_set_window(ep, b"new_window\0".as_ptr() as *const ::core::ffi::c_char, window);
    event_payload_set_int(ep, b"window_index\0".as_ptr() as *const ::core::ffi::c_char, winlink.idx);
    event_payload_set_int(ep, b"new_window_index\0".as_ptr() as *const ::core::ffi::c_char, winlink.idx);
    if !old.is_null() {
        let old_winlink = &*old;
        event_payload_set_window(
            ep,
            b"old_window\0".as_ptr() as *const ::core::ffi::c_char,
            old_winlink.window(),
        );
        event_payload_set_int(ep, b"old_window_index\0".as_ptr() as *const ::core::ffi::c_char, old_winlink.idx);
    }
    events_fire(b"session-window-changed\0".as_ptr() as *const ::core::ffi::c_char, ep);
}
pub unsafe fn session_set_current(s: *mut session, wl: *mut winlink) -> i32 {
    let session = &mut *s;
    let old = session.current();
    if wl.is_null() {
        return -1 as i32;
    }
    if wl == old {
        return 1 as i32;
    }
    winlink_stack_remove(&raw mut session.lastw, wl);
    winlink_stack_push(&raw mut session.lastw, old);
    session.assign_current(wl.as_ref());
    let focus_window = {
        let winlink = &*wl;
        winlink.window()
    };
    if options_get_number(global_options, b"focus-events\0".as_ptr() as *const ::core::ffi::c_char) != 0 {
        if !old.is_null() {
            let old_winlink = &*old;
            window_update_focus(old_winlink.window());
        }
        window_update_focus(focus_window);
    }
    winlink_clear_flags(wl);
    let activity_window = {
        let winlink = &*wl;
        winlink.window()
    };
    window_update_activity(activity_window);
    let offset_window = {
        let winlink = &*wl;
        winlink.window()
    };
    tty_update_window_offset(offset_window);
    session_fire_window_changed(s, wl, old);
    return 0 as i32;
}
pub unsafe extern "C" fn session_group_contains(mut target: *mut session) -> *mut session_group {
    let model = (*target)
        .model
        .expect("registered session must have a model");
    let key = (*target)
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
pub unsafe fn session_group_find(model: CoreHandle, name: *const ::core::ffi::c_char) -> *mut session_group {
    model.with_registry(|registry| {
        let Some(key) = registry.group_key(CStr::from_ptr(name)) else {
            return ptr::null_mut();
        };
        registry
            .group(key)
            .expect("indexed group disappeared") as *const session_group as *mut session_group
    })
}
pub unsafe fn session_group_new(model: CoreHandle, name: *const ::core::ffi::c_char) -> *mut session_group {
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
unsafe extern "C" fn session_group_fire(
    mut name: *const ::core::ffi::c_char,
    mut sg: *mut session_group,
    mut s: *mut session,
) {
    let mut ep: *mut event_payload = ptr::null_mut();
    let mut target = cmd_find_state::default();
    ep = event_payload_create();
    if session_alive(s) != 0 {
        cmd_find_from_session(&mut target, s, FindFlags::empty());
        event_payload_set_target(ep, &target);
    }
    event_payload_set_session(ep, b"session\0".as_ptr() as *const ::core::ffi::c_char, s);
    event_payload_set_string(ep, c"group".as_ptr(), |value| {
        value.c_str(
            (*sg)
                .name
                .as_ptr(),
        )
    });
    event_payload_set_uint(ep, b"group_size\0".as_ptr() as *const ::core::ffi::c_char, session_group_count(sg));
    events_fire(name, ep);
}
pub unsafe extern "C" fn session_group_add(mut sg: *mut session_group, mut s: *mut session) {
    if session_group_contains(s).is_null() {
        (*sg)
            .sessions
            .push(
                (*s).key
                    .expect("group member must be registered"),
            );
        session_group_fire(b"session-added-to-group\0".as_ptr() as *const ::core::ffi::c_char, sg, s);
    }
}
unsafe extern "C" fn session_group_remove(mut s: *mut session) {
    let mut sg: *mut session_group = ptr::null_mut();
    sg = session_group_contains(s);
    if sg.is_null() {
        return;
    }
    session_group_fire(b"session-removed-from-group\0".as_ptr() as *const ::core::ffi::c_char, sg, s);
    let key = (*s)
        .key
        .expect("group member must be registered");
    (*sg)
        .sessions
        .retain(|&member| member != key);
    if (*sg)
        .sessions
        .is_empty()
    {
        let owner = (*sg)
            .model
            .with_registry(|registry| {
                registry.remove_group(
                    (*sg)
                        .key
                        .expect("registered group must have a key"),
                )
            });
        drop(owner);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_group_count(mut sg: *mut session_group) -> u32 {
    (*sg)
        .sessions
        .len() as u32
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_group_attached_count(mut sg: *mut session_group) -> u32 {
    let mut n: u32 = 0;
    for index in 0..(*sg)
        .sessions
        .len()
    {
        n += (*session_group_member(sg, index)).attached;
    }
    n
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_group_synchronize_to(mut s: *mut session) {
    let mut sg: *mut session_group = ptr::null_mut();
    let mut target: *mut session = ptr::null_mut();
    sg = session_group_contains(s);
    if sg.is_null() {
        return;
    }
    target = session_group_member(sg, 0);
    while !target.is_null() {
        if target != s {
            break;
        }
        target = session_group_next_member(sg, target);
    }
    if !target.is_null() {
        session_group_synchronize1(target, s);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_group_synchronize_from(mut target: *mut session) {
    let mut sg: *mut session_group = ptr::null_mut();
    let mut s: *mut session = ptr::null_mut();
    sg = session_group_contains(target);
    if sg.is_null() {
        return;
    }
    s = session_group_member(sg, 0);
    while !s.is_null() {
        if s != target {
            session_group_synchronize1(target, s);
        }
        s = session_group_next_member(sg, s);
    }
}
unsafe fn session_group_synchronize1(target: *mut session, s: *mut session) {
    let mut old_windows = winlinks::new();
    let mut ww: *mut winlinks = ptr::null_mut();
    let mut wl: *mut winlink = ptr::null_mut();
    let mut wl2: *mut winlink = ptr::null_mut();
    {
        let target_session = &mut *target;
        ww = &raw mut target_session.windows;
    }
    if winlinks_empty(ww) != 0 {
        return;
    }
    let current = {
        let session = &*s;
        session.current()
    };
    let current_index = if current.is_null() {
        None
    } else {
        let current_winlink = &*current;
        Some(current_winlink.idx)
    };
    let current_missing = match current_index {
        Some(index) => winlink_find_by_index(ww, index).is_null(),
        None => false,
    };
    if current_missing && session_last(s) != 0 as i32 && session_previous(s, 0 as i32) != 0 as i32 {
        session_next(s, 0 as i32);
    }
    {
        let session = &mut *s;
        winlinks_move(&raw mut old_windows, &raw mut session.windows);
    }
    wl = winlinks_first(ww);
    while !wl.is_null() {
        let winlink = &*wl;
        let window = winlink.window();
        let index = winlink.idx;
        {
            let session = &mut *s;
            wl2 = winlink_add(&raw mut session.windows, index);
            let new_winlink = &mut *wl2;
            new_winlink.set_session(session);
        }
        winlink_set_window(wl2, window);
        events_fire_winlink(b"window-linked\0".as_ptr() as *const ::core::ffi::c_char, wl2);
        let winlink = &*wl;
        let new_winlink = &mut *wl2;
        new_winlink.flags |= winlink.flags & WINLINK_ALERTFLAGS;
        wl = winlinks_next(wl);
    }
    let session = &mut *s;
    let current = session.current();
    if !current.is_null() {
        let current_winlink = &*current;
        let replacement = winlink_find_by_index(&raw mut session.windows, current_winlink.idx);
        session.assign_current(replacement.as_ref());
    } else {
        let target_session = &*target;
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
        wl2 = winlink_find_by_index(&raw mut session.windows, old_winlink.idx);
        if !wl2.is_null() {
            let new_winlink = &mut *wl2;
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
        wl = winlinks_first_in(&raw mut old_windows, model);
        let winlink = &*wl;
        let window = &*winlink.window();
        wl2 = {
            let session = &mut *s;
            winlink_find_by_window_id(&raw mut session.windows, window.id)
        };
        if wl2.is_null() {
            events_fire_winlink(b"window-unlinked\0".as_ptr() as *const ::core::ffi::c_char, wl);
        }
        winlink_remove(&raw mut old_windows, wl);
    }
}
pub unsafe fn session_renumber_windows(s: *mut session) {
    let mut wl: *mut winlink = ptr::null_mut();
    let mut wl1: *mut winlink = ptr::null_mut();
    let mut wl_new: *mut winlink = ptr::null_mut();
    let mut old_wins = winlinks::new();
    let mut new_idx: i32 = 0;
    let mut new_curw_idx: i32 = 0;
    let mut marked_idx: i32 = -1 as i32;
    let session = &mut *s;
    winlinks_move(&raw mut old_wins, &raw mut session.windows);
    new_idx = options_get_number(session.options, b"base-index\0".as_ptr() as *const ::core::ffi::c_char) as i32;
    new_curw_idx = 0 as i32;
    let model = session
        .model
        .expect("registered session must have a model");
    wl = winlinks_first_in(&raw mut old_wins, model);
    while !wl.is_null() {
        let old_winlink = &*wl;
        let window = old_winlink.window();
        let alert_flags = old_winlink.flags & WINLINK_ALERTFLAGS;
        wl_new = winlink_add(&raw mut session.windows, new_idx);
        {
            let new_winlink = &mut *wl_new;
            new_winlink.set_session(session);
        }
        winlink_set_window(wl_new, window);
        let new_winlink = &mut *wl_new;
        new_winlink.flags |= alert_flags;
        if wl == marked_pane_state().winlink() {
            marked_idx = new_winlink.idx;
        }
        if wl == session.current() {
            new_curw_idx = new_winlink.idx;
        }
        new_idx += 1;
        wl = winlinks_next_in(&raw mut old_wins, wl);
    }
    let old_lastw = std::mem::take(&mut session.lastw);
    for key in old_lastw {
        let wl = winlink_pointer(model, key);
        let old_winlink = &mut *wl;
        old_winlink.flags &= !WINLINK_VISITED;
        let window = old_winlink.window();
        wl_new = winlink_find_by_window(&raw mut session.windows, window);
        if !wl_new.is_null() {
            let new_winlink = &mut *wl_new;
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
    if marked_idx != -1 as i32 {
        let marked_winlink = winlink_find_by_index(&raw mut session.windows, marked_idx);
        marked_pane_state().set_winlink(marked_winlink.as_ref());
        if marked_winlink.is_null() {
            server_clear_marked();
        }
    }
    let current = winlink_find_by_index(&raw mut session.windows, new_curw_idx);
    session.assign_current(current.as_ref());
    wl = winlinks_first_in(&raw mut old_wins, model);
    while !wl.is_null() && {
        wl1 = winlinks_next_in(&raw mut old_wins, wl);
        1 as i32 != 0
    } {
        winlink_remove(&raw mut old_wins, wl);
        wl = wl1;
    }
}
pub unsafe fn session_theme_changed(s: *mut session) {
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut wl: *mut winlink = ptr::null_mut();
    if !s.is_null() {
        let session = &mut *s;
        wl = winlinks_first(&raw mut session.windows);
        while !wl.is_null() {
            let winlink = &*wl;
            let window = winlink.window();
            wp = crate::mux::window::window_pane_first(window);
            while !wp.is_null() {
                (*wp)
                    .flags
                    .insert(crate::mux::window::PaneFlags::THEMECHANGED);
                wp = crate::mux::window::window_pane_next(window, wp);
            }
            wl = winlinks_next(wl);
        }
    }
}
pub unsafe fn session_update_history(s: *mut session) {
    let mut wl: *mut winlink = ptr::null_mut();
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut gd: *mut Grid = ptr::null_mut();
    let mut limit: u32 = 0;
    let mut osize: u32 = 0;
    let session = &mut *s;
    limit =
        options_get_number(session.options, b"history-limit\0".as_ptr() as *const ::core::ffi::c_char) as u32;
    wl = winlinks_first(&raw mut session.windows);
    while !wl.is_null() {
        let winlink = &*wl;
        let window = winlink.window();
        wp = crate::mux::window::window_pane_first(window);
        while !wp.is_null() {
            gd = (*wp)
                .base
                .grid;
            osize = (*gd).history_size;
            (*gd).history_limit = limit;
            grid_collect_history(gd, 1 as i32);
            if (*gd).history_size != osize {
                log_debug(
                    b"%s: %%%u %u -> %u\0".as_ptr() as *const ::core::ffi::c_char,
                    b"session_update_history\0".as_ptr() as *const ::core::ffi::c_char,
                    (*wp)
                        .id
                        .get(),
                    osize,
                    (*gd).history_size,
                );
            }
            wp = crate::mux::window::window_pane_next(window, wp);
        }
        wl = winlinks_next(wl);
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
