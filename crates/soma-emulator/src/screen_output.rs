use std::ops::Range;

use smallvec::SmallVec;
use soma_kernel::cell::{Cell, GRID_DEFAULT_CELL};
use soma_kernel::colour::colour::Colour;
use soma_kernel::colour::colour_palette::ColourPalette;
use soma_kernel::geometry::Point;
use soma_kernel::model_key::PaneKey;

use crate::drawing_context::DrawingContext;
use crate::hyperlinks::Hyperlinks;
use crate::screen::default_cursor::CursorStyle;
use crate::screen::screen::{Screen, ScreenMode};
use crate::screen_write::writer_screen::WriterScreen;
use crate::writer_dispatch_state::WriterDispatchState;

/// Half-open window-coordinate spans, retaining two inline slots for the common clipped row.
pub type DrawingRanges = SmallVec<[Range<u32>; 2]>;

/// Fallback scope for an incremental command whose pane is partly obscured.
pub enum Redraw {
    /// Redraws the given zero-based visible screen row instead of the incremental command.
    Line(u32),
    /// Redraws the entire pane because a single-row fallback is insufficient.
    Pane,
}

/// Totals the widths of computed emission spans without modifying their table.
pub(crate) fn visible_width(ranges: &[Range<u32>]) -> u32 {
    ranges
        .iter()
        .map(|range| range.end - range.start)
        .sum()
}

/// Whether window column `x` belongs to one of the uncovered half-open ranges.
pub fn position_is_visible(ranges: &[Range<u32>], x: u32) -> bool {
    ranges
        .iter()
        .any(|range| range.contains(&x))
}

/// Port of the C `window_visible_ranges` prologue, clipping negative rows and left columns.
pub fn clip_window_span(mut x: i32, y: i32, mut width: u32) -> Option<(u32, u32)> {
    if y < 0 || width == 0 {
        return None;
    }
    if x < 0 {
        // A negative pane offset clips the visible range from the left.
        let clipped_width = (-x) as u32;
        if clipped_width >= width {
            return None;
        }
        width -= clipped_width;
        x = 0;
    }
    Some((x as u32, width))
}

/// Terminal emission service consulted only for pane targets; detached writers stay in the emulator.
/// State, route data and borrowed payloads remain emulator-owned. Implementations must preserve
/// the writer's screen-release and reentrant callback boundaries.
pub trait ScreenOutput {
    /// Installs pane style defaults, dim, palette, client route and target; called only for a pane target.
    /// The caller releases the source screen before model reads or reentrant style expansion.
    fn install_pane_target(&self, context: &mut DrawingContext, pane: PaneKey);
    /// Queries UI synchronization policy; called only for a pane target with its source screen released.
    fn pane_needs_sync(&self, pane: PaneKey) -> bool;
    /// Captures required post-update rows, then synchronously fans out the borrowed command payload.
    /// Called only for a pane target.
    /// Payloads must not borrow the source screen; callbacks may read it while the writer is released.
    fn send(
        &self,
        state: &mut WriterDispatchState,
        screen: &mut WriterScreen<'_>,
        command: ScreenOutputCommand<'_>,
        context: &mut DrawingContext,
    );
    /// Redraws visible screen row `y` through the target's existing route, respecting screen release.
    /// Called only for a pane target.
    fn redraw_line(
        &self,
        state: &mut WriterDispatchState,
        screen: &mut WriterScreen<'_>,
        context: &mut DrawingContext,
        y: u32,
    );
    /// Requests a whole-target redraw instead of emitting an unsafe incremental update.
    /// Called only for a pane target, preserving source-screen release for callbacks.
    fn redraw_pane(
        &self,
        state: &mut WriterDispatchState,
        screen: &mut WriterScreen<'_>,
        context: &mut DrawingContext,
    );
    /// Emits the command when unobscured, otherwise applies its line/pane redraw fallback.
    /// Called only for a pane target.
    /// Retain synchronous ordering and release the writer before calling external routes.
    fn dispatch_or_redraw(
        &self,
        state: &mut WriterDispatchState,
        screen: &mut WriterScreen<'_>,
        context: &mut DrawingContext,
        command: ScreenOutputCommand<'_>,
        redraw: Redraw,
    );
    /// Executes the context's redraw route after the caller releases its screen/output borrow.
    /// Called only for a pane target.
    fn redraw(&self, context: &DrawingContext, row: u32, count: u32);
    /// Queries pane overlap without caching; called only for a pane target with its source screen released.
    fn pane_is_obscured(&self, pane: PaneKey) -> bool;
    /// Computes uncovered half-open window-column ranges for the requested signed window row/span.
    /// Called only for a pane target; model access must occur with its source screen released.
    fn uncovered_ranges(
        &self,
        pane: PaneKey,
        screen: &mut WriterScreen<'_>,
        x: i32,
        y: i32,
        width: u32,
    ) -> DrawingRanges;
    /// Copies the signed window-cell origin; called only for a pane target without retaining a model borrow.
    fn pane_offset(&self, pane: PaneKey) -> Point<i32>;
    /// Arms the window-offset deadline; called only for a pane target with its source screen released.
    fn cursor_moved(&self, pane: PaneKey);
    /// Emits deferred upward scrolling with the sync redraw route temporarily installed.
    /// Called only for a pane target.
    /// Restore the original route before returning and preserve all writer-release boundaries.
    fn send_sync_scroll(
        &self,
        state: &mut WriterDispatchState,
        screen: &mut WriterScreen<'_>,
        context: &mut DrawingContext,
        count: u32,
    );
}

