use soma_emulator::screen_write::screen_writer::ScreenWriter;

use crate::mode::mode_ctx::ModeCtx;

/// Pane and slider geometry used to project a mouse row into a history offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrollbarDrag {
    /// Scrollbar track height in terminal rows.
    pub height: u32,
    /// First track row in window coordinates.
    pub top: u32,
    /// Slider height in terminal rows, used to clamp its travel along the track.
    pub slider_height: u32,
    /// Mouse grab offset from the slider's first row, retained throughout the drag.
    pub grab_position: i32,
}

impl ScrollbarDrag {
    /// Converts the live track geometry and TTY view offset to a clamped history delta.
    pub fn scroll_delta(self, offset: (u32, u32), mouse_y: u32, tty_y_offset: u32) -> i32 {
        // Terminal mouse rows can exceed the client height; adding the tty view offset can wrap.
        let window_y = mouse_y.wrapping_add(tty_y_offset);
        let grab_position = self.grab_position as u32;
        let slider_y = if window_y <= self.top + grab_position {
            0
        } else if window_y - grab_position > self.top + self.height - self.slider_height {
            self.height - self.slider_height
        } else {
            window_y - self.top - grab_position
        };
        let new_offset = (slider_y as f32 * ((offset.1 + self.height) as f32 / self.height as f32)) as u32;
        // A downward slider move makes the unsigned difference encode a negative signed delta.
        offset
            .0
            .wrapping_sub(new_offset) as i32
    }
}

/// Writes the visible pane screen without retaining a mode-state borrow over output callbacks.
pub fn write_pane<R>(
    context: &mut ModeCtx<'_>,
    write: impl FnOnce(&mut ModeCtx<'_>, &mut ScreenWriter<'_>) -> R,
) -> R {
    let ui = context.ui();
    let pane = context.pane_key();
    ui.with_pane_writer(pane, |borrow| {
        let screens = crate::pane::visible_screen::VisibleScreens::new(
            ui.mux()
                .mux(),
            ui.panes(),
            ui.mux()
                .screens(),
        );
        let screen = screens.take(pane);
        let mut writer = ScreenWriter::start_pane(borrow, pane, screen);
        let result = write(context, &mut writer);
        writer.finish();
        result
    })
}

/// Tests the live pane's scrollbar geometry without retaining model borrows during drawing.
pub fn scrollbar_overlay_visible(context: &ModeCtx<'_>) -> bool {
    context
        .ui()
        .mux()
        .with_registry(|registry| {
            let pane = registry
                .pane(context.pane_key())
                .expect("copy pane is registered");
            let window = registry
                .window_storage(
                    pane.window_key()
                        .expect("copy pane has a window"),
                )
                .expect("copy window is registered");
            let modes = pane.scrollbar_modes(registry, window);
            let auto_visible = pane
                .scrollbar_facts()
                .visible;
            let mux = context
                .ui()
                .mux();
            let alternate = mux
                .screens()
                .is_alternate(pane.model_key());
            pane.scrollbar_overlay(window, modes, alternate)
                && pane.scrollbar_visible(window, modes, auto_visible, alternate)
        })
}

#[cfg(test)]
mod tests {
    use super::ScrollbarDrag;

    #[test]
    fn scrollbar_drag_preserves_inverse_geometry_and_tty_offset() {
        let drag = ScrollbarDrag {
            height: 10,
            top: 5,
            slider_height: 2,
            grab_position: 1,
        };
        assert_eq!(drag.scroll_delta((50, 90), 0, 0), 50);
        assert_eq!(drag.scroll_delta((50, 90), 10, 0), 10);
        assert_eq!(drag.scroll_delta((50, 90), 7, 3), 10);
        assert_eq!(drag.scroll_delta((50, 90), 100, 0), -30);
        assert_eq!(drag.scroll_delta((50, 90), u32::MAX, 1), 50);
    }
}
