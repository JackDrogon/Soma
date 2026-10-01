use super::*;
use crate::app::core::CoreState;
use crate::geometry::{Point, Rect, Size};
use std::cell::RefCell;
use std::fs::File;

/// Options resolved once at an output boundary, without retaining an option-store borrow.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TtyOutputOptions {
    default_terminal_is_screen: bool,
}

impl TtyOutputOptions {
    pub(crate) fn resolve(core: &CoreState, has_italics: bool) -> Self {
        Self {
            default_terminal_is_screen: has_italics
                && core
                    .options(OptionOwner::Global)
                    .with_string(b"default-terminal", |name| name == b"screen" || name.starts_with(b"screen-")),
        }
    }
}

/// Disjoint client fields used by output. No root, client borrow, or callback may enter a leaf.
pub(crate) struct TtyOutputContext<'a> {
    name: &'a [u8],
    flags: ClientFlags,
    theme: ClientTheme,
    theme_colours: &'a [Colour; ThemeColour::COUNT],
    written: &'a mut usize,
    discarded: &'a mut usize,
    options: TtyOutputOptions,
    log: &'a RefCell<Option<File>>,
    overlay: Option<OverlayClip<'a>>,
    has_overlay: bool,
    effects: TtyEffects,
}

pub(crate) struct OverlayClip<'a> {
    area: Rect,
    ranges: &'a mut VisibleRanges,
}

impl<'a> OverlayClip<'a> {
    pub(crate) fn new(area: Rect, ranges: &'a mut VisibleRanges) -> Self {
        Self {
            area,
            ranges,
        }
    }
}

impl<'a> TtyOutputContext<'a> {
    pub(crate) fn new(
        name: &'a [u8],
        flags: ClientFlags,
        theme: ClientTheme,
        theme_colours: &'a [Colour; ThemeColour::COUNT],
        counters: (&'a mut usize, &'a mut usize),
        options: TtyOutputOptions,
        log: &'a RefCell<Option<File>>,
    ) -> Self {
        Self {
            name,
            flags,
            theme,
            theme_colours,
            written: counters.0,
            discarded: counters.1,
            options,
            log,
            overlay: None,
            has_overlay: false,
            effects: TtyEffects::default(),
        }
    }

    // Capability bytes borrow a different Tty field. Sharing this accounting boundary avoids
    // cloning those strings just to pass the entire terminal to tty_add.
    pub(super) fn add(&mut self, output: &mut super::output::TtyOutput, blocked: bool, bytes: &[u8]) {
        if !output.queue(bytes, blocked) {
            return;
        }
        let debug_bytes = bytes
            .split(|&byte| byte == 0)
            .next()
            .unwrap_or_default();
        crate::log_debug!("{}: {}", LogBytes(self.name), LogBytes(debug_bytes));
        *self.written += bytes.len();
        if let Some(log) = self
            .log
            .borrow_mut()
            .as_mut()
        {
            // C ignores short and failed log writes.
            let _ = log.write(bytes);
        }
    }

    pub(crate) fn flags(&self) -> ClientFlags {
        self.flags
    }
    pub(crate) fn set_overlay(&mut self, has_overlay: bool, clip: Option<OverlayClip<'a>>) {
        self.has_overlay = has_overlay;
        self.overlay = clip;
    }
    pub(super) fn has_overlay(&self) -> bool {
        self.has_overlay
    }
    pub(crate) fn overlay_checks_content(&self) -> bool {
        self.overlay
            .is_some()
    }
    pub(super) fn ranges<'b>(&'b self, tty: &'b Tty) -> &'b VisibleRanges {
        match &self.overlay {
            Some(overlay) => overlay.ranges,
            None => &tty.r,
        }
    }
    pub(super) fn check_ranges(&mut self, tty: &mut Tty, position: Point, width: u32) {
        if let Some(overlay) = &mut self.overlay {
            crate::app::server_client::server_client_overlay_range(
                overlay.area,
                position,
                width,
                overlay.ranges,
            );
            return;
        }
        tty.r
            .ranges
            .clear();
        tty.r
            .ranges
            .push(VisibleRange {
                px: position.x,
                nx: width,
            });
    }
    pub(super) fn name(&self) -> &[u8] {
        self.name
    }
    pub(super) fn theme(&self) -> ClientTheme {
        self.theme
    }
    pub(super) fn theme_colours(&self) -> [Colour; ThemeColour::COUNT] {
        *self.theme_colours
    }
    pub(super) fn map_theme_colour(&self, colour: Colour) -> Colour {
        super::colours::resolve_theme_colour(colour, Some(*self.theme_colours))
    }
    pub(super) fn default_terminal_is_screen(&self) -> bool {
        self.options
            .default_terminal_is_screen
    }
    pub(super) fn discard(&mut self, bytes: usize) {
        *self.discarded += bytes;
    }
    pub(super) fn redraw(&mut self) {
        self.effects
            .redraw = true;
    }
    pub(super) fn redraw_target(&mut self) {
        self.effects
            .target_redraw = true;
    }
    pub(super) fn rearm_block(&mut self) {
        self.effects
            .block_deadline = Some(Instant::now() + TTY_BLOCK_INTERVAL);
    }
    pub(crate) fn effects(&self) -> TtyEffects {
        self.effects
    }
}

