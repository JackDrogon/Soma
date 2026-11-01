use std::mem;
use std::ops::{Deref, DerefMut};

use soma_kernel::cell::Cell;
use soma_kernel::colour::colour::{AnsiColour, Colour};
use soma_kernel::colour::colour_palette::ColourPalette;
use soma_kernel::geometry::{Point, Rect, Size};
use soma_kernel::model_key::PaneKey;

use crate::hyperlinks::Hyperlinks;
use crate::screen::screen::Screen;
use crate::screen_output::{CellStyle, DrawingFlags, ScreenOutputCommand};
use crate::screen_write::drawing_screen::DrawingScreen;

/// Selects the existing TTY fallback without retaining its host or an executable callback.
/// Execution happens after screen/output borrows end, so either route may re-enter its pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RedrawRoute {
    /// Falls back to the pane's ordinary redraw policy.
    Pane,
    /// Accumulates damage through the pane's synchronized-output redraw policy.
    SyncPane,
}

/// Selects the existing pane-client policy; the executor supplies its host after screen release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientRoute {
    /// Selects clients displaying the target pane and computes their individual placement.
    PaneClients,
}

/// Stable target identity passed to callbacks without retaining an owner borrow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DrawingTarget {
    #[default]
    /// A standalone screen with no live pane for callbacks to resolve.
    Detached,
    /// A registered pane resolved when output or redraw callbacks run.
    Pane {
        /// Registry identity retained without borrowing or owning the pane.
        pane: PaneKey,
    },
}

/// Style dependencies retained across source-screen release.
#[derive(Default)]
struct DrawingStyle {
    palette: Option<ColourPalette>,
    dim: u32,
    hyperlinks: Option<Hyperlinks>,
}

/// One axis of a target region clipped to the client's viewport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClippedSpan {
    /// Cells left off at the start of the span.
    pub skip: u32,
    /// Zero-based output position along this axis after viewport clipping.
    pub start: u32,
    /// Number of visible character cells remaining along this axis.
    pub length: u32,
}

/// Screen-independent drawing facts and output routes for one synchronous emission.
/// Captured rows and style outlive screen release; per-client placement is updated during fan-out.
#[derive(Default)]
pub struct DrawingContext {
    facts: DrawingFacts,
    redraw: Option<RedrawRoute>,
    client: Option<ClientRoute>,
}

/// Callback-independent drawing state, borrowed directly by terminal output handlers.
/// Owns the only copy of captured rows, style and per-client placement facts.
pub struct DrawingFacts {
    screen: DrawingScreen,
    target: DrawingTarget,
    flags: DrawingFlags,
    cursor: Point,
    scroll_region: (u32, u32),
    terminal_offset: Point<i32>,
    window_offset: Point<i32>,
    size: Size,
    background: Colour,
    defaults: Cell,
    style: DrawingStyle,
    visible: Rect,
}

impl Default for DrawingFacts {
    /// Preserves the zeroed command defaults until the writer installs target style.
    fn default() -> Self {
        Self {
            screen: DrawingScreen::default(),
            target: DrawingTarget::Detached,
            flags: DrawingFlags::empty(),
            cursor: Point::default(),
            scroll_region: (0, 0),
            terminal_offset: Point::default(),
            window_offset: Point::default(),
            size: Size::default(),
            background: Colour::Basic(AnsiColour::Black),
            defaults: Cell::ZEROED,
            style: DrawingStyle::default(),
            visible: Rect::default(),
        }
    }
}

impl DrawingContext {
    /// Borrows the same facts that capture and client selection update, without exposing routes.
    pub fn facts(&self) -> &DrawingFacts {
        &self.facts
    }

    /// Deferred redraw policy; `None` means this target has no redraw callback.
    pub fn redraw_route(&self) -> Option<RedrawRoute> {
        self.redraw
    }

    /// Installs the fallback to execute after source-screen borrows have ended.
    pub fn set_redraw_route(&mut self, redraw: Option<RedrawRoute>) {
        self.redraw = redraw;
    }

    /// Client-selection policy, absent for a detached drawing target.
    pub fn client_route(&self) -> Option<ClientRoute> {
        self.client
    }

    /// Selects client fan-out without retaining a callback or borrowing its host.
    pub fn set_client_route(&mut self, client: Option<ClientRoute>) {
        self.client = client;
    }
}

impl Deref for DrawingContext {
    type Target = DrawingFacts;

    fn deref(&self) -> &DrawingFacts {
        self.facts()
    }
}

impl DerefMut for DrawingContext {
    fn deref_mut(&mut self) -> &mut DrawingFacts {
        &mut self.facts
    }
}

impl DrawingFacts {
    /// Stable target identity, usable after the source screen is released.
    pub fn target(&self) -> DrawingTarget {
        self.target
    }

