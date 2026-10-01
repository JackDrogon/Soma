use crate::app::core::CoreState;
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DueDeadline};
use crate::terminal::colour::Colour;
pub use crate::terminal::screen::Screen;
pub use crate::terminal::screen_write::ScreenWriter;

pub use crate::format::FormatTree;

use crate::config::options::number as option_number;
use crate::mux::window::{
    ModeCtx, ModeId, ModeInitArgs, ModeKeyArgs, ModeStateScreen, WindowModeDescriptor, window_pane_reset_mode,
};
use crate::terminal::grid::{Cell, CellFlags, grid_default_cell};
use crate::terminal::screen::ScreenMode;
use crate::terminal::style::style_apply;

use crate::platform::time::{gmtime, localtime, strftime};
use rustix::time::{ClockId, clock_gettime};
use std::time::Duration;
use tokio::time::Instant;
pub struct ClockMode {
    screen: Screen,
    tim: i64,
    timer_deadline_order: DeadlineDispatchOrder,
    owner: DeadlineOwner,
}
impl ModeStateScreen for ClockMode {
    fn lend_screen(&self, read: &mut dyn FnMut(&Screen)) {
        read(&self.screen);
    }

    fn lend_screen_mut(&mut self, write: &mut dyn FnMut(&mut Screen)) {
        write(&mut self.screen);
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
pub(crate) fn window_clock_handle_deadline(core: &CoreState, id: ModeId, due: DueDeadline) {
    if due.owner != id.deadline_owner() || due.kind != DeadlineKind::WindowClock {
        return;
    }
    core.modes()
        .with_mode(id, window_clock_dispatch_deadline);
}

fn window_clock_dispatch_deadline(context: &mut ModeCtx<'_>) {
    let timestamp = clock_gettime(ClockId::Realtime).tv_sec;
    let previous_time = context
        .state::<ClockMode>()
        .borrow()
        .tim;
    if gmtime(timestamp).second() != gmtime(previous_time).second() {
        context
            .state::<ClockMode>()
            .borrow_mut()
            .tim = timestamp;
        window_clock_draw_screen(context);
        context
            .core()
            .with_registry_mut(|registry| {
                registry
                    .pane_mut(context.pane_key())
                    .expect("clock pane")
                    .flags
                    .insert(crate::mux::window::PaneFlags::REDRAW);
            });
    }
    let time = clock_gettime(ClockId::Realtime);
    let state = context.state::<ClockMode>();
    let data = state.borrow();
    data.arm_timer(context.core(), time.tv_nsec);
}
fn window_clock_init(context: &mut ModeCtx<'_>, _arguments: ModeInitArgs<'_>) -> bool {
    let core = context.core();
    let (_, owner) = context.deadline_owner();
    let deadline_order = core
        .allocate_deadline_order()
        .unwrap_or_else(|_| crate::fatalx!("out of memory"));
    let mut data = ClockMode {
        screen: Screen::default(),
        tim: clock_gettime(ClockId::Realtime).tv_sec,
        timer_deadline_order: deadline_order,
        owner,
    };
    let screen = &mut data.screen;
    let (width, height) = core.with_registry(|registry| {
        let pane = registry
            .pane(context.pane_key())
            .expect("clock pane");
        let grid = pane
            .base()
            .grid();
        (grid.width, grid.height)
    });
    screen.init(core, width, height, 0);
    screen
        .mode
        .remove(ScreenMode::CURSOR);
    // Format creation can query this entry before its initializer returns.
    let state = context.install_state(data, false);
    let time = clock_gettime(ClockId::Realtime);
    state
        .borrow()
        .arm_timer(core, time.tv_nsec);
    window_clock_draw_screen(context);
    true
}

fn window_clock_teardown(context: &mut ModeCtx<'_>, _args: ()) {
    let state = context.state::<ClockMode>();
    let mut data = state.borrow_mut();
    context
        .core()
        .remove_deadline_owner(data.owner);
    data.screen
        .free();
}

fn window_clock_resize(context: &mut ModeCtx<'_>, (sx, sy): (u32, u32)) {
    {
        let state = context.state::<ClockMode>();
        state
            .borrow_mut()
            .screen
            .resize(sx, sy, false);
    }
    window_clock_draw_screen(context);
}

fn window_clock_key(context: &mut ModeCtx<'_>, _arguments: ModeKeyArgs<'_>) {
    window_pane_reset_mode(context.core(), context.pane_key());
}

fn window_clock_draw_screen(context: &mut ModeCtx<'_>) {
    let core = context.core();
    let owner = context.window_owner();
    let mut gc: Cell = Cell::default();
    let mut ft = FormatTree::new_with_defaults(core, None, None, None, None, Some(context.pane_key()));
    style_apply(&mut gc, core.options(owner), b"clock-mode-colour", Some(&mut ft));
    let colour = gc.foreground;
    let style = option_number(core, owner, b"clock-mode-style") as i32;

    let state = context.state::<ClockMode>();
    let mut data = state.borrow_mut();
    let mut ctx = ScreenWriter::start(core, &mut data.screen);
    let calendar = localtime(clock_gettime(ClockId::Realtime).tv_sec);
    let format = match style {
        0 => c"%l:%M ",
        2 => c"%l:%M:%S ",
        3 => c"%H:%M:%S",
        _ => c"%H:%M",
    };
    let mut text = strftime(format, &calendar);
    if style == 0 || style == 2 {
        text.extend_from_slice(if calendar.hour() >= 12 { b"PM" } else { b"AM" });
    }
    ctx.clear_screen(Colour::Default);
    let text_columns = text.len() as u32;
    let (width, height) = {
        let grid = ctx
            .screen
            .grid();
        (grid.width, grid.height)
    };
    if width < 6 * text_columns || height < 6 {
        if width >= text_columns && height != 0 {
            let column = width / 2 - text_columns / 2;
            ctx.cursor_move(Some(column), Some(height / 2), false);
            gc = grid_default_cell;
            gc.flags
                .insert(CellFlags::NO_PALETTE);
            gc.foreground = colour;
            ctx.puts(&gc, |out| out.bytes(&text));
        }
        ctx.finish();
        return;
    }
    let mut x = width / 2 - 3 * text_columns;
    let y = height / 2 - 3;
    gc = grid_default_cell;
    gc.flags
        .insert(CellFlags::NO_PALETTE);
    gc.background = colour;
    gc.foreground = colour;
    for byte in text {
        let glyph = match byte {
            b'0'..=b'9' => Some(usize::from(byte - b'0')),
            b':' => Some(10),
            b'A' => Some(11),
            b'P' => Some(12),
            b'M' => Some(13),
            _ => None,
        };
        if let Some(glyph) = glyph {
            for (row, cells) in window_clock_table[glyph]
                .iter()
                .enumerate()
            {
                for (column, &cell) in cells
                    .iter()
                    .enumerate()
                {
                    ctx.cursor_move(Some(x + column as u32), Some(y + row as u32), false);
                    if cell != 0 {
                        ctx.put_char(&gc, b'#');
                    }
                }
            }
        }
        x += 6;
    }
    ctx.finish();
}