bitflags::bitflags! {
    /// Placement and emission policy for a drawing command (tmux `TTY_CTX_*`).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct DrawingFlags: u32 {
        /// The text continues a line that wrapped into this one.
        const WRAPPED = 0x1;
        /// Also send to clients whose current window does not show the pane.
        const INVISIBLE_PANES = 0x2;
        /// The window is bigger than the client's terminal.
        const WINDOW_BIGGER = 0x4;
        /// Start synchronized output for the command.
        const SYNC = 0x8;
        /// Forget the terminal's cell state around the cell.
        const CELL_INVALIDATE = 0x20;
        /// Other panes cover part of the target pane.
        const PANE_OBSCURED = 0x40;
    }
}

/// Selects one client or ends dispatch when the target needs a deferred redraw.
#[derive(Debug, PartialEq, Eq)]
pub enum ClientSelection {
    /// Ends client fan-out because a deferred redraw supersedes incremental output.
    Stop,
    /// Skips this client without preventing delivery to later clients.
    Skip,
    /// Emits to this client using the placement installed in the drawing context.
    Send,
}

/// Borrowed drawing defaults and style dependencies for one output call.
#[derive(Clone, Copy)]
pub struct CellStyle<'a> {
    defaults: &'a Cell,
    palette: Option<&'a ColourPalette>,
    dim: u32,
    hyperlinks: Option<&'a Hyperlinks>,
}

impl Default for CellStyle<'_> {
    fn default() -> Self {
        Self {
            defaults: &GRID_DEFAULT_CELL,
            palette: None,
            dim: 0,
            hyperlinks: None,
        }
    }
}

impl<'a> CellStyle<'a> {
    /// Borrowed target defaults used to resolve unspecified cell colours during this emission.
    pub fn defaults(&self) -> &'a Cell {
        self.defaults
    }

    /// Optional retained target palette; absent means no palette override is available.
    pub fn palette(&self) -> Option<&'a ColourPalette> {
        self.palette
    }

    /// Percentage dim level applied to the emitted target's colours.
    pub fn dim(&self) -> u32 {
        self.dim
    }

    /// Registry resolving cell link IDs during this output call, without retaining the screen.
    pub fn hyperlinks(&self) -> Option<&'a Hyperlinks> {
        self.hyperlinks
    }

    /// Rebinds only the borrowed link registry when drawing cells captured from another screen.
    pub fn with_hyperlinks(mut self, hyperlinks: Option<&'a Hyperlinks>) -> Self {
        self.hyperlinks = hyperlinks;
        self
    }

    /// Borrows drawing defaults, optional palette/link registry and dim level for one output call.
    pub fn new(
        defaults: &'a Cell,
        palette: Option<&'a ColourPalette>,
        dim: u32,
        hyperlinks: Option<&'a Hyperlinks>,
    ) -> Self {
        Self {
            defaults,
            palette,
            dim,
            hyperlinks,
        }
    }
}

/// Owned cursor appearance and default-mode facts captured before releasing a screen borrow.
/// Used to resolve the terminal's effective cursor without retaining the source screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenAppearance {
    /// Application-selected cursor shape, with `Default` deferring to the screen's default shape.
    pub cursor_style: CursorStyle,
    /// Option-derived cursor shape used when the application has not selected one.
    pub default_cursor_style: CursorStyle,
    /// Application cursor colour override, or `Colour::Unset` to use the default.
    pub cursor_colour: Colour,
    /// Option-derived colour used when the application cursor colour is unset.
    pub default_cursor_colour: Colour,
    /// Default mode bits used to resolve cursor blinking when no application override is set.
    pub default_mode: ScreenMode,
}

impl From<&Screen> for ScreenAppearance {
    /// Copies cursor overrides and defaults without changing the screen or emitting terminal output.
    fn from(screen: &Screen) -> Self {
        Self {
            cursor_style: screen.cursor_style(),
            default_cursor_style: screen.default_cursor_style(),
            cursor_colour: screen.cursor_colour(),
            default_cursor_colour: screen.default_cursor_colour(),
            default_mode: screen.default_mode(),
        }
    }
}

