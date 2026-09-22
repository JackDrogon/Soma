use crate::app::core::{CoreHandle, DeferredFree};
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_find::{cmd_find_from_session, cmd_find_from_winlink};
pub use crate::config::options::options;
use crate::environment::{environ, environ_free};
use crate::mux::SessionId;
use crate::mux::model::SessionKey;
pub use crate::mux::window::{window, window_pane, winlink, winlink_stack, winlinks};
use crate::mux::window::{
    window_reference_count, window_update_activity, window_update_focus, winlink_add,
    winlink_clear_flags, winlink_find_by_index, winlink_find_by_window, winlink_find_by_window_id,
    winlink_next, winlink_previous, winlink_remove, winlink_set_window, winlink_stack_push,
    winlink_stack_remove, winlinks_RB_MINMAX, winlinks_RB_NEXT, winlinks_empty, winlinks_move,
};
use crate::platform::libc_bindings::strtonum;
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DueDeadline};
pub use crate::terminal::grid::grid;
use crate::terminal::grid::grid_collect_history;
use crate::terminal::tty::tty_update_window_offset;
use crate::ui::sort::{sort_criteria, sort_get_sessions};
use crate::ui::status::status_update_cache;

pub use crate::events::payload::event_payload;
use crate::events::payload::{
    event_payload_create, event_payload_set_int, event_payload_set_session,
    event_payload_set_string, event_payload_set_target, event_payload_set_uint,
    event_payload_set_window,
};
use crate::events::{events_fire, events_fire_session, events_fire_winlink};

