use super::glyphs::WINDOW_CLOCK_TABLE;
use crate::emulator::screen::Screen;
use crate::emulator::screen_write::ScreenWriter;
use crate::kernel::colour::Colour;
use crate::runtime::deadline_state::DeadlineState;
use crate::runtime::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DueDeadline};
use crate::ui::UiBorrow;
use crate::ui::mode::panes::WindowPanesFlags;

use crate::format::{FormatFlags, FormatTag, FormatTree};

use crate::format::style_options::apply_style;
use crate::kernel::cell::{Cell, CellFlags, GRID_DEFAULT_CELL};
use crate::ui::mode::{ModeCtx, ModeKind, descriptor::WindowModeDescriptor, id::ModeId, state::ModeStateScreen};

use crate::platform::time::{gmtime, localtime};
use crate::platform::{Calendar, TimeLocale};
use jiff::Timestamp;
use std::time::Duration;
use tokio::time::Instant;
/// Cursorless clock screen and the deadline identity owned by one installed mode.
/// Mirrors `struct window_clock_mode_data`; teardown removes all deadlines for its
/// owner before freeing the screen, whose slot is empty only during writer transfer.
pub struct ClockMode {
    /// Cursorless pane-sized screen; `None` only while a writer holds it.
    screen: Option<Box<Screen>>,
    /// Last rendered timer sample in Unix seconds, compared by second-of-minute on each tick.
    tim: i64,
    /// Dispatch order fixed at initialization and reused by every rearm.
    timer_deadline_order: DeadlineDispatchOrder,
    /// Deadline owner whose registrations teardown removes.
    owner: DeadlineOwner,
}
impl ModeStateScreen for ClockMode {
    /// Lends the present clock screen; the reader must not re-enter mode state.
    fn read_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R {
        read(
            self.screen
                .as_deref()
                .expect("mode screen is with its writer"),
        )
    }

    /// Exposes the screen slot for writer transfer; `None` means a writer owns the screen.
    fn with_screen_slot<R>(&mut self, access: impl FnOnce(&mut Option<Box<Screen>>) -> R) -> R {
        access(&mut self.screen)
    }
}
impl ClockMode {
    /// Creates clock state with its screen slot, sampled time and deadline identity.
    pub fn new(
        screen: Option<Box<Screen>>,
        tim: i64,
        timer_deadline_order: DeadlineDispatchOrder,
        owner: DeadlineOwner,
    ) -> Self {
        Self {
            screen,
            tim,
            timer_deadline_order,
            owner,
        }
    }

    /// Returns the dispatch order retained for every rearm of this mode's timer.
    pub fn timer_deadline_order(&self) -> DeadlineDispatchOrder {
        self.timer_deadline_order
    }

    /// Borrows the clock screen when no writer has taken it from its slot.
    pub fn screen_mut(&mut self) -> &mut Screen {
        self.screen
            .as_deref_mut()
            .expect("mode screen is with its writer")
    }

    /// Arms this mode's deadline for the next wall-clock second using a monotonic delay.
    /// Port of `window_clock_start_timer()`; the supplied subsecond nanoseconds
    /// determine the microsecond delay, with nonpositive delays clamped to one second.
    pub fn arm_timer(deadlines: &DeadlineState, order: DeadlineDispatchOrder, id: ModeId, nanoseconds: i64) {
        // Nanoseconds until the next second, in microseconds. A clock stepped backwards yields a
        // non-positive delay, which C clamps to one second.
        let mut delay = 1_000_000 - nanoseconds / 1000;
        if delay <= 0 {
            delay = 1_000_000;
        }
        let delay_micros = delay as u64;
        let at = Instant::now() + Duration::from_micros(delay_micros);
        deadlines
            .records()
            .borrow_mut()
            .register(id.deadline_owner(), DeadlineKind::WindowClock, order, at);
    }
}
pub static WINDOW_CLOCK_MODE: WindowModeDescriptor =
    WindowModeDescriptor::new(ModeKind::Clock, c"clock-mode", WindowPanesFlags::empty());
/// Routes a clock deadline only when its kind and owner match this exact mode identity.
/// Removed modes and mismatched deadlines are ignored without touching a replacement mode.
pub fn window_clock_handle_deadline(ui: UiBorrow<'_>, id: ModeId, due: DueDeadline) {
    if due.owner != id.deadline_owner() || due.kind != DeadlineKind::WindowClock {
        return;
    }
    crate::ui::mode::Modes::new(ui).with_mode(id, window_clock_dispatch_deadline);
}