/// A drawing operation sent synchronously to every client showing its target.
/// Payloads borrow caller-owned values, never the screen being re-entered by dispatch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenOutputCommand<'a> {
    /// Repaints the given number of columns from the captured cursor using post-update cells.
    RedrawLine(u32),
    /// Inserts the given number of blank columns at the captured cursor, shifting existing cells right.
    InsertCharacters(u32),
    /// Deletes the given number of columns at the captured cursor, shifting remaining cells left.
    DeleteCharacters(u32),
    /// Erases the given number of columns at the captured cursor without shifting cells.
    ClearCharacters(u32),
    /// Inserts the given number of rows at the cursor within the scrolling region.
    InsertLines(u32),
    /// Deletes the given number of rows at the cursor within the scrolling region.
    DeleteLines(u32),
    /// Moves the cursor up, scrolling content down if it is at the region's upper edge.
    ReverseIndex,
    /// Scrolls content upward by the given number of rows within the scrolling region.
    ScrollUp(u32),
    /// Scrolls content downward by the given number of rows within the scrolling region.
    ScrollDown(u32),
    /// Erases from the captured cursor through the end of the screen.
    ClearEndOfScreen,
    /// Erases from the beginning of the screen through the captured cursor.
    ClearStartOfScreen,
    /// Erases the whole screen using the drawing context's background colour.
    ClearScreen,
    /// Fills the target with default-style `E` characters for the DEC alignment test.
    AlignmentTest,
    /// Emits one styled character at the captured pre-update cursor position.
    Cell(&'a Cell),
    /// Emits a collected run of single-column bytes with a shared cell style.
    Cells {
        /// Style applied to the entire run; its character does not supply the text.
        cell: &'a Cell,
        /// Collected text bytes, each occupying one terminal column.
        bytes: &'a [u8],
    },
    /// Sets the requested outer-terminal selections through the clipboard capability.
    SetSelection {
        /// OSC 52 selection designators, such as `c` for the clipboard.
        clip: &'a [u8],
        /// Raw selection contents, encoded as Base64 by the terminal-output implementation.
        data: &'a [u8],
    },
    /// Passes bytes directly to the outer terminal without normal cell rendering.
    RawString(&'a [u8]),
    /// Begins a synchronized terminal-output update for this drawing command.
    SyncStart,
}

impl ScreenOutputCommand<'_> {
    /// Chooses inclusive post-update rows needed by this command's redraw fallbacks.
    /// Returns `None` for commands that need no grid snapshot; scrolling captures the whole region.
    pub(crate) fn capture_rows(self, cursor_row: u32, scroll_region: (u32, u32)) -> Option<(u32, u32)> {
        match self {
            Self::Cell(cell)
                if cell
                    .character
                    .width()
                    > 1 =>
            {
                Some((cursor_row, cursor_row))
            }
            Self::RedrawLine(_)
            | Self::InsertCharacters(_)
            | Self::DeleteCharacters(_)
            | Self::Cells {
                ..
            } => Some((cursor_row, cursor_row)),
            Self::InsertLines(_)
            | Self::DeleteLines(_)
            | Self::ReverseIndex
            | Self::ScrollUp(_)
            | Self::ScrollDown(_) => Some(scroll_region),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_capture_only_the_rows_their_handlers_can_read() {
        use crate::test_fixtures;
        let fixture = test_fixtures::fixture::EmulatorFixture::new();
        let mut screen = Screen::default();
        screen.init(fixture.screen_resources(), 12, 6, 0);
        screen.set_cursor(Point {
            x: 3,
            y: 4,
        });
        screen.set_scroll_region(1, 5);
        let mut context = DrawingContext::default();
        context.capture_drawing_state(&screen);
        let cell = GRID_DEFAULT_CELL;
        let mut wide = cell;
        wide.character
            .set_width(2);

        for command in [
            ScreenOutputCommand::RedrawLine(2),
            ScreenOutputCommand::InsertCharacters(2),
            ScreenOutputCommand::DeleteCharacters(2),
            ScreenOutputCommand::Cells {
                cell: &cell,
                bytes: b"ab",
            },
            ScreenOutputCommand::Cell(&wide),
        ] {
            assert_eq!(
                command.capture_rows(
                    context
                        .cursor()
                        .y,
                    (context.scroll_upper(), context.scroll_lower())
                ),
                Some((4, 4)),
                "{command:?}"
            );
        }
        for command in [
            ScreenOutputCommand::InsertLines(2),
            ScreenOutputCommand::DeleteLines(2),
            ScreenOutputCommand::ReverseIndex,
            ScreenOutputCommand::ScrollUp(2),
            ScreenOutputCommand::ScrollDown(2),
        ] {
            assert_eq!(
                command.capture_rows(
                    context
                        .cursor()
                        .y,
                    (context.scroll_upper(), context.scroll_lower())
                ),
                Some((1, 5)),
                "{command:?}"
            );
        }
        for command in [
            ScreenOutputCommand::Cell(&cell),
            ScreenOutputCommand::ClearCharacters(2),
            ScreenOutputCommand::ClearEndOfScreen,
            ScreenOutputCommand::ClearStartOfScreen,
            ScreenOutputCommand::ClearScreen,
            ScreenOutputCommand::AlignmentTest,
            ScreenOutputCommand::SetSelection {
                clip: b"c\0",
                data: b"data",
            },
            ScreenOutputCommand::RawString(b"raw"),
            ScreenOutputCommand::SyncStart,
        ] {
            assert_eq!(
                command.capture_rows(
                    context
                        .cursor()
                        .y,
                    (context.scroll_upper(), context.scroll_lower())
                ),
                None,
                "{command:?}"
            );
        }
    }
}