/// Effects are applied in their original order after the output projection ends.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct TtyEffects {
    pub(crate) redraw: bool,
    pub(crate) target_redraw: bool,
    pub(crate) block_deadline: Option<Instant>,
}

/// Read-only style dependencies after the legacy pointer boundary has been checked.
#[derive(Clone, Copy)]
pub(crate) struct TtyCellStyle<'a> {
    pub(super) defaults: &'a Cell,
    pub(super) palette: Option<&'a ColourPalette>,
    pub(super) dim: u32,
    pub(super) hyperlinks: Option<&'a Hyperlinks>,
}

impl Default for TtyCellStyle<'_> {
    fn default() -> Self {
        Self {
            defaults: &grid_default_cell,
            palette: None,
            dim: 0,
            hyperlinks: None,
        }
    }
}

impl<'a> TtyCellStyle<'a> {
    pub(crate) fn defaults(&self) -> &Cell {
        self.defaults
    }
    pub(crate) fn with_hyperlinks(mut self, hyperlinks: Option<&'a Hyperlinks>) -> Self {
        self.hyperlinks = hyperlinks;
        self
    }
    pub(crate) fn new(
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

/// Closed dispatch vocabulary: unlike a closure, it cannot re-enter the registry from output.
#[derive(Clone, Copy)]
pub(crate) enum TtyOutputCommand<'a> {
    Bytes(&'a [u8]),
    Code(TtyCode),
    CodeStrings(TtyCode, &'a [u8], &'a [u8]),
    Status(TtyCode, &'a [u8]),
    Progress(&'a ProgressBar),
    Block,
    BlockExpired,
    Mode(ScreenMode, Option<TtyScreenMode>),
    Reset,
    Invalidate,
    RegionOff,
    MarginOff,
    Cursor(u32, u32),
    Attributes(&'a Cell, TtyCellStyle<'a>),
    Cell(&'a Cell, TtyCellStyle<'a>),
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
    Command(TtyCommand<'a>, &'a TtyCommandContext),
    SyncStart,
    SyncEnd,
    Selection(&'a [u8], &'a [u8]),
    DrawLine {
        screen: &'a dyn crate::terminal::tty_draw::DrawingSource,
        source: Point,
        count: u32,
        destination: Point,
        style: Option<TtyCellStyle<'a>>,
    },
}

/// One drawing command on its way to every client showing a screen (tmux
/// `struct tty_ctx`): the screen state before the change, where the target
/// region sits, and the callbacks that place it on each client.
pub struct TtyCommandContext {
    screen: TtyDrawingScreen,
    /// Redraws the target whole when a command cannot be applied in place.
    pub(crate) redraw: TtyRedrawCallback,
    /// Whether a client is sent the command, placing the target on its terminal.
    pub set_client: TtySetClientCallback,
    /// Stable identity passed to callbacks instead of an object address.
    pub(crate) target: TtyCommandTarget,
    pub flags: TtyContextFlags,
    #[cfg(test)]
    record_command: Option<fn(&Self, TtyCommand<'_>)>,
    /// Cursor and scroll region before the screen was updated: where the
    /// command applies, as the screen already holds the new values.
    cursor: Point,
    pub scroll_upper: u32,
    pub scroll_lower: u32,
    /// Where the target region (usually a pane) starts, moved down past a
    /// status line at the top.
    pub offset_x: i32,
    pub offset_y: i32,
    /// Where the target region starts in its window, without that move.
    pub window_offset_x: i32,
    pub window_offset_y: i32,
    /// The target region's size.
    size: Size,
    /// The colour used for clearing.
    background: Colour,
    pub defaults: Cell,
    pub(crate) style: TtyCommandStyle,
    /// The part of the containing region (usually the window) the client's
    /// terminal shows.
    pub visible_x: u32,
    pub visible_y: u32,
    pub visible_width: u32,
    pub visible_height: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TtyCommandTarget {
    #[default]
    Detached,
    Pane {
        pane: PaneKey,
    },
    Popup {
        client: ClientKey,
        job: JobId,
        borderless: bool,
        x: u32,
        y: u32,
    },
}

bitflags::bitflags! {
    /// How a tty command is sent (tmux `TTY_CTX_*`). The bit values are tmux's.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct TtyContextFlags: u32 {
        /// The text continues a line that wrapped into this one.
        const WRAPPED = 0x1;
        /// Also send to clients whose current window does not show the pane.
        const INVISIBLE_PANES = 0x2;
        /// The window is bigger than the client's terminal.
        const WINDOW_BIGGER = 0x4;
        /// Start synchronized output for the command.
        const SYNC = 0x8;
        /// Synchronize only when the command is also marked `SYNC`.
        const OVERLAY_SYNC = 0x10;
        /// Forget the terminal's cell state around the cell.
        const CELL_INVALIDATE = 0x20;
        /// Other panes cover part of the target pane.
        const PANE_OBSCURED = 0x40;
    }
}

impl Default for TtyCommandContext {
    /// An empty command context, before its screen writer installs a target and drawing state.
    fn default() -> Self {
        Self {
            screen: TtyDrawingScreen::default(),
            redraw: None,
            set_client: None,
            target: TtyCommandTarget::Detached,
            flags: TtyContextFlags::empty(),
            #[cfg(test)]
            record_command: None,
            cursor: Point::default(),
            scroll_upper: 0,
            scroll_lower: 0,
            offset_x: 0,
            offset_y: 0,
            window_offset_x: 0,
            window_offset_y: 0,
            size: Size::default(),
            background: Colour::Basic(AnsiColour::Black),
            defaults: Cell::ZEROED,
            style: TtyCommandStyle::default(),
            visible_x: 0,
            visible_y: 0,
            visible_width: 0,
            visible_height: 0,
        }
    }
}

impl TtyCommandContext {
    pub(crate) fn prepare_dispatch<'context, 'command>(
        &'context mut self,
        command: TtyCommand<'command>,
        screen: &Screen,
    ) -> PreparedTtyDispatch<'context, 'command> {
        if let Some((first_row, last_row)) = command.capture_rows(self) {
            self.snapshot_screen(screen, first_row, last_row);
        }
        PreparedTtyDispatch::new(command, self)
    }

    pub(crate) fn cursor(&self) -> Point {
        self.cursor
    }

    pub(crate) fn move_cursor(&mut self, cursor: Point) {
        self.cursor = cursor;
    }

    pub(crate) fn size(&self) -> Size {
        self.size
    }

    pub(crate) fn capture_drawing_state(&mut self, screen: &Screen) {
        let grid = screen.grid();
        self.size = Size {
            width: grid.width,
            height: grid.height,
        };
        self.cursor = Point {
            x: screen.cursor_x,
            y: screen.cursor_y,
        };
        self.scroll_upper = screen.scroll_upper;
        self.scroll_lower = screen.scroll_lower;
        self.style
            .set_hyperlinks(
                screen
                    .hyperlinks
                    .as_ref(),
            );
    }

    pub(crate) fn clear_with(&mut self, background: Colour) {
        self.background = background;
    }

    pub(crate) fn background(&self) -> Colour {
        self.background
    }

    pub(super) fn drawing_screen(&self) -> &TtyDrawingScreen {
        &self.screen
    }

    pub(crate) fn terminal_offset(&self) -> Point<i32> {
        Point {
            x: self.offset_x,
            y: self.offset_y,
        }
    }

    pub(crate) fn window_offset(&self) -> Point<i32> {
        Point {
            x: self.window_offset_x,
            y: self.window_offset_y,
        }
    }

    pub(crate) fn visible_rect(&self) -> Rect {
        Rect {
            origin: Point {
                x: self.visible_x,
                y: self.visible_y,
            },
            size: Size {
                width: self.visible_width,
                height: self.visible_height,
            },
        }
    }

    pub(super) fn cell_style(&self) -> TtyCellStyle<'_> {
        TtyCellStyle {
            defaults: &self.defaults,
            palette: self
                .style
                .palette(),
            dim: self
                .style
                .dim,
            hyperlinks: self
                .style
                .hyperlinks
                .as_ref(),
        }
    }

    pub(super) fn snapshot_screen(&mut self, source: &Screen, first_row: u32, last_row: u32) {
        self.screen = TtyDrawingScreen::capture(source, first_row, last_row);
    }

    /// Where column `x` of the target region is on the client's terminal.
    pub(super) fn terminal_x(&self, x: u32) -> Option<u32> {
        u32::try_from(self.offset_x + x as i32 - self.visible_x as i32).ok()
    }

    /// Where row `y` of the target region is on the client's terminal.
    pub(super) fn terminal_y(&self, y: u32) -> Option<u32> {
        u32::try_from(self.offset_y + y as i32 - self.visible_y as i32).ok()
    }
}

#[derive(Default)]
pub(crate) struct TtyCommandStyle {
    palette: Option<Rc<ColourPalette>>,
    dim: u32,
    hyperlinks: Option<Hyperlinks>,
}

impl TtyCommandStyle {
    pub(crate) fn dim_mut(&mut self) -> &mut u32 {
        &mut self.dim
    }

    pub(crate) fn set_palette(&mut self, palette: &ColourPalette) {
        self.palette = Some(tty_palette_snapshot(palette));
    }

    pub(crate) fn set_palette_snapshot(&mut self, palette: Rc<ColourPalette>) {
        self.palette = Some(palette);
    }

    pub(crate) fn set_hyperlinks(&mut self, hyperlinks: Option<&Hyperlinks>) {
        self.hyperlinks = hyperlinks.cloned();
    }

    pub(crate) fn palette(&self) -> Option<&ColourPalette> {
        self.palette
            .as_deref()
    }
}

/// The palette a queued command draws with. Taken for every command, so it is
/// a plain copy: the tables are usually absent and cost nothing to clone.
pub(crate) fn tty_palette_snapshot(palette: &ColourPalette) -> Rc<ColourPalette> {
    Rc::new(palette.clone())
}

pub type TtySetClientCallback = Option<fn(&CoreState, &mut TtyCommandContext, ClientKey) -> i32>;
pub(crate) type TtyRedrawCallback = Option<fn(&CoreState, &TtyCommandContext)>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_context_keeps_zeroed_defaults() {
        let context = TtyCommandContext::default();
        assert_eq!(context.target, TtyCommandTarget::Detached);
        assert_eq!(context.background, Colour::Basic(AnsiColour::Black));
        assert_eq!(context.defaults, Cell::ZEROED);
        assert_eq!(
            context
                .defaults
                .underline_colour,
            Cell::ZEROED.underline_colour
        );
        assert_ne!(context.defaults, grid_default_cell);
        assert!(
            context
                .flags
                .is_empty()
        );
        assert!(
            context
                .redraw
                .is_none()
        );
        assert!(
            context
                .set_client
                .is_none()
        );
        assert_eq!(context.cursor(), Point::default());
        assert_eq!(context.size(), Size::default());
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::{TtyCommand, TtyCommandContext};
    use crate::app::core::{CoreOwner, test_core};
    use crate::config::options::OptionDef;
    pub(crate) use crate::terminal::tty::tests::Fixture;

    pub(crate) fn drawing_core() -> CoreOwner {
        let core = test_core();
        let extended_keys = OptionDef::find(b"extended-keys").expect("extended-keys is a known option");
        core.global_options()
            .borrow_mut()
            .set_default(&core, extended_keys);
        core
    }

    impl TtyCommandContext {
        pub(crate) fn record_commands(&mut self, record: fn(&Self, TtyCommand<'_>)) {
            self.record_command = Some(record);
        }

        pub(crate) fn record_dispatch(&self, command: TtyCommand<'_>) {
            if let Some(record) = self.record_command {
                record(self, command);
            }
        }
    }
}