/// Redraws and marks the pane when the wall-clock second-of-minute changed, then rearms the timer.
/// Port of `window_clock_timer_callback()`; releases the state borrow before format-driven drawing.
fn window_clock_dispatch_deadline(context: &mut ModeCtx<'_>) {
    let timestamp = Timestamp::now().as_second();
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
        let mux = context
            .ui()
            .mux();
        mux.screens()
            .mark_redraw(context.pane_key());
    }
    let time = Timestamp::now();
    let state = context.state::<ClockMode>();
    let data = state.borrow();
    ClockMode::arm_timer(
        context
            .ui()
            .mux()
            .deadlines(),
        data.timer_deadline_order,
        context.id(),
        i64::from(time.subsec_nanosecond()),
    );
}
/// Cancels all deadlines owned by this mode before freeing its screen.
/// Port of `window_clock_free()`.
pub(in crate::ui::mode) fn window_clock_teardown(context: &mut ModeCtx<'_>) {
    let state = context.state::<ClockMode>();
    let mut data = state.borrow_mut();
    let mux = context
        .ui()
        .mux();
    mux.deadlines()
        .remove_owner(data.owner);
    data.screen_mut()
        .free();
}

/// Resizes the clock screen, releases its borrow, then redraws using current time/options.
/// Port of `window_clock_resize()`.
pub(in crate::ui::mode) fn window_clock_resize(context: &mut ModeCtx<'_>, (sx, sy): (u32, u32)) {
    {
        let state = context.state::<ClockMode>();
        state
            .borrow_mut()
            .screen_mut()
            .resize(sx, sy, false);
    }
    window_clock_draw_screen(context);
}

/// Clears and draws local time with configured clock style/colour, using block glyphs when they fit.
/// Port of `window_clock_draw_screen()`; expands style before borrowing mode state,
/// falls back to centered text in smaller panes and leaves undersized panes blank.
pub fn window_clock_draw_screen(context: &mut ModeCtx<'_>) {
    // Step 1: expand live style before borrowing mode state, because formats may query the mode.
    let input = context.input();
    let owner = context.window_owner();
    let mut gc: Cell = Cell::default();
    let mut ft =
        FormatTree::new_with_defaults(input.formats(), None, None, None, None, Some(context.pane_key()));
    apply_style(&mut gc, input.options(owner), b"clock-mode-colour", Some(&mut ft), || {
        FormatTree::new_no_jobs(input.formats(), None, None, FormatTag::None, FormatFlags::NO_JOBS)
    });
    let colour = gc.foreground;
    let style = input
        .options(owner)
        .number(b"clock-mode-style") as i32;

    // Step 2: sample time only after starting the writer, then choose the fitting representation.
    let state = context.state::<ClockMode>();
    let mut data = state.borrow_mut();
    let mut ctx = ScreenWriter::start(input.writer(), data.screen_mut());
    let calendar = localtime(Timestamp::now().as_second());
    let text = window_clock_text(calendar, *input.time_locale(), style);
    window_clock_render(&mut ctx, &text, colour);
    ctx.finish();
}

/// Formats one already sampled calendar without reading time, options or mode state.
/// Twelve-hour styles append the fixed AM/PM suffix used by `window_clock_draw_screen()`.
fn window_clock_text(calendar: Calendar, locale: TimeLocale, style: i32) -> Vec<u8> {
    let format = match style {
        0 => c"%l:%M ",
        2 => c"%l:%M:%S ",
        3 => c"%H:%M:%S",
        _ => c"%H:%M",
    };
    let mut text = calendar.format_clock(format.to_bytes(), locale);
    if style == 0 || style == 2 {
        text.extend_from_slice(if calendar.hour() >= 12 { b"PM" } else { b"AM" });
    }
    text
}

/// Clears and fits prepared clock bytes, leaving undersized screens blank and smaller panes in text mode.
/// Writer ownership stays with the controller so it can sample time after writer start, as in C.
fn window_clock_render(ctx: &mut ScreenWriter<'_>, text: &[u8], colour: Colour) {
    ctx.clear_screen(Colour::Default);
    let text_columns = text.len() as u32;
    let (width, height) = {
        let grid = ctx
            .screen()
            .grid();
        (grid.width(), grid.height())
    };
    if width < 6 * text_columns || height < 6 {
        if width >= text_columns && height != 0 {
            let column = width / 2 - text_columns / 2;
            ctx.cursor_move(Some(column), Some(height / 2), false);
            let mut gc = GRID_DEFAULT_CELL;
            gc.flags
                .insert(CellFlags::NO_PALETTE);
            gc.foreground = colour;
            ctx.puts(&gc, |out| out.bytes(text));
        }
        return;
    }
    window_clock_draw_glyphs(ctx, text, colour, width, height);
}

