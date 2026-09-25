use crate::app::core::CoreHandle;
use crate::app::server::clients as server_clients;
use crate::app::server::server_add_message;
use crate::app::server_client::server_client_clear_overlay;
pub use crate::app::server_client::{client, mouse_event};
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_queue::cmdq_append;
use crate::command::cmd_queue::cmdq_get_callback1;
use crate::config::options::options_string_to_style;
use crate::format::draw::format_draw;
use crate::format::{
    format_add, format_create, format_create_defaults, format_defaults, format_expand_time,
    format_free,
};
pub use crate::mux::session::{options, session};
pub use crate::mux::window::{window_pane, winlink};
use crate::platform::bytes::{ByteWriter, build_c_string_or_fatal};
use crate::platform::opaque::OpaqueCString;
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner, DueDeadline};
pub use crate::terminal::grid::{grid, grid_cell, utf8_data};
use crate::terminal::grid::{grid_cells_equal, grid_compare};
pub use crate::terminal::screen::{
    hyperlinks, progress_bar, progress_bar_state, screen, screen_cursor_style, screen_sel,
    screen_titles, screen_write_cline,
};
use crate::terminal::screen::{screen_free, screen_init, screen_resize};
pub use crate::terminal::screen_write::screen_write_ctx;
use crate::terminal::screen_write::{
    screen_write_cursormove, screen_write_fast_copy, screen_write_putc, screen_write_start,
    screen_write_stop,
};
pub use crate::terminal::style::{
    format_tree, style, style_align, style_line_entry, style_range, style_ranges,
};
use crate::terminal::style::{
    style_apply, style_ranges_free, style_ranges_get_range, style_ranges_init,
};
pub use crate::terminal::tty::tty;
pub use crate::ui::prompt::{
    prompt, prompt_create_data, prompt_draw_data, prompt_free_cb, prompt_input_cb,
    prompt_key_result, prompt_result, prompt_type,
};
use crate::ui::prompt::{
    prompt_closed, prompt_create, prompt_draw, prompt_free, prompt_incremental_start, prompt_key,
    prompt_mouse, prompt_set_options, prompt_update,
};
use std::time::Duration;
use tokio::time::Instant;

pub use crate::command::cmd::cmd_retval;
pub use crate::command::cmd_queue::cmdq_item;

pub use crate::config::options::options_entry;

use crate::config::options::{
    options_array_get_index, options_array_item_string, options_get, options_get_number,
    options_get_string,
};

pub use crate::terminal::screen_write::screen_write_citem;

