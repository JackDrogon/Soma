use crate::app::core::CoreHandle;
pub use crate::app::server_client::{client, mouse_event};
pub use crate::command::cmd_find::cmd_find_state;
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DueDeadline};
pub use crate::terminal::screen::screen;
pub use crate::terminal::screen_write::screen_write_ctx;
use crate::terminal::screen_write::screen_write_puts;

pub use crate::command::arguments::args;
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::config::options::options;
pub use crate::format::format_tree;
use crate::format::{format_create_defaults, format_free};
pub use crate::mux::session::session;
pub use crate::mux::window::{window, window_mode, window_mode_entry, window_pane, winlink};
use crate::terminal::grid::{grid_cell, utf8_data};
use crate::terminal::style::style_apply;

pub use crate::terminal::screen_write::screen_write_citem;

unsafe extern "C" {
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
    unsafe fn options_get_number(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_longlong;
    static grid_default_cell: grid_cell;
    unsafe fn screen_write_start(_: *mut screen_write_ctx, _: *mut screen);
    unsafe fn screen_write_stop(_: *mut screen_write_ctx);
    unsafe fn screen_write_putc(_: *mut screen_write_ctx, _: *const grid_cell, _: u_char);
    unsafe fn screen_write_cursormove(
        _: *mut screen_write_ctx,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    );
    unsafe fn screen_write_clearscreen(_: *mut screen_write_ctx, _: u_int);
    unsafe fn screen_init(_: *mut screen, _: u_int, _: u_int, _: u_int);
    unsafe fn screen_free(_: *mut screen);
    unsafe fn screen_resize(_: *mut screen, _: u_int, _: u_int, _: ::core::ffi::c_int);
    unsafe fn window_pane_reset_mode(_: *mut window_pane);
}
pub use crate::config::key_string::key_code;
pub use crate::platform::libc_bindings::{
    __syscall_slong_t, CLOCK_REALTIME, size_t, time_t, timespec, tm, u_char, u_int,
};
use crate::platform::libc_bindings::{
    clock_gettime, gmtime_r, localtime, memcpy, strftime, strlcat, strlen, time,
};
use std::time::Duration;
use tokio::time::Instant;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_clock_mode_data {
    pub screen: screen,
    pub tim: time_t,
    pub timer_deadline_order: Option<DeadlineDispatchOrder>,
}
pub const MODE_CURSOR: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const GRID_FLAG_NOPALETTE: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const PANE_REDRAW: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut window_clock_mode: window_mode = window_mode {
    name: b"clock-mode\0".as_ptr() as *const ::core::ffi::c_char,
    default_format: ::core::ptr::null::<::core::ffi::c_char>(),
    flags: 0,
    init: Some(
        window_clock_init
            as unsafe extern "C" fn(
                *mut window_mode_entry,
                *mut cmdq_item,
                *mut cmd_find_state,
                *mut args,
            ) -> *mut screen,
    ),
    free: Some(window_clock_free as unsafe extern "C" fn(*mut window_mode_entry) -> ()),
    resize: Some(
        window_clock_resize as unsafe extern "C" fn(*mut window_mode_entry, u_int, u_int) -> (),
    ),
    update: None,
    style_changed: None,
    key: Some(
        window_clock_key
            as unsafe extern "C" fn(
                *mut window_mode_entry,
                *mut client,
                *mut session,
                *mut winlink,
                key_code,
                *mut mouse_event,
            ) -> (),
    ),
    key_table: None,
    command: None,
    formats: None,
    get_screen: None,
};
#[unsafe(no_mangle)]
pub static mut window_clock_table: [[[::core::ffi::c_char; 5]; 5]; 14] = [
    [
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
    ],
    [
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
    ],
    [
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
    ],
    [
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
    ],
    [
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
    ],
    [
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
    ],
    [
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
    ],
    [
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
    ],
    [
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
    ],
    [
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
    ],
    [
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
        ],
    ],
    [
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
    ],
    [
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
        ],
    ],
    [
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
    ],
];
unsafe extern "C" fn window_clock_start_timer(mut wme: *mut window_mode_entry) {
    let mut data: *mut window_clock_mode_data = (*wme).data as *mut window_clock_mode_data;
    let mut ts: timespec = timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    let mut delay: ::core::ffi::c_long = 0;
    clock_gettime(CLOCK_REALTIME, &raw mut ts);
    delay = (1000000 as __syscall_slong_t - ts.tv_nsec / 1000 as __syscall_slong_t)
        as ::core::ffi::c_long;
    if delay <= 0 {
        delay = 1000000;
    }
    let (core, owner) = window_clock_deadline_owner(wme);
    let order = (*data)
        .timer_deadline_order
        .expect("clock mode has no deadline order");
    core.try_arm(
        owner,
        DeadlineKind::WindowClock,
        order,
        Instant::now() + Duration::from_micros(delay as u64),
    )
    .unwrap_or_else(|_| fatalx(b"out of memory\0".as_ptr().cast()));
}
unsafe fn window_clock_deadline_owner(wme: *mut window_mode_entry) -> (CoreHandle, DeadlineOwner) {
    let wp = (*wme).wp;
    let core = (*wp).model.expect("clock mode pane has no core owner");
    let pane = (*wp).key.expect("clock mode pane has no model key");
    let instance = (*wme)
        .instance
        .expect("clock mode has no instance identity");
    (core, DeadlineOwner::UiMode { pane, instance })
}
pub(crate) unsafe fn window_clock_handle_deadline(
    mut wme: *mut window_mode_entry,
    due: DueDeadline,
) {
    let (_, owner) = window_clock_deadline_owner(wme);
    if due.owner != owner || due.kind != DeadlineKind::WindowClock {
        return;
    }
    let mut wp: *mut window_pane = (*wme).wp;
    let mut data: *mut window_clock_mode_data = (*wme).data as *mut window_clock_mode_data;
    let mut now: tm = tm {
        tm_sec: 0,
        tm_min: 0,
        tm_hour: 0,
        tm_mday: 0,
        tm_mon: 0,
        tm_year: 0,
        tm_wday: 0,
        tm_yday: 0,
        tm_isdst: 0,
        tm_gmtoff: 0,
        tm_zone: ::core::ptr::null::<::core::ffi::c_char>(),
    };
    let mut then: tm = tm {
        tm_sec: 0,
        tm_min: 0,
        tm_hour: 0,
        tm_mday: 0,
        tm_mon: 0,
        tm_year: 0,
        tm_wday: 0,
        tm_yday: 0,
        tm_isdst: 0,
        tm_gmtoff: 0,
        tm_zone: ::core::ptr::null::<::core::ffi::c_char>(),
    };
    let mut t: time_t = 0;
    t = time(::core::ptr::null_mut::<time_t>());
    gmtime_r(&raw mut t, &raw mut now);
    gmtime_r(&raw mut (*data).tim, &raw mut then);
    if now.tm_sec != then.tm_sec {
        (*data).tim = t;
        window_clock_draw_screen(wme);
        (*wp).flags |= PANE_REDRAW;
    }
    window_clock_start_timer(wme);
}
unsafe extern "C" fn window_clock_init(
    mut wme: *mut window_mode_entry,
    _item: *mut cmdq_item,
    _fs: *mut cmd_find_state,
    _args: *mut args,
) -> *mut screen {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut data: *mut window_clock_mode_data;
    let mut s: *mut screen = ::core::ptr::null_mut::<screen>();
    let (core, _) = window_clock_deadline_owner(wme);
    let deadline_order = core
        .allocate_deadline_order()
        .unwrap_or_else(|_| fatalx(b"out of memory\0".as_ptr().cast()));
    let mut owner: Box<window_clock_mode_data> = Box::new(::core::mem::zeroed());
    owner.timer_deadline_order = Some(deadline_order);
    data = Box::into_raw(owner);
    (*wme).data = data as *mut ::core::ffi::c_void;
    (*data).tim = time(::core::ptr::null_mut::<time_t>());
    window_clock_start_timer(wme);
    s = &raw mut (*data).screen;
    screen_init(s, (*(*wp).base.grid).sx, (*(*wp).base.grid).sy, 0 as u_int);
    (*s).mode &= !MODE_CURSOR;
    window_clock_draw_screen(wme);
    return s;
}
unsafe extern "C" fn window_clock_free(mut wme: *mut window_mode_entry) {
    let mut data: *mut window_clock_mode_data = (*wme).data as *mut window_clock_mode_data;
    let (core, owner) = window_clock_deadline_owner(wme);
    core.remove_deadline_owner(owner);
    screen_free(&raw mut (*data).screen);
    drop(Box::from_raw(data));
}
unsafe extern "C" fn window_clock_resize(
    mut wme: *mut window_mode_entry,
    mut sx: u_int,
    mut sy: u_int,
) {
    let mut data: *mut window_clock_mode_data = (*wme).data as *mut window_clock_mode_data;
    let mut s: *mut screen = &raw mut (*data).screen;
    screen_resize(s, sx, sy, 0 as ::core::ffi::c_int);
    window_clock_draw_screen(wme);
}
unsafe extern "C" fn window_clock_key(
    mut wme: *mut window_mode_entry,
    _c: *mut client,
    _s: *mut session,
    _wl: *mut winlink,
    _key: key_code,
    _m: *mut mouse_event,
) {
    window_pane_reset_mode((*wme).wp);
}
unsafe extern "C" fn window_clock_draw_screen(mut wme: *mut window_mode_entry) {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut w: *mut window = (*wp).window;
    let mut data: *mut window_clock_mode_data = (*wme).data as *mut window_clock_mode_data;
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
    let mut colour: ::core::ffi::c_int = 0;
    let mut style: ::core::ffi::c_int = 0;
    let mut s: *mut screen = &raw mut (*data).screen;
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
    let mut tim: [::core::ffi::c_char; 64] = [0; 64];
    let mut ptr: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut t: time_t = 0;
    let mut tm: *mut tm = ::core::ptr::null_mut::<tm>();
    let mut i: u_int = 0;
    let mut j: u_int = 0;
    let mut x: u_int = 0;
    let mut y: u_int = 0;
    let mut idx: u_int = 0;
    ft = format_create_defaults(
        (*wp).model.expect("clock mode pane has no core owner"),
        ::core::ptr::null_mut::<cmdq_item>(),
        ::core::ptr::null_mut::<client>(),
        ::core::ptr::null_mut::<session>(),
        ::core::ptr::null_mut::<winlink>(),
        wp,
    );
    style_apply(
        &raw mut gc,
        (*w).options,
        b"clock-mode-colour\0".as_ptr() as *const ::core::ffi::c_char,
        ft,
    );
    format_free(ft);
    colour = gc.fg;
    style = options_get_number(
        (*w).options,
        b"clock-mode-style\0".as_ptr() as *const ::core::ffi::c_char,
    ) as ::core::ffi::c_int;
    screen_write_start(&raw mut ctx, s);
    t = time(::core::ptr::null_mut::<time_t>());
    tm = localtime(&raw mut t) as *mut tm;
    if style == 0 as ::core::ffi::c_int || style == 2 as ::core::ffi::c_int {
        if style == 2 as ::core::ffi::c_int {
            strftime(
                &raw mut tim as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
                b"%l:%M:%S \0".as_ptr() as *const ::core::ffi::c_char,
                localtime(&raw mut t),
            );
        } else {
            strftime(
                &raw mut tim as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
                b"%l:%M \0".as_ptr() as *const ::core::ffi::c_char,
                localtime(&raw mut t),
            );
        }
        if (*tm).tm_hour >= 12 as ::core::ffi::c_int {
            strlcat(
                &raw mut tim as *mut ::core::ffi::c_char,
                b"PM\0".as_ptr() as *const ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
            );
        } else {
            strlcat(
                &raw mut tim as *mut ::core::ffi::c_char,
                b"AM\0".as_ptr() as *const ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
            );
        }
    } else if style == 3 as ::core::ffi::c_int {
        strftime(
            &raw mut tim as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
            b"%H:%M:%S\0".as_ptr() as *const ::core::ffi::c_char,
            tm as *const tm,
        );
    } else {
        strftime(
            &raw mut tim as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
            b"%H:%M\0".as_ptr() as *const ::core::ffi::c_char,
            tm as *const tm,
        );
    }
    screen_write_clearscreen(&raw mut ctx, 8 as u_int);
    if ((*(*s).grid).sx as size_t)
        < (6 as size_t).wrapping_mul(strlen(&raw mut tim as *mut ::core::ffi::c_char))
        || (*(*s).grid).sy < 6 as u_int
    {
        if (*(*s).grid).sx as size_t >= strlen(&raw mut tim as *mut ::core::ffi::c_char)
            && (*(*s).grid).sy != 0 as u_int
        {
            x = ((*(*s).grid).sx.wrapping_div(2 as u_int) as size_t).wrapping_sub(
                strlen(&raw mut tim as *mut ::core::ffi::c_char).wrapping_div(2 as size_t),
            ) as u_int;
            y = (*(*s).grid).sy.wrapping_div(2 as u_int);
            screen_write_cursormove(
                &raw mut ctx,
                x as ::core::ffi::c_int,
                y as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            );
            memcpy(
                &raw mut gc as *mut ::core::ffi::c_void,
                &raw const grid_default_cell as *const ::core::ffi::c_void,
                ::core::mem::size_of::<grid_cell>(),
            );
            gc.flags = (gc.flags as ::core::ffi::c_int | GRID_FLAG_NOPALETTE) as u_char;
            gc.fg = colour;
            screen_write_puts(&raw mut ctx, &raw mut gc, |out| {
                out.c_str(&raw const tim as *const ::core::ffi::c_char)
            });
        }
        screen_write_stop(&raw mut ctx);
        return;
    }
    x = ((*(*s).grid).sx.wrapping_div(2 as u_int) as size_t)
        .wrapping_sub((3 as size_t).wrapping_mul(strlen(&raw mut tim as *mut ::core::ffi::c_char)))
        as u_int;
    y = (*(*s).grid)
        .sy
        .wrapping_div(2 as u_int)
        .wrapping_sub(3 as u_int);
    memcpy(
        &raw mut gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    gc.flags = (gc.flags as ::core::ffi::c_int | GRID_FLAG_NOPALETTE) as u_char;
    gc.bg = colour;
    gc.fg = colour;
    ptr = &raw mut tim as *mut ::core::ffi::c_char;
    while *ptr as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        's_166: {
            if *ptr as ::core::ffi::c_int >= '0' as ::core::ffi::c_int
                && *ptr as ::core::ffi::c_int <= '9' as ::core::ffi::c_int
            {
                idx = (*ptr as ::core::ffi::c_int - '0' as ::core::ffi::c_int) as u_int;
            } else if *ptr as ::core::ffi::c_int == ':' as ::core::ffi::c_int {
                idx = 10 as u_int;
            } else if *ptr as ::core::ffi::c_int == 'A' as ::core::ffi::c_int {
                idx = 11 as u_int;
            } else if *ptr as ::core::ffi::c_int == 'P' as ::core::ffi::c_int {
                idx = 12 as u_int;
            } else if *ptr as ::core::ffi::c_int == 'M' as ::core::ffi::c_int {
                idx = 13 as u_int;
            } else {
                x = x.wrapping_add(6 as u_int);
                break 's_166;
            }
            j = 0 as u_int;
            while j < 5 as u_int {
                i = 0 as u_int;
                while i < 5 as u_int {
                    screen_write_cursormove(
                        &raw mut ctx,
                        x.wrapping_add(i) as ::core::ffi::c_int,
                        y.wrapping_add(j) as ::core::ffi::c_int,
                        0 as ::core::ffi::c_int,
                    );
                    if window_clock_table[idx as usize][j as usize][i as usize] != 0 {
                        screen_write_putc(&raw mut ctx, &raw mut gc, '#' as u_char);
                    }
                    i = i.wrapping_add(1);
                }
                j = j.wrapping_add(1);
            }
            x = x.wrapping_add(6 as u_int);
        }
        ptr = ptr.offset(1);
    }
    screen_write_stop(&raw mut ctx);
}
