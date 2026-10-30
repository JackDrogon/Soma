#[cfg(test)]
mod tests {
    use crate::emulator::drawing_context::DrawingContext;
    use crate::emulator::screen::Screen;
    use crate::emulator::screen_output::DrawingFlags;
    use crate::emulator::test_support::screen_output::clear_with;
    use crate::kernel::colour::Colour;
    use crate::kernel::geometry::Size;
    use crate::tty::client_tty::tty_cursor::clipped_pane_margins;
    use crate::tty::test_support::TtyFixture;

    mod clipping_ranges {
        use super::*;

        /// Given a span exactly touching the viewport, when clipped, then both endpoints stay unchanged.
        #[test]
        fn exact_viewport_span_keeps_all_columns() {
            // Given
            let context = panned(10);
            // When
            let clipped = line(&context, 0, 2, 20);
            // Then
            assert_eq!(clipped, Some([0, 0, 20, 2]), "clipped span {clipped:?}");
        }
    }

    fn context(bigger: bool) -> DrawingContext {
        let mut context = DrawingContext::default();
        context
            .flags_mut()
            .set(DrawingFlags::WINDOW_BIGGER, bigger);
        clear_with(&mut context, Colour::Default);
        context
    }

    fn panned(x: i32) -> DrawingContext {
        let mut context = context(true);
        context
            .window_offset_mut()
            .x = x;
        context
            .terminal_offset_mut()
            .x = x;
        context
            .visible_rect_mut()
            .origin
            .x = 10;
        context
            .visible_rect_mut()
            .size = Size {
            width: 20,
            height: 24,
        };
        context
    }

    fn line(context: &DrawingContext, px: u32, py: u32, nx: u32) -> Option<[u32; 4]> {
        context
            .clamp_line(px, py, nx)
            .map(|(columns, row)| [columns.skip, columns.start, columns.length, row])
    }

    #[test]
    fn pinned_clipping() {
        let mut whole = context(false);
        whole
            .visible_rect_mut()
            .size
            .width = 80;
        assert_eq!(line(&whole, 3, 2, 5), Some([0, 3, 5, 2]), "all visible");
        assert_eq!(line(&panned(25), 0, 1, 10), Some([0, 15, 5, 1]), "cut at the end");
        assert_eq!(line(&panned(5), 0, 1, 10), Some([5, 0, 5, 1]), "cut at the start");
        assert_eq!(line(&panned(5), 0, 1, 40), Some([10, 0, 20, 1]), "cut at both ends");
        assert_eq!(line(&panned(40), 0, 1, 5), None, "right of what shows");

        let mut floating = context(false);
        floating
            .window_offset_mut()
            .x = -3;
        floating
            .terminal_offset_mut()
            .x = -3;
        floating
            .visible_rect_mut()
            .size = Size {
            width: 80,
            height: 24,
        };
        assert_eq!(line(&floating, 0, 0, 10), Some([3, 0, 7, 0]));
        let (columns, rows) = floating
            .clamp_area(0, 0, 10, 2)
            .unwrap();
        assert_eq!((columns.start, columns.length), ((-3_i32) as u32, 10));
        assert_eq!((rows.skip, rows.start, rows.length), (0, 0, 2));
        *floating.flags_mut() = DrawingFlags::WINDOW_BIGGER;
        assert_eq!(line(&floating, 0, 0, 10), None, "C's unsigned visibility rejects a negative origin");
        assert!(
            floating
                .clamp_area(0, 0, 10, 2)
                .is_none()
        );
    }

    #[test]
    fn empty_spans_and_views_draw_nothing() {
        let mut context = panned(10);
        assert_eq!(line(&context, 0, 0, 0), None);
        assert!(
            context
                .clamp_area(0, 0, 10, 0)
                .is_none()
        );
        context
            .visible_rect_mut()
            .size
            .width = 0;
        assert_eq!(line(&context, 0, 0, 10), None);
        assert!(
            context
                .clamp_area(0, 0, 10, 2)
                .is_none()
        );
    }

    #[test]
    fn pane_margins_keep_signed_offsets_and_c_narrowing() {
        let fixture = TtyFixture::new();
        let mut context = context(true);
        context
            .terminal_offset_mut()
            .x = -3;
        context
            .visible_rect_mut()
            .size
            .width = 20;
        let mut screen = Screen::default();
        screen.init(
            fixture
                .emulator()
                .screen_resources(),
            10,
            1,
            0,
        );
        context.capture_drawing_state(&screen);
        assert_eq!(clipped_pane_margins(context.facts()), (0, 6));
        context
            .terminal_offset_mut()
            .x = 30;
        assert_eq!(clipped_pane_margins(context.facts()), (20, 20));
    }
}