unsafe extern "C" {
    unsafe fn xmalloc(_: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    static mut global_s_options: *mut options;
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
}
use crate::config::key_string::key_code_special;
pub use crate::config::key_string::{key_code, key_code_type};
pub use crate::platform::libc_bindings::bitstr_t;
use crate::platform::libc_bindings::{free, memcpy, memset, strcmp, strlen};
pub use crate::platform::libc_bindings::{size_t, u_char, u_int, uint64_t};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct status_line {
    pub screen: screen,
    pub active: *mut screen,
    pub references: ::core::ffi::c_int,
    pub prompt_cx: u_int,
    pub style: grid_cell,
    pub entries: [style_line_entry; 5],
}

pub type status_prompt_input_cb = Option<
    unsafe extern "C" fn(
        *mut client,
        *mut ::core::ffi::c_void,
        *const ::core::ffi::c_char,
        prompt_key_result,
    ) -> prompt_result,
>;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct status_prompt_data {
    pub c: *mut client,
    pub inputcb: status_prompt_input_cb,
    pub freecb: prompt_free_cb,
    pub data: *mut ::core::ffi::c_void,
}
pub const KEYC_MASK_TYPE: ::core::ffi::c_ulonglong = 0xff00000000 as ::core::ffi::c_ulonglong;
pub const KEYC_MASK_KEY: ::core::ffi::c_ulonglong = 0xffffffffff as ::core::ffi::c_ulonglong;
pub const MOUSE_MASK_BUTTONS: ::core::ffi::c_int = 195 as ::core::ffi::c_int;
pub const MOUSE_MASK_DRAG: ::core::ffi::c_int = 32 as ::core::ffi::c_int;
pub const MOUSE_BUTTON_1: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const TTY_NOCURSOR: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const TTY_FREEZE: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const PROMPT_SINGLE: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const PROMPT_INCREMENTAL: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const PROMPT_ACCEPT: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const PROMPT_NOFREEZE: ::core::ffi::c_int = 0x100 as ::core::ffi::c_int;
pub const CLIENT_REDRAWWINDOW: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const CLIENT_REDRAWSTATUS: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const CLIENT_REDRAWBORDERS: ::core::ffi::c_int = 0x400 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const CLIENT_STATUSFORCE: ::core::ffi::c_int = 0x80000 as ::core::ffi::c_int;
pub const CLIENT_STATUSOFF: ::core::ffi::c_int = 0x800000 as ::core::ffi::c_int;
pub const CLIENT_REDRAWSTATUSALWAYS: ::core::ffi::c_int = 0x1000000 as ::core::ffi::c_int;
pub const CLIENT_REDRAWOVERLAY: ::core::ffi::c_int = 0x2000000 as ::core::ffi::c_int;
pub const CLIENT_REDRAWMENU: ::core::ffi::c_int = 0x20000000 as ::core::ffi::c_int;
pub const CLIENT_ALLREDRAWFLAGS: ::core::ffi::c_int = CLIENT_REDRAWWINDOW
    | CLIENT_REDRAWSTATUS
    | CLIENT_REDRAWSTATUSALWAYS
    | CLIENT_REDRAWBORDERS
    | CLIENT_REDRAWOVERLAY
    | CLIENT_REDRAWMENU;
pub const FORMAT_STATUS: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const FORMAT_FORCE: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const FORMAT_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
unsafe fn status_client_deadline(c: *mut client) -> (CoreHandle, DeadlineOwner) {
    let core = (*c).core_handle.expect("client missing core handle");
    let key = (*c).model_key.expect("client missing model key");
    (core, DeadlineOwner::Client(key))
}

unsafe fn status_arm_deadline(c: *mut client, kind: DeadlineKind, after: Duration) {
    let (core, owner) = status_client_deadline(c);
    let order = match kind {
        DeadlineKind::ClientStatus => (*c).status_deadline_order,
        DeadlineKind::ClientMessage => (*c).message_deadline_order,
        _ => panic!("unexpected status deadline kind: {:?}", kind),
    }
    .expect("client missing status deadline order");
    core.try_arm(owner, kind, order, Instant::now() + after)
        .unwrap_or_else(|_| fatalx(b"status deadline registration failed\0".as_ptr().cast()));
}

unsafe fn status_timer_due(c: *mut client) {
    let mut s: *mut session = (*c).session;
    if s.is_null() {
        return;
    }
    if (*c).message_string.is_none() && (*c).prompt.is_null() {
        (*c).flags |= CLIENT_REDRAWSTATUS as uint64_t;
    }
    let interval = options_get_number(
        (*s).options,
        b"status-interval\0".as_ptr() as *const ::core::ffi::c_char,
    );
    if interval != 0 {
        status_arm_deadline(
            c,
            DeadlineKind::ClientStatus,
            Duration::from_secs(interval as u64),
        );
    }
    log_debug(
        b"client %p, status interval %d\0".as_ptr() as *const ::core::ffi::c_char,
        c,
        interval as ::core::ffi::c_int,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_timer_start(mut c: *mut client) {
    let mut s: *mut session = (*c).session;
    let (core, owner) = status_client_deadline(c);
    core.disarm(owner, DeadlineKind::ClientStatus);
    if !s.is_null()
        && options_get_number(
            (*s).options,
            b"status\0".as_ptr() as *const ::core::ffi::c_char,
        ) != 0
    {
        status_timer_due(c);
    }
}

pub(crate) unsafe fn status_handle_deadline(c: *mut client, due: DueDeadline) {
    let (_, owner) = status_client_deadline(c);
    assert_eq!(due.owner, owner, "status deadline owner changed");
    match due.kind {
        DeadlineKind::ClientStatus => status_timer_due(c),
        DeadlineKind::ClientMessage => status_message_clear(c),
        _ => panic!("unexpected status deadline kind: {:?}", due.kind),
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_timer_start_all() {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    c = server_clients.tqh_first;
    while !c.is_null() {
        status_timer_start(c);
        c = (*c).entry.tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_update_cache(mut s: *mut session) {
    (*s).statuslines = options_get_number(
        (*s).options,
        b"status\0".as_ptr() as *const ::core::ffi::c_char,
    ) as u_int;
    if (*s).statuslines == 0 as u_int {
        (*s).statusat = -1 as ::core::ffi::c_int;
    } else if options_get_number(
        (*s).options,
        b"status-position\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0 as ::core::ffi::c_longlong
    {
        (*s).statusat = 0 as ::core::ffi::c_int;
    } else {
        (*s).statusat = 1 as ::core::ffi::c_int;
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_at_line(mut c: *mut client) -> ::core::ffi::c_int {
    let mut s: *mut session = (*c).session;
    if (*c).flags & (CLIENT_STATUSOFF | CLIENT_CONTROL) as uint64_t != 0 {
        return -1 as ::core::ffi::c_int;
    }
    if (*s).statusat != 1 as ::core::ffi::c_int {
        return (*s).statusat;
    }
    return (*c).tty.sy.wrapping_sub(status_line_size(c)) as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_line_size(mut c: *mut client) -> u_int {
    let mut s: *mut session = (*c).session;
    if (*c).flags & (CLIENT_STATUSOFF | CLIENT_CONTROL) as uint64_t != 0 {
        return 0 as u_int;
    }
    if s.is_null() {
        return options_get_number(
            global_s_options,
            b"status\0".as_ptr() as *const ::core::ffi::c_char,
        ) as u_int;
    }
    return (*s).statuslines;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_prompt_line_at(mut c: *mut client) -> u_int {
    let mut s: *mut session = (*c).session;
    let mut line: u_int = 0;
    let mut lines: u_int = 0;
    lines = status_line_size(c);
    if lines == 0 as u_int {
        return 0 as u_int;
    }
    line = options_get_number(
        (*s).options,
        b"message-line\0".as_ptr() as *const ::core::ffi::c_char,
    ) as u_int;
    if line >= lines {
        return lines.wrapping_sub(1 as u_int);
    }
    return line;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_get_range(
    mut c: *mut client,
    mut x: u_int,
    mut y: u_int,
) -> *mut style_range {
    let mut sl: *mut status_line = &raw mut (*c).status;
    if y as usize
        >= ::core::mem::size_of::<[style_line_entry; 5]>()
            .wrapping_div(::core::mem::size_of::<style_line_entry>())
    {
        return ::core::ptr::null_mut::<style_range>();
    }
    return style_ranges_get_range(
        &raw mut (*(&raw mut (*sl).entries as *mut style_line_entry).offset(y as isize)).ranges,
        x,
    );
}
unsafe extern "C" fn status_push_screen(mut c: *mut client) {
    let mut sl: *mut status_line = &raw mut (*c).status;
    if (*sl).active == &raw mut (*sl).screen {
        (*sl).active = xmalloc(::core::mem::size_of::<screen>()) as *mut screen;
        screen_init((*sl).active, (*c).tty.sx, status_line_size(c), 0 as u_int);
    }
    (*sl).references += 1;
}
unsafe extern "C" fn status_pop_screen(mut c: *mut client) {
    let mut sl: *mut status_line = &raw mut (*c).status;
    (*sl).references -= 1;
    if (*sl).references == 0 as ::core::ffi::c_int {
        screen_free((*sl).active);
        free((*sl).active as *mut ::core::ffi::c_void);
        (*sl).active = &raw mut (*sl).screen;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_init(mut c: *mut client) {
    let mut sl: *mut status_line = &raw mut (*c).status;
    let mut i: u_int = 0;
    i = 0 as u_int;
    while (i as usize)
        < ::core::mem::size_of::<[style_line_entry; 5]>()
            .wrapping_div(::core::mem::size_of::<style_line_entry>())
    {
        style_ranges_init(
            &raw mut (*(&raw mut (*sl).entries as *mut style_line_entry).offset(i as isize)).ranges,
        );
        i = i.wrapping_add(1);
    }
    screen_init(&raw mut (*sl).screen, (*c).tty.sx, 1 as u_int, 0 as u_int);
    (*sl).active = &raw mut (*sl).screen;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_free(mut c: *mut client) {
    let mut sl: *mut status_line = &raw mut (*c).status;
    let mut i: u_int = 0;
    i = 0 as u_int;
    while (i as usize)
        < ::core::mem::size_of::<[style_line_entry; 5]>()
            .wrapping_div(::core::mem::size_of::<style_line_entry>())
    {
        style_ranges_free(
            &raw mut (*(&raw mut (*sl).entries as *mut style_line_entry).offset(i as isize)).ranges,
        );
        free((*sl).entries[i as usize].expanded as *mut ::core::ffi::c_void);
        i = i.wrapping_add(1);
    }
    if (*sl).active != &raw mut (*sl).screen {
        screen_free((*sl).active);
        free((*sl).active as *mut ::core::ffi::c_void);
    }
    screen_free(&raw mut (*sl).screen);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_redraw(mut c: *mut client) -> ::core::ffi::c_int {
    let mut sl: *mut status_line = &raw mut (*c).status;
    let mut sle: *mut style_line_entry = ::core::ptr::null_mut::<style_line_entry>();
    let mut s: *mut session = (*c).session;
    let mut ctx: screen_write_ctx = screen_write_ctx {
        wp: ::core::ptr::null_mut::<window_pane>(),
        s: ::core::ptr::null_mut::<screen>(),
        flags: 0,
        init_ctx_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        item: ::core::ptr::null_mut::<screen_write_citem>(),
        scrolled: 0,
        bg: 0,
    };
    let mut gc: grid_cell = grid_cell {
        data: utf8_data {
            data: [0; 32],
            have: 0,
            size: 0,
            width: 0,
        },
        attr: 0,
        flags: 0,
        fg: 0,
        bg: 0,
        us: 0,
        link: 0,
    };
    let mut lines: u_int = 0;
    let mut i: u_int = 0;
    let mut n: u_int = 0;
    let mut width: u_int = (*c).tty.sx;
    let mut flags: ::core::ffi::c_int = 0;
    let mut force: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut changed: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut fg: ::core::ffi::c_int = 0;
    let mut bg: ::core::ffi::c_int = 0;
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    log_debug(
        b"%s enter\0".as_ptr() as *const ::core::ffi::c_char,
        b"status_redraw\0".as_ptr() as *const ::core::ffi::c_char,
    );
    if (*sl).active != &raw mut (*sl).screen {
        fatalx(b"not the active screen\0".as_ptr() as *const ::core::ffi::c_char);
    }
    lines = status_line_size(c);
    if (*c).tty.sy == 0 as u_int || lines == 0 as u_int {
        return 1 as ::core::ffi::c_int;
    }
    flags = FORMAT_STATUS;
    if (*c).flags & CLIENT_STATUSFORCE as uint64_t != 0 {
        flags |= FORMAT_FORCE;
    }
    ft = format_create(
        (*c).core_handle.expect("client missing core handle"),
        c,
        ::core::ptr::null_mut::<cmdq_item>(),
        FORMAT_NONE,
        flags,
    );
    format_defaults(
        ft,
        c,
        ::core::ptr::null_mut::<session>(),
        ::core::ptr::null_mut::<winlink>(),
        ::core::ptr::null_mut::<window_pane>(),
    );
    style_apply(
        &raw mut gc,
        (*s).options,
        b"status-style\0".as_ptr() as *const ::core::ffi::c_char,
        ft,
    );
    fg = options_get_number(
        (*s).options,
        b"status-fg\0".as_ptr() as *const ::core::ffi::c_char,
    ) as ::core::ffi::c_int;
    if !(fg == 8 as ::core::ffi::c_int || fg == 9 as ::core::ffi::c_int) {
        gc.fg = fg;
    }
    bg = options_get_number(
        (*s).options,
        b"status-bg\0".as_ptr() as *const ::core::ffi::c_char,
    ) as ::core::ffi::c_int;
    if !(bg == 8 as ::core::ffi::c_int || bg == 9 as ::core::ffi::c_int) {
        gc.bg = bg;
    }
    if grid_cells_equal(&raw mut gc, &raw mut (*sl).style) == 0 {
        force = 1 as ::core::ffi::c_int;
        memcpy(
            &raw mut (*sl).style as *mut ::core::ffi::c_void,
            &raw mut gc as *const ::core::ffi::c_void,
            ::core::mem::size_of::<grid_cell>(),
        );
    }
    if (*(*sl).screen.grid).sx != width || (*(*sl).screen.grid).sy != lines {
        screen_resize(&raw mut (*sl).screen, width, lines, 0 as ::core::ffi::c_int);
        force = 1 as ::core::ffi::c_int;
        changed = force;
    }
    screen_write_start(&raw mut ctx, &raw mut (*sl).screen);
    o = options_get(
        (*s).options,
        b"status-format\0".as_ptr() as *const ::core::ffi::c_char,
    );
    if o.is_null() {
        n = 0 as u_int;
        while n < width.wrapping_mul(lines) {
            screen_write_putc(&raw mut ctx, &raw mut gc, ' ' as u_char);
            n = n.wrapping_add(1);
        }
    } else {
        i = 0 as u_int;
        while i < lines {
            screen_write_cursormove(
                &raw mut ctx,
                0 as ::core::ffi::c_int,
                i as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            );
            let item = options_array_get_index(o, i);
            if item.is_null() {
                n = 0 as u_int;
                while n < width {
                    screen_write_putc(&raw mut ctx, &raw mut gc, ' ' as u_char);
                    n = n.wrapping_add(1);
                }
            } else {
                sle = (&raw mut (*sl).entries as *mut style_line_entry).offset(i as isize);
                expanded = format_expand_time(ft, options_array_item_string(item));
                if force == 0
                    && !(*sle).expanded.is_null()
                    && strcmp(expanded, (*sle).expanded) == 0 as ::core::ffi::c_int
                {
                    free(expanded as *mut ::core::ffi::c_void);
                } else {
                    changed = 1 as ::core::ffi::c_int;
                    n = 0 as u_int;
                    while n < width {
                        screen_write_putc(&raw mut ctx, &raw mut gc, ' ' as u_char);
                        n = n.wrapping_add(1);
                    }
                    screen_write_cursormove(
                        &raw mut ctx,
                        0 as ::core::ffi::c_int,
                        i as ::core::ffi::c_int,
                        0 as ::core::ffi::c_int,
                    );
                    style_ranges_free(&raw mut (*sle).ranges);
                    format_draw(
                        &raw mut ctx,
                        &raw mut gc,
                        width,
                        expanded,
                        &raw mut (*sle).ranges,
                        0 as ::core::ffi::c_int,
                    );
                    free((*sle).expanded as *mut ::core::ffi::c_void);
                    (*sle).expanded = expanded;
                }
            }
            i = i.wrapping_add(1);
        }
    }
    screen_write_stop(&raw mut ctx);
    format_free(ft);
    log_debug(
        b"%s exit: force=%d, changed=%d\0".as_ptr() as *const ::core::ffi::c_char,
        b"status_redraw\0".as_ptr() as *const ::core::ffi::c_char,
        force,
        changed,
    );
    return (force != 0 || changed != 0) as ::core::ffi::c_int;
}
#[cfg(test)]
mod tests {
    mod status_message {
        //! Who owns a status-line message, and what "no message" means.
        //!
        //! The message used to be a `char *` the client both pointed at and freed, so
        //! NULL meant no message and a non-NULL empty string meant an empty message.
        //! The native owner preserves that distinction for exactly as long as the client
        //! shows the message. These cases pin that
        //! distinction, the raw bytes a message may carry, and the release points.
        //!
        //! The client here is allocated the way the server allocates one, minus
        //! everything showing a message does not read. `delay` is `0` throughout: a
        //! message that never expires is the only case that needs neither a session to
        //! read `display-time` from nor a running event loop to arm a deadline. The
        //! expiry path is not directly asserted by these tests or the existing PTY evidence.
        //!
        //! Allocation failure ends the process, so those cases go through the shared
        //! [`crate::platform::alloc_failure_harness`] instead of being observed here.

        use std::ffi::{CStr, CString};
        use std::mem::MaybeUninit;

        use crate::app::log::{log_add_level, log_open};
        use crate::app::server::tests::message::MessageLog;
        use crate::app::tmux::{global_options, global_s_options};
        use crate::config::options::{
            options_create, options_default, options_free, options_search,
        };
        use crate::platform::alloc_failure_harness::{
            arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root,
            run_child,
        };
        use crate::terminal::tty::tty;

        use super::super::*;

        /// Gives one option its table default in an already-created set.
        unsafe fn default_option(set: *mut options, name: &CStr) {
            let entry = options_search(name.as_ptr());
            assert!(!entry.is_null(), "{name:?} is not a known option");
            assert!(!options_default(set, entry).is_null());
        }

        /// The options the status line reads beyond the message log's own.
        ///
        /// `status` decides how tall the pushed message screen is, and it is read from
        /// the session options because this client has no session; `extended-keys` is
        /// read by every screen this creates.
        struct StatusOptions;

        impl StatusOptions {
            unsafe fn install() -> Self {
                assert!(
                    global_s_options.is_null(),
                    "another test left session options behind",
                );
                global_s_options = options_create(::core::ptr::null_mut());
                default_option(global_s_options, c"status");
                default_option(global_options, c"extended-keys");
                Self
            }
        }

        impl Drop for StatusOptions {
            fn drop(&mut self) {
                unsafe {
                    options_free(global_s_options);
                    global_s_options = ::core::ptr::null_mut();
                }
            }
        }

        /// A client that can show a message, and the process-wide state showing one
        /// reads. Dropping it tears the client down the way the server does, which is
        /// also where a message the test left behind has to be released.
        struct MessageClient {
            storage: Box<MaybeUninit<client>>,
            /// Owns the bytes `(*c).name` points at.
            _name: CString,
            _status_options: StatusOptions,
            log: MessageLog,
        }

        impl MessageClient {
            fn new(name: &str) -> Self {
                let log = unsafe { MessageLog::new(1000, 0) };
                let status_options = unsafe { StatusOptions::install() };

                let name = CString::new(name).expect("client name with an interior NUL");
                let mut storage = Box::<MaybeUninit<client>>::new(MaybeUninit::zeroed());
                unsafe {
                    let c = storage.as_mut_ptr();
                    std::ptr::addr_of_mut!((*c).tty).write(tty::new());
                    std::ptr::addr_of_mut!((*c).message_string).write(None);
                    (*c).fd = -1;
                    (*c).name = name.as_ptr();
                    status_init(c);
                }

                Self {
                    storage,
                    _name: name,
                    _status_options: status_options,
                    log,
                }
            }

            fn pointer(&mut self) -> *mut client {
                self.storage.as_mut_ptr()
            }

            /// The message this client is showing, as the bytes a reader sees, or
            /// `None` when it is showing none.
            fn shown(&self) -> Option<Vec<u8>> {
                unsafe { (*self.storage.as_ptr()).message_string.as_ref() }
                    .map(|message| message.as_bytes().to_vec())
            }

            fn tty_flags(&self) -> ::core::ffi::c_int {
                unsafe { (*self.storage.as_ptr()).tty.flags }
            }

            /// How many owners the status line has: the message pushes one screen and
            /// has to pop exactly that one back.
            fn screen_references(&self) -> ::core::ffi::c_int {
                unsafe { (*self.storage.as_ptr()).status.references }
            }

            /// What the server log recorded, oldest first.
            fn logged(&self) -> Vec<Vec<u8>> {
                self.log
                    .stored()
                    .into_iter()
                    .map(|(text, _number)| text)
                    .collect()
            }

            fn show(&mut self, build: impl FnOnce(&mut ByteWriter)) {
                unsafe { status_message_set(self.pointer(), 0, 0, 0, 0, build) };
            }
        }

        impl Drop for MessageClient {
            fn drop(&mut self) {
                unsafe {
                    let c = self.storage.as_mut_ptr();
                    status_message_clear(c);
                    status_free(c);
                }
            }
        }

        /// The message is an arbitrary byte string: it reached the status line through
        /// `%s`, which never required UTF-8.
        #[test]
        fn a_message_keeps_its_raw_bytes() {
            let mut client = MessageClient::new("raw-bytes");

            client.show(|message| message.bytes(b"broken \xff\xfe utf-8"));

            assert_eq!(
                client.shown().as_deref(),
                Some(&b"broken \xff\xfe utf-8"[..]),
            );
        }

        /// `xvasprintf` produced a C string and the status line still draws it with
        /// `%s`, so a message ends at its first NUL rather than carrying bytes no
        /// reader could reach.
        #[test]
        fn a_message_ends_at_its_first_nul() {
            let mut client = MessageClient::new("first-nul");

            client.show(|message| message.bytes(b"visible\0hidden"));

            assert_eq!(client.shown().as_deref(), Some(&b"visible"[..]));
        }

        /// Preserve the old non-NULL empty string: a client showing an empty message
        /// is still showing a message rather than the normal status.
        #[test]
        fn an_empty_message_is_still_a_message() {
            let mut client = MessageClient::new("empty");
            assert_eq!(client.shown(), None, "a new client is showing a message");

            client.show(|_message| {});

            assert_eq!(client.shown().as_deref(), Some(&b""[..]));
        }

        /// Showing a message freezes the terminal under it, and clearing it hands the
        /// terminal back and releases the message.
        #[test]
        fn clearing_a_message_releases_it_and_the_terminal() {
            let mut client = MessageClient::new("clear");
            client.show(|message| message.bytes(b"shown"));
            assert_eq!(
                client.tty_flags() & (TTY_FREEZE | TTY_NOCURSOR),
                TTY_FREEZE | TTY_NOCURSOR
            );
            assert_eq!(client.screen_references(), 1);

            unsafe { status_message_clear(client.pointer()) };

            assert_eq!(client.shown(), None);
            assert_eq!(client.tty_flags() & (TTY_FREEZE | TTY_NOCURSOR), 0);
            assert_eq!(client.screen_references(), 0);
        }

        /// Every key press clears the message first, so clearing one that is not there
        /// has to stay free -- in particular it must not pop a screen nobody pushed.
        #[test]
        fn clearing_without_a_message_changes_nothing() {
            let mut client = MessageClient::new("clear-idle");
            let references = client.screen_references();

            unsafe { status_message_clear(client.pointer()) };

            assert_eq!(client.shown(), None);
            assert_eq!(client.screen_references(), references);
            assert_eq!(client.tty_flags(), 0);
        }

        /// A new message replaces the one before it, which is released rather than
        /// leaked, and the screen it pushed is popped before the new one pushes again.
        #[test]
        fn a_message_replaces_the_one_before_it() {
            let mut client = MessageClient::new("replace");

            client.show(|message| message.bytes(b"first"));
            client.show(|message| message.bytes(b"second"));

            assert_eq!(client.shown().as_deref(), Some(&b"second"[..]));
            assert_eq!(client.screen_references(), 1);
        }

        /// A zero delay leaves the existing key policy unchanged, ignoring the newly
        /// supplied `ignore_keys` value. This fresh client starts with keys enabled.
        #[test]
        fn a_message_that_never_expires_still_accepts_keys() {
            let mut client = MessageClient::new("ignore-keys");

            unsafe {
                status_message_set(client.pointer(), 0, 0, 1, 0, |message| {
                    message.bytes(b"stays")
                })
            };

            assert_eq!(unsafe { (*client.pointer()).message_ignore_keys }, 0);
        }

        /// `no_freeze` is the one caller-selected part of the terminal state: the
        /// cursor is hidden either way, but the pane under the message keeps running
        /// visibly.
        #[test]
        fn a_message_can_leave_the_terminal_unfrozen() {
            let mut client = MessageClient::new("no-freeze");

            unsafe {
                status_message_set(client.pointer(), 0, 0, 0, 1, |message| {
                    message.bytes(b"live")
                })
            };

            assert_eq!(client.tty_flags() & TTY_FREEZE, 0);
            assert_eq!(client.tty_flags() & TTY_NOCURSOR, TTY_NOCURSOR);
        }

        /// The server log names the client the message was shown to.
        #[test]
        fn a_shown_message_is_recorded_against_its_client() {
            let mut client = MessageClient::new("named");

            client.show(|message| message.bytes(b"hello"));

            assert_eq!(client.logged(), vec![b"named message: hello".to_vec()]);
        }

        /// A message with no client to show it to is only recorded, under the prefix
        /// the fixed C path used.
        #[test]
        fn a_message_without_a_client_is_only_recorded() {
            let log = unsafe { MessageLog::new(1000, 0) };

            unsafe {
                status_message_set(::core::ptr::null_mut(), 0, 0, 0, 0, |message| {
                    message.bytes(b"no client")
                })
            };

            assert_eq!(
                log.stored(),
                vec![(b"message: no client".to_vec(), 0 as u_int)],
            );
        }

        /// Bytes the child's message carries. The length is odd and unusual so no
        /// unrelated allocation in the child matches the message reservation.
        const MESSAGE_SIZE: usize = 6143;

        const CHILD_ENV: &str = "SOMA_STATUS_MESSAGE_ALLOC_FAILURE_CHILD";
        const CHILD_TEST: &str = "ui::status::tests::status_message::allocation_failure_child";
        const LOG_PREFIX: &str = "tmux-status-message-allocation-";
        const PROCEEDED: &str = "proceeded";

        /// Building the message is the first of the two allocations that replaced
        /// `xvasprintf`, and it reports what `xvasprintf` reported.
        #[test]
        fn message_allocation_failure_exits_like_fatal() {
            prove_fatal(
                "status-message",
                MESSAGE_SIZE,
                "fatal: Cannot allocate memory: xvasprintf",
            );
        }

        /// The second: the assembled bytes are copied into an independent
        /// NUL-terminated buffer, which is the one the client goes on to own.
        #[test]
        fn nul_buffer_allocation_failure_exits_like_fatal() {
            prove_fatal(
                "status-message-nul",
                MESSAGE_SIZE + 1,
                "fatal: Cannot allocate memory: xvasprintf",
            );
        }

        /// Negative control: the same child and the same payload with only the refused
        /// reservation removed, so the fatal exits above are attributable to the
        /// injected failure rather than to the payload or the harness.
        #[test]
        fn showing_a_message_succeeds_without_the_injected_failure() {
            let run_root = new_run_root("status-message-control");

            let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, MESSAGE_SIZE, None);
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output.status.code(),
                Some(0),
                "control child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            assert!(
                !log.contains("fatal:"),
                "control child reported a fatal without an injected failure:\n{log}",
            );
            assert!(
                run_root.join(PROCEEDED).is_file(),
                "control child never recorded its message",
            );

            std::fs::remove_dir_all(&run_root)
                .expect("failed to clean the message allocation directory");
        }

        fn prove_fatal(case: &str, fail_size: usize, expected_fatal: &str) {
            let run_root = new_run_root(case);
            let preload = compile_interposer(&run_root);

            let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, fail_size, Some(&preload));
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output.status.code(),
                Some(1),
                "{case} refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            let child_stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !child_stderr.contains("memory allocation of"),
                "{case} aborted in the allocator instead of exiting like fatal:\n{child_stderr}",
            );
            assert_timestamped_fatal(&log, expected_fatal);
            assert!(
                !run_root.join(PROCEEDED).exists(),
                "{case} recorded a message after a refused allocation",
            );

            std::fs::remove_dir_all(&run_root)
                .expect("failed to clean the message allocation directory");
        }

        /// The child shows one large message to no client, which is the shortest path
        /// through both message allocations.
        #[test]
        fn allocation_failure_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            // `fatal` reports to the log file rather than to a standard stream.
            unsafe {
                log_add_level();
                log_open(c"status-message-allocation".as_ptr());
            }

            let log = unsafe { MessageLog::new(1000, 0) };

            // The payload is built with spare capacity, before arming, so neither its
            // own buffer nor its length can be confused with the reservations under
            // test.
            let mut text = Vec::with_capacity(2 * MESSAGE_SIZE);
            text.resize(MESSAGE_SIZE, b'x');

            arm_interposer();
            unsafe {
                status_message_set(::core::ptr::null_mut(), 0, 0, 0, 0, |message| {
                    message.bytes(&text)
                })
            };

            let mut expected = b"message: ".to_vec();
            expected.extend_from_slice(&text);
            assert_eq!(
                log.stored(),
                vec![(expected, 0 as u_int)],
                "the message did not reach the server log",
            );
            std::fs::write(PROCEEDED, b"1").expect("failed to record message allocation progress");
        }
    }
}

unsafe extern "C" fn status_message_escape(
    mut s: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut cp: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut out: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut p: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut n: size_t = 0 as size_t;
    cp = s;
    while *cp as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        if *cp as ::core::ffi::c_int == '#' as ::core::ffi::c_int {
            n = n.wrapping_add(1);
        }
        cp = cp.offset(1);
    }
    out = xmalloc(strlen(s).wrapping_add(n).wrapping_add(1 as size_t)) as *mut ::core::ffi::c_char;
    p = out;
    cp = s;
    while *cp as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        if *cp as ::core::ffi::c_int == '#' as ::core::ffi::c_int {
            let c2rust_fresh0 = p;
            p = p.offset(1);
            *c2rust_fresh0 = '#' as ::core::ffi::c_char;
        }
        let c2rust_fresh1 = p;
        p = p.offset(1);
        *c2rust_fresh1 = *cp;
        cp = cp.offset(1);
    }
    *p = '\0' as ::core::ffi::c_char;
    return out;
}
/// Shows one message on a client's status line, replacing whatever it was
/// showing.
///
/// `c` may be null: a message with no client to show it to is only recorded in
/// the server log, which is what a command run without a client produces.
///
/// `delay` is how long the message stays, in milliseconds. `-1` asks the
/// session's `display-time`. A zero delay does not arm a new deadline or update
/// `message_ignore_keys`; any earlier deadline and key policy remain in effect.
pub(crate) unsafe fn status_message_set(
    c: *mut client,
    mut delay: ::core::ffi::c_int,
    ignore_styles: ::core::ffi::c_int,
    ignore_keys: ::core::ffi::c_int,
    no_freeze: ::core::ffi::c_int,
    build: impl FnOnce(&mut ByteWriter),
) {
    let text = build_c_string_or_fatal(build);
    log_debug(
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"status_message_set\0".as_ptr() as *const ::core::ffi::c_char,
        text.as_ptr(),
    );
    if c.is_null() {
        server_add_message(|message| {
            message.bytes(b"message: ");
            message.bytes(text.as_bytes());
        });
        return;
    }

    status_message_clear(c);
    status_push_screen(c);
    server_add_message(|message| {
        message.c_str((*c).name);
        message.bytes(b" message: ");
        message.bytes(text.as_bytes());
    });
    (*c).message_string = Some(OpaqueCString::new(text));

    if delay == -1 as ::core::ffi::c_int {
        delay = options_get_number(
            (*(*c).session).options,
            b"display-time\0".as_ptr() as *const ::core::ffi::c_char,
        ) as ::core::ffi::c_int;
    }
    if delay > 0 as ::core::ffi::c_int {
        status_arm_deadline(
            c,
            DeadlineKind::ClientMessage,
            Duration::from_millis(delay as u64),
        );
    }
    if delay != 0 as ::core::ffi::c_int {
        (*c).message_ignore_keys = ignore_keys;
    }
    (*c).message_ignore_styles = ignore_styles;
    if no_freeze == 0 {
        (*c).tty.flags |= TTY_FREEZE;
    }
    (*c).tty.flags |= TTY_NOCURSOR;
    (*c).flags |= CLIENT_REDRAWSTATUS as uint64_t;
}

/// Stops showing a message and releases it. Doing this to a client that has no
/// message must stay free, because every key press reaches it.
pub(crate) unsafe fn status_message_clear(c: *mut client) {
    if (*c).message_string.take().is_none() {
        return;
    }
    // A prompt is still using the frozen terminal it shares with the message.
    if (*c).prompt.is_null() {
        (*c).tty.flags &= !(TTY_NOCURSOR | TTY_FREEZE);
    }
    (*c).flags |= CLIENT_ALLREDRAWFLAGS as uint64_t;
    status_pop_screen(c);
}
unsafe extern "C" fn status_message_area(
    mut c: *mut client,
    mut area_x: *mut u_int,
    mut area_w: *mut u_int,
) {
    let mut s: *mut session = (*c).session;
    let mut sy: *mut style = ::core::ptr::null_mut::<style>();
    let mut w: u_int = 0;
    sy = options_string_to_style(
        (*s).options,
        b"message-style\0".as_ptr() as *const ::core::ffi::c_char,
        ::core::ptr::null_mut::<format_tree>(),
    );
    if !sy.is_null() && (*sy).width >= 0 as ::core::ffi::c_int {
        if (*sy).width_percentage != 0 {
            w = (*c)
                .tty
                .sx
                .wrapping_mul((*sy).width as u_int)
                .wrapping_div(100 as u_int);
        } else {
            w = (*sy).width as u_int;
        }
    } else {
        w = (*c).tty.sx;
    }
    if w == 0 as u_int || w > (*c).tty.sx {
        w = (*c).tty.sx;
    }
    if !sy.is_null() {
        match (*sy).align {
            style_align::STYLE_ALIGN_CENTRE | style_align::STYLE_ALIGN_ABSOLUTE_CENTRE => {
                *area_x = (*c).tty.sx.wrapping_sub(w).wrapping_div(2 as u_int);
            }
            style_align::STYLE_ALIGN_RIGHT => {
                *area_x = (*c).tty.sx.wrapping_sub(w);
            }
            _ => {
                *area_x = 0 as u_int;
            }
        }
    } else {
        *area_x = 0 as u_int;
    }
    *area_w = w;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_message_redraw(mut c: *mut client) -> ::core::ffi::c_int {
    let mut sl: *mut status_line = &raw mut (*c).status;
    let mut ctx: screen_write_ctx = screen_write_ctx {
        wp: ::core::ptr::null_mut::<window_pane>(),
        s: ::core::ptr::null_mut::<screen>(),
        flags: 0,
        init_ctx_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        item: ::core::ptr::null_mut::<screen_write_citem>(),
        scrolled: 0,
        bg: 0,
    };
    let mut s: *mut session = (*c).session;
    let mut old_screen: screen = screen {
        title: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        path: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        titles: ::core::ptr::null_mut::<screen_titles>(),
        ntitles: 0,
        grid: ::core::ptr::null_mut::<grid>(),
        cx: 0,
        cy: 0,
        cstyle: screen_cursor_style::SCREEN_CURSOR_DEFAULT,
        default_cstyle: screen_cursor_style::SCREEN_CURSOR_DEFAULT,
        ccolour: 0,
        default_ccolour: 0,
        rupper: 0,
        rlower: 0,
        mode: 0,
        default_mode: 0,
        saved_cx: 0,
        saved_cy: 0,
        saved_grid: ::core::ptr::null_mut::<grid>(),
        saved_cell: grid_cell {
            data: utf8_data {
                data: [0; 32],
                have: 0,
                size: 0,
                width: 0,
            },
            attr: 0,
            flags: 0,
            fg: 0,
            bg: 0,
            us: 0,
            link: 0,
        },
        saved_flags: 0,
        tabs: ::core::ptr::null_mut::<bitstr_t>(),
        sel: ::core::ptr::null_mut::<screen_sel>(),
        write_list: ::core::ptr::null_mut::<screen_write_cline>(),
        hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
        progress_bar: progress_bar {
            state: progress_bar_state::PROGRESS_BAR_HIDDEN,
            progress: 0,
        },
    };
    let mut lines: u_int = 0;
    let mut messageline: u_int = 0;
    let mut ax: u_int = 0;
    let mut aw: u_int = 0;
    let mut gc: grid_cell = grid_cell {
        data: utf8_data {
            data: [0; 32],
            have: 0,
            size: 0,
            width: 0,
        },
        attr: 0,
        flags: 0,
        fg: 0,
        bg: 0,
        us: 0,
        link: 0,
    };
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut msgfmt: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut msg: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if (*c).tty.sx == 0 as u_int || (*c).tty.sy == 0 as u_int {
        return 0 as ::core::ffi::c_int;
    }
    memcpy(
        &raw mut old_screen as *mut ::core::ffi::c_void,
        (*sl).active as *const ::core::ffi::c_void,
        ::core::mem::size_of::<screen>(),
    );
    lines = status_line_size(c);
    if lines <= 1 as u_int {
        lines = 1 as u_int;
    }
    screen_init((*sl).active, (*c).tty.sx, lines, 0 as u_int);
    messageline = status_prompt_line_at(c);
    if messageline > lines.wrapping_sub(1 as u_int) {
        messageline = lines.wrapping_sub(1 as u_int);
    }
    status_message_area(c, &raw mut ax, &raw mut aw);
    ft = format_create_defaults(
        (*c).core_handle.expect("client missing core handle"),
        ::core::ptr::null_mut::<cmdq_item>(),
        c,
        ::core::ptr::null_mut::<session>(),
        ::core::ptr::null_mut::<winlink>(),
        ::core::ptr::null_mut::<window_pane>(),
    );
    style_apply(
        &raw mut gc,
        (*s).options,
        b"message-style\0".as_ptr() as *const ::core::ffi::c_char,
        ft,
    );
    // Only reached through the status redraw path, which tests for a message
    // first; a client without one draws its status line instead.
    let message = (*c)
        .message_string
        .as_ref()
        .expect("status message redraw without a message");
    if (*c).message_ignore_styles != 0 {
        msg = status_message_escape(message.as_ptr());
        format_add(
            ft,
            b"message\0".as_ptr() as *const ::core::ffi::c_char,
            |formatted| formatted.c_str(msg),
        );
        free(msg as *mut ::core::ffi::c_void);
    } else {
        format_add(
            ft,
            b"message\0".as_ptr() as *const ::core::ffi::c_char,
            |formatted| formatted.c_str(message.as_ptr()),
        );
    }
    format_add(
        ft,
        b"command_prompt\0".as_ptr() as *const ::core::ffi::c_char,
        |formatted| write!(formatted, "{}", 0 as ::core::ffi::c_int),
    );
    msgfmt = options_get_string(
        (*s).options,
        b"message-format\0".as_ptr() as *const ::core::ffi::c_char,
    );
    expanded = format_expand_time(ft, msgfmt);
    format_free(ft);
    screen_write_start(&raw mut ctx, (*sl).active);
    screen_write_fast_copy(
        &raw mut ctx,
        &raw mut (*sl).screen,
        0 as u_int,
        0 as u_int,
        (*c).tty.sx,
        lines,
    );
    screen_write_cursormove(
        &raw mut ctx,
        ax as ::core::ffi::c_int,
        messageline as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    format_draw(
        &raw mut ctx,
        &raw mut gc,
        aw,
        expanded,
        ::core::ptr::null_mut::<style_ranges>(),
        0 as ::core::ffi::c_int,
    );
    screen_write_stop(&raw mut ctx);
    free(expanded as *mut ::core::ffi::c_void);
    if grid_compare((*(*sl).active).grid, old_screen.grid) == 0 as ::core::ffi::c_int {
        screen_free(&raw mut old_screen);
        return 0 as ::core::ffi::c_int;
    }
    screen_free(&raw mut old_screen);
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn status_prompt_input_callback(
    mut data: *mut ::core::ffi::c_void,
    mut s: *const ::core::ffi::c_char,
    mut key: prompt_key_result,
) -> prompt_result {
    let mut spd: *mut status_prompt_data = data as *mut status_prompt_data;
    let mut c: *mut client = (*spd).c;
    let mut inputcb: status_prompt_input_cb = (*spd).inputcb;
    let mut arg: *mut ::core::ffi::c_void = (*spd).data;
    if inputcb.is_some() {
        return inputcb.expect("non-null function pointer")(c, arg, s, key);
    }
    return prompt_result::PROMPT_CLOSE;
}
unsafe extern "C" fn status_prompt_free_callback(mut data: *mut ::core::ffi::c_void) {
    let mut spd: *mut status_prompt_data = data as *mut status_prompt_data;
    let mut freecb: prompt_free_cb = (*spd).freecb;
    let mut arg: *mut ::core::ffi::c_void = (*spd).data;
    if freecb.is_some() {
        freecb.expect("non-null function pointer")(arg);
    }
    free(spd as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn status_prompt_accept(
    _item: *mut cmdq_item,
    mut data: *mut ::core::ffi::c_void,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut c: *mut client = data as *mut client;
    if !(*c).prompt.is_null() {
        status_prompt_key(c, 'y' as key_code, ::core::ptr::null_mut::<mouse_event>());
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_prompt_set(
    mut c: *mut client,
    mut fs: *mut cmd_find_state,
    mut msg: *const ::core::ffi::c_char,
    mut input: *const ::core::ffi::c_char,
    mut inputcb: status_prompt_input_cb,
    mut freecb: prompt_free_cb,
    mut data: *mut ::core::ffi::c_void,
    mut flags: ::core::ffi::c_int,
    mut prompt_type_0: prompt_type,
) {
    let mut pd: prompt_create_data = prompt_create_data {
        core: (*c).core_handle.expect("client missing core handle"),
        fs: ::core::ptr::null_mut::<cmd_find_state>(),
        prompt: ::core::ptr::null::<::core::ffi::c_char>(),
        input: ::core::ptr::null::<::core::ffi::c_char>(),
        r#type: prompt_type::PROMPT_TYPE_COMMAND,
        flags: 0,
        style: grid_cell {
            data: utf8_data {
                data: [0; 32],
                have: 0,
                size: 0,
                width: 0,
            },
            attr: 0,
            flags: 0,
            fg: 0,
            bg: 0,
            us: 0,
            link: 0,
        },
        command_style: grid_cell {
            data: utf8_data {
                data: [0; 32],
                have: 0,
                size: 0,
                width: 0,
            },
            attr: 0,
            flags: 0,
            fg: 0,
            bg: 0,
            us: 0,
            link: 0,
        },
        style_str: ::core::ptr::null::<::core::ffi::c_char>(),
        command_style_str: ::core::ptr::null::<::core::ffi::c_char>(),
        cstyle: screen_cursor_style::SCREEN_CURSOR_DEFAULT,
        command_cstyle: screen_cursor_style::SCREEN_CURSOR_DEFAULT,
        ccolour: 0,
        command_ccolour: 0,
        cmode: 0,
        command_cmode: 0,
        message_format: ::core::ptr::null::<::core::ffi::c_char>(),
        keys: 0,
        word_separators: ::core::ptr::null::<::core::ffi::c_char>(),
        inputcb: None,
        freecb: None,
        data: ::core::ptr::null_mut::<::core::ffi::c_void>(),
    };
    let mut spd: *mut status_prompt_data = ::core::ptr::null_mut::<status_prompt_data>();
    server_client_clear_overlay(c);
    status_message_clear(c);
    status_prompt_clear(c);
    status_push_screen(c);
    spd = xcalloc(1 as size_t, ::core::mem::size_of::<status_prompt_data>())
        as *mut status_prompt_data;
    (*spd).c = c;
    (*spd).inputcb = inputcb;
    (*spd).freecb = freecb;
    (*spd).data = data;
    memset(
        &raw mut pd as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<prompt_create_data>(),
    );
    prompt_set_options(&raw mut pd, (*c).session);
    pd.fs = fs;
    pd.prompt = msg;
    pd.input = input;
    pd.r#type = prompt_type_0;
    pd.flags = flags;
    pd.inputcb = Some(
        status_prompt_input_callback
            as unsafe extern "C" fn(
                *mut ::core::ffi::c_void,
                *const ::core::ffi::c_char,
                prompt_key_result,
            ) -> prompt_result,
    ) as prompt_input_cb;
    pd.freecb =
        Some(status_prompt_free_callback as unsafe extern "C" fn(*mut ::core::ffi::c_void) -> ())
            as prompt_free_cb;
    pd.data = spd as *mut ::core::ffi::c_void;
    (*c).prompt = prompt_create(&raw mut pd);
    if !flags & PROMPT_INCREMENTAL != 0 && !flags & PROMPT_NOFREEZE != 0 {
        (*c).tty.flags |= TTY_FREEZE;
    }
    (*c).flags |= CLIENT_REDRAWSTATUS as uint64_t;
    prompt_incremental_start((*c).prompt);
    if flags & PROMPT_SINGLE != 0 && flags & PROMPT_ACCEPT != 0 {
        cmdq_append(
            c,
            cmdq_get_callback1(
                b"status_prompt_accept\0".as_ptr() as *const ::core::ffi::c_char,
                Some(
                    status_prompt_accept
                        as unsafe extern "C" fn(
                            *mut cmdq_item,
                            *mut ::core::ffi::c_void,
                            &mut crate::app::driver::IoContext<'_>,
                        ) -> cmd_retval,
                ),
                c as *mut ::core::ffi::c_void,
            ),
        );
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_prompt_clear(mut c: *mut client) {
    if (*c).prompt.is_null() {
        return;
    }
    prompt_free((*c).prompt);
    (*c).prompt = ::core::ptr::null_mut::<prompt>();
    (*c).tty.flags &= !(TTY_NOCURSOR | TTY_FREEZE);
    (*c).flags |= CLIENT_ALLREDRAWFLAGS as uint64_t;
    status_pop_screen(c);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_prompt_update(
    mut c: *mut client,
    mut msg: *const ::core::ffi::c_char,
    mut input: *const ::core::ffi::c_char,
) {
    if (*c).prompt.is_null() {
        return;
    }
    prompt_update((*c).prompt, msg, input);
    (*c).flags |= CLIENT_REDRAWSTATUS as uint64_t;
}
unsafe extern "C" fn status_prompt_screen_line(mut c: *mut client) -> u_int {
    let mut tty: *mut tty = &raw mut (*c).tty;
    let mut n: u_int = 0;
    if options_get_number(
        (*(*c).session).options,
        b"status-position\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0 as ::core::ffi::c_longlong
    {
        return status_prompt_line_at(c);
    }
    n = status_line_size(c).wrapping_sub(status_prompt_line_at(c));
    if n <= (*tty).sy {
        return (*tty).sy.wrapping_sub(n);
    }
    return (*tty).sy.wrapping_sub(1 as u_int);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_prompt_redraw(mut c: *mut client) -> ::core::ffi::c_int {
    let mut sl: *mut status_line = &raw mut (*c).status;
    let mut ctx: screen_write_ctx = screen_write_ctx {
        wp: ::core::ptr::null_mut::<window_pane>(),
        s: ::core::ptr::null_mut::<screen>(),
        flags: 0,
        init_ctx_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        item: ::core::ptr::null_mut::<screen_write_citem>(),
        scrolled: 0,
        bg: 0,
    };
    let mut old_screen: screen = screen {
        title: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        path: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        titles: ::core::ptr::null_mut::<screen_titles>(),
        ntitles: 0,
        grid: ::core::ptr::null_mut::<grid>(),
        cx: 0,
        cy: 0,
        cstyle: screen_cursor_style::SCREEN_CURSOR_DEFAULT,
        default_cstyle: screen_cursor_style::SCREEN_CURSOR_DEFAULT,
        ccolour: 0,
        default_ccolour: 0,
        rupper: 0,
        rlower: 0,
        mode: 0,
        default_mode: 0,
        saved_cx: 0,
        saved_cy: 0,
        saved_grid: ::core::ptr::null_mut::<grid>(),
        saved_cell: grid_cell {
            data: utf8_data {
                data: [0; 32],
                have: 0,
                size: 0,
                width: 0,
            },
            attr: 0,
            flags: 0,
            fg: 0,
            bg: 0,
            us: 0,
            link: 0,
        },
        saved_flags: 0,
        tabs: ::core::ptr::null_mut::<bitstr_t>(),
        sel: ::core::ptr::null_mut::<screen_sel>(),
        write_list: ::core::ptr::null_mut::<screen_write_cline>(),
        hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
        progress_bar: progress_bar {
            state: progress_bar_state::PROGRESS_BAR_HIDDEN,
            progress: 0,
        },
    };
    let mut pdd: prompt_draw_data = prompt_draw_data {
        ctx: ::core::ptr::null_mut::<screen_write_ctx>(),
        cursor_x: ::core::ptr::null_mut::<u_int>(),
        area_x: 0,
        area_width: 0,
        prompt_line: 0,
    };
    let mut lines: u_int = 0;
    let mut ax: u_int = 0;
    let mut aw: u_int = 0;
    let mut promptline: u_int = 0;
    if (*c).tty.sx == 0 as u_int || (*c).tty.sy == 0 as u_int {
        return 0 as ::core::ffi::c_int;
    }
    memcpy(
        &raw mut old_screen as *mut ::core::ffi::c_void,
        (*sl).active as *const ::core::ffi::c_void,
        ::core::mem::size_of::<screen>(),
    );
    lines = status_line_size(c);
    if lines <= 1 as u_int {
        lines = 1 as u_int;
    }
    screen_init((*sl).active, (*c).tty.sx, lines, 0 as u_int);
    promptline = status_prompt_line_at(c);
    if promptline > lines.wrapping_sub(1 as u_int) {
        promptline = lines.wrapping_sub(1 as u_int);
    }
    status_message_area(c, &raw mut ax, &raw mut aw);
    screen_write_start(&raw mut ctx, (*sl).active);
    screen_write_fast_copy(
        &raw mut ctx,
        &raw mut (*sl).screen,
        0 as u_int,
        0 as u_int,
        (*c).tty.sx,
        lines,
    );
    pdd.ctx = &raw mut ctx;
    pdd.area_x = ax;
    pdd.area_width = aw;
    pdd.prompt_line = promptline;
    pdd.cursor_x = &raw mut (*sl).prompt_cx;
    prompt_draw((*c).prompt, &raw mut pdd);
    screen_write_stop(&raw mut ctx);
    if grid_compare((*(*sl).active).grid, old_screen.grid) == 0 as ::core::ffi::c_int {
        screen_free(&raw mut old_screen);
        return 0 as ::core::ffi::c_int;
    }
    screen_free(&raw mut old_screen);
    return 1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_prompt_cursor(
    mut c: *mut client,
    mut cx: *mut u_int,
    mut cy: *mut u_int,
) {
    *cy = status_prompt_screen_line(c);
    *cx = (*c).status.prompt_cx;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_prompt_key(
    mut c: *mut client,
    mut key: key_code,
    mut m: *mut mouse_event,
) -> prompt_key_result {
    let mut result: prompt_key_result = prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    let mut ax: u_int = 0;
    let mut aw: u_int = 0;
    let mut redraw: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    if key & KEYC_MASK_KEY == key_code_special::KEYC_MOUSE.0 as ::core::ffi::c_ulonglong
        || key & KEYC_MASK_TYPE
            >= (key_code_type::KEYC_TYPE_MOUSEMOVE.0 as ::core::ffi::c_int
                as ::core::ffi::c_ulonglong)
                << 32 as ::core::ffi::c_int
            && key & KEYC_MASK_TYPE
                <= (key_code_type::KEYC_TYPE_TRIPLECLICK.0 as ::core::ffi::c_int
                    as ::core::ffi::c_ulonglong)
                    << 32 as ::core::ffi::c_int
    {
        if m.is_null()
            || (*m).b & MOUSE_MASK_BUTTONS as u_int != MOUSE_BUTTON_1 as u_int
            || (*m).b & MOUSE_MASK_DRAG as u_int != 0
            || (*m).b & MOUSE_MASK_BUTTONS as u_int == 3 as u_int
            || (*m).y != status_prompt_screen_line(c)
        {
            return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
        }
        status_message_area(c, &raw mut ax, &raw mut aw);
        result = prompt_mouse((*c).prompt, (*m).x, ax, aw, &raw mut redraw);
    } else {
        result = prompt_key((*c).prompt, key, &raw mut redraw);
    }
    if redraw != 0 && !(*c).prompt.is_null() {
        (*c).flags |= CLIENT_REDRAWSTATUS as uint64_t;
    }
    if !(*c).prompt.is_null() && prompt_closed((*c).prompt) != 0 {
        status_prompt_clear(c);
    }
    return result;
}
