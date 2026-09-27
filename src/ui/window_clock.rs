use crate::app::core::CoreHandle;
pub use crate::app::server_client::client;
pub use crate::command::cmd_find::cmd_find_state;
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DueDeadline};
use crate::terminal::colour::{AnsiColour, Colour};
pub use crate::terminal::screen::Screen;
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{
    screen_write_clearscreen, screen_write_cursormove, screen_write_putc, screen_write_puts,
};
use crate::terminal::tty_keys::MouseEvent;
use std::ptr;

use crate::app::log::fatalx;
use crate::command::arguments::Args;
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::format::format_tree;
use crate::format::{format_create_defaults, format_free};
pub use crate::mux::session::session;

use crate::mux::window::{
    WindowMode, WindowModeDescriptor, window_mode_entry, window_mode_state, window_pane_reset_mode,
};
pub use crate::mux::window::{window_pane, winlink};
use crate::terminal::grid::{Cell, CellFlags, grid_default_cell};
use crate::terminal::screen::{ScreenMode, screen_free, screen_init, screen_resize};
use crate::terminal::style::style_apply;

pub use crate::config::key_string::Key;
pub use crate::platform::libc_bindings::{CLOCK_REALTIME, timespec, tm};
use crate::platform::libc_bindings::{
    clock_gettime, gmtime_r, localtime, memcpy, strftime, strlcat, strlen, time,
};
use std::time::Duration;
use tokio::time::Instant;
pub struct ClockMode {
    screen: Screen,
    tim: i64,
    timer_deadline_order: DeadlineDispatchOrder,
    core: CoreHandle,
    owner: DeadlineOwner,
}
pub static window_clock_mode: WindowModeDescriptor =
    WindowModeDescriptor::native(c"clock-mode", None, 0, window_clock_init);