unsafe extern "C" {
    unsafe fn xmalloc(_: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn xasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    static mut global_options: *mut options;
    unsafe fn options_free(_: *mut options);
    unsafe fn options_get_number(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_longlong;
    static mut marked_pane: cmd_find_state;
    unsafe fn server_clear_marked();
    unsafe fn server_lock_session(_: *mut session);
    unsafe fn recalculate_sizes();
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatal(_: *const ::core::ffi::c_char, ...) -> !;
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
}
use crate::platform::libc_bindings::{free, gettimeofday, memcpy, strcmp};
pub use crate::platform::libc_bindings::{size_t, termios, timeval, u_int};
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::ops::Bound;
use std::time::Duration;
use tokio::time::Instant;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct session {
    pub id: SessionId,
    pub(crate) model: Option<CoreHandle>,
    pub(crate) key: Option<SessionKey>,
    pub name: *mut ::core::ffi::c_char,
    pub cwd: *const ::core::ffi::c_char,
    pub creation_time: timeval,
    pub last_attached_time: timeval,
    pub activity_time: timeval,
    pub last_activity_time: timeval,
    pub(crate) lock_deadline_order: Option<DeadlineDispatchOrder>,
    pub curw: *mut winlink,
    pub lastw: winlink_stack,
    pub windows: winlinks,
    pub statusat: ::core::ffi::c_int,
    pub statuslines: u_int,
    pub options: *mut options,
    pub flags: ::core::ffi::c_int,
    pub attached: u_int,
    pub tio: *mut termios,
    pub environ: *mut environ,
    pub references: ::core::ffi::c_int,
    pub gentry: C2Rust_Unnamed_15,
    pub entry: C2Rust_Unnamed_14,
}

fn zeroed_session() -> session {
    session {
        id: SessionId::new(0),
        model: None,
        key: None,
        name: ::core::ptr::null_mut(),
        cwd: ::core::ptr::null(),
        creation_time: timeval {
            tv_sec: 0,
            tv_usec: 0,
        },
        last_attached_time: timeval {
            tv_sec: 0,
            tv_usec: 0,
        },
        activity_time: timeval {
            tv_sec: 0,
            tv_usec: 0,
        },
        last_activity_time: timeval {
            tv_sec: 0,
            tv_usec: 0,
        },
        lock_deadline_order: None,
        curw: ::core::ptr::null_mut(),
        lastw: winlink_stack {
            tqh_first: ::core::ptr::null_mut(),
            tqh_last: ::core::ptr::null_mut(),
        },
        windows: winlinks {
            rbh_root: ::core::ptr::null_mut(),
        },
        statusat: 0,
        statuslines: 0,
        options: ::core::ptr::null_mut(),
        flags: 0,
        attached: 0,
        tio: ::core::ptr::null_mut(),
        environ: ::core::ptr::null_mut(),
        references: 0,
        gentry: C2Rust_Unnamed_15 {
            tqe_next: ::core::ptr::null_mut(),
            tqe_prev: ::core::ptr::null_mut(),
        },
        entry: C2Rust_Unnamed_14 {
            rbe_left: ::core::ptr::null_mut(),
            rbe_right: ::core::ptr::null_mut(),
            rbe_parent: ::core::ptr::null_mut(),
            rbe_color: 0,
        },
    }
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_14 {
    pub rbe_left: *mut session,
    pub rbe_right: *mut session,
    pub rbe_parent: *mut session,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_15 {
    pub tqe_next: *mut session,
    pub tqe_prev: *mut *mut session,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct session_group {
    pub name: *const ::core::ffi::c_char,
    pub sessions: C2Rust_Unnamed_36,
    pub entry: C2Rust_Unnamed_35,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_35 {
    pub rbe_left: *mut session_group,
    pub rbe_right: *mut session_group,
    pub rbe_parent: *mut session_group,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_36 {
    pub tqh_first: *mut session,
    pub tqh_last: *mut *mut session,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct session_groups {
    pub rbh_root: *mut session_group,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct sessions {
    pub rbh_root: *mut session,
}
pub use crate::platform::libc_bindings::NULL;
pub use crate::platform::libc_bindings::UINT_MAX;
pub const RB_NEGINF: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const RB_INF: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const PANE_THEMECHANGED: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const WINLINK_BELL: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const WINLINK_ACTIVITY: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const WINLINK_SILENCE: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const WINLINK_ALERTFLAGS: ::core::ffi::c_int =
    WINLINK_BELL | WINLINK_ACTIVITY | WINLINK_SILENCE;
pub const WINLINK_VISITED: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut sessions: sessions = sessions {
    rbh_root: ::core::ptr::null_mut::<session>(),
};
#[unsafe(no_mangle)]
pub static mut next_session_id: u_int = 0;
#[unsafe(no_mangle)]
pub static mut session_groups: session_groups = session_groups {
    rbh_root: ::core::ptr::null_mut::<session_group>(),
};

#[derive(Clone, Copy)]
struct CStrKey(*const ::core::ffi::c_char);

impl PartialEq for CStrKey {
    fn eq(&self, other: &Self) -> bool {
        unsafe { strcmp(self.0, other.0) == 0 }
    }
}
impl Eq for CStrKey {}
impl Ord for CStrKey {
    fn cmp(&self, other: &Self) -> Ordering {
        unsafe { strcmp(self.0, other.0) }.cmp(&0)
    }
}
impl PartialOrd for CStrKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

static mut SESSIONS: BTreeMap<CStrKey, *mut session> = BTreeMap::new();
static mut SESSION_GROUPS: BTreeMap<CStrKey, *mut session_group> = BTreeMap::new();

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sessions_empty() -> ::core::ffi::c_int {
    (*(&raw mut SESSIONS)).is_empty() as ::core::ffi::c_int
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sessions_clear() {
    (*(&raw mut SESSIONS)).clear();
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_cmp(
    mut s1: *mut session,
    mut s2: *mut session,
) -> ::core::ffi::c_int {
    return strcmp((*s1).name, (*s2).name);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sessions_RB_INSERT(
    mut head: *mut sessions,
    mut elm: *mut session,
) -> *mut session {
    match (*(&raw mut SESSIONS)).entry(CStrKey((*elm).name)) {
        std::collections::btree_map::Entry::Occupied(occupied) => return *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(elm);
        }
    }
    let _ = head;
    return ::core::ptr::null_mut::<session>();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sessions_RB_FIND(
    mut _head: *mut sessions,
    mut elm: *mut session,
) -> *mut session {
    return (*(&raw mut SESSIONS))
        .get(&CStrKey((*elm).name))
        .copied()
        .unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sessions_RB_NFIND(
    mut _head: *mut sessions,
    mut elm: *mut session,
) -> *mut session {
    return (*(&raw mut SESSIONS))
        .range(CStrKey((*elm).name)..)
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sessions_RB_REMOVE(
    mut head: *mut sessions,
    mut elm: *mut session,
) -> *mut session {
    let _ = (*(&raw mut SESSIONS)).remove(&CStrKey((*elm).name));
    let _ = head;
    return elm;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sessions_RB_NEXT(mut elm: *mut session) -> *mut session {
    return (*(&raw mut SESSIONS))
        .range((Bound::Excluded(CStrKey((*elm).name)), Bound::Unbounded))
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sessions_RB_PREV(mut elm: *mut session) -> *mut session {
    return (*(&raw mut SESSIONS))
        .range(..CStrKey((*elm).name))
        .next_back()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sessions_RB_MINMAX(
    mut _head: *mut sessions,
    mut val: ::core::ffi::c_int,
) -> *mut session {
    let ptr = if val < 0 as ::core::ffi::c_int {
        (*(&raw mut SESSIONS)).values().next()
    } else {
        (*(&raw mut SESSIONS)).values().next_back()
    };
    return ptr.copied().unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_group_cmp(
    mut s1: *mut session_group,
    mut s2: *mut session_group,
) -> ::core::ffi::c_int {
    return strcmp((*s1).name, (*s2).name);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_groups_RB_NEXT(mut elm: *mut session_group) -> *mut session_group {
    return (*(&raw mut SESSION_GROUPS))
        .range((Bound::Excluded(CStrKey((*elm).name)), Bound::Unbounded))
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_groups_RB_NFIND(
    mut _head: *mut session_groups,
    mut elm: *mut session_group,
) -> *mut session_group {
    return (*(&raw mut SESSION_GROUPS))
        .range(CStrKey((*elm).name)..)
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_groups_RB_MINMAX(
    mut _head: *mut session_groups,
    mut val: ::core::ffi::c_int,
) -> *mut session_group {
    let ptr = if val < 0 as ::core::ffi::c_int {
        (*(&raw mut SESSION_GROUPS)).values().next()
    } else {
        (*(&raw mut SESSION_GROUPS)).values().next_back()
    };
    return ptr.copied().unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_groups_RB_REMOVE(
    mut head: *mut session_groups,
    mut elm: *mut session_group,
) -> *mut session_group {
    let _ = (*(&raw mut SESSION_GROUPS)).remove(&CStrKey((*elm).name));
    let _ = head;
    return elm;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_groups_RB_INSERT(
    mut head: *mut session_groups,
    mut elm: *mut session_group,
) -> *mut session_group {
    match (*(&raw mut SESSION_GROUPS)).entry(CStrKey((*elm).name)) {
        std::collections::btree_map::Entry::Occupied(occupied) => return *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(elm);
        }
    }
    let _ = head;
    return ::core::ptr::null_mut::<session_group>();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_groups_RB_FIND(
    mut _head: *mut session_groups,
    mut elm: *mut session_group,
) -> *mut session_group {
    return (*(&raw mut SESSION_GROUPS))
        .get(&CStrKey((*elm).name))
        .copied()
        .unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_groups_RB_PREV(mut elm: *mut session_group) -> *mut session_group {
    return (*(&raw mut SESSION_GROUPS))
        .range(..CStrKey((*elm).name))
        .next_back()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_alive(mut s: *mut session) -> ::core::ffi::c_int {
    let mut s_loop: *mut session = ::core::ptr::null_mut::<session>();
    s_loop = sessions_RB_MINMAX(&raw mut sessions, RB_NEGINF);
    while !s_loop.is_null() {
        if s_loop == s {
            return 1 as ::core::ffi::c_int;
        }
        s_loop = sessions_RB_NEXT(s_loop);
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_find(mut name: *const ::core::ffi::c_char) -> *mut session {
    let mut s = zeroed_session();
    s.name = name as *mut ::core::ffi::c_char;
    return sessions_RB_FIND(&raw mut sessions, &raw mut s);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_find_by_id_str(mut s: *const ::core::ffi::c_char) -> *mut session {
    let mut errstr: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut id = SessionId::new(0);
    if *s as ::core::ffi::c_int != '$' as ::core::ffi::c_int {
        return ::core::ptr::null_mut::<session>();
    }
    id = SessionId::new(strtonum(
        s.offset(1 as ::core::ffi::c_int as isize),
        0 as ::core::ffi::c_longlong,
        UINT_MAX as ::core::ffi::c_longlong,
        &raw mut errstr,
    ) as u_int);
    if !errstr.is_null() {
        return ::core::ptr::null_mut::<session>();
    }
    return session_find_by_id(id);
}
pub unsafe fn session_find_by_id(id: SessionId) -> *mut session {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    s = sessions_RB_MINMAX(&raw mut sessions, RB_NEGINF);
    while !s.is_null() {
        if (*s).id == id {
            return s;
        }
        s = sessions_RB_NEXT(s);
    }
    return ::core::ptr::null_mut::<session>();
}
pub unsafe fn session_create(
    model: CoreHandle,
    mut prefix: *const ::core::ffi::c_char,
    mut name: *const ::core::ffi::c_char,
    mut cwd: *const ::core::ffi::c_char,
    mut env: *mut environ,
    mut oo: *mut options,
    mut tio: *mut termios,
) -> *mut session {
    let mut owner = Box::new(zeroed_session());
    owner.model = Some(model);
    owner.lock_deadline_order = Some(
        model
            .allocate_deadline_order()
            .unwrap_or_else(|_| fatalx(b"session deadline order exhausted\0".as_ptr().cast())),
    );
    let s = owner.as_mut() as *mut session;
    (*s).references = 1 as ::core::ffi::c_int;
    (*s).flags = 0 as ::core::ffi::c_int;
    (*s).cwd = xstrdup(cwd);
    (*s).lastw.tqh_first = ::core::ptr::null_mut::<winlink>();
    (*s).lastw.tqh_last = &raw mut (*s).lastw.tqh_first;
    (*s).windows.rbh_root = ::core::ptr::null_mut::<winlink>();
    (*s).environ = env;
    (*s).options = oo;
    status_update_cache(s);
    (*s).tio = ::core::ptr::null_mut::<termios>();
    if !tio.is_null() {
        (*s).tio = xmalloc(::core::mem::size_of::<termios>()) as *mut termios;
        memcpy(
            (*s).tio as *mut ::core::ffi::c_void,
            tio as *const ::core::ffi::c_void,
            ::core::mem::size_of::<termios>(),
        );
    }
    if !name.is_null() {
        (*s).name = xstrdup(name);
        let c2rust_fresh0 = next_session_id;
        next_session_id = next_session_id.wrapping_add(1);
        (*s).id = SessionId::new(c2rust_fresh0);
    } else {
        loop {
            let c2rust_fresh1 = next_session_id;
            next_session_id = next_session_id.wrapping_add(1);
            (*s).id = SessionId::new(c2rust_fresh1);
            free((*s).name as *mut ::core::ffi::c_void);
            if !prefix.is_null() {
                xasprintf(
                    &raw mut (*s).name,
                    b"%s-%u\0".as_ptr() as *const ::core::ffi::c_char,
                    prefix,
                    (*s).id.get(),
                );
            } else {
                xasprintf(
                    &raw mut (*s).name,
                    b"%u\0".as_ptr() as *const ::core::ffi::c_char,
                    (*s).id.get(),
                );
            }
            if sessions_RB_FIND(&raw mut sessions, s).is_null() {
                break;
            }
        }
    }
    let key = model.with_registry(|registry| {
        let key = registry
            .try_insert_session(owner)
            .unwrap_or_else(|_| fatalx(b"session registry full\0".as_ptr().cast()));
        registry
            .session_mut(key)
            .expect("newly registered session disappeared")
            .key = Some(key);
        key
    });
    debug_assert_eq!((*s).key, Some(key));

    sessions_RB_INSERT(&raw mut sessions, s);
    log_debug(
        b"new session %s $%u\0".as_ptr() as *const ::core::ffi::c_char,
        (*s).name,
        (*s).id.get(),
    );
    if gettimeofday(&raw mut (*s).creation_time, NULL) != 0 as ::core::ffi::c_int {
        fatal(b"gettimeofday failed\0".as_ptr() as *const ::core::ffi::c_char);
    }
    session_update_activity(s, &raw mut (*s).creation_time);
    return s;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_add_ref(
    mut s: *mut session,
    mut from: *const ::core::ffi::c_char,
) {
    (*s).references += 1;
    log_debug(
        b"%s: %s %s, now %d\0".as_ptr() as *const ::core::ffi::c_char,
        b"session_add_ref\0".as_ptr() as *const ::core::ffi::c_char,
        (*s).name,
        from,
        (*s).references,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_remove_ref(
    mut s: *mut session,
    mut from: *const ::core::ffi::c_char,
) {
    (*s).references -= 1;
    log_debug(
        b"%s: %s %s, now %d\0".as_ptr() as *const ::core::ffi::c_char,
        b"session_remove_ref\0".as_ptr() as *const ::core::ffi::c_char,
        (*s).name,
        from,
        (*s).references,
    );
    if (*s).references == 0 as ::core::ffi::c_int {
        let model = (*s).model.expect("registered session has no model handle");
        let key = (*s).key.expect("registered session has no model key");
        model
            .try_defer_free(DeferredFree::Session(key))
            .unwrap_or_else(|_| fatalx(b"out of memory\0".as_ptr().cast()));
    }
}

pub(crate) unsafe fn session_free_deferred(s: *mut session) {
    log_debug(
        b"session %s freed (%d references)\0".as_ptr() as *const ::core::ffi::c_char,
        (*s).name,
        (*s).references,
    );
    if (*s).references == 0 as ::core::ffi::c_int {
        let model = (*s).model.expect("registered session has no model handle");
        let key = (*s).key.expect("registered session has no model key");
        environ_free((*s).environ);
        options_free((*s).options);
        free((*s).name as *mut ::core::ffi::c_void);
        let owner = model
            .with_registry(|registry| registry.remove_session(key))
            .expect("session registry entry disappeared before final free");
        assert_eq!(owner.as_ref() as *const session, s as *const session);
        drop(owner);
    }
}

unsafe fn session_remove_deadline_owner(s: *mut session) {
    let model = (*s).model.expect("registered session has no model handle");
    let key = (*s).key.expect("registered session has no model key");
    model.remove_deadline_owner(DeadlineOwner::Session(key));
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_destroy(
    mut s: *mut session,
    mut notify: ::core::ffi::c_int,
    mut from: *const ::core::ffi::c_char,
) {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    log_debug(
        b"session %s destroyed (%s)\0".as_ptr() as *const ::core::ffi::c_char,
        (*s).name,
        from,
    );
    if (*s).curw.is_null() {
        return;
    }
    session_remove_deadline_owner(s);
    (*s).curw = ::core::ptr::null_mut::<winlink>();
    sessions_RB_REMOVE(&raw mut sessions, s);
    if notify != 0 {
        events_fire_session(
            b"session-closed\0".as_ptr() as *const ::core::ffi::c_char,
            s,
        );
    }
    free((*s).tio as *mut ::core::ffi::c_void);
    session_group_remove(s);
    while !(*s).lastw.tqh_first.is_null() {
        winlink_stack_remove(&raw mut (*s).lastw, (*s).lastw.tqh_first);
    }
    while winlinks_empty(&raw mut (*s).windows) == 0 {
        wl = winlinks_RB_MINMAX(&raw mut (*s).windows, RB_NEGINF);
        events_fire_winlink(
            b"window-unlinked\0".as_ptr() as *const ::core::ffi::c_char,
            wl,
        );
        winlink_remove(&raw mut (*s).windows, wl);
    }
    free((*s).cwd as *mut ::core::ffi::c_void);
    session_remove_ref(
        s,
        b"session_destroy\0".as_ptr() as *const ::core::ffi::c_char,
    );
}
pub(crate) unsafe fn session_handle_deadline(s: *mut session, due: DueDeadline) {
    let Some(key) = (*s).key else {
        return;
    };
    if due.owner != DeadlineOwner::Session(key) || due.kind != DeadlineKind::SessionLock {
        return;
    }
    if (*s).attached == 0 as u_int {
        return;
    }
    log_debug(
        b"session %s locked, activity time %lld\0".as_ptr() as *const ::core::ffi::c_char,
        (*s).name,
        (*s).activity_time.tv_sec as ::core::ffi::c_longlong,
    );
    server_lock_session(s);
    recalculate_sizes();
}

unsafe fn session_sync_lock_deadline(s: *mut session, lock_after_seconds: u64) {
    let model = (*s).model.expect("registered session has no model handle");
    let key = (*s).key.expect("registered session has no model key");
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
        .unwrap_or_else(|_| fatalx(b"out of memory\0".as_ptr().cast()));
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_update_activity(mut s: *mut session, mut from: *mut timeval) {
    if from.is_null() {
        gettimeofday(&raw mut (*s).activity_time, NULL);
    } else {
        memcpy(
            &raw mut (*s).activity_time as *mut ::core::ffi::c_void,
            from as *const ::core::ffi::c_void,
            ::core::mem::size_of::<timeval>(),
        );
    }
    log_debug(
        b"session $%u %s activity %lld.%06d\0".as_ptr() as *const ::core::ffi::c_char,
        (*s).id.get(),
        (*s).name,
        (*s).activity_time.tv_sec as ::core::ffi::c_longlong,
        (*s).activity_time.tv_usec as ::core::ffi::c_int,
    );
    let lock_after_seconds = options_get_number(
        (*s).options,
        b"lock-after-time\0".as_ptr() as *const ::core::ffi::c_char,
    ) as u64;
    session_sync_lock_deadline(s, lock_after_seconds);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_next_session(
    mut s: *mut session,
    mut sort_crit: *mut sort_criteria,
) -> *mut session {
    let mut l: *mut *mut session = ::core::ptr::null_mut::<*mut session>();
    let mut n: u_int = 0;
    let mut i: u_int = 0;
    if sessions_empty() != 0 || session_alive(s) == 0 {
        return ::core::ptr::null_mut::<session>();
    }
    l = sort_get_sessions(&raw mut n, sort_crit);
    i = 0 as u_int;
    while i < n {
        if *l.offset(i as isize) == s {
            break;
        }
        i = i.wrapping_add(1);
    }
    if i == n {
        fatalx(
            b"session %s not found in sorted list\0".as_ptr() as *const ::core::ffi::c_char,
            (*s).name,
        );
    }
    i = i.wrapping_add(1);
    if i == n {
        i = 0 as u_int;
    }
    return *l.offset(i as isize);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_previous_session(
    mut s: *mut session,
    mut sort_crit: *mut sort_criteria,
) -> *mut session {
    let mut l: *mut *mut session = ::core::ptr::null_mut::<*mut session>();
    let mut n: u_int = 0;
    let mut i: u_int = 0;
    if sessions_empty() != 0 || session_alive(s) == 0 {
        return ::core::ptr::null_mut::<session>();
    }
    l = sort_get_sessions(&raw mut n, sort_crit);
    i = 0 as u_int;
    while i < n {
        if *l.offset(i as isize) == s {
            break;
        }
        i = i.wrapping_add(1);
    }
    if i == n {
        fatalx(
            b"session %s not found in sorted list\0".as_ptr() as *const ::core::ffi::c_char,
            (*s).name,
        );
    }
    if i == 0 as u_int {
        i = n;
    }
    i = i.wrapping_sub(1);
    return *l.offset(i as isize);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_attach(
    mut s: *mut session,
    mut w: *mut window,
    mut idx: ::core::ffi::c_int,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> *mut winlink {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    wl = winlink_add(&raw mut (*s).windows, idx);
    if wl.is_null() {
        xasprintf(
            cause,
            b"index in use: %d\0".as_ptr() as *const ::core::ffi::c_char,
            idx,
        );
        return ::core::ptr::null_mut::<winlink>();
    }
    (*wl).session = s as *mut session;
    winlink_set_window(wl, w);
    events_fire_winlink(
        b"window-linked\0".as_ptr() as *const ::core::ffi::c_char,
        wl,
    );
    session_group_synchronize_from(s);
    return wl;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_detach(
    mut s: *mut session,
    mut wl: *mut winlink,
) -> ::core::ffi::c_int {
    if (*s).curw == wl
        && session_last(s) != 0 as ::core::ffi::c_int
        && session_previous(s, 0 as ::core::ffi::c_int) != 0 as ::core::ffi::c_int
    {
        session_next(s, 0 as ::core::ffi::c_int);
    }
    (*wl).flags &= !WINLINK_ALERTFLAGS;
    events_fire_winlink(
        b"window-unlinked\0".as_ptr() as *const ::core::ffi::c_char,
        wl,
    );
    winlink_stack_remove(&raw mut (*s).lastw, wl);
    winlink_remove(&raw mut (*s).windows, wl);
    session_group_synchronize_from(s);
    if winlinks_empty(&raw mut (*s).windows) != 0 {
        return 1 as ::core::ffi::c_int;
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_has(
    mut s: *mut session,
    mut w: *mut window,
) -> ::core::ffi::c_int {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    wl = (*w).winlinks.tqh_first as *mut winlink;
    while !wl.is_null() {
        if (*wl).session == s {
            return 1 as ::core::ffi::c_int;
        }
        wl = (*wl).wentry.tqe_next;
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_is_linked(
    mut s: *mut session,
    mut w: *mut window,
) -> ::core::ffi::c_int {
    let mut sg: *mut session_group = ::core::ptr::null_mut::<session_group>();
    sg = session_group_contains(s);
    if !sg.is_null() {
        return (window_reference_count(w) != session_group_count(sg)) as ::core::ffi::c_int;
    }
    return (window_reference_count(w) != 1 as u_int) as ::core::ffi::c_int;
}
unsafe extern "C" fn session_next_alert(mut wl: *mut winlink) -> *mut winlink {
    while !wl.is_null() {
        if (*wl).flags & WINLINK_ALERTFLAGS != 0 {
            break;
        }
        wl = winlink_next(wl);
    }
    return wl;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_next(
    mut s: *mut session,
    mut alert: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    if (*s).curw.is_null() {
        return -1 as ::core::ffi::c_int;
    }
    wl = winlink_next((*s).curw);
    if alert != 0 {
        wl = session_next_alert(wl);
    }
    if wl.is_null() {
        wl = winlinks_RB_MINMAX(&raw mut (*s).windows, RB_NEGINF);
        if alert != 0 && {
            wl = session_next_alert(wl);
            wl.is_null()
        } {
            return -1 as ::core::ffi::c_int;
        }
    }
    return session_set_current(s, wl);
}
unsafe extern "C" fn session_previous_alert(mut wl: *mut winlink) -> *mut winlink {
    while !wl.is_null() {
        if (*wl).flags & WINLINK_ALERTFLAGS != 0 {
            break;
        }
        wl = winlink_previous(wl);
    }
    return wl;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_previous(
    mut s: *mut session,
    mut alert: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    if (*s).curw.is_null() {
        return -1 as ::core::ffi::c_int;
    }
    wl = winlink_previous((*s).curw);
    if alert != 0 {
        wl = session_previous_alert(wl);
    }
    if wl.is_null() {
        wl = winlinks_RB_MINMAX(&raw mut (*s).windows, RB_INF);
        if alert != 0 && {
            wl = session_previous_alert(wl);
            wl.is_null()
        } {
            return -1 as ::core::ffi::c_int;
        }
    }
    return session_set_current(s, wl);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_select(
    mut s: *mut session,
    mut idx: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    wl = winlink_find_by_index(&raw mut (*s).windows, idx);
    return session_set_current(s, wl);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_last(mut s: *mut session) -> ::core::ffi::c_int {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    wl = (*s).lastw.tqh_first;
    if wl.is_null() {
        return -1 as ::core::ffi::c_int;
    }
    if wl == (*s).curw {
        return 1 as ::core::ffi::c_int;
    }
    return session_set_current(s, wl);
}
unsafe extern "C" fn session_fire_window_changed(
    mut s: *mut session,
    mut wl: *mut winlink,
    mut old: *mut winlink,
) {
    let mut ep: *mut event_payload = ::core::ptr::null_mut::<event_payload>();
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    ep = event_payload_create();
    cmd_find_from_winlink(&raw mut fs, wl, 0 as ::core::ffi::c_int);
    event_payload_set_target(ep, &raw mut fs);
    event_payload_set_session(ep, b"session\0".as_ptr() as *const ::core::ffi::c_char, s);
    event_payload_set_window(
        ep,
        b"window\0".as_ptr() as *const ::core::ffi::c_char,
        (*wl).window,
    );
    event_payload_set_window(
        ep,
        b"new_window\0".as_ptr() as *const ::core::ffi::c_char,
        (*wl).window,
    );
    event_payload_set_int(
        ep,
        b"window_index\0".as_ptr() as *const ::core::ffi::c_char,
        (*wl).idx,
    );
    event_payload_set_int(
        ep,
        b"new_window_index\0".as_ptr() as *const ::core::ffi::c_char,
        (*wl).idx,
    );
    if !old.is_null() {
        event_payload_set_window(
            ep,
            b"old_window\0".as_ptr() as *const ::core::ffi::c_char,
            (*old).window,
        );
        event_payload_set_int(
            ep,
            b"old_window_index\0".as_ptr() as *const ::core::ffi::c_char,
            (*old).idx,
        );
    }
    events_fire(
        b"session-window-changed\0".as_ptr() as *const ::core::ffi::c_char,
        ep,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_set_current(
    mut s: *mut session,
    mut wl: *mut winlink,
) -> ::core::ffi::c_int {
    let mut old: *mut winlink = (*s).curw;
    if wl.is_null() {
        return -1 as ::core::ffi::c_int;
    }
    if wl == (*s).curw {
        return 1 as ::core::ffi::c_int;
    }
    winlink_stack_remove(&raw mut (*s).lastw, wl);
    winlink_stack_push(&raw mut (*s).lastw, (*s).curw);
    (*s).curw = wl;
    if options_get_number(
        global_options,
        b"focus-events\0".as_ptr() as *const ::core::ffi::c_char,
    ) != 0
    {
        if !old.is_null() {
            window_update_focus((*old).window);
        }
        window_update_focus((*wl).window);
    }
    winlink_clear_flags(wl);
    window_update_activity((*wl).window);
    tty_update_window_offset((*wl).window);
    session_fire_window_changed(s, wl, old);
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_group_contains(mut target: *mut session) -> *mut session_group {
    let mut sg: *mut session_group = ::core::ptr::null_mut::<session_group>();
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    sg = session_groups_RB_MINMAX(&raw mut session_groups, RB_NEGINF);
    while !sg.is_null() {
        s = (*sg).sessions.tqh_first as *mut session;
        while !s.is_null() {
            if s == target {
                return sg;
            }
            s = (*s).gentry.tqe_next;
        }
        sg = session_groups_RB_NEXT(sg);
    }
    return ::core::ptr::null_mut::<session_group>();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_group_find(
    mut name: *const ::core::ffi::c_char,
) -> *mut session_group {
    let mut sg: session_group = session_group {
        name: ::core::ptr::null::<::core::ffi::c_char>(),
        sessions: C2Rust_Unnamed_36 {
            tqh_first: ::core::ptr::null_mut::<session>(),
            tqh_last: ::core::ptr::null_mut::<*mut session>(),
        },
        entry: C2Rust_Unnamed_35 {
            rbe_left: ::core::ptr::null_mut::<session_group>(),
            rbe_right: ::core::ptr::null_mut::<session_group>(),
            rbe_parent: ::core::ptr::null_mut::<session_group>(),
            rbe_color: 0,
        },
    };
    sg.name = name;
    return session_groups_RB_FIND(&raw mut session_groups, &raw mut sg);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_group_new(
    mut name: *const ::core::ffi::c_char,
) -> *mut session_group {
    let mut sg: *mut session_group = ::core::ptr::null_mut::<session_group>();
    sg = session_group_find(name);
    if !sg.is_null() {
        return sg;
    }
    sg = xcalloc(1 as size_t, ::core::mem::size_of::<session_group>()) as *mut session_group;
    (*sg).name = xstrdup(name);
    (*sg).sessions.tqh_first = ::core::ptr::null_mut::<session>();
    (*sg).sessions.tqh_last = &raw mut (*sg).sessions.tqh_first;
    session_groups_RB_INSERT(&raw mut session_groups, sg);
    return sg;
}
unsafe extern "C" fn session_group_fire(
    mut name: *const ::core::ffi::c_char,
    mut sg: *mut session_group,
    mut s: *mut session,
) {
    let mut ep: *mut event_payload = ::core::ptr::null_mut::<event_payload>();
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    ep = event_payload_create();
    if session_alive(s) != 0 {
        cmd_find_from_session(&raw mut fs, s, 0 as ::core::ffi::c_int);
        event_payload_set_target(ep, &raw mut fs);
    }
    event_payload_set_session(ep, b"session\0".as_ptr() as *const ::core::ffi::c_char, s);
    event_payload_set_string(
        ep,
        b"group\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        (*sg).name,
    );
    event_payload_set_uint(
        ep,
        b"group_size\0".as_ptr() as *const ::core::ffi::c_char,
        session_group_count(sg),
    );
    events_fire(name, ep);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_group_add(mut sg: *mut session_group, mut s: *mut session) {
    if session_group_contains(s).is_null() {
        (*s).gentry.tqe_next = ::core::ptr::null_mut::<session>();
        (*s).gentry.tqe_prev = (*sg).sessions.tqh_last as *mut *mut session;
        *(*sg).sessions.tqh_last = s as *mut session;
        (*sg).sessions.tqh_last = &raw mut (*s).gentry.tqe_next as *mut *mut session;
        session_group_fire(
            b"session-added-to-group\0".as_ptr() as *const ::core::ffi::c_char,
            sg,
            s,
        );
    }
}
unsafe extern "C" fn session_group_remove(mut s: *mut session) {
    let mut sg: *mut session_group = ::core::ptr::null_mut::<session_group>();
    sg = session_group_contains(s);
    if sg.is_null() {
        return;
    }
    session_group_fire(
        b"session-removed-from-group\0".as_ptr() as *const ::core::ffi::c_char,
        sg,
        s,
    );
    if !(*s).gentry.tqe_next.is_null() {
        (*(*s).gentry.tqe_next).gentry.tqe_prev = (*s).gentry.tqe_prev;
    } else {
        (*sg).sessions.tqh_last = (*s).gentry.tqe_prev as *mut *mut session;
    }
    *(*s).gentry.tqe_prev = (*s).gentry.tqe_next;
    if (*sg).sessions.tqh_first.is_null() {
        session_groups_RB_REMOVE(&raw mut session_groups, sg);
        free((*sg).name as *mut ::core::ffi::c_void);
        free(sg as *mut ::core::ffi::c_void);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_group_count(mut sg: *mut session_group) -> u_int {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut n: u_int = 0;
    n = 0 as u_int;
    s = (*sg).sessions.tqh_first as *mut session;
    while !s.is_null() {
        n = n.wrapping_add(1);
        s = (*s).gentry.tqe_next;
    }
    return n;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_group_attached_count(mut sg: *mut session_group) -> u_int {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut n: u_int = 0;
    n = 0 as u_int;
    s = (*sg).sessions.tqh_first as *mut session;
    while !s.is_null() {
        n = n.wrapping_add((*s).attached);
        s = (*s).gentry.tqe_next;
    }
    return n;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_group_synchronize_to(mut s: *mut session) {
    let mut sg: *mut session_group = ::core::ptr::null_mut::<session_group>();
    let mut target: *mut session = ::core::ptr::null_mut::<session>();
    sg = session_group_contains(s);
    if sg.is_null() {
        return;
    }
    target = ::core::ptr::null_mut::<session>();
    target = (*sg).sessions.tqh_first as *mut session;
    while !target.is_null() {
        if target != s {
            break;
        }
        target = (*target).gentry.tqe_next;
    }
    if !target.is_null() {
        session_group_synchronize1(target, s);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_group_synchronize_from(mut target: *mut session) {
    let mut sg: *mut session_group = ::core::ptr::null_mut::<session_group>();
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    sg = session_group_contains(target);
    if sg.is_null() {
        return;
    }
    s = (*sg).sessions.tqh_first as *mut session;
    while !s.is_null() {
        if s != target {
            session_group_synchronize1(target, s);
        }
        s = (*s).gentry.tqe_next;
    }
}
unsafe extern "C" fn session_group_synchronize1(mut target: *mut session, mut s: *mut session) {
    let mut old_windows: winlinks = winlinks {
        rbh_root: ::core::ptr::null_mut::<winlink>(),
    };
    let mut ww: *mut winlinks = ::core::ptr::null_mut::<winlinks>();
    let mut old_lastw: winlink_stack = winlink_stack {
        tqh_first: ::core::ptr::null_mut::<winlink>(),
        tqh_last: ::core::ptr::null_mut::<*mut winlink>(),
    };
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut wl2: *mut winlink = ::core::ptr::null_mut::<winlink>();
    ww = &raw mut (*target).windows;
    if winlinks_empty(ww) != 0 {
        return;
    }
    if !(*s).curw.is_null()
        && winlink_find_by_index(ww, (*(*s).curw).idx).is_null()
        && session_last(s) != 0 as ::core::ffi::c_int
        && session_previous(s, 0 as ::core::ffi::c_int) != 0 as ::core::ffi::c_int
    {
        session_next(s, 0 as ::core::ffi::c_int);
    }
    winlinks_move(&raw mut old_windows, &raw mut (*s).windows);
    wl = winlinks_RB_MINMAX(ww, RB_NEGINF);
    while !wl.is_null() {
        wl2 = winlink_add(&raw mut (*s).windows, (*wl).idx);
        (*wl2).session = s as *mut session;
        winlink_set_window(wl2, (*wl).window);
        events_fire_winlink(
            b"window-linked\0".as_ptr() as *const ::core::ffi::c_char,
            wl2,
        );
        (*wl2).flags |= (*wl).flags & WINLINK_ALERTFLAGS;
        wl = winlinks_RB_NEXT(wl);
    }
    if !(*s).curw.is_null() {
        (*s).curw = winlink_find_by_index(&raw mut (*s).windows, (*(*s).curw).idx);
    } else if !(*target).curw.is_null() {
        (*s).curw = winlink_find_by_index(&raw mut (*s).windows, (*(*target).curw).idx);
    }
    if (*s).curw.is_null() {
        (*s).curw = winlinks_RB_MINMAX(&raw mut (*s).windows, RB_NEGINF);
    }
    memcpy(
        &raw mut old_lastw as *mut ::core::ffi::c_void,
        &raw mut (*s).lastw as *const ::core::ffi::c_void,
        ::core::mem::size_of::<winlink_stack>(),
    );
    (*s).lastw.tqh_first = ::core::ptr::null_mut::<winlink>();
    (*s).lastw.tqh_last = &raw mut (*s).lastw.tqh_first;
    wl = old_lastw.tqh_first;
    while !wl.is_null() {
        wl2 = winlink_find_by_index(&raw mut (*s).windows, (*wl).idx);
        if !wl2.is_null() {
            (*wl2).sentry.tqe_next = ::core::ptr::null_mut::<winlink>();
            (*wl2).sentry.tqe_prev = (*s).lastw.tqh_last;
            *(*s).lastw.tqh_last = wl2;
            (*s).lastw.tqh_last = &raw mut (*wl2).sentry.tqe_next;
            (*wl2).flags |= WINLINK_VISITED;
        }
        wl = (*wl).sentry.tqe_next;
    }
    while winlinks_empty(&raw mut old_windows) == 0 {
        wl = winlinks_RB_MINMAX(&raw mut old_windows, RB_NEGINF);
        wl2 = winlink_find_by_window_id(&raw mut (*s).windows, (*(*wl).window).id);
        if wl2.is_null() {
            events_fire_winlink(
                b"window-unlinked\0".as_ptr() as *const ::core::ffi::c_char,
                wl,
            );
        }
        winlink_remove(&raw mut old_windows, wl);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_renumber_windows(mut s: *mut session) {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut wl1: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut wl_new: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut old_wins: winlinks = winlinks {
        rbh_root: ::core::ptr::null_mut::<winlink>(),
    };
    let mut old_lastw: winlink_stack = winlink_stack {
        tqh_first: ::core::ptr::null_mut::<winlink>(),
        tqh_last: ::core::ptr::null_mut::<*mut winlink>(),
    };
    let mut new_idx: ::core::ffi::c_int = 0;
    let mut new_curw_idx: ::core::ffi::c_int = 0;
    let mut marked_idx: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
    winlinks_move(&raw mut old_wins, &raw mut (*s).windows);
    new_idx = options_get_number(
        (*s).options,
        b"base-index\0".as_ptr() as *const ::core::ffi::c_char,
    ) as ::core::ffi::c_int;
    new_curw_idx = 0 as ::core::ffi::c_int;
    wl = winlinks_RB_MINMAX(&raw mut old_wins, RB_NEGINF);
    while !wl.is_null() {
        wl_new = winlink_add(&raw mut (*s).windows, new_idx);
        (*wl_new).session = s as *mut session;
        winlink_set_window(wl_new, (*wl).window);
        (*wl_new).flags |= (*wl).flags & WINLINK_ALERTFLAGS;
        if wl == marked_pane.wl {
            marked_idx = (*wl_new).idx;
        }
        if wl == (*s).curw {
            new_curw_idx = (*wl_new).idx;
        }
        new_idx += 1;
        wl = winlinks_RB_NEXT(wl);
    }
    memcpy(
        &raw mut old_lastw as *mut ::core::ffi::c_void,
        &raw mut (*s).lastw as *const ::core::ffi::c_void,
        ::core::mem::size_of::<winlink_stack>(),
    );
    (*s).lastw.tqh_first = ::core::ptr::null_mut::<winlink>();
    (*s).lastw.tqh_last = &raw mut (*s).lastw.tqh_first;
    wl = old_lastw.tqh_first;
    while !wl.is_null() {
        (*wl).flags &= !WINLINK_VISITED;
        wl_new = winlink_find_by_window(&raw mut (*s).windows, (*wl).window);
        if !wl_new.is_null() {
            (*wl_new).sentry.tqe_next = ::core::ptr::null_mut::<winlink>();
            (*wl_new).sentry.tqe_prev = (*s).lastw.tqh_last;
            *(*s).lastw.tqh_last = wl_new;
            (*s).lastw.tqh_last = &raw mut (*wl_new).sentry.tqe_next;
            (*wl_new).flags |= WINLINK_VISITED;
        }
        wl = (*wl).sentry.tqe_next;
    }
    if marked_idx != -1 as ::core::ffi::c_int {
        marked_pane.wl = winlink_find_by_index(&raw mut (*s).windows, marked_idx);
        if marked_pane.wl.is_null() {
            server_clear_marked();
        }
    }
    (*s).curw = winlink_find_by_index(&raw mut (*s).windows, new_curw_idx);
    wl = winlinks_RB_MINMAX(&raw mut old_wins, RB_NEGINF);
    while !wl.is_null() && {
        wl1 = winlinks_RB_NEXT(wl);
        1 as ::core::ffi::c_int != 0
    } {
        winlink_remove(&raw mut old_wins, wl);
        wl = wl1;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_theme_changed(mut s: *mut session) {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    if !s.is_null() {
        wl = winlinks_RB_MINMAX(&raw mut (*s).windows, RB_NEGINF);
        while !wl.is_null() {
            wp = (*(*wl).window).panes.tqh_first;
            while !wp.is_null() {
                (*wp).flags |= PANE_THEMECHANGED;
                wp = (*wp).entry.tqe_next;
            }
            wl = winlinks_RB_NEXT(wl);
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_update_history(mut s: *mut session) {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut gd: *mut grid = ::core::ptr::null_mut::<grid>();
    let mut limit: u_int = 0;
    let mut osize: u_int = 0;
    limit = options_get_number(
        (*s).options,
        b"history-limit\0".as_ptr() as *const ::core::ffi::c_char,
    ) as u_int;
    wl = winlinks_RB_MINMAX(&raw mut (*s).windows, RB_NEGINF);
    while !wl.is_null() {
        wp = (*(*wl).window).panes.tqh_first;
        while !wp.is_null() {
            gd = (*wp).base.grid;
            osize = (*gd).hsize;
            (*gd).hlimit = limit;
            grid_collect_history(gd, 1 as ::core::ffi::c_int);
            if (*gd).hsize != osize {
                log_debug(
                    b"%s: %%%u %u -> %u\0".as_ptr() as *const ::core::ffi::c_char,
                    b"session_update_history\0".as_ptr() as *const ::core::ffi::c_char,
                    (*wp).id.get(),
                    osize,
                    (*gd).hsize,
                );
            }
            wp = (*wp).entry.tqe_next;
        }
        wl = winlinks_RB_NEXT(wl);
    }
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