    /// Records target identity before synchronous client fan-out begins.
    pub fn set_target(&mut self, target: DrawingTarget) {
        self.target = target;
    }

    /// Placement and emission policy for the current drawing command.
    pub fn flags(&self) -> DrawingFlags {
        self.flags
    }

    /// Borrows command policy for initialization and per-client placement updates.
    pub fn flags_mut(&mut self) -> &mut DrawingFlags {
        &mut self.flags
    }

    /// Retained target defaults used to resolve unspecified cell colours.
    pub fn defaults(&self) -> &Cell {
        &self.defaults
    }

    /// Borrows target defaults while preparing a command, before client emission.
    pub fn defaults_mut(&mut self) -> &mut Cell {
        &mut self.defaults
    }

    /// Records the target's percentage dim level for subsequent cell styling.
    pub fn set_dim(&mut self, dim: u32) {
        self.style
            .dim = dim;
    }

    /// Retains a palette snapshot so emission need not borrow the live pane.
    pub fn set_palette(&mut self, palette: &ColourPalette) {
        self.style
            .palette = Some(palette.clone());
    }

    /// Resolves only unspecified target defaults from the initializer's retained palette.
    pub fn apply_palette_defaults(&mut self) {
        let Some(palette) = self
            .style
            .palette
            .as_ref()
        else {
            return;
        };
        if self
            .defaults
            .foreground
            == Colour::Default
        {
            self.defaults
                .foreground = palette.foreground();
        }
        if self
            .defaults
            .background
            == Colour::Default
        {
            self.defaults
                .background = palette.background();
        }
    }

    /// Pre-command cursor position in zero-based screen cells.
    pub fn cursor(&self) -> Point {
        self.cursor
    }

    /// Replaces the command's screen-cell cursor without moving the live screen cursor.
    pub fn move_cursor(&mut self, cursor: Point) {
        self.cursor = cursor;
    }

    /// Captured target dimensions in cells, independent of later screen mutations.
    pub fn size(&self) -> Size {
        self.size
    }

    /// Inclusive top row of the captured screen scroll region.
    pub fn scroll_upper(&self) -> u32 {
        self.scroll_region
            .0
    }

    /// Inclusive bottom row of the captured screen scroll region.
    pub fn scroll_lower(&self) -> u32 {
        self.scroll_region
            .1
    }

    /// Borrows the inclusive bottom row for clipping before scroll emission.
    pub(crate) fn scroll_lower_mut(&mut self) -> &mut u32 {
        &mut self
            .scroll_region
            .1
    }

    /// Installs inclusive screen-row bounds for this command's scrolling operation.
    pub(crate) fn set_scroll_region(&mut self, region: (u32, u32)) {
        self.scroll_region = region;
    }

    /// Copies pre-update geometry and shares the screen's existing hyperlink handle.
    /// Post-update rows are captured separately, immediately before releasing the source screen.
    pub fn capture_drawing_state(&mut self, screen: &Screen) {
        let grid = screen.grid();
        self.size = Size {
            width: grid.width(),
            height: grid.height(),
        };
        self.cursor = screen.cursor();
        self.scroll_region = screen.scroll_region();
        self.style
            .hyperlinks = screen
            .hyperlinks()
            .cloned();
    }

    /// Captures exactly the post-update rows required by the command, without retaining its screen.
    pub fn capture_command(&mut self, command: ScreenOutputCommand<'_>, screen: &Screen) {
        if let Some((first_row, last_row)) = command.capture_rows(
            self.cursor
                .y,
            self.scroll_region,
        ) {
            self.screen
                .capture_into(screen, first_row, last_row);
        }
    }

    /// Selects the erase background without changing retained cell defaults.
    pub(crate) fn clear_with(&mut self, background: Colour) {
        self.background = background;
    }

    /// Erase background requested by the current drawing command.
    pub fn background(&self) -> Colour {
        self.background
    }

    /// Captured post-command rows, valid without borrowing the original screen.
    pub fn drawing_screen(&self) -> &DrawingScreen {
        &self.screen
    }

    /// Signed target origin on the terminal, including any top status-line offset.
    pub fn terminal_offset(&self) -> Point<i32> {
        self.terminal_offset
    }

    /// Borrows the signed cell origin on this client, including top status lines.
    pub fn terminal_offset_mut(&mut self) -> &mut Point<i32> {
        &mut self.terminal_offset
    }

    /// Signed target origin in its window, before terminal status-line adjustment.
    pub(crate) fn window_offset(&self) -> Point<i32> {
        self.window_offset
    }

    /// Borrows the signed cell origin in the window, before status-line adjustment.
    pub fn window_offset_mut(&mut self) -> &mut Point<i32> {
        &mut self.window_offset
    }

