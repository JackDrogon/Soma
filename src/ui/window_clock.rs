use crate::app::core::{CoreHandle, CoreState};
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DueDeadline};
use crate::terminal::colour::{AnsiColour, Colour};
pub use crate::terminal::screen::Screen;
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{
    screen_write_clearscreen, screen_write_cursormove, screen_write_putc, screen_write_puts,
};
use std::ptr;

pub use crate::format::FormatTree;

use crate::config::options::number as option_number;
use crate::mux::window::{
    ModeCtx, ModeId, ModeInitArgs, ModeKeyArgs, ModeStateScreen, WindowModeDescriptor, window_pane_reset_mode,
};
use crate::terminal::grid::{Cell, CellFlags, grid_default_cell};
use crate::terminal::screen::ScreenMode;
use crate::terminal::style::style_apply;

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
impl ModeStateScreen for ClockMode {
    fn mode_screen(&mut self) -> ptr::NonNull<Screen> {
        ptr::NonNull::from(&mut self.screen)
    }
}
impl ClockMode {
    fn arm_timer(&self, core: &CoreState, nanoseconds: i64) {
        // Nanoseconds until the next second, in microseconds. A clock stepped backwards yields a
        // non-positive delay, which C clamps to one second.
        let mut delay = 1_000_000 - nanoseconds / 1000;
        if delay <= 0 {
            delay = 1_000_000;
        }
        let delay_micros = delay as u64;
        core.try_arm(
            self.owner,
            DeadlineKind::WindowClock,
            self.timer_deadline_order,
            Instant::now() + Duration::from_micros(delay_micros),
        )
        .unwrap_or_else(|_| crate::fatalx!("out of memory"));
    }
}
pub static window_clock_mode: WindowModeDescriptor = {
    let mut descriptor =
        WindowModeDescriptor::native(c"clock-mode", None, 0, window_clock_init, window_clock_teardown);
    descriptor.resize = Some(window_clock_resize);
    descriptor.key = Some(window_clock_key);
    descriptor
};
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
pub(crate) unsafe fn window_clock_handle_deadline(core: &CoreState, id: ModeId, due: DueDeadline) {
    if due.owner != id.deadline_owner() || due.kind != DeadlineKind::WindowClock {
        return;
    }
    core.with_mode(id, |context| window_clock_dispatch_deadline(context));
}

unsafe fn window_clock_dispatch_deadline(context: &mut ModeCtx<'_>) {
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
    let mut t = time(ptr::null_mut());
    gmtime_r(&raw mut t, &raw mut now);
    let previous_time = context
        .state::<ClockMode>()
        .borrow()
        .tim;
    gmtime_r(&raw const previous_time, &raw mut then);
    if now.tm_sec != then.tm_sec {
        context
            .state::<ClockMode>()
            .borrow_mut()
            .tim = t;
        window_clock_draw_screen(context);
        let pane = &mut *context.pane();
        pane.flags
            .insert(crate::mux::window::PaneFlags::REDRAW);
    }
    let mut ts = timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    clock_gettime(CLOCK_REALTIME, &raw mut ts);
    let state = context.state::<ClockMode>();
    let data = state.borrow();
    data.arm_timer(
        data.core
            .state(),
        ts.tv_nsec,
    );
}
unsafe fn window_clock_init(context: &mut ModeCtx<'_>, _arguments: ModeInitArgs<'_>) -> bool {
    let pane_pointer = context.pane();
    let (core, owner) = context.deadline_owner();
    let deadline_order = core
        .allocate_deadline_order()
        .unwrap_or_else(|_| crate::fatalx!("out of memory"));
    let mut data = ClockMode {
        screen: Screen::default(),
        tim: time(ptr::null_mut()),
        timer_deadline_order: deadline_order,
        core,
        owner,
    };
    let screen = &mut data.screen;
    let pane = &*pane_pointer;
    let base_screen = &pane.base;
    let base_grid = base_screen.grid();
    screen.init(base_grid.width, base_grid.height, 0 as u32);
    screen
        .mode
        .remove(ScreenMode::CURSOR);
    // Format creation can query this entry before its initializer returns.
    let state = context.install_state(data, false);
    let mut ts = timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    clock_gettime(CLOCK_REALTIME, &raw mut ts);
    state
        .borrow()
        .arm_timer(core.state(), ts.tv_nsec);
    window_clock_draw_screen(context);
    true
}

unsafe fn window_clock_teardown(context: &mut ModeCtx<'_>, _args: ()) {
    let state = context.state::<ClockMode>();
    let mut data = state.borrow_mut();
    data.core
        .remove_deadline_owner(data.owner);
    data.screen
        .free();
}

unsafe fn window_clock_resize(context: &mut ModeCtx<'_>, (sx, sy): (u32, u32)) {
    {
        let state = context.state::<ClockMode>();
        state
            .borrow_mut()
            .screen
            .resize(sx, sy, false);
    }
    window_clock_draw_screen(context);
}

unsafe fn window_clock_key(context: &mut ModeCtx<'_>, _arguments: ModeKeyArgs<'_>) {
    window_pane_reset_mode(context.pane());
}

unsafe fn window_clock_draw_screen(context: &mut ModeCtx<'_>) {
    let pane_pointer = context.pane();
    let pane = &*pane_pointer;
    let window_pointer = pane.window();
    let window = &*window_pointer;
    let mut colour: Colour = Colour::Basic(AnsiColour::Black);
    let mut style: i32 = 0;
    let mut gc: Cell = Cell::default();
    let mut tim: [::core::ffi::c_char; 64] = [0; 64];
    let mut ptr: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut t: i64 = 0;
    let mut tm: *mut tm = ptr::null_mut();
    let mut i: u32 = 0;
    let mut j: u32 = 0;
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut idx: u32 = 0;
    let model = pane.model();
    let mut ft = FormatTree::new_with_defaults(
        model,
        None,
        ptr::null_mut(),
        ptr::null_mut(),
        ptr::null_mut(),
        pane_pointer,
    );
    style_apply(
        &mut gc,
        model
            .state()
            .options(window.option_owner()),
        b"clock-mode-colour\0"
            .as_ptr()
            .cast(),
        ptr::from_mut(&mut *ft),
    );
    colour = gc.foreground;
    style = option_number(model.state(), window.option_owner(), b"clock-mode-style") as i32;

    let state = context.state::<ClockMode>();
    let mut data = state.borrow_mut();
    let mut ctx = ScreenWriter::start(&mut data.screen);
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
    screen_write_clearscreen(&mut ctx, Colour::Default);
    let text_columns = strlen(&raw mut tim as *mut ::core::ffi::c_char) as u32;
    let (width, height) = {
        let grid = ctx
            .screen
            .grid();
        (grid.width, grid.height)
    };
    if width < 6 * text_columns || height < 6 {
        if width >= text_columns && height != 0 {
            let column = width / 2 - text_columns / 2;
            screen_write_cursormove(&mut ctx, Some(column), Some(height / 2), false);
            memcpy(
                &raw mut gc as *mut ::core::ffi::c_void,
                &raw const grid_default_cell as *const ::core::ffi::c_void,
                size_of::<Cell>(),
            );
            gc.flags
                .insert(CellFlags::NO_PALETTE);
            gc.foreground = colour;
            screen_write_puts(&mut ctx, &raw mut gc, |out| {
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
                    screen_write_cursormove(&mut ctx, Some(x + i), Some(y + j), false);
                    if window_clock_table[idx as usize][j as usize][i as usize] != 0 {
                        screen_write_putc(&mut ctx, &raw mut gc, '#' as u8);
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
