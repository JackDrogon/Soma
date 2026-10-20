use crate::command::CommandBorrow;
use crate::emulator::screen::ScreenMode;
use crate::server::pane_mode::reset_pane;
use crate::ui::mode::ModeCtx;
use crate::ui::mode::clock::clock_mode::{ClockMode, window_clock_draw_screen};
use crate::ui::mode::descriptor::{ModeInitArgs, ModeKeyArgs};
use jiff::Timestamp;

/// Installs a pane-sized cursorless clock, arms its timer and draws the initial time.
/// Port of `window_clock_init()`; installs state before drawing because formats can
/// query the mode during initialization. Returns true after installation.
pub(crate) fn window_clock_init(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    _arguments: ModeInitArgs<'_>,
) -> bool {
    // Step 1: allocate the deadline identity and a cursorless screen sized to the pane.
    let mux = command.mux();
    let (_, owner) = context.deadline_owner();
    let deadlines = mux.deadlines();
    let deadline_order = deadlines.new_deadline_order();
    let mut data = ClockMode::new(Some(Box::default()), Timestamp::now().as_second(), deadline_order, owner);
    let screen = data.screen_mut();
    let (width, height) = mux
        .screens()
        .with_pane(context.pane_key(), |pane| {
            let grid = pane
                .base()
                .grid();
            (grid.width(), grid.height())
        })
        .expect("clock pane screens are registered");
    screen.init(
        context
            .input()
            .screen_resources(),
        width,
        height,
        0,
    );
    screen.remove_mode(ScreenMode::CURSOR);
    // Step 2: install, then arm and draw; format creation can query this entry before init returns.
    let state = context.install_state(data, false);
    let time = Timestamp::now();
    ClockMode::arm_timer(
        deadlines,
        state
            .borrow()
            .timer_deadline_order(),
        context.id(),
        i64::from(time.subsec_nanosecond()),
    );
    window_clock_draw_screen(context);
    true
}

/// Leaves clock mode on any dispatched key, restoring the pane's underlying mode.
/// Port of `window_clock_key()`.
pub(crate) fn window_clock_key(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    _arguments: ModeKeyArgs<'_>,
) {
    reset_pane(command.server(), context.pane_key());
}