    /// Client viewport in window-cell coordinates, used when the window exceeds the terminal.
    pub fn visible_rect(&self) -> Rect {
        self.visible
    }

    /// Borrows the client viewport while selecting that client's placement facts.
    pub fn visible_rect_mut(&mut self) -> &mut Rect {
        &mut self.visible
    }

    /// Borrows retained style for output without consulting live pane state.
    pub fn cell_style(&self) -> CellStyle<'_> {
        CellStyle::new(
            &self.defaults,
            self.style
                .palette
                .as_ref(),
            self.style
                .dim,
            self.style
                .hyperlinks
                .as_ref(),
        )
    }

    /// Exchanges captured-row storage with the writer to reuse allocations between emissions.
    pub(crate) fn swap_drawing_screen(&mut self, drawing: &mut DrawingScreen) {
        mem::swap(&mut self.screen, drawing);
    }

    /// Where column `x` of the target region is on the client's terminal.
    pub fn terminal_x(&self, x: u32) -> Option<u32> {
        u32::try_from(
            self.terminal_offset
                .x
                + x as i32
                - self
                    .visible
                    .origin
                    .x as i32,
        )
        .ok()
    }

    /// Where row `y` of the target region is on the client's terminal.
    pub fn terminal_y(&self, y: u32) -> Option<u32> {
        u32::try_from(
            self.terminal_offset
                .y
                + y as i32
                - self
                    .visible
                    .origin
                    .y as i32,
        )
        .ok()
    }

    /// Clips a target line to the visible columns and terminal row.
    pub fn clamp_line(&self, px: u32, py: u32, nx: u32) -> Option<(ClippedSpan, u32)> {
        if !self.is_visible(px, py, nx, 1) {
            return None;
        }
        let window_x = self
            .window_offset
            .x
            + px as i32;
        let columns = clip_span(
            window_x
                >= self
                    .visible
                    .origin
                    .x as i32,
            window_x,
            self.terminal_offset
                .x
                + px as i32,
            nx,
            self.visible
                .origin
                .x,
            self.visible
                .size
                .width,
        );
        if columns.length > nx {
            soma_platform::fatalx!("tty_clamp_line: x too big, {} > {nx}", columns.length);
        }
        Some((columns, self.terminal_y(py)?))
    }

    /// Clips a target rectangle, preserving C's unsigned-origin area-clamp boundary.
    /// Port of `tty_clamp_area()`; spans use screen cells and retain the existing signed-offset policy.
    pub fn clamp_area(&self, px: u32, py: u32, nx: u32, ny: u32) -> Option<(ClippedSpan, ClippedSpan)> {
        // Step 1: reject invisible rectangles before applying either axis's clipping rules.
        if !self.is_visible(px, py, nx, ny) {
            return None;
        }
        let visible_origin = self
            .visible
            .origin;
        let visible_size = self
            .visible
            .size;
        let terminal = self.terminal_offset;
        let window = self.window_offset;
        let window_x = window.x + px as i32;
        let window_y = window.y + py as i32;
        // Step 2: clip columns, retaining C's unsigned boundary for a negative pane origin.
        let mut columns = clip_span(
            window_x >= visible_origin.x as i32,
            window_x,
            terminal.x + px as i32,
            nx,
            visible_origin.x,
            visible_size.width,
        );
        if !self
            .flags
            .contains(DrawingFlags::WINDOW_BIGGER)
            && window_x < 0
            && window_x + nx as i32 >= 0
        {
            columns = ClippedSpan {
                skip: 0,
                // A negative pane offset crosses C's unsigned area-clamp boundary.
                start: (terminal.x as u32)
                    .wrapping_add(px)
                    .wrapping_sub(visible_origin.x),
                length: nx,
            };
        }
        if columns.length > nx {
            soma_platform::fatalx!("tty_clamp_area: x too big, {} > {nx}", columns.length);
        }
        // Step 3: clip rows in window coordinates, then place them below top status lines.
        let visible_y = visible_origin.y as i32;
        let visible_bottom = visible_y + visible_size.height as i32;
        let status_top = (terminal.y - window.y) as u32;
        let rows = match (window_y >= visible_y, window_y + ny as i32 <= visible_bottom) {
            (true, true) => ClippedSpan {
                skip: 0,
                start: (terminal.y + py as i32 - visible_y) as u32,
                length: ny,
            },
            (false, false) => ClippedSpan {
                skip: (visible_y - window_y) as u32,
                start: status_top,
                length: visible_size.height,
            },
            (false, true) => {
                let skip = (visible_y - window_y) as u32;
                ClippedSpan {
                    skip,
                    start: status_top,
                    length: ny - skip,
                }
            }
            (true, false) => ClippedSpan {
                skip: 0,
                start: (terminal.y + py as i32 - visible_y) as u32,
                length: (visible_bottom - window_y) as u32,
            },
        };
        if rows.length > ny {
            soma_platform::fatalx!("tty_clamp_area: y too big, {} > {ny}", rows.length);
        }
        Some((columns, rows))
    }

    /// Whether a nonempty target rectangle intersects the visible terminal viewport.
    pub fn is_visible(&self, x: u32, y: u32, width: u32, height: u32) -> bool {
        if width == 0 || height == 0 {
            return false;
        }
        if !self
            .flags
            .contains(DrawingFlags::WINDOW_BIGGER)
        {
            return true;
        }
        let offset = self.window_offset();
        let x = offset.x + x as i32;
        let y = offset.y + y as i32;
        if self
            .visible
            .size
            .width
            == 0
            || self
                .visible
                .size
                .height
                == 0
            || x < 0
            || y < 0
        {
            // C treats a negative origin as an unsigned coordinate beyond the view.
            return false;
        }
        let right = i64::from(
            self.visible
                .origin
                .x,
        ) + i64::from(
            self.visible
                .size
                .width,
        );
        let bottom = i64::from(
            self.visible
                .origin
                .y,
        ) + i64::from(
            self.visible
                .size
                .height,
        );
        x + width as i32
            > self
                .visible
                .origin
                .x as i32
            && i64::from(x) < right
            && y + height as i32
                > self
                    .visible
                    .origin
                    .y as i32
            && i64::from(y) < bottom
    }
}

