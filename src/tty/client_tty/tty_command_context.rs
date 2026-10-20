use super::{Tty, TtyFlags};
use crate::emulator::drawing_context::DrawingContext;
use crate::emulator::drawing_source::DrawingSource;
use crate::emulator::screen::{ProgressBar, Screen, ScreenMode};
use crate::emulator::screen_output::{CellStyle, DrawingFlags, ScreenAppearance, ScreenOutputCommand};
use crate::kernel::cell::Cell;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::geometry::{Point, Size};
use crate::kernel::model_key::SessionKey;
use crate::mux::ModelRegistry;
use crate::tty::TtyCode;

/// Closed output vocabulary, specialized at the TTY fan-out boundary rather than in its executor.
#[derive(Clone, Copy)]
pub enum TtyOutputCommand<'a> {
    Bytes(&'a [u8]),
    Code(TtyCode),
    CodeStrings(TtyCode, &'a [u8], &'a [u8]),
    Status(TtyCode, &'a [u8]),
    Progress(&'a ProgressBar),
    Block,
    BlockExpired,
    Mode(ScreenMode, Option<ScreenAppearance>),
    Reset,
    Invalidate,
    RegionOff,
    MarginOff,
    Cursor(u32, u32),
    Attributes(&'a Cell, CellStyle<'a>),
    Cell(&'a Cell, CellStyle<'a>),
    SendRequests(i64),
    RepeatRequests(i64, bool),
    ClipboardQuery,
    Start(bool),
    Features {
        extended_keys: bool,
        focus_events: bool,
    },
    Resize {
        size: Size,
        cell_pixels: Size,
        queryable: bool,
    },
    Command(ScreenOutputCommand<'a>, &'a DrawingContext),
    SyncStart,
    SyncEnd,
    Selection(&'a [u8], &'a [u8]),
    DrawLine {
        screen: &'a dyn DrawingSource,
        source: Point,
        count: u32,
        destination: Point,
        style: Option<CellStyle<'a>>,
    },
}

/// Borrowed command and mutable per-client placement context, ready for synchronous fan-out.
/// Its payload and drawing snapshot must not borrow a live screen that dispatch may re-enter.
pub struct PreparedTtyDispatch<'context, 'command> {
    pub command: ScreenOutputCommand<'command>,
    pub context: &'context mut DrawingContext,
}

impl<'context, 'command> PreparedTtyDispatch<'context, 'command> {
    /// Captures command rows without retaining a live screen borrow in the prepared fan-out.
    pub fn prepare(
        command: ScreenOutputCommand<'command>,
        context: &'context mut DrawingContext,
        screen: &Screen,
    ) -> Self {
        context.capture_command(command, screen);
        Self {
            command,
            context,
        }
    }
}

/// Tests whether an attached, initialized and unsuspended client can receive incremental output.
/// `INVISIBLE_PANES` bypasses redraw/freeze suppression, but not session or terminal readiness.
pub fn client_ready(
    context: &DrawingContext,
    flags: ClientFlags,
    session: Option<SessionKey>,
    tty: &Tty,
    registry: &ModelRegistry,
) -> bool {
    if session.is_none_or(|session| {
        registry
            .session(session)
            .is_none()
    }) || !tty.has_term()
    {
        return false;
    }
    if flags.intersects(ClientFlags::SUSPENDED) {
        return false;
    }
    if context
        .flags()
        .contains(DrawingFlags::INVISIBLE_PANES)
    {
        return true;
    }
    !flags.intersects(ClientFlags::REDRAW_WINDOW)
        && !tty
            .flags()
            .contains(TtyFlags::FREEZE)
}

#[cfg(test)]
mod tests {
    mod area_clipping {
        use super::super::{DrawingContext, DrawingFlags};
        use crate::emulator::drawing_context::ClippedSpan;
        use crate::kernel::geometry::{Point, Rect, Size};

        #[test]
        fn area_rows_keep_top_status_with_a_nonzero_pane_origin_and_smaller_client() {
            let mut context = DrawingContext::default();
            *context.flags_mut() = DrawingFlags::WINDOW_BIGGER;
            *context.window_offset_mut() = Point {
                x: 3,
                y: 5,
            };
            *context.terminal_offset_mut() = Point {
                x: 3,
                y: 7,
            };
            *context.visible_rect_mut() = Rect {
                origin: Point {
                    x: 0,
                    y: 10,
                },
                size: Size {
                    width: 80,
                    height: 8,
                },
            };
            let cases = [
                (
                    "top cut",
                    2,
                    7,
                    ClippedSpan {
                        skip: 3,
                        start: 2,
                        length: 4,
                    },
                ),
                (
                    "bottom cut",
                    8,
                    9,
                    ClippedSpan {
                        skip: 0,
                        start: 5,
                        length: 5,
                    },
                ),
                (
                    "both cut",
                    2,
                    14,
                    ClippedSpan {
                        skip: 3,
                        start: 2,
                        length: 8,
                    },
                ),
                (
                    "fully visible",
                    6,
                    7,
                    ClippedSpan {
                        skip: 0,
                        start: 3,
                        length: 7,
                    },
                ),
            ];
            for (name, py, ny, rows) in cases {
                assert_eq!(
                    context.clamp_area(2, py, 10, ny),
                    Some((
                        ClippedSpan {
                            skip: 0,
                            start: 5,
                            length: 10
                        },
                        rows
                    )),
                    "{name}"
                );
            }
        }
    }

    use super::*;
    use crate::emulator::drawing_context::DrawingTarget;
    use crate::kernel::cell::{Cell, GRID_DEFAULT_CELL};
    use crate::kernel::colour::{AnsiColour, Colour};
    use crate::kernel::geometry::{Point, Size};

    #[test]
    fn empty_context_keeps_zeroed_defaults() {
        let context = DrawingContext::default();
        assert_eq!(context.target(), DrawingTarget::Detached);
        assert_eq!(context.background(), Colour::Basic(AnsiColour::Black));
        assert_eq!(*context.defaults(), Cell::ZEROED);
        assert_eq!(
            context
                .defaults()
                .underline_colour,
            Cell::ZEROED.underline_colour
        );
        assert_ne!(*context.defaults(), GRID_DEFAULT_CELL);
        assert!(
            context
                .flags()
                .is_empty()
        );
        assert!(
            context
                .redraw_route()
                .is_none()
        );
        assert!(
            context
                .client_route()
                .is_none()
        );
        assert_eq!(context.cursor(), Point::default());
        assert_eq!(context.size(), Size::default());
    }
}