pub static window_clock_table: [[[u8; 5]; 5]; 14] = [
    [[1, 1, 1, 1, 1], [1, 0, 0, 0, 1], [1, 0, 0, 0, 1], [1, 0, 0, 0, 1], [1, 1, 1, 1, 1]],
    [[0, 0, 0, 0, 1], [0, 0, 0, 0, 1], [0, 0, 0, 0, 1], [0, 0, 0, 0, 1], [0, 0, 0, 0, 1]],
    [[1, 1, 1, 1, 1], [0, 0, 0, 0, 1], [1, 1, 1, 1, 1], [1, 0, 0, 0, 0], [1, 1, 1, 1, 1]],
    [[1, 1, 1, 1, 1], [0, 0, 0, 0, 1], [1, 1, 1, 1, 1], [0, 0, 0, 0, 1], [1, 1, 1, 1, 1]],
    [[1, 0, 0, 0, 1], [1, 0, 0, 0, 1], [1, 1, 1, 1, 1], [0, 0, 0, 0, 1], [0, 0, 0, 0, 1]],
    [[1, 1, 1, 1, 1], [1, 0, 0, 0, 0], [1, 1, 1, 1, 1], [0, 0, 0, 0, 1], [1, 1, 1, 1, 1]],
    [[1, 1, 1, 1, 1], [1, 0, 0, 0, 0], [1, 1, 1, 1, 1], [1, 0, 0, 0, 1], [1, 1, 1, 1, 1]],
    [[1, 1, 1, 1, 1], [0, 0, 0, 0, 1], [0, 0, 0, 0, 1], [0, 0, 0, 0, 1], [0, 0, 0, 0, 1]],
    [[1, 1, 1, 1, 1], [1, 0, 0, 0, 1], [1, 1, 1, 1, 1], [1, 0, 0, 0, 1], [1, 1, 1, 1, 1]],
    [[1, 1, 1, 1, 1], [1, 0, 0, 0, 1], [1, 1, 1, 1, 1], [0, 0, 0, 0, 1], [1, 1, 1, 1, 1]],
    [[0, 0, 0, 0, 0], [0, 0, 1, 0, 0], [0, 0, 0, 0, 0], [0, 0, 1, 0, 0], [0, 0, 0, 0, 0]],
    [[1, 1, 1, 1, 1], [1, 0, 0, 0, 1], [1, 1, 1, 1, 1], [1, 0, 0, 0, 1], [1, 0, 0, 0, 1]],
    [[1, 1, 1, 1, 1], [1, 0, 0, 0, 1], [1, 1, 1, 1, 1], [1, 0, 0, 0, 0], [1, 0, 0, 0, 0]],
    [[1, 0, 0, 0, 1], [1, 1, 0, 1, 1], [1, 0, 1, 0, 1], [1, 0, 0, 0, 1], [1, 0, 0, 0, 1]],
];
unsafe fn window_clock_start_timer(data: *mut ClockMode) {
    let mut ts: timespec = timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    clock_gettime(CLOCK_REALTIME, &raw mut ts);
    // Nanoseconds until the next second, in microseconds. A clock stepped backwards yields a
    // non-positive delay, which C clamps to one second.
    let mut delay = 1_000_000 - ts.tv_nsec / 1000;
    if delay <= 0 {
        delay = 1_000_000;
    }
    let delay_micros = delay as u64;
    (*data)
        .core
        .try_arm(
            (*data).owner,
            DeadlineKind::WindowClock,
            (*data).timer_deadline_order,
            Instant::now() + Duration::from_micros(delay_micros),
        )
        .unwrap_or_else(|_| {
            fatalx(
                b"out of memory\0"
                    .as_ptr()
                    .cast(),
            )
        });
}
unsafe fn window_clock_deadline_owner(wme: *mut window_mode_entry) -> (CoreHandle, DeadlineOwner) {
    let wp = (*wme).pane();
    let core = (*wp)
        .model
        .expect("clock mode pane has no core owner");
    let pane = (*wp)
        .key
        .expect("clock mode pane has no model key");
    let instance = (*wme)
        .instance
        .expect("clock mode has no instance identity");
    (
        core,
        DeadlineOwner::UiMode {
            pane,
            instance,
        },
    )
}
pub(crate) unsafe fn window_clock_handle_deadline(mut wme: *mut window_mode_entry, due: DueDeadline) {
    let (_, owner) = window_clock_deadline_owner(wme);
    if due.owner != owner || due.kind != DeadlineKind::WindowClock {
        return;
    }
    let mut wp: *mut window_pane = (*wme).pane();
    let data = window_mode_state::<ClockMode>(wme);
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
        tm_zone: ptr::null(),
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
        tm_zone: ptr::null(),
    };
    let mut t: i64 = 0;
    t = time(ptr::null_mut());
    gmtime_r(&raw mut t, &raw mut now);
    gmtime_r(&raw mut (*data).tim, &raw mut then);
    if now.tm_sec != then.tm_sec {
        (*data).tim = t;
        window_clock_draw_screen(wme, data);
        (*wp)
            .flags
            .insert(crate::mux::window::PaneFlags::REDRAW);
    }
    window_clock_start_timer(data);
}
unsafe fn window_clock_init(
    mut wme: *mut window_mode_entry,
    _item: *mut cmdq_item,
    _fs: *const cmd_find_state,
    _args: *mut Args,
) -> (Box<dyn WindowMode>, *mut Screen) {
    let mut wp: *mut window_pane = (*wme).pane();
    let (core, owner) = window_clock_deadline_owner(wme);
    let deadline_order = core
        .allocate_deadline_order()
        .unwrap_or_else(|_| {
            fatalx(
                b"out of memory\0"
                    .as_ptr()
                    .cast(),
            )
        });
    let mut data = Box::new(ClockMode {
        screen: Screen::default(),
        tim: time(ptr::null_mut()),
        timer_deadline_order: deadline_order,
        core,
        owner,
    });
    window_clock_start_timer(&raw mut *data);
    let s = &raw mut data.screen;
    let pane = &*wp;
    let base_screen = &pane.base;
    let base_grid = &*base_screen.grid;
    screen_init(s, base_grid.width, base_grid.height, 0 as u32);
    (*s).mode
        .remove(ScreenMode::CURSOR);
    // Format creation can query this entry before its initializer returns.
    (*wme).state = Some(data);
    let data = window_mode_state::<ClockMode>(wme);
    window_clock_draw_screen(wme, data);
    (
        (*wme)
            .state
            .take()
            .expect("initialized clock state"),
        s,
    )
}
impl WindowMode for ClockMode {
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    unsafe fn free(&mut self, _entry: *mut window_mode_entry) {
        self.core
            .remove_deadline_owner(self.owner);
        screen_free(&raw mut self.screen);
    }

    unsafe fn resize(&mut self, entry: *mut window_mode_entry, sx: u32, sy: u32) {
        screen_resize(&raw mut self.screen, sx, sy, false);
        window_clock_draw_screen(entry, self);
    }

    unsafe fn key(
        &mut self,
        entry: *mut window_mode_entry,
        _client: *mut client,
        _session: *mut session,
        _winlink: *mut winlink,
        _key: Key,
        _mouse: *mut MouseEvent,
    ) {
        window_pane_reset_mode((*entry).pane());
    }
}

