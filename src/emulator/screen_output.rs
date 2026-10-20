use crate::emulator::drawing_context::DrawingContext;
use crate::emulator::screen::{CursorStyle, Hyperlinks, Screen, ScreenMode};
use crate::emulator::screen_write::WriterScreen;
use crate::emulator::writer_dispatch_state::WriterDispatchState;
use crate::kernel::cell::{Cell, GRID_DEFAULT_CELL};
use crate::kernel::colour::{Colour, ColourPalette};
use crate::kernel::geometry::Point;
use smallvec::SmallVec;
use std::ops::Range;

/// Half-open window-coordinate spans, retaining two inline slots for the common clipped row.
pub type DrawingRanges = SmallVec<[Range<u32>; 2]>;

/// Fallback scope for an incremental command whose pane is partly obscured.
pub enum Redraw {
    Line(u32),
    Pane,
}

/// Totals the widths of computed emission spans without modifying their table.
pub(crate) fn visible_width(ranges: &[Range<u32>]) -> u32 {
    ranges
        .iter()
        .map(|range| range.end - range.start)
        .sum()
}

/// Terminal emission service; state, route data and borrowed payloads remain emulator-owned.
/// Implementations must preserve the writer's screen-release and callback boundaries.
pub trait ScreenOutput {
    /// Prepares placement/style and optional sync/obscuration state before one emission.
    /// Release the source screen through `WriterScreen` around model reads or reentrant callbacks.
    fn initialize(
        &self,
        state: &mut WriterDispatchState,
        screen: &mut WriterScreen<'_>,
        context: &mut DrawingContext,
        is_sync: bool,
        check_obscured: bool,
    );
    /// Captures required post-update rows, then synchronously fans out the borrowed command payload.
    /// Payloads must not borrow the source screen; callbacks may read it while the writer is released.
    fn send(
        &self,
        state: &mut WriterDispatchState,
        screen: &mut WriterScreen<'_>,
        command: ScreenOutputCommand<'_>,
        context: &mut DrawingContext,
    );
    /// Redraws visible screen row `y` through the target's existing route, respecting screen release.
    fn redraw_line(
        &self,
        state: &mut WriterDispatchState,
        screen: &mut WriterScreen<'_>,
        context: &mut DrawingContext,
        y: u32,
    );
    /// Requests a whole-target redraw instead of emitting an unsafe incremental update.
    fn redraw_pane(
        &self,
        state: &mut WriterDispatchState,
        screen: &mut WriterScreen<'_>,
        context: &mut DrawingContext,
    );
    /// Emits the command when unobscured, otherwise applies its line/pane redraw fallback.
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
    fn redraw(&self, context: &DrawingContext, row: u32, count: u32);
    /// Checks whether another pane covers this writer target, caching the answer for this writer.
    fn pane_is_obscured(&self, state: &mut WriterDispatchState) -> bool;
    /// Computes uncovered half-open window-column ranges for the requested signed window row/span.
    /// Any model access must occur with the writer's source screen released.
    fn uncovered_ranges(
        &self,
        state: &WriterDispatchState,
        screen: &mut WriterScreen<'_>,
        x: i32,
        y: i32,
        width: u32,
    ) -> DrawingRanges;
    /// Whether window column `x` belongs to one of the uncovered half-open ranges.
    fn position_is_visible(&self, ranges: &[Range<u32>], x: u32) -> bool;
    /// Signed cell origin in the window, or the detached target's zero origin.
    fn pane_offset(&self, state: &WriterDispatchState) -> Point<i32>;
    /// Decides whether `count` visible rows from `y` may draw now, recording dirty rows during sync.
    /// The requested range must lie within the initialized screen; model access uses screen release.
    fn should_draw_lines(
        &self,
        state: &WriterDispatchState,
        screen: &mut WriterScreen<'_>,
        y: u32,
        count: u32,
    ) -> bool;
    /// Updates writer cursor axes for emission; `None` preserves the corresponding screen coordinate.
    fn set_cursor(
        &self,
        state: &WriterDispatchState,
        screen: &mut WriterScreen<'_>,
        x: Option<u32>,
        y: Option<u32>,
    );
    /// Emits deferred upward scrolling with the sync redraw route temporarily installed.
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
    Stop,
    Skip,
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
    pub cursor_style: CursorStyle,
    pub default_cursor_style: CursorStyle,
    pub cursor_colour: Colour,
    pub default_cursor_colour: Colour,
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
    RedrawLine(u32),
    InsertCharacters(u32),
    DeleteCharacters(u32),
    ClearCharacters(u32),
    InsertLines(u32),
    DeleteLines(u32),
    ReverseIndex,
    ScrollUp(u32),
    ScrollDown(u32),
    ClearEndOfScreen,
    ClearStartOfScreen,
    ClearScreen,
    AlignmentTest,
    Cell(&'a Cell),
    Cells {
        cell: &'a Cell,
        bytes: &'a [u8],
    },
    SetSelection {
        clip: &'a [u8],
        data: &'a [u8],
    },
    RawString(&'a [u8]),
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