/// Draws the large-glyph phase of `window_clock_draw_screen()` without allocating or changing writer ownership.
/// The caller has established a six-cell-wide slot per byte and at least six screen rows.
fn window_clock_draw_glyphs(ctx: &mut ScreenWriter<'_>, text: &[u8], colour: Colour, width: u32, height: u32) {
    let mut x = width / 2 - 3 * text.len() as u32;
    let y = height / 2 - 3;
    let mut gc = GRID_DEFAULT_CELL;
    gc.flags
        .insert(CellFlags::NO_PALETTE);
    gc.background = colour;
    gc.foreground = colour;
    for &byte in text {
        let glyph = match byte {
            b'0'..=b'9' => Some(usize::from(byte - b'0')),
            b':' => Some(10),
            b'A' => Some(11),
            b'P' => Some(12),
            b'M' => Some(13),
            _ => None,
        };
        let Some(glyph) = glyph else {
            x += 6;
            continue;
        };
        for (row, cells) in WINDOW_CLOCK_TABLE[glyph]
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
        x += 6;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emulator::screen::ScreenMode;
    use crate::kernel::model_key::PaneKey;
    use crate::kernel::slots::GenerationalKey;
    use crate::runtime::ModeInstance;
    use std::rc::Rc;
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

    fn mode(instance: u64) -> ModeId {
        ModeId::new(PaneKey::from_parts(1, 1).unwrap(), ModeInstance::new(instance).unwrap())
    }

    #[test]
    fn glyphs_pin_blank_slots_colon_pixels_and_palette_bypass() {
        use crate::emulator::test_support::screen_write::{render, row_bytes};
        use crate::kernel::colour::AnsiColour;

        let colour = Colour::Basic(AnsiColour::Red);
        let rows = render(18, 6, |writer| {
            window_clock_draw_glyphs(writer, b"1:?", colour, 18, 6);
        });
        assert_eq!(
            rows.iter()
                .map(|row| row_bytes(row))
                .collect::<Vec<_>>(),
            [
                b"    #".to_vec(),
                b"    #   #".to_vec(),
                b"    #".to_vec(),
                b"    #   #".to_vec(),
                b"    #".to_vec(),
                vec![]
            ]
        );
        for row in &rows {
            for cell in row {
                if cell
                    .character
                    .as_bytes()
                    == b"#"
                {
                    assert_eq!(cell.foreground, colour);
                    assert_eq!(cell.background, colour);
                    assert!(
                        cell.flags
                            .contains(CellFlags::NO_PALETTE)
                    );
                }
            }
        }
    }

    #[test]
    fn prepared_clock_text_pins_styles_midnight_and_noon() {
        for (seconds, expected) in [
            (0, ["12:00 AM", "00:00", "12:00:00 AM", "00:00:00"]),
            (13 * 3600 + 2 * 60 + 3, [" 1:02 PM", "13:02", " 1:02:03 PM", "13:02:03"]),
        ] {
            for (style, expected) in expected
                .into_iter()
                .enumerate()
            {
                assert_eq!(
                    window_clock_text(gmtime(seconds), TimeLocale::POSIX, style as i32),
                    expected.as_bytes()
                );
            }
        }
    }

    #[test]
    fn prepared_render_pins_text_centering_and_glyph_fit_thresholds() {
        use crate::emulator::test_support::screen_write::{render, row_bytes};
        use crate::kernel::colour::AnsiColour;

        let colour = Colour::Basic(AnsiColour::Red);
        for (width, height, expected) in [
            (4, 1, vec![b"".as_slice()]),
            (11, 1, vec![b"   12:34".as_slice()]),
            (5, 3, vec![b"".as_slice(), b"12:34", b""]),
        ] {
            let rows = render(width, height, |writer| window_clock_render(writer, b"12:34", colour));
            assert_eq!(
                rows.iter()
                    .map(|row| row_bytes(row))
                    .collect::<Vec<_>>(),
                expected
            );
        }
        for (width, height, expected) in
            [(5, 6, b"  1".as_slice()), (6, 5, b"   1".as_slice()), (6, 6, b"    #".as_slice())]
        {
            let rows = render(width, height, |writer| window_clock_render(writer, b"1", colour));
            let row = if width == 6 && height == 6 {
                0
            } else {
                height as usize / 2
            };
            assert_eq!(row_bytes(&rows[row]), expected);
        }
    }

    #[test]
    fn small_clock_pins_centered_text_and_undersized_blank_screen() {
        use crate::emulator::test_support::input::PaneFixture;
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

    #[test]
    fn screen_initialization_reads_extended_keys_after_borrow_admission() {
        let core = crate::app::core::test_support::test_core();
        let mux = core.mux_borrow();
        let globals = mux.globals();
        let definition = crate::config::options::OptionDef::find(b"extended-keys").unwrap();
        let mut options = globals
            .global_options()
            .borrow_mut();
        options.set_default(definition, None);
        options.set_number(b"extended-keys", 0);
        // Admission must not borrow even the option store that is already exclusively borrowed.
        core.ui_borrow()
            .with_mode(|input| {
                options.set_number(b"extended-keys", 2);
                drop(options);
                crate::emulator::test_support::input::refresh_settings(&core);

                let resources = input.screen_resources();
                assert_eq!(resources.extended_keys, crate::kernel::option_choices::ExtendedKeys::Always);
                assert!(Rc::ptr_eq(&resources.widths, mux.widths()));
                assert!(Rc::ptr_eq(
                    &resources.characters,
                    core.format_borrow()
                        .characters()
                ));
                assert!(Rc::ptr_eq(
                    &resources.hyperlink_store,
                    &Rc::clone(
                        core.ui_borrow()
                            .hyperlinks()
                    )
                ));
                let mut screen = Screen::default();
                screen.init(resources, 80, 24, 0);
                assert!(
                    screen
                        .mode()
                        .contains(ScreenMode::EXTENDED_KEYS)
                );

                globals
                    .global_options()
                    .borrow_mut()
                    .set_number(b"extended-keys", 0);
                crate::emulator::test_support::input::refresh_settings(&core);
                screen.init(input.screen_resources(), 80, 24, 0);
                assert!(
                    !screen
                        .mode()
                        .intersects(ScreenMode::EXTENDED_KEY_MODES)
                );
                assert!(Rc::ptr_eq(
                    screen
                        .grid()
                        .widths(),
                    mux.widths()
                ));
                assert!(Rc::ptr_eq(
                    screen
                        .grid()
                        .character_table(),
                    core.format_borrow()
                        .characters()
                ));
            });
    }

    #[test]
    fn timer_keeps_the_sampled_subsecond_offset_and_microsecond_clamp() {
        let runtime = paused_runtime();
        let _entered = runtime.enter();
        let deadlines = DeadlineState::new();
        let order = deadlines.new_deadline_order();
        let id = mode(1);
        let now = Instant::now();

        for (nanoseconds, delay_micros) in
            [(0, 1_000_000), (123_456_789, 876_544), (999_999_999, 1), (1_000_000_000, 1_000_000)]
        {
            ClockMode::arm_timer(&deadlines, order, id, nanoseconds);
            let mut records = deadlines
                .records()
                .borrow_mut();
            let cutoff = records.revision_cutoff();
            let at = now + Duration::from_micros(delay_micros);
            assert_eq!(records.pop_due(at - Duration::from_micros(1), cutoff), None);
            let due = records
                .pop_due(at, cutoff)
                .expect("clock timer due at its original offset");
            assert_eq!(due.owner, id.deadline_owner());
            assert_eq!(due.kind, DeadlineKind::WindowClock);
            assert_eq!(records.pop_due(at, cutoff), None);
        }
    }

    #[test]
    fn equal_time_rearming_keeps_the_supplied_order_and_mode_identity() {
        let runtime = paused_runtime();
        let _entered = runtime.enter();
        let deadlines = DeadlineState::new();
        let first_order = deadlines.new_deadline_order();
        let second_order = deadlines.new_deadline_order();
        let first = mode(1);
        let second = mode(2);
        let at = Instant::now() + Duration::from_secs(1);

        ClockMode::arm_timer(&deadlines, second_order, second, 0);
        ClockMode::arm_timer(&deadlines, first_order, first, 0);
        ClockMode::arm_timer(&deadlines, first_order, first, 0);

        let mut records = deadlines
            .records()
            .borrow_mut();
        let cutoff = records.revision_cutoff();
        let due = records
            .pop_due(at, cutoff)
            .unwrap();
        assert_eq!(due.owner, first.deadline_owner());
        assert_eq!(
            due.revision
                .get(),
            3
        );
        let due = records
            .pop_due(at, cutoff)
            .unwrap();
        assert_eq!(due.owner, second.deadline_owner());
        assert_eq!(
            due.revision
                .get(),
            1
        );
        assert_eq!(records.pop_due(at, cutoff), None);
    }
}
