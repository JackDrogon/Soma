use super::*;
use crate::app::core::CoreState;
use crate::geometry::Point;

/// Runs `draw` on each non-empty range of `ranges`, reading the list afresh
/// every time: `draw` may check overlays again, which reuses (and may grow)
/// the same list, and C carried on with whatever it then held.
pub(super) fn for_each_range(
    tty: &mut Tty,
    out: &mut TtyOutputContext<'_>,
    mut draw: impl FnMut(&mut Tty, &mut TtyOutputContext<'_>, VisibleRange),
) {
    let mut index = 0;
    while let Some(&range) = out
        .ranges(tty)
        .as_slice()
        .get(index)
    {
        if range.nx != 0 {
            draw(tty, out, range);
        }
        index += 1;
    }
}

/// Range-table access between output boundaries, where a redraw may expand formats or call back.
pub(crate) struct TtyClip<'a> {
    core: &'a CoreState,
    client: ClientKey,
}

impl<'a> TtyClip<'a> {
    pub(crate) fn new(core: &'a CoreState, client: ClientKey) -> Self {
        Self {
            core,
            client,
        }
    }

    pub(crate) fn prepare(&self, position: Point, width: u32) {
        self.core
            .with_registry_mut(|registry| {
                let Some(client) = registry.client_mut(self.client) else {
                    return;
                };
                if let Some(overlay) = client
                    .overlay_mut()
                    .filter(|overlay| overlay.checks_content())
                {
                    overlay.visible_ranges(position.x, position.y, width);
                } else {
                    client
                        .tty_mut()
                        .r
                        .show_line(position.x, width);
                }
            });
    }

    pub(crate) fn range(&self, index: usize) -> Option<VisibleRange> {
        self.core
            .with_registry(|registry| {
                let client = registry.client(self.client)?;
                let ranges = match client.overlay() {
                    Some(overlay) if overlay.checks_content() => overlay.ranges(),
                    _ => {
                        &client
                            .tty()
                            .r
                    }
                };
                ranges
                    .as_slice()
                    .get(index)
                    .copied()
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod nested_ranges {
        use super::*;

        /// Given a reused range table, when a draw replaces and grows it, then later ranges come from the new table.
        #[test]
        fn nested_draw_reloads_the_remaining_ranges() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut tty = Tty::new();
            tty.r
                .show_line(1, 2);
            let mut written = 0;
            let mut discarded = 0;
            let colours = [Colour::Default; ThemeColour::COUNT];
            let mut out = TtyOutputContext::new(
                &core,
                b"nested",
                ClientFlags::empty(),
                ClientTheme::THEME_UNKNOWN,
                &colours,
                (&mut written, &mut discarded),
                TtyOutputOptions::resolve(&core, false),
            );
            let mut drawn = Vec::new();
            // When
            for_each_range(&mut tty, &mut out, |tty, _, range| {
                drawn.push((range.px, range.nx));
                if drawn.len() == 1 {
                    tty.r
                        .exclude_overlay(
                            crate::geometry::Rect {
                                origin: Point {
                                    x: 0,
                                    y: 0,
                                },
                                size: crate::geometry::Size {
                                    width: 5,
                                    height: 1,
                                },
                            },
                            Point {
                                x: 0,
                                y: 0,
                            },
                            8,
                        );
                }
            });
            // Then
            assert_eq!(drawn, [(1, 2), (5, 3)], "nested range reload changed");
        }
    }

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

    fn context(bigger: bool) -> TtyCommandContext {
        let mut context = TtyCommandContext::default();
        context
            .flags
            .set(TtyContextFlags::WINDOW_BIGGER, bigger);
        context.clear_with(Colour::Default);
        context
    }

    fn panned(x: i32) -> TtyCommandContext {
        let mut context = context(true);
        (context.window_offset_x, context.offset_x) = (x, x);
        (context.visible_x, context.visible_width) = (10, 20);
        context.visible_height = 24;
        context
    }

    fn line(context: &TtyCommandContext, px: u32, py: u32, nx: u32) -> Option<[u32; 4]> {
        context
            .clamp_line(px, py, nx)
            .map(|(columns, row)| [columns.skip, columns.start, columns.length, row])
    }

    #[test]
    fn pinned_clipping() {
        let mut whole = context(false);
        whole.visible_width = 80;
        assert_eq!(line(&whole, 3, 2, 5), Some([0, 3, 5, 2]), "all visible");
        assert_eq!(line(&panned(25), 0, 1, 10), Some([0, 15, 5, 1]), "cut at the end");
        assert_eq!(line(&panned(5), 0, 1, 10), Some([5, 0, 5, 1]), "cut at the start");
        assert_eq!(line(&panned(5), 0, 1, 40), Some([10, 0, 20, 1]), "cut at both ends");
        assert_eq!(line(&panned(40), 0, 1, 5), None, "right of what shows");

        let mut floating = context(false);
        (floating.window_offset_x, floating.offset_x) = (-3, -3);
        (floating.visible_width, floating.visible_height) = (80, 24);
        assert_eq!(line(&floating, 0, 0, 10), Some([3, 0, 7, 0]));
        let (columns, rows) = floating
            .clamp_area(0, 0, 10, 2)
            .unwrap();
        assert_eq!((columns.start, columns.length), ((-3_i32) as u32, 10));
        assert_eq!((rows.skip, rows.start, rows.length), (0, 0, 2));
        floating.flags = TtyContextFlags::WINDOW_BIGGER;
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
        context.visible_width = 0;
        assert_eq!(line(&context, 0, 0, 10), None);
        assert!(
            context
                .clamp_area(0, 0, 10, 2)
                .is_none()
        );
    }

    #[test]
    fn pane_margins_keep_signed_offsets_and_c_narrowing() {
        let _core = crate::terminal::tty::test_support::drawing_core();
        let mut context = context(true);
        context.offset_x = -3;
        context.visible_width = 20;
        let mut screen = Screen::default();
        screen.init(&_core, 10, 1, 0);
        context.capture_drawing_state(&screen);
        assert_eq!(clipped_pane_margins(&context), (0, 6));
        context.offset_x = 30;
        assert_eq!(clipped_pane_margins(&context), (20, 20));
    }
}
