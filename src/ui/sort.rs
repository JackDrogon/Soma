use crate::app::paste::{paste_buffer, paste_walk};
use crate::app::server::clients as server_clients;
pub use crate::app::server_client::client;
use crate::config::key_bindings::{
    key_binding, key_bindings_first, key_bindings_first_table, key_bindings_next,
    key_bindings_next_table, key_table,
};
pub use crate::mux::session::session;
use crate::mux::session::{sessions, sessions_RB_MINMAX, sessions_RB_NEXT};
pub use crate::mux::window::{window, window_pane, winlink, winlinks};

unsafe extern "C" {
    unsafe fn xreallocarray(
        _: *mut ::core::ffi::c_void,
        _: size_t,
        _: size_t,
    ) -> *mut ::core::ffi::c_void;
    unsafe fn winlinks_RB_NEXT(_: *mut winlink) -> *mut winlink;
    unsafe fn winlinks_RB_MINMAX(_: *mut winlinks, _: ::core::ffi::c_int) -> *mut winlink;
    unsafe fn window_pane_index(_: *mut window_pane, _: *mut u_int) -> ::core::ffi::c_int;
    unsafe fn window_pane_zindex(_: *mut window_pane, _: *mut u_int) -> ::core::ffi::c_int;
}
use crate::platform::libc_bindings::{qsort, strcasecmp, strcmp};
pub use crate::platform::libc_bindings::{size_t, u_int, uint64_t};
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct sort_order(pub ::core::ffi::c_uint);
impl sort_order {
    pub const SORT_ACTIVITY: Self = Self(0);
    pub const SORT_CREATION: Self = Self(1);
    pub const SORT_INDEX: Self = Self(2);
    pub const SORT_MODIFIER: Self = Self(3);
    pub const SORT_NAME: Self = Self(4);
    pub const SORT_ORDER: Self = Self(5);
    pub const SORT_SIZE: Self = Self(6);
    pub const SORT_Z: Self = Self(7);
    pub const SORT_END: Self = Self(8);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct sort_criteria {
    pub order: sort_order,
    pub reversed: ::core::ffi::c_int,
    pub order_seq: *mut sort_order,
}
pub const RB_NEGINF: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const KEYC_MASK_MODIFIERS: ::core::ffi::c_ulonglong =
    0xff0000000000 as ::core::ffi::c_ulonglong;
pub const CLIENT_EXIT: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CLIENT_SUSPENDED: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const CLIENT_ATTACHED: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const CLIENT_DEAD: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const CLIENT_UNATTACHEDFLAGS: ::core::ffi::c_int = CLIENT_DEAD | CLIENT_SUSPENDED | CLIENT_EXIT;
static mut sort_criteria: *mut sort_criteria = ::core::ptr::null_mut::<sort_criteria>();
unsafe extern "C" fn sort_qsort(
    mut l: *mut ::core::ffi::c_void,
    mut len: u_int,
    mut size: u_int,
    mut cmp: Option<
        unsafe extern "C" fn(
            *const ::core::ffi::c_void,
            *const ::core::ffi::c_void,
        ) -> ::core::ffi::c_int,
    >,
    mut sort_crit: *mut sort_criteria,
) {
    let mut i: u_int = 0;
    let mut tmp: *mut ::core::ffi::c_void = ::core::ptr::null_mut::<::core::ffi::c_void>();
    let mut ll: *mut *mut ::core::ffi::c_void = ::core::ptr::null_mut::<*mut ::core::ffi::c_void>();
    if len < 2 as u_int || (*sort_crit).order.0 == sort_order::SORT_END.0 {
        return;
    }
    if (*sort_crit).order.0 == sort_order::SORT_ORDER.0 {
        if (*sort_crit).reversed != 0 {
            ll = l as *mut *mut ::core::ffi::c_void;
            i = 0 as u_int;
            while i < len.wrapping_div(2 as u_int) {
                tmp = *ll.offset(i as isize);
                *ll.offset(i as isize) =
                    *ll.offset(len.wrapping_sub(1 as u_int).wrapping_sub(i) as isize);
                *ll.offset(len.wrapping_sub(1 as u_int).wrapping_sub(i) as isize) = tmp;
                i = i.wrapping_add(1);
            }
        }
    } else {
        sort_criteria = sort_crit;
        qsort(l, len as size_t, size as size_t, cmp);
    };
}
unsafe extern "C" fn sort_buffer_cmp(
    mut a0: *const ::core::ffi::c_void,
    mut b0: *const ::core::ffi::c_void,
) -> ::core::ffi::c_int {
    let mut sort_crit: *mut sort_criteria = sort_criteria;
    let mut a: *const *const paste_buffer = a0 as *const *const paste_buffer;
    let mut b: *const *const paste_buffer = b0 as *const *const paste_buffer;
    let mut pa: *const paste_buffer = *a;
    let mut pb: *const paste_buffer = *b;
    let mut result: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    match (*sort_crit).order {
        sort_order::SORT_NAME => {
            result = strcmp((*pa).name, (*pb).name);
        }
        sort_order::SORT_CREATION => {
            if (*pa).order > (*pb).order {
                result = -1 as ::core::ffi::c_int;
            } else if (*pa).order < (*pb).order {
                result = 1 as ::core::ffi::c_int;
            } else {
                result = 0 as ::core::ffi::c_int;
            }
        }
        sort_order::SORT_SIZE => {
            result = (*pa).size.wrapping_sub((*pb).size) as ::core::ffi::c_int;
        }
        sort_order::SORT_ACTIVITY
        | sort_order::SORT_INDEX
        | sort_order::SORT_MODIFIER
        | sort_order::SORT_ORDER
        | sort_order::SORT_Z
        | sort_order::SORT_END
        | _ => {}
    }
    if result == 0 as ::core::ffi::c_int {
        result = strcmp((*pa).name, (*pb).name);
    }
    if (*sort_crit).reversed != 0 {
        result = -result;
    }
    return result;
}
unsafe extern "C" fn sort_client_cmp(
    mut a0: *const ::core::ffi::c_void,
    mut b0: *const ::core::ffi::c_void,
) -> ::core::ffi::c_int {
    let mut sort_crit: *mut sort_criteria = sort_criteria;
    let mut a: *const *const client = a0 as *const *const client;
    let mut b: *const *const client = b0 as *const *const client;
    let mut ca: *const client = *a;
    let mut cb: *const client = *b;
    let mut result: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    match (*sort_crit).order {
        sort_order::SORT_NAME => {
            result = strcmp((*ca).name, (*cb).name);
        }
        sort_order::SORT_SIZE => {
            result = (*ca).tty.sx.wrapping_sub((*cb).tty.sx) as ::core::ffi::c_int;
            if result == 0 as ::core::ffi::c_int {
                result = (*ca).tty.sy.wrapping_sub((*cb).tty.sy) as ::core::ffi::c_int;
            }
        }
        sort_order::SORT_CREATION => {
            if if (*ca).creation_time.tv_sec == (*cb).creation_time.tv_sec {
                ((*ca).creation_time.tv_usec > (*cb).creation_time.tv_usec) as ::core::ffi::c_int
            } else {
                ((*ca).creation_time.tv_sec > (*cb).creation_time.tv_sec) as ::core::ffi::c_int
            } != 0
            {
                result = 1 as ::core::ffi::c_int;
            } else if if (*ca).creation_time.tv_sec == (*cb).creation_time.tv_sec {
                ((*ca).creation_time.tv_usec < (*cb).creation_time.tv_usec) as ::core::ffi::c_int
            } else {
                ((*ca).creation_time.tv_sec < (*cb).creation_time.tv_sec) as ::core::ffi::c_int
            } != 0
            {
                result = -1 as ::core::ffi::c_int;
            }
        }
        sort_order::SORT_ACTIVITY => {
            if if (*ca).activity_time.tv_sec == (*cb).activity_time.tv_sec {
                ((*ca).activity_time.tv_usec > (*cb).activity_time.tv_usec) as ::core::ffi::c_int
            } else {
                ((*ca).activity_time.tv_sec > (*cb).activity_time.tv_sec) as ::core::ffi::c_int
            } != 0
            {
                result = -1 as ::core::ffi::c_int;
            } else if if (*ca).activity_time.tv_sec == (*cb).activity_time.tv_sec {
                ((*ca).activity_time.tv_usec < (*cb).activity_time.tv_usec) as ::core::ffi::c_int
            } else {
                ((*ca).activity_time.tv_sec < (*cb).activity_time.tv_sec) as ::core::ffi::c_int
            } != 0
            {
                result = 1 as ::core::ffi::c_int;
            }
        }
        sort_order::SORT_INDEX
        | sort_order::SORT_MODIFIER
        | sort_order::SORT_ORDER
        | sort_order::SORT_Z
        | sort_order::SORT_END
        | _ => {}
    }
    if result == 0 as ::core::ffi::c_int {
        result = strcmp((*ca).name, (*cb).name);
    }
    if (*sort_crit).reversed != 0 {
        result = -result;
    }
    return result;
}
unsafe extern "C" fn sort_session_cmp(
    mut a0: *const ::core::ffi::c_void,
    mut b0: *const ::core::ffi::c_void,
) -> ::core::ffi::c_int {
    let mut sort_crit: *mut sort_criteria = sort_criteria;
    let mut a: *const *const session = a0 as *const *const session;
    let mut b: *const *const session = b0 as *const *const session;
    let mut sa: *const session = *a;
    let mut sb: *const session = *b;
    let mut result: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    match (*sort_crit).order {
        sort_order::SORT_INDEX => {
            result = (*sa).id.get().wrapping_sub((*sb).id.get()) as ::core::ffi::c_int;
        }
        sort_order::SORT_CREATION => {
            if if (*sa).creation_time.tv_sec == (*sb).creation_time.tv_sec {
                ((*sa).creation_time.tv_usec > (*sb).creation_time.tv_usec) as ::core::ffi::c_int
            } else {
                ((*sa).creation_time.tv_sec > (*sb).creation_time.tv_sec) as ::core::ffi::c_int
            } != 0
            {
                result = 1 as ::core::ffi::c_int;
            } else if if (*sa).creation_time.tv_sec == (*sb).creation_time.tv_sec {
                ((*sa).creation_time.tv_usec < (*sb).creation_time.tv_usec) as ::core::ffi::c_int
            } else {
                ((*sa).creation_time.tv_sec < (*sb).creation_time.tv_sec) as ::core::ffi::c_int
            } != 0
            {
                result = -1 as ::core::ffi::c_int;
            }
        }
        sort_order::SORT_ACTIVITY => {
            if if (*sa).activity_time.tv_sec == (*sb).activity_time.tv_sec {
                ((*sa).activity_time.tv_usec > (*sb).activity_time.tv_usec) as ::core::ffi::c_int
            } else {
                ((*sa).activity_time.tv_sec > (*sb).activity_time.tv_sec) as ::core::ffi::c_int
            } != 0
            {
                result = -1 as ::core::ffi::c_int;
            } else if if (*sa).activity_time.tv_sec == (*sb).activity_time.tv_sec {
                ((*sa).activity_time.tv_usec < (*sb).activity_time.tv_usec) as ::core::ffi::c_int
            } else {
                ((*sa).activity_time.tv_sec < (*sb).activity_time.tv_sec) as ::core::ffi::c_int
            } != 0
            {
                result = 1 as ::core::ffi::c_int;
            }
        }
        sort_order::SORT_NAME => {
            result = strcmp((*sa).name, (*sb).name);
        }
        sort_order::SORT_MODIFIER
        | sort_order::SORT_ORDER
        | sort_order::SORT_SIZE
        | sort_order::SORT_Z
        | sort_order::SORT_END
        | _ => {}
    }
    if result == 0 as ::core::ffi::c_int {
        result = strcmp((*sa).name, (*sb).name);
    }
    if (*sort_crit).reversed != 0 {
        result = -result;
    }
    return result;
}
unsafe extern "C" fn sort_pane_cmp(
    mut a0: *const ::core::ffi::c_void,
    mut b0: *const ::core::ffi::c_void,
) -> ::core::ffi::c_int {
    let mut sort_crit: *mut sort_criteria = sort_criteria;
    let mut a: *mut window_pane = *(a0 as *mut *mut window_pane);
    let mut b: *mut window_pane = *(b0 as *mut *mut window_pane);
    let mut result: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut ai: u_int = 0;
    let mut bi: u_int = 0;
    match (*sort_crit).order {
        sort_order::SORT_ACTIVITY => {
            result = (*a).active_point.wrapping_sub((*b).active_point) as ::core::ffi::c_int;
        }
        sort_order::SORT_CREATION => {
            result = (*a).id.get().wrapping_sub((*b).id.get()) as ::core::ffi::c_int;
        }
        sort_order::SORT_SIZE => {
            result = (*a)
                .sx
                .wrapping_mul((*a).sy)
                .wrapping_sub((*b).sx.wrapping_mul((*b).sy))
                as ::core::ffi::c_int;
        }
        sort_order::SORT_INDEX => {
            window_pane_index(a, &raw mut ai);
            window_pane_index(b, &raw mut bi);
            result = ai.wrapping_sub(bi) as ::core::ffi::c_int;
        }
        sort_order::SORT_NAME => {
            result = strcmp((*(*a).screen).title, (*(*b).screen).title);
        }
        sort_order::SORT_Z => {
            window_pane_zindex(a, &raw mut ai);
            window_pane_zindex(b, &raw mut bi);
            result = ai.wrapping_sub(bi) as ::core::ffi::c_int;
        }
        sort_order::SORT_MODIFIER | sort_order::SORT_ORDER | sort_order::SORT_END | _ => {}
    }
    if result == 0 as ::core::ffi::c_int {
        result = strcmp((*(*a).screen).title, (*(*b).screen).title);
    }
    if (*sort_crit).reversed != 0 {
        result = -result;
    }
    return result;
}
unsafe extern "C" fn sort_winlink_cmp(
    mut a0: *const ::core::ffi::c_void,
    mut b0: *const ::core::ffi::c_void,
) -> ::core::ffi::c_int {
    let mut sort_crit: *mut sort_criteria = sort_criteria;
    let mut a: *const *const winlink = a0 as *const *const winlink;
    let mut b: *const *const winlink = b0 as *const *const winlink;
    let mut wla: *const winlink = *a;
    let mut wlb: *const winlink = *b;
    let mut wa: *mut window = (*wla).window;
    let mut wb: *mut window = (*wlb).window;
    let mut result: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    match (*sort_crit).order {
        sort_order::SORT_INDEX => {
            result = (*wla).idx - (*wlb).idx;
        }
        sort_order::SORT_CREATION => {
            if if (*wa).creation_time.tv_sec == (*wb).creation_time.tv_sec {
                ((*wa).creation_time.tv_usec > (*wb).creation_time.tv_usec) as ::core::ffi::c_int
            } else {
                ((*wa).creation_time.tv_sec > (*wb).creation_time.tv_sec) as ::core::ffi::c_int
            } != 0
            {
                result = 1 as ::core::ffi::c_int;
            } else if if (*wa).creation_time.tv_sec == (*wb).creation_time.tv_sec {
                ((*wa).creation_time.tv_usec < (*wb).creation_time.tv_usec) as ::core::ffi::c_int
            } else {
                ((*wa).creation_time.tv_sec < (*wb).creation_time.tv_sec) as ::core::ffi::c_int
            } != 0
            {
                result = -1 as ::core::ffi::c_int;
            }
        }
        sort_order::SORT_ACTIVITY => {
            if if (*wa).activity_time.tv_sec == (*wb).activity_time.tv_sec {
                ((*wa).activity_time.tv_usec > (*wb).activity_time.tv_usec) as ::core::ffi::c_int
            } else {
                ((*wa).activity_time.tv_sec > (*wb).activity_time.tv_sec) as ::core::ffi::c_int
            } != 0
            {
                result = -1 as ::core::ffi::c_int;
            } else if if (*wa).activity_time.tv_sec == (*wb).activity_time.tv_sec {
                ((*wa).activity_time.tv_usec < (*wb).activity_time.tv_usec) as ::core::ffi::c_int
            } else {
                ((*wa).activity_time.tv_sec < (*wb).activity_time.tv_sec) as ::core::ffi::c_int
            } != 0
            {
                result = 1 as ::core::ffi::c_int;
            }
        }
        sort_order::SORT_NAME => {
            result = strcmp((*wa).name, (*wb).name);
        }
        sort_order::SORT_SIZE => {
            result = (*wa)
                .sx
                .wrapping_mul((*wa).sy)
                .wrapping_sub((*wb).sx.wrapping_mul((*wb).sy))
                as ::core::ffi::c_int;
        }
        sort_order::SORT_MODIFIER
        | sort_order::SORT_ORDER
        | sort_order::SORT_Z
        | sort_order::SORT_END
        | _ => {}
    }
    if result == 0 as ::core::ffi::c_int {
        result = strcmp((*wa).name, (*wb).name);
    }
    if (*sort_crit).reversed != 0 {
        result = -result;
    }
    return result;
}
unsafe extern "C" fn sort_key_binding_cmp(
    mut a0: *const ::core::ffi::c_void,
    mut b0: *const ::core::ffi::c_void,
) -> ::core::ffi::c_int {
    let mut sort_crit: *mut sort_criteria = sort_criteria;
    let mut a: *const key_binding = *(a0 as *mut *mut key_binding);
    let mut b: *const key_binding = *(b0 as *mut *mut key_binding);
    let mut result: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    match (*sort_crit).order {
        sort_order::SORT_INDEX => {
            result = (*a).key.wrapping_sub((*b).key) as ::core::ffi::c_int;
        }
        sort_order::SORT_MODIFIER => {
            result = ((*a).key & KEYC_MASK_MODIFIERS).wrapping_sub((*b).key & KEYC_MASK_MODIFIERS)
                as ::core::ffi::c_int;
        }
        sort_order::SORT_NAME => {
            result = (strcasecmp((*a).tablename, (*b).tablename) == 0 as ::core::ffi::c_int)
                as ::core::ffi::c_int;
        }
        sort_order::SORT_ACTIVITY
        | sort_order::SORT_CREATION
        | sort_order::SORT_ORDER
        | sort_order::SORT_SIZE
        | sort_order::SORT_Z
        | sort_order::SORT_END
        | _ => {}
    }
    if result == 0 as ::core::ffi::c_int {
        result = (strcasecmp((*a).tablename, (*b).tablename) == 0 as ::core::ffi::c_int)
            as ::core::ffi::c_int;
    }
    if (*sort_crit).reversed != 0 {
        result = -result;
    }
    return result;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_next_order(mut sort_crit: *mut sort_criteria) {
    let mut i: u_int = 0;
    if (*sort_crit).order_seq.is_null() {
        return;
    }
    i = 0 as u_int;
    while (*(*sort_crit).order_seq.offset(i as isize)).0 != sort_order::SORT_END.0 {
        if (*sort_crit).order.0 == (*(*sort_crit).order_seq.offset(i as isize)).0 {
            break;
        }
        i = i.wrapping_add(1);
    }
    if (*(*sort_crit).order_seq.offset(i as isize)).0 == sort_order::SORT_END.0 {
        i = 0 as u_int;
    } else {
        i = i.wrapping_add(1);
        if (*(*sort_crit).order_seq.offset(i as isize)).0 == sort_order::SORT_END.0 {
            i = 0 as u_int;
        }
    }
    (*sort_crit).order = *(*sort_crit).order_seq.offset(i as isize);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_order_from_string(
    mut order: *const ::core::ffi::c_char,
) -> sort_order {
    if !order.is_null() {
        if strcasecmp(order, b"activity\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
        {
            return sort_order::SORT_ACTIVITY;
        }
        if strcasecmp(order, b"creation\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
        {
            return sort_order::SORT_CREATION;
        }
        if strcasecmp(order, b"index\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
            || strcasecmp(order, b"key\0".as_ptr() as *const ::core::ffi::c_char)
                == 0 as ::core::ffi::c_int
        {
            return sort_order::SORT_INDEX;
        }
        if strcasecmp(order, b"modifier\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
        {
            return sort_order::SORT_MODIFIER;
        }
        if strcasecmp(order, b"name\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
            || strcasecmp(order, b"title\0".as_ptr() as *const ::core::ffi::c_char)
                == 0 as ::core::ffi::c_int
        {
            return sort_order::SORT_NAME;
        }
        if strcasecmp(order, b"order\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
        {
            return sort_order::SORT_ORDER;
        }
        if strcasecmp(order, b"size\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
        {
            return sort_order::SORT_SIZE;
        }
        if strcasecmp(order, b"z\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
        {
            return sort_order::SORT_Z;
        }
    }
    return sort_order::SORT_END;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_order_to_string(mut order: sort_order) -> *const ::core::ffi::c_char {
    if order.0 == sort_order::SORT_ACTIVITY.0 {
        return b"activity\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if order.0 == sort_order::SORT_CREATION.0 {
        return b"creation\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if order.0 == sort_order::SORT_INDEX.0 {
        return b"index\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if order.0 == sort_order::SORT_MODIFIER.0 {
        return b"modifier\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if order.0 == sort_order::SORT_NAME.0 {
        return b"name\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if order.0 == sort_order::SORT_ORDER.0 {
        return b"order\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if order.0 == sort_order::SORT_SIZE.0 {
        return b"size\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if order.0 == sort_order::SORT_Z.0 {
        return b"z\0".as_ptr() as *const ::core::ffi::c_char;
    }
    return ::core::ptr::null::<::core::ffi::c_char>();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_would_window_tree_swap(
    mut sort_crit: *mut sort_criteria,
    mut wla: *mut winlink,
    mut wlb: *mut winlink,
) -> ::core::ffi::c_int {
    if (*sort_crit).order.0 == sort_order::SORT_INDEX.0 {
        return 0 as ::core::ffi::c_int;
    }
    sort_criteria = sort_crit;
    return (sort_winlink_cmp(
        &raw mut wla as *const ::core::ffi::c_void,
        &raw mut wlb as *const ::core::ffi::c_void,
    ) != 0 as ::core::ffi::c_int) as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_get_buffers(
    mut n: *mut u_int,
    mut sort_crit: *mut sort_criteria,
) -> *mut *mut paste_buffer {
    let mut pb: *mut paste_buffer = ::core::ptr::null_mut::<paste_buffer>();
    let mut i: u_int = 0;
    static mut l: *mut *mut paste_buffer = ::core::ptr::null_mut::<*mut paste_buffer>();
    static mut lsz: u_int = 0 as u_int;
    i = 0 as u_int;
    loop {
        pb = paste_walk(pb);
        if pb.is_null() {
            break;
        }
        if lsz <= i {
            lsz = lsz.wrapping_add(100 as u_int);
            l = xreallocarray(
                l as *mut ::core::ffi::c_void,
                lsz as size_t,
                ::core::mem::size_of::<*mut paste_buffer>(),
            ) as *mut *mut paste_buffer;
        }
        let c2rust_fresh0 = i;
        i = i.wrapping_add(1);
        *l.offset(c2rust_fresh0 as isize) = pb;
    }
    sort_qsort(
        l as *mut ::core::ffi::c_void,
        i,
        ::core::mem::size_of::<*mut paste_buffer>() as u_int,
        Some(
            sort_buffer_cmp
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
        sort_crit,
    );
    *n = i;
    return l;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_get_clients(
    mut n: *mut u_int,
    mut sort_crit: *mut sort_criteria,
) -> *mut *mut client {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut i: u_int = 0;
    static mut l: *mut *mut client = ::core::ptr::null_mut::<*mut client>();
    static mut lsz: u_int = 0 as u_int;
    i = 0 as u_int;
    c = server_clients.tqh_first;
    while !c.is_null() {
        if (*c).flags & CLIENT_UNATTACHEDFLAGS as uint64_t == 0 {
            if !(*c).flags & CLIENT_ATTACHED as uint64_t == 0 {
                if lsz <= i {
                    lsz = lsz.wrapping_add(100 as u_int);
                    l = xreallocarray(
                        l as *mut ::core::ffi::c_void,
                        lsz as size_t,
                        ::core::mem::size_of::<*mut client>(),
                    ) as *mut *mut client;
                }
                let c2rust_fresh1 = i;
                i = i.wrapping_add(1);
                *l.offset(c2rust_fresh1 as isize) = c;
            }
        }
        c = (*c).entry.tqe_next;
    }
    sort_qsort(
        l as *mut ::core::ffi::c_void,
        i,
        ::core::mem::size_of::<*mut client>() as u_int,
        Some(
            sort_client_cmp
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
        sort_crit,
    );
    *n = i;
    return l;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_get_sessions(
    mut n: *mut u_int,
    mut sort_crit: *mut sort_criteria,
) -> *mut *mut session {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut i: u_int = 0;
    static mut l: *mut *mut session = ::core::ptr::null_mut::<*mut session>();
    static mut lsz: u_int = 0 as u_int;
    i = 0 as u_int;
    s = sessions_RB_MINMAX(&raw mut sessions, RB_NEGINF);
    while !s.is_null() {
        if lsz <= i {
            lsz = lsz.wrapping_add(100 as u_int);
            l = xreallocarray(
                l as *mut ::core::ffi::c_void,
                lsz as size_t,
                ::core::mem::size_of::<*mut session>(),
            ) as *mut *mut session;
        }
        let c2rust_fresh2 = i;
        i = i.wrapping_add(1);
        *l.offset(c2rust_fresh2 as isize) = s;
        s = sessions_RB_NEXT(s);
    }
    sort_qsort(
        l as *mut ::core::ffi::c_void,
        i,
        ::core::mem::size_of::<*mut session>() as u_int,
        Some(
            sort_session_cmp
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
        sort_crit,
    );
    *n = i;
    return l;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_get_panes(
    mut n: *mut u_int,
    mut sort_crit: *mut sort_criteria,
) -> *mut *mut window_pane {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut i: u_int = 0;
    static mut l: *mut *mut window_pane = ::core::ptr::null_mut::<*mut window_pane>();
    static mut lsz: u_int = 0 as u_int;
    i = 0 as u_int;
    s = sessions_RB_MINMAX(&raw mut sessions, RB_NEGINF);
    while !s.is_null() {
        wl = winlinks_RB_MINMAX(&raw mut (*s).windows, RB_NEGINF);
        while !wl.is_null() {
            w = (*wl).window;
            wp = (*w).panes.tqh_first;
            while !wp.is_null() {
                if lsz <= i {
                    lsz = lsz.wrapping_add(100 as u_int);
                    l = xreallocarray(
                        l as *mut ::core::ffi::c_void,
                        lsz as size_t,
                        ::core::mem::size_of::<*mut window_pane>(),
                    ) as *mut *mut window_pane;
                }
                let c2rust_fresh3 = i;
                i = i.wrapping_add(1);
                *l.offset(c2rust_fresh3 as isize) = wp;
                wp = (*wp).entry.tqe_next;
            }
            wl = winlinks_RB_NEXT(wl);
        }
        s = sessions_RB_NEXT(s);
    }
    sort_qsort(
        l as *mut ::core::ffi::c_void,
        i,
        ::core::mem::size_of::<*mut window_pane>() as u_int,
        Some(
            sort_pane_cmp
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
        sort_crit,
    );
    *n = i;
    return l;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_get_panes_session(
    mut s: *mut session,
    mut n: *mut u_int,
    mut sort_crit: *mut sort_criteria,
) -> *mut *mut window_pane {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut i: u_int = 0;
    static mut l: *mut *mut window_pane = ::core::ptr::null_mut::<*mut window_pane>();
    static mut lsz: u_int = 0 as u_int;
    i = 0 as u_int;
    wl = winlinks_RB_MINMAX(&raw mut (*s).windows, RB_NEGINF);
    while !wl.is_null() {
        w = (*wl).window;
        wp = (*w).panes.tqh_first;
        while !wp.is_null() {
            if lsz <= i {
                lsz = lsz.wrapping_add(100 as u_int);
                l = xreallocarray(
                    l as *mut ::core::ffi::c_void,
                    lsz as size_t,
                    ::core::mem::size_of::<*mut window_pane>(),
                ) as *mut *mut window_pane;
            }
            let c2rust_fresh4 = i;
            i = i.wrapping_add(1);
            *l.offset(c2rust_fresh4 as isize) = wp;
            wp = (*wp).entry.tqe_next;
        }
        wl = winlinks_RB_NEXT(wl);
    }
    sort_qsort(
        l as *mut ::core::ffi::c_void,
        i,
        ::core::mem::size_of::<*mut window_pane>() as u_int,
        Some(
            sort_pane_cmp
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
        sort_crit,
    );
    *n = i;
    return l;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_get_panes_window(
    mut w: *mut window,
    mut n: *mut u_int,
    mut sort_crit: *mut sort_criteria,
) -> *mut *mut window_pane {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut i: u_int = 0;
    static mut l: *mut *mut window_pane = ::core::ptr::null_mut::<*mut window_pane>();
    static mut lsz: u_int = 0 as u_int;
    i = 0 as u_int;
    wp = (*w).panes.tqh_first;
    while !wp.is_null() {
        if lsz <= i {
            lsz = lsz.wrapping_add(100 as u_int);
            l = xreallocarray(
                l as *mut ::core::ffi::c_void,
                lsz as size_t,
                ::core::mem::size_of::<*mut window_pane>(),
            ) as *mut *mut window_pane;
        }
        let c2rust_fresh5 = i;
        i = i.wrapping_add(1);
        *l.offset(c2rust_fresh5 as isize) = wp;
        wp = (*wp).entry.tqe_next;
    }
    sort_qsort(
        l as *mut ::core::ffi::c_void,
        i,
        ::core::mem::size_of::<*mut window_pane>() as u_int,
        Some(
            sort_pane_cmp
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
        sort_crit,
    );
    *n = i;
    return l;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_get_winlinks(
    mut n: *mut u_int,
    mut sort_crit: *mut sort_criteria,
) -> *mut *mut winlink {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut i: u_int = 0;
    static mut l: *mut *mut winlink = ::core::ptr::null_mut::<*mut winlink>();
    static mut lsz: u_int = 0 as u_int;
    i = 0 as u_int;
    s = sessions_RB_MINMAX(&raw mut sessions, RB_NEGINF);
    while !s.is_null() {
        wl = winlinks_RB_MINMAX(&raw mut (*s).windows, RB_NEGINF);
        while !wl.is_null() {
            if lsz <= i {
                lsz = lsz.wrapping_add(100 as u_int);
                l = xreallocarray(
                    l as *mut ::core::ffi::c_void,
                    lsz as size_t,
                    ::core::mem::size_of::<*mut winlink>(),
                ) as *mut *mut winlink;
            }
            let c2rust_fresh6 = i;
            i = i.wrapping_add(1);
            *l.offset(c2rust_fresh6 as isize) = wl;
            wl = winlinks_RB_NEXT(wl);
        }
        s = sessions_RB_NEXT(s);
    }
    sort_qsort(
        l as *mut ::core::ffi::c_void,
        i,
        ::core::mem::size_of::<*mut winlink>() as u_int,
        Some(
            sort_winlink_cmp
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
        sort_crit,
    );
    *n = i;
    return l;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_get_winlinks_session(
    mut s: *mut session,
    mut n: *mut u_int,
    mut sort_crit: *mut sort_criteria,
) -> *mut *mut winlink {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut i: u_int = 0;
    static mut l: *mut *mut winlink = ::core::ptr::null_mut::<*mut winlink>();
    static mut lsz: u_int = 0 as u_int;
    i = 0 as u_int;
    wl = winlinks_RB_MINMAX(&raw mut (*s).windows, RB_NEGINF);
    while !wl.is_null() {
        if lsz <= i {
            lsz = lsz.wrapping_add(100 as u_int);
            l = xreallocarray(
                l as *mut ::core::ffi::c_void,
                lsz as size_t,
                ::core::mem::size_of::<*mut winlink>(),
            ) as *mut *mut winlink;
        }
        let c2rust_fresh7 = i;
        i = i.wrapping_add(1);
        *l.offset(c2rust_fresh7 as isize) = wl;
        wl = winlinks_RB_NEXT(wl);
    }
    sort_qsort(
        l as *mut ::core::ffi::c_void,
        i,
        ::core::mem::size_of::<*mut winlink>() as u_int,
        Some(
            sort_winlink_cmp
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
        sort_crit,
    );
    *n = i;
    return l;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_get_key_bindings(
    mut n: *mut u_int,
    mut sort_crit: *mut sort_criteria,
) -> *mut *mut key_binding {
    let mut table: *mut key_table = ::core::ptr::null_mut::<key_table>();
    let mut bd: *mut key_binding = ::core::ptr::null_mut::<key_binding>();
    let mut i: u_int = 0 as u_int;
    static mut l: *mut *mut key_binding = ::core::ptr::null_mut::<*mut key_binding>();
    static mut lsz: u_int = 0 as u_int;
    table = key_bindings_first_table();
    while !table.is_null() {
        bd = key_bindings_first(table);
        while !bd.is_null() {
            if lsz <= i {
                lsz = lsz.wrapping_add(100 as u_int);
                l = xreallocarray(
                    l as *mut ::core::ffi::c_void,
                    lsz as size_t,
                    ::core::mem::size_of::<*mut key_binding>(),
                ) as *mut *mut key_binding;
            }
            let c2rust_fresh8 = i;
            i = i.wrapping_add(1);
            *l.offset(c2rust_fresh8 as isize) = bd;
            bd = key_bindings_next(table, bd);
        }
        table = key_bindings_next_table(table);
    }
    sort_qsort(
        l as *mut ::core::ffi::c_void,
        i,
        ::core::mem::size_of::<*mut key_binding>() as u_int,
        Some(
            sort_key_binding_cmp
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
        sort_crit,
    );
    *n = i;
    return l;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_get_key_bindings_table(
    mut table: *mut key_table,
    mut n: *mut u_int,
    mut sort_crit: *mut sort_criteria,
) -> *mut *mut key_binding {
    let mut bd: *mut key_binding = ::core::ptr::null_mut::<key_binding>();
    let mut i: u_int = 0 as u_int;
    static mut l: *mut *mut key_binding = ::core::ptr::null_mut::<*mut key_binding>();
    static mut lsz: u_int = 0 as u_int;
    bd = key_bindings_first(table);
    while !bd.is_null() {
        if lsz <= i {
            lsz = lsz.wrapping_add(100 as u_int);
            l = xreallocarray(
                l as *mut ::core::ffi::c_void,
                lsz as size_t,
                ::core::mem::size_of::<*mut key_binding>(),
            ) as *mut *mut key_binding;
        }
        let c2rust_fresh9 = i;
        i = i.wrapping_add(1);
        *l.offset(c2rust_fresh9 as isize) = bd;
        bd = key_bindings_next(table, bd);
    }
    sort_qsort(
        l as *mut ::core::ffi::c_void,
        i,
        ::core::mem::size_of::<*mut key_binding>() as u_int,
        Some(
            sort_key_binding_cmp
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
        sort_crit,
    );
    *n = i;
    return l;
}
