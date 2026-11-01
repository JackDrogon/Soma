use soma_emulator::drawing_context::DrawingContext;
use soma_emulator::drawing_source::DrawingSource;
use soma_emulator::screen::progress::ProgressBar;
use soma_emulator::screen::screen::{Screen, ScreenMode};
use soma_emulator::screen_output::{CellStyle, DrawingFlags, ScreenAppearance, ScreenOutputCommand};
use soma_kernel::cell::Cell;
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::geometry::{Point, Size};
use soma_kernel::model_key::SessionKey;
use soma_mux::model_registry::ModelRegistry;

use super::tty::{Tty, TtyFlags};
use crate::term::TtyCode;

/// Closed output vocabulary, specialized at the TTY fan-out boundary rather than in its executor.
#[derive(Clone, Copy)]
pub enum TtyOutputCommand<'a> {
    /// Queues raw bytes without advancing the cached cursor position.
    Bytes(&'a [u8]),
    /// Emits a terminal capability without parameter expansion.
    Code(TtyCode),
    /// Expands a terminal capability with two borrowed byte-string parameters.
    CodeStrings(TtyCode, &'a [u8], &'a [u8]),
    /// Frames title or path bytes with the opening capability and the terminal's FSL terminator.
    Status(TtyCode, &'a [u8]),
    /// Reports progress through the terminal's progress-bar capability when available.
    Progress(&'a ProgressBar),
    /// Applies the backlog limit and reports whether terminal output is blocked.
    Block,
    /// Rechecks discarded output after the block timer expires and requests a redraw.
    BlockExpired,
    /// Applies screen modes and optional cursor appearance to the outer terminal.
    Mode(ScreenMode, Option<ScreenAppearance>),
    /// Restores default drawing attributes and leaves the alternate character set.
    Reset,
    /// Invalidates drawing caches and restores known output state when the terminal is started.
    Invalidate,
    /// Restores the scrolling region to the full terminal height.
    RegionOff,
    /// Restores horizontal margins to the full terminal width.
    MarginOff,
    /// Moves to a zero-based terminal column and row, measured in cells.
    Cursor(u32, u32),
    /// Selects a cell's resolved drawing attributes without emitting its character.
    Attributes(&'a Cell, CellStyle<'a>),
    /// Emits a cell's character with attributes resolved against the supplied style.
    Cell(&'a Cell, CellStyle<'a>),
    /// Sends terminal discovery queries using the supplied Unix timestamp in seconds.
    SendRequests(i64),
    /// Accepts a due or forced colour-query repeat using Unix seconds, reporting whether it was accepted.
    RepeatRequests(i64, bool),
    /// Starts an OSC 52 clipboard query unless one is already pending.
    ClipboardQuery,
    /// Initializes terminal output modes, optionally clearing the display on attach.
    Start(bool),
    /// Enables supported input features according to the caller's resolved options.
    Features {
        /// Whether to enable the terminal's extended-key reporting capability.
        extended_keys: bool,
        /// Whether to enable the terminal's focus-event reporting capability.
        focus_events: bool,
    },
    /// Updates terminal dimensions and invalidates drawing state after a size change.
    Resize {
        /// Terminal width and height in character cells.
        size: Size,
        /// Width and height of one character cell in pixels, or zero when unknown.
        cell_pixels: Size,
        /// Whether terminal queries may be sent to fill in unknown pixel dimensions.
        queryable: bool,
    },
    /// Executes a screen update against the prepared per-client drawing context.
    Command(ScreenOutputCommand<'a>, &'a DrawingContext),
    /// Begins a synchronized update unless one is already open or output is blocked.
    SyncStart,
    /// Ends an open synchronized update unless output is blocked.
    SyncEnd,
    /// Sends selection bytes to the clipboard selectors named by the first byte string.
    Selection(&'a [u8], &'a [u8]),
    /// Draws a horizontal span from a captured screen onto the outer terminal.
    DrawLine {
        /// Captured cells and character identities used during this synchronous draw.
        screen: &'a dyn DrawingSource,
        /// Zero-based starting column and row in the captured screen.
        source: Point,
        /// Number of character cells in the requested span.
        count: u32,
        /// Zero-based starting column and row on the outer terminal.
        destination: Point,
        /// Optional pane style used to resolve default attributes and palette colours.
        style: Option<CellStyle<'a>>,
    },
}

/// Borrowed command and mutable per-client placement context, ready for synchronous fan-out.
/// Its payload and drawing snapshot must not borrow a live screen that dispatch may re-enter.
pub struct PreparedTtyDispatch<'context, 'command> {
    /// Screen update whose borrowed payload remains valid throughout synchronous fan-out.
    pub command: ScreenOutputCommand<'command>,
    /// Captured drawing data and mutable placement state specialized for each receiving client.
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
        use soma_emulator::drawing_context::ClippedSpan;
        use soma_kernel::geometry::{Point, Rect, Size};

        use super::super::{DrawingContext, DrawingFlags};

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

    use soma_emulator::drawing_context::DrawingTarget;
    use soma_kernel::cell::{Cell, GRID_DEFAULT_CELL};
    use soma_kernel::colour::colour::{AnsiColour, Colour};
    use soma_kernel::geometry::{Point, Size};

    use super::*;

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
