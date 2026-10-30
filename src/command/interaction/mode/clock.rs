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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::cell::CellFlags;
    use crate::platform::time::localtime;
    use crate::ui::mode::clock::clock_mode::WINDOW_CLOCK_MODE;
    use crate::ui::test_support::clock_mode::resize as window_clock_resize;
    use crate::ui::test_support::mode_state::ModeStateScreen;
    use tokio::runtime::{Builder, Runtime};

    fn paused_runtime() -> Runtime {
        let mut builder = Builder::new_current_thread();
        builder
            .enable_time()
            .start_paused(true);
        builder
            .build()
            .unwrap()
    }

    #[test]
    fn small_clock_pins_centered_text_and_undersized_blank_screen() {
        use crate::command::test_support::root::PaneFixture;
        use crate::emulator::test_support::screen_write::row_bytes;
        use crate::platform::TimeLocale;
        use crate::ui::mode::Modes;

        let runtime = paused_runtime();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(0);
        let core = fixture.core();
        let pane = fixture.pane();
        let globals = core
            .mux_borrow()
            .globals();
        globals
            .global_window_options()
            .borrow_mut()
            .set_number(b"clock-mode-style", 1);
        assert!(crate::command::interaction::mode::entry::ModeEntry::new(core.command_borrow()).set_pane(
            pane,
            None,
            &WINDOW_CLOCK_MODE,
            None,
            None,
            None
        ));
        let mode = core
            .ui_borrow()
            .with_pane_ui(pane, |ui| {
                ui.current_mode_id()
                    .unwrap()
            })
            .unwrap();
        Modes::new(core.ui_borrow())
            .with_mode(mode, |context| {
                for width in [4, 5, 11] {
                    let before =
                        localtime(Timestamp::now().as_second()).format_clock(b"%H:%M", TimeLocale::POSIX);
                    window_clock_resize(context, (width, 1));
                    let after =
                        localtime(Timestamp::now().as_second()).format_clock(b"%H:%M", TimeLocale::POSIX);
                    let state = context.state::<ClockMode>();
                    let data = state.borrow();
                    data.read_screen(|screen| {
                        let row: Vec<_> = (0..width)
                            .map(|x| {
                                screen
                                    .grid()
                                    .view_cell(x, 0)
                            })
                            .collect();
                        let text = row_bytes(&row);
                        if width == 4 {
                            assert!(text.is_empty());
                        } else {
                            let prefix = vec![b' '; (width / 2 - 2) as usize];
                            let expected_before = [prefix.as_slice(), before.as_slice()].concat();
                            let expected_after = [prefix.as_slice(), after.as_slice()].concat();
                            assert!(text == expected_before || text == expected_after, "{text:?}");
                            assert!(
                                row[(width / 2 - 2) as usize]
                                    .flags
                                    .contains(CellFlags::NO_PALETTE)
                            );
                        }
                        assert!(
                            !screen
                                .mode()
                                .contains(ScreenMode::CURSOR)
                        );
                    });
                }
            })
            .unwrap();
        crate::server::pane_mode::reset_pane(core.server_borrow(), pane);
    }
}