unsafe fn window_clock_draw_screen(mut wme: *mut window_mode_entry, data: *mut ClockMode) {
    let mut wp: *mut window_pane = (*wme).pane();
    let pane = &*wp;
    let window_pointer = pane.window();
    let window = &*window_pointer;
    let mut ctx: ScreenWriter = ScreenWriter::default();
    let mut colour: Colour = Colour::Basic(AnsiColour::Black);
    let mut style: i32 = 0;
    let mut s: *mut Screen = &raw mut (*data).screen;
    let mut gc: Cell = Cell::default();
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut tim: [::core::ffi::c_char; 64] = [0; 64];
    let mut ptr: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut t: i64 = 0;
    let mut tm: *mut tm = ptr::null_mut();
    let mut i: u32 = 0;
    let mut j: u32 = 0;
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut idx: u32 = 0;
    ft = format_create_defaults(
        pane.model
            .expect("clock mode pane has no core owner"),
        ptr::null_mut(),
        ptr::null_mut(),
        ptr::null_mut(),
        ptr::null_mut(),
        wp,
    );
    style_apply(
        &raw mut gc,
        window.options,
        b"clock-mode-colour\0"
            .as_ptr()
            .cast(),
        ft,
    );
    format_free(ft);
    colour = gc.foreground;
    // SAFETY: the window owns its option store for the duration of this draw.
    let options = &mut *window.options;
    style = options.number(b"clock-mode-style") as i32;
    ctx = ScreenWriter::start(s);
    t = time(ptr::null_mut());
    tm = localtime(&raw mut t) as *mut tm;
    if style == 0 as i32 || style == 2 as i32 {
        if style == 2 as i32 {
            strftime(
                &raw mut tim as *mut ::core::ffi::c_char,
                size_of::<[::core::ffi::c_char; 64]>(),
                b"%l:%M:%S \0".as_ptr() as *const ::core::ffi::c_char,
                localtime(&raw mut t),
            );
        } else {
            strftime(
                &raw mut tim as *mut ::core::ffi::c_char,
                size_of::<[::core::ffi::c_char; 64]>(),
                b"%l:%M \0".as_ptr() as *const ::core::ffi::c_char,
                localtime(&raw mut t),
            );
        }
        if (*tm).tm_hour >= 12 as i32 {
            strlcat(
                &raw mut tim as *mut ::core::ffi::c_char,
                b"PM\0".as_ptr() as *const ::core::ffi::c_char,
                size_of::<[::core::ffi::c_char; 64]>(),
            );
        } else {
            strlcat(
                &raw mut tim as *mut ::core::ffi::c_char,
                b"AM\0".as_ptr() as *const ::core::ffi::c_char,
                size_of::<[::core::ffi::c_char; 64]>(),
            );
        }
    } else if style == 3 as i32 {
        strftime(
            &raw mut tim as *mut ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 64]>(),
            b"%H:%M:%S\0".as_ptr() as *const ::core::ffi::c_char,
            tm as *const tm,
        );
    } else {
        strftime(
            &raw mut tim as *mut ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 64]>(),
            b"%H:%M\0".as_ptr() as *const ::core::ffi::c_char,
            tm as *const tm,
        );
    }
    screen_write_clearscreen(&raw mut ctx, Colour::Default);
    let text_columns = strlen(&raw mut tim as *mut ::core::ffi::c_char) as u32;
    let screen = &*s;
    let grid = &*screen.grid;
    let width = grid.width;
    let height = grid.height;
    if width < 6 * text_columns || height < 6 {
        if width >= text_columns && height != 0 {
            let column = width / 2 - text_columns / 2;
            screen_write_cursormove(&raw mut ctx, Some(column), Some(height / 2), false);
            memcpy(
                &raw mut gc as *mut ::core::ffi::c_void,
                &raw const grid_default_cell as *const ::core::ffi::c_void,
                size_of::<Cell>(),
            );
            gc.flags
                .insert(CellFlags::NO_PALETTE);
            gc.foreground = colour;
            screen_write_puts(&raw mut ctx, &raw mut gc, |out| {
                out.c_str(&raw const tim as *const ::core::ffi::c_char)
            });
        }
        ctx.finish();
        return;
    }
    x = width / 2 - 3 * text_columns;
    y = height / 2 - 3;
    memcpy(
        &raw mut gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        size_of::<Cell>(),
    );
    gc.flags
        .insert(CellFlags::NO_PALETTE);
    gc.background = colour;
    gc.foreground = colour;
    ptr = &raw mut tim as *mut ::core::ffi::c_char;
    while *ptr as i32 != '\0' as i32 {
        's_166: {
            if *ptr as i32 >= '0' as i32 && *ptr as i32 <= '9' as i32 {
                idx = (*ptr as i32 - '0' as i32) as u32;
            } else if *ptr as i32 == ':' as i32 {
                idx = 10 as u32;
            } else if *ptr as i32 == 'A' as i32 {
                idx = 11 as u32;
            } else if *ptr as i32 == 'P' as i32 {
                idx = 12 as u32;
            } else if *ptr as i32 == 'M' as i32 {
                idx = 13 as u32;
            } else {
                x += 6;
                break 's_166;
            }
            j = 0 as u32;
            while j < 5 as u32 {
                i = 0 as u32;
                while i < 5 as u32 {
                    screen_write_cursormove(&raw mut ctx, Some(x + i), Some(y + j), false);
                    if window_clock_table[idx as usize][j as usize][i as usize] != 0 {
                        screen_write_putc(&raw mut ctx, &raw mut gc, '#' as u8);
                    }
                    i += 1;
                }
                j += 1;
            }
            x += 6;
        }
        ptr = ptr.offset(1);
    }
    ctx.finish();
}