/// Clips a window span after accounting for terminal status-line offsets.
/// The caller chooses the signed-origin visibility rule, as C differs for lines and areas.
fn clip_span(
    starts_visible: bool,
    window_start: i32,
    terminal_start: i32,
    length: u32,
    visible_start: u32,
    visible_length: u32,
) -> ClippedSpan {
    let visible_end = i64::from(visible_start) + i64::from(visible_length);
    let ends_visible = i64::from(window_start + length as i32) <= visible_end;
    match (starts_visible, ends_visible) {
        (true, true) => ClippedSpan {
            skip: 0,
            // Negative terminal positions are clipped at the drawing boundary.
            start: (terminal_start - visible_start as i32).max(0) as u32,
            length,
        },
        // Cut at both ends: tmux skips `visible_start` cells.
        (false, false) => ClippedSpan {
            skip: visible_start,
            start: 0,
            length: visible_length,
        },
        (false, true) => {
            let skip = u32::try_from(visible_start as i32 - terminal_start).unwrap_or(length);
            ClippedSpan {
                skip,
                start: 0,
                length: length.saturating_sub(skip),
            }
        }
        (true, false) => {
            let start = (terminal_start - visible_start as i32).max(0) as u32;
            ClippedSpan {
                skip: 0,
                start,
                length: visible_length.saturating_sub(start),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facts_borrow_observes_context_updates_without_copying_storage() {
        use std::ptr;
        let mut context = DrawingContext::default();
        assert!(ptr::eq(context.facts(), &*context));
        assert!(ptr::eq(
            context
                .facts()
                .drawing_screen(),
            context.drawing_screen()
        ));
        assert!(ptr::eq(
            context
                .facts()
                .defaults(),
            context.defaults()
        ));

        context.move_cursor(Point {
            x: 3,
            y: 4,
        });
        context.set_scroll_region((1, 6));
        *context.terminal_offset_mut() = Point {
            x: -2,
            y: 1,
        };
        context
            .flags_mut()
            .insert(DrawingFlags::SYNC);
        context.clear_with(Colour::Default);
        *context.defaults_mut() = Cell::default();

        let facts = context.facts();
        assert_eq!(
            facts.cursor(),
            Point {
                x: 3,
                y: 4
            }
        );
        assert_eq!((facts.scroll_upper(), facts.scroll_lower()), (1, 6));
        assert_eq!(facts.terminal_x(3), Some(1));
        assert_eq!(facts.terminal_y(4), Some(5));
        assert!(
            facts
                .flags()
                .contains(DrawingFlags::SYNC)
        );
        assert_eq!(facts.background(), Colour::Default);
        assert_eq!(*facts.defaults(), Cell::default());
    }

    #[test]
    fn different_routes_expose_the_same_concrete_facts_type() {
        let mut first = DrawingContext::default();
        let mut second = DrawingContext::default();
        first.set_redraw_route(Some(RedrawRoute::Pane));
        second.set_redraw_route(Some(RedrawRoute::SyncPane));
        first.move_cursor(Point {
            x: 2,
            y: 1,
        });
        second.move_cursor(Point {
            x: 2,
            y: 1,
        });

        for facts in [first.facts(), second.facts()] {
            assert_eq!(
                facts.cursor(),
                Point {
                    x: 2,
                    y: 1
                }
            );
        }
    }
}
