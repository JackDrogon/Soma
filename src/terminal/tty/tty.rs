use super::*;
use crate::geometry::{Point, Rect, Size};
use crate::terminal::grid::LineFlags;
use crate::terminal::tty_acs::{AcsDrawing, tty_acs_get};
use crate::terminal::tty_draw::DrawingSource;
use crate::terminal::tty_keys::mouse_button;
use std::io::{self, IsTerminal};

#[path = "native.rs"]
mod native;
pub(crate) use native::TtyClientHandle;
pub(crate) use native::{TtyDriveOutcome, TtyDriver, TtyNative};
#[path = "context.rs"]
mod context;
#[path = "deadlines.rs"]
mod deadlines;
pub use context::*;
#[path = "code.rs"]
mod code;
pub use code::*;
#[path = "lifecycle.rs"]
mod lifecycle;
pub(crate) use lifecycle::TtyClient;
pub use lifecycle::tty_create_log;
#[path = "output.rs"]
mod output;
#[path = "requests.rs"]
mod requests;
use output::is_printable;
#[path = "cursor.rs"]
mod cursor;
pub(crate) use cursor::*;
#[path = "viewport.rs"]
mod viewport;
pub(crate) use viewport::*;
#[path = "clip.rs"]
mod clip;
pub(crate) use clip::TtyClip;
use clip::for_each_range;
#[path = "commands.rs"]
mod commands;
pub use commands::*;
#[path = "colours.rs"]
mod colours;
#[path = "defaults.rs"]
mod defaults;
pub(crate) use defaults::TtyPaneStyle;
#[path = "attributes.rs"]
mod attributes;
use colours::{
    ColourCapabilities, TtyColourWriter, select_background, select_foreground, select_underline, write_colours,
};

/// Handles mouse motion or release while a drag started by a command or mode is in progress.
pub type MouseDragFn = fn(&crate::app::core::CoreState, ClientKey, &MouseEvent);

#[derive(Default)]
struct TtyMouseDrag {
    button: Option<u32>,
    origin: Point,
    scrolling: bool,
    slider_grab: Option<i32>,
    last_pane: Option<u32>,
    update: Option<MouseDragFn>,
    release: Option<MouseDragFn>,
}

pub struct Tty {
    model: Option<CoreHandle>,
    client_key: Option<ClientKey>,
    last_requests: i64,
    /// The outer terminal's size in cells.
    width: u32,
    height: u32,
    xpixel: u32,
    ypixel: u32,
    /// Where the outer terminal's cursor is known to be; `None` when unknown.
    cursor_x: Option<u32>,
    cursor: cursor::TtyCursor,
    /// The window is bigger than the terminal, so only the offset area below is drawn.
    window_bigger: bool,
    offset_x: u32,
    offset_y: u32,
    offset_width: u32,
    offset_height: u32,
    /// The modes the outer terminal was last put in.
    mode: ScreenMode,
    /// The outer terminal's own foreground and background, once it reports them.
    fg: Option<Colour>,
    bg: Option<Colour>,
    output: output::TtyOutput,
    deadlines: deadlines::TtyDeadlines,
    tio: Option<Termios>,
    r: VisibleRanges,
    attributes: attributes::TtyAttributes,
    flags: TtyFlags,
    /// Present while the tty is open; dropping it also removes its registry entry.
    term: Option<Box<TermCaps>>,
    mouse_last_x: u32,
    mouse_last_y: u32,
    mouse_last_b: u32,
    mouse_drag: TtyMouseDrag,
    /// Built by `tty_keys_build` when the tty opens; emptied when it closes.
    key_trie: Box<KeyTrie>,
    input: Vec<u8>,
    native: Box<TtyNative>,
}

impl Tty {
    /// Draws a cell unless it is padding, covered, or would scroll a terminal without automatic margins.
    fn cell_output(&mut self, out: &mut TtyOutputContext<'_>, cell: &Cell, style: TtyCellStyle<'_>) {
        if self
            .term()
            .flags()
            .contains(TermFlags::NO_AM)
            && self
                .cursor
                .row()
                .is_some()
            && self
                .cursor
                .row()
                == self.last_row()
            && self
                .cursor_x
                .is_some()
            && self.cursor_x == self.last_column()
        {
            return;
        }
        if cell
            .flags
            .contains(CellFlags::PADDING)
        {
            return;
        }
        let column = self
            .cursor_x
            .unwrap_or(u32::MAX);
        let row = self
            .cursor
            .row()
            .unwrap_or(u32::MAX);
        if !self.check_overlay(out, column, row) {
            return;
        }
        let cell = self.check_codeset_for(cell, out.flags());
        self.attributes_output(out, &cell, style);
        let character = &cell.character;
        if character.len() == 1 {
            if is_printable(character.first_byte()) {
                self.put_byte(out, character.first_byte());
            }
            return;
        }
        self.put_text(out, character.as_bytes(), u32::from(character.width()));
    }

    /// Applies pane defaults, palette and terminal capabilities before emitting changed cell attributes.
    fn attributes_output(&mut self, out: &mut TtyOutputContext<'_>, cell: &Cell, style: TtyCellStyle<'_>) {
        let defaults = style.defaults;
        let palette = style.palette;
        let mut drawn = *cell;
        if !cell
            .flags
            .contains(CellFlags::NO_PALETTE)
        {
            if drawn.foreground == Colour::Default {
                drawn.foreground = defaults.foreground;
            }
            if drawn.background == Colour::Default {
                drawn.background = defaults.background;
            }
            if let Some(palette) = palette {
                if let Some(colour) = palette.get(drawn.foreground) {
                    drawn.foreground = colour;
                }
                if let Some(colour) = palette.get(drawn.background) {
                    drawn.background = colour;
                }
            }
        }
        drawn.foreground = out.map_theme_colour(drawn.foreground);
        drawn.background = out.map_theme_colour(drawn.background);
        drawn.underline_colour = out.map_theme_colour(drawn.underline_colour);
        if style.dim != 0 {
            drawn.foreground = self.dim_default_colour_for(drawn.foreground, true, out.theme());
            drawn.background = self.dim_default_colour_for(drawn.background, false, out.theme());
            drawn.foreground = drawn
                .foreground
                .dimmed(style.dim);
            drawn.background = drawn
                .background
                .dimmed(style.dim);
        }
        let last_cell = self
            .attributes
            .last();
        if drawn.attributes == last_cell.attributes
            && drawn.foreground == last_cell.foreground
            && drawn.background == last_cell.background
            && drawn.underline_colour == last_cell.underline_colour
            && drawn.link == last_cell.link
        {
            return;
        }

        // Without setab, reverse video stands in for a background colour.
        if !self
            .term()
            .has(TtyCode::TTYC_SETAB)
        {
            if drawn
                .attributes
                .contains(CellAttributes::REVERSE)
            {
                if drawn.foreground != Colour::Basic(AnsiColour::White)
                    && !drawn
                        .foreground
                        .is_default_or_terminal()
                {
                    drawn
                        .attributes
                        .remove(CellAttributes::REVERSE);
                }
            } else if drawn.background != Colour::Basic(AnsiColour::Black)
                && !drawn
                    .background
                    .is_default_or_terminal()
            {
                drawn
                    .attributes
                    .insert(CellAttributes::REVERSE);
            }
        }
        let capabilities = ColourCapabilities::of(self.term());
        let theme_colours = Some(out.theme_colours());
        select_foreground(&mut drawn, palette, theme_colours, &capabilities);
        select_background(&mut drawn, palette, theme_colours, &capabilities);
        select_underline(&mut drawn, palette, theme_colours, &capabilities);
        // tmux resets for an underline colour of 0 (black) as well as for removed attributes.
        let current = self
            .attributes
            .current();
        if !current
            .attributes
            .difference(drawn.attributes)
            .is_empty()
            || current.underline_colour != drawn.underline_colour
                && drawn.underline_colour == Colour::Basic(AnsiColour::Black)
        {
            self.reset_output(out);
        }
        write_colours(&mut TtyColourWriter::new(self, out), &drawn, &capabilities);
        let added = drawn
            .attributes
            .difference(
                self.attributes
                    .current()
                    .attributes,
            );
        self.attributes
            .current_mut()
            .attributes = drawn.attributes;
        if added.contains(CellAttributes::BRIGHT) {
            self.put_code(out, TtyCode::TTYC_BOLD);
        }
        if added.contains(CellAttributes::DIM) {
            self.put_code(out, TtyCode::TTYC_DIM);
        }
        if added.contains(CellAttributes::ITALICS) {
            // screen's sitm means standout rather than italics.
            let code = if self
                .term()
                .has(TtyCode::TTYC_SITM)
                && !out.default_terminal_is_screen()
            {
                TtyCode::TTYC_SITM
            } else {
                TtyCode::TTYC_SMSO
            };
            self.put_code(out, code);
        }
        if added.intersects(CellAttributes::ALL_UNDERSCORES) {
            if added.contains(CellAttributes::UNDERSCORE) {
                self.put_code(out, TtyCode::TTYC_SMUL);
            } else if added.contains(CellAttributes::DOUBLE_UNDERSCORE) {
                self.put_code_i(out, TtyCode::TTYC_SMULX, 2);
            } else if added.contains(CellAttributes::CURLY_UNDERSCORE) {
                self.put_code_i(out, TtyCode::TTYC_SMULX, 3);
            } else if added.contains(CellAttributes::DOTTED_UNDERSCORE) {
                self.put_code_i(out, TtyCode::TTYC_SMULX, 4);
            } else if added.contains(CellAttributes::DASHED_UNDERSCORE) {
                self.put_code_i(out, TtyCode::TTYC_SMULX, 5);
            }
        }
        if added.contains(CellAttributes::BLINK) {
            self.put_code(out, TtyCode::TTYC_BLINK);
        }
        if added.contains(CellAttributes::REVERSE) {
            if self
                .term()
                .has(TtyCode::TTYC_REV)
            {
                self.put_code(out, TtyCode::TTYC_REV);
            } else if self
                .term()
                .has(TtyCode::TTYC_SMSO)
            {
                self.put_code(out, TtyCode::TTYC_SMSO);
            }
        }
        if added.contains(CellAttributes::HIDDEN) {
            self.put_code(out, TtyCode::TTYC_INVIS);
        }
        if added.contains(CellAttributes::STRIKETHROUGH) {
            self.put_code(out, TtyCode::TTYC_SMXX);
        }
        if added.contains(CellAttributes::OVERLINE) {
            self.put_code(out, TtyCode::TTYC_SMOL);
        }
        if added.contains(CellAttributes::CHARSET)
            && self
                .term()
                .needs_acs(out.flags())
        {
            self.put_code(out, TtyCode::TTYC_SMACS);
        }
        self.hyperlink(out, cell, style.hyperlinks);
        self.attributes
            .remember(drawn);
    }

    /// Sends a selection through OSC 52 only after the terminal has started.
    fn set_selection(&mut self, out: &mut TtyOutputContext<'_>, clip: &[u8], data: &[u8]) -> TtyEffects {
        if !self
            .flags
            .contains(TtyFlags::STARTED)
            || !self
                .term()
                .has(TtyCode::TTYC_MS)
        {
            return out.effects();
        }
        let mut encoded = vec![
            0_u8;
            4 * data
                .len()
                .div_ceil(3)
                + 1
        ];
        let length =
            crate::platform::base64::b64_ntop(data, &mut encoded).expect("base64 buffer is sized for the input");
        self.flags |= TtyFlags::NO_BLOCK;
        self.put_code_ss(out, TtyCode::TTYC_MS, clip, &encoded[..length]);
        out.effects()
    }

    /// Updates cursor appearance before applying the rest of the terminal modes.
    fn update_cursor(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        mode: ScreenMode,
        screen: Option<TtyScreenMode>,
    ) -> ScreenMode {
        let mut cursor_mode = mode;
        if let Some(screen) = screen {
            let colour = if screen.cursor_colour == Colour::Unset {
                screen.default_cursor_colour
            } else {
                screen.cursor_colour
            };
            self.force_cursor_colour_output(out, colour);
        }
        if !cursor_mode.contains(ScreenMode::CURSOR) {
            if self
                .mode
                .contains(ScreenMode::CURSOR)
            {
                self.put_code(out, TtyCode::TTYC_CIVIS);
            }
            return cursor_mode;
        }

        // A default screen style also supplies blinking unless explicitly requested.
        let style = match screen {
            None => self
                .cursor
                .style(),
            Some(screen) if screen.cursor_style != CursorStyle::Default => screen.cursor_style,
            Some(screen) => {
                if !cursor_mode.contains(ScreenMode::CURSOR_BLINKING_SET) {
                    cursor_mode.set(
                        ScreenMode::CURSOR_BLINKING,
                        screen
                            .default_mode
                            .contains(ScreenMode::CURSOR_BLINKING),
                    );
                }
                screen.default_cursor_style
            }
        };
        let changed = cursor_mode ^ self.mode;
        if !changed.intersects(ScreenMode::CURSOR_MODES)
            && style
                == self
                    .cursor
                    .style()
        {
            return cursor_mode;
        }

        self.put_code(out, TtyCode::TTYC_CNORM);
        let blinking = cursor_mode.contains(ScreenMode::CURSOR_BLINKING);
        let has_reset_style = self
            .term()
            .has(TtyCode::TTYC_SE);
        let has_set_style = self
            .term()
            .has(TtyCode::TTYC_SS);
        // DECSCUSR shapes: each style is blinking N or steady N + 1.
        let shape = match style {
            CursorStyle::Default => {
                if self
                    .cursor
                    .style()
                    != CursorStyle::Default
                {
                    if has_reset_style {
                        self.put_code(out, TtyCode::TTYC_SE);
                    } else {
                        self.put_code_i(out, TtyCode::TTYC_SS, 0);
                    }
                }
                if cursor_mode.intersects(ScreenMode::CURSOR_BLINKING | ScreenMode::CURSOR_VERY_VISIBLE) {
                    self.put_code(out, TtyCode::TTYC_CVVIS);
                }
                None
            }
            CursorStyle::Block => Some(1),
            CursorStyle::Underline => Some(3),
            CursorStyle::Bar => Some(5),
        };
        if let Some(blinking_shape) = shape {
            if has_set_style {
                let shape = if blinking { blinking_shape } else { blinking_shape + 1 };
                self.put_code_i(out, TtyCode::TTYC_SS, shape);
            } else if blinking {
                self.put_code(out, TtyCode::TTYC_CVVIS);
            }
        }
        self.cursor
            .set_style(style);
        cursor_mode
    }

    /// Emits changed cursor and mouse modes, retaining the effective blinking state.
    fn update_mode_output(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        mut mode: ScreenMode,
        screen: Option<TtyScreenMode>,
    ) {
        if self
            .flags
            .contains(TtyFlags::NO_CURSOR)
        {
            mode.remove(ScreenMode::CURSOR);
        }
        let blinking = self
            .update_cursor(out, mode, screen)
            .contains(ScreenMode::CURSOR_BLINKING);
        mode.set(ScreenMode::CURSOR_BLINKING, blinking);
        let changed = mode ^ self.mode;
        if !changed.is_empty() {
            crate::log_debug!("{}: current mode {}", LogBytes(out.name()), self.mode);
            crate::log_debug!("{}: setting mode {mode}", LogBytes(out.name()));
        }
        if changed.intersects(ScreenMode::ALL_MOUSE_MODES)
            && self
                .term()
                .has(TtyCode::TTYC_KMOUS)
        {
            self.put_bytes(out, b"\x1B[?1006l\x1B[?1000l\x1B[?1002l\x1B[?1003l");
            if mode.intersects(ScreenMode::ALL_MOUSE_MODES) {
                self.put_bytes(out, b"\x1B[?1006h");
            }
            if mode.contains(ScreenMode::MOUSE_ALL) {
                self.put_bytes(out, b"\x1B[?1000h\x1B[?1002h\x1B[?1003h");
            } else if mode.contains(ScreenMode::MOUSE_BUTTON) {
                self.put_bytes(out, b"\x1B[?1000h\x1B[?1002h");
            } else if mode.contains(ScreenMode::MOUSE_STANDARD) {
                self.put_bytes(out, b"\x1B[?1000h");
            }
        }
        self.mode = mode;
    }

    /// Sets a pane's scroll region only when both bounds have visible terminal coordinates.
    fn region_pane_output(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        context: &TtyCommandContext,
        upper: u32,
        lower: u32,
    ) {
        if let (Some(upper), Some(lower)) = (context.terminal_y(upper), context.terminal_y(lower)) {
            self.region_output(out, upper, lower);
        }
    }

    /// Sets a pane's horizontal margins after clipping its signed offset.
    fn margin_pane_output(&mut self, out: &mut TtyOutputContext<'_>, context: &TtyCommandContext) {
        let (left, right) = cursor::clipped_pane_margins(context);
        self.margin_output(out, left, right);
    }

    /// Preserves pending automatic wrapping rather than emitting an unnecessary cursor move.
    fn cursor_pane_unless_wrap_output(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        context: &TtyCommandContext,
        position: Point,
    ) {
        if !self.will_wrap(context, position) {
            self.cursor_pane_output(out, context, position);
            return;
        }
        crate::log_debug!(
            "tty_cursor_pane_unless_wrap: will wrap at {:?},{:?}",
            self.cursor_x,
            self.cursor
                .row()
        );
    }

    /// Moves to a pane position only when it maps to nonnegative terminal coordinates.
    fn cursor_pane_output(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        context: &TtyCommandContext,
        position: Point,
    ) {
        if let (Some(x), Some(y)) = (context.terminal_x(position.x), context.terminal_y(position.y)) {
            self.cursor_output(out, x, y);
        }
    }

    /// Erases a terminal line with a capability when possible, otherwise draws uncovered spaces.
    fn clear_line(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        defaults: &Cell,
        py: u32,
        px: u32,
        nx: u32,
        bg: Colour,
    ) {
        let overlay_checks_content = out.overlay_checks_content();
        crate::log_debug!("tty_clear_line: {}, {nx} at {px},{py}", LogBytes(out.name()));
        if nx == 0 {
            return;
        }
        let (has_clear_to_end, has_clear_to_start, has_clear_characters) = {
            let term = self.term();
            (term.has(TtyCode::TTYC_EL), term.has(TtyCode::TTYC_EL1), term.has(TtyCode::TTYC_ECH))
        };
        if !overlay_checks_content && !self.fake_bce(defaults, bg) {
            if (px >= self.width || nx >= self.width - px) && has_clear_to_end {
                self.cursor_output(out, px, py);
                self.put_code(out, TtyCode::TTYC_EL);
                return;
            }
            if px == 0 && has_clear_to_start {
                self.cursor_output(out, nx - 1, py);
                self.put_code(out, TtyCode::TTYC_EL1);
                return;
            }
            if has_clear_characters {
                self.cursor_output(out, px, py);
                self.put_code_i(out, TtyCode::TTYC_ECH, nx as i32);
                return;
            }
        }
        self.check_overlay_range(out, px, py, nx);
        for_each_range(self, out, |tty, out, range| {
            tty.cursor_output(out, range.px, py);
            tty.repeat_space(out, range.nx);
        });
    }

    /// Clears the visible portion of a target line, preserving overlay clipping at every output boundary.
    fn clear_pane_line(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        context: &TtyCommandContext,
        py: u32,
        px: u32,
        nx: u32,
        bg: Colour,
    ) {
        crate::log_debug!("tty_clear_pane_line: {}, {nx} at {px},{py}", LogBytes(out.name()));
        let Some((columns, row)) = context.clamp_line(px, py, nx) else {
            return;
        };
        self.check_overlay_range(out, columns.start, row, columns.length);
        for_each_range(self, out, |tty, out, range| {
            tty.clear_line(out, &context.defaults, row, range.px, range.nx, bg);
        });
    }

    /// Clears a terminal rectangle with the cheapest sequence it supports, or line by line.
    fn clear_area(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        context: &TtyCommandContext,
        area: Rect,
        bg: Colour,
    ) {
        let Point {
            x: px,
            y: py,
        } = area.origin;
        let Size {
            width: mut nx,
            height: mut ny,
        } = area.size;
        let overlay_checks_content = out.overlay_checks_content();
        let defaults = &context.defaults;
        crate::log_debug!("tty_clear_area: {}, {nx},{ny} at {px},{py}", LogBytes(out.name()));
        if nx == 0 || ny == 0 || px >= self.width || py >= self.height {
            return;
        }
        let right = px + nx.min(self.width - px);
        let bottom = py + ny.min(self.height - py);
        nx = right - px;
        ny = bottom - py;
        let (has_clear_to_end, has_rectfill, has_margins, has_region, has_scroll) = {
            let term = self.term();
            let flags = term.flags();
            (
                term.has(TtyCode::TTYC_ED),
                flags.contains(TermFlags::DECFRA),
                flags.contains(TermFlags::DECSLRM),
                term.has(TtyCode::TTYC_CSR),
                term.has(TtyCode::TTYC_INDN),
            )
        };
        if !overlay_checks_content && !self.fake_bce(defaults, bg) {
            // Prefer erasing to the terminal's end, then a background-filled rectangle, then scrolling.
            if px == 0 && right >= self.width && bottom >= self.height && has_clear_to_end {
                self.cursor_output(out, 0, py);
                self.put_code(out, TtyCode::TTYC_ED);
                return;
            }
            if has_rectfill && !bg.is_default_or_terminal() {
                let sequence = format!("\x1B[32;{};{};{bottom};{right}$x", py + 1, px + 1);
                self.put_bytes(out, sequence.as_bytes());
                return;
            }
            let full_width = px == 0 && right >= self.width;
            let with_margins = nx > 2 && has_margins;
            if ny > 2 && (full_width || with_margins) && has_region && has_scroll {
                self.region_output(out, py, bottom - 1);
                if full_width {
                    self.margin_off_output(out);
                } else {
                    self.margin_output(out, px, right - 1);
                }
                self.put_code_i(out, TtyCode::TTYC_INDN, ny as i32);
                return;
            }
        }
        for y in py..bottom {
            self.clear_line(out, defaults, y, px, nx, bg);
        }
    }

    /// Clears the part of a target rectangle that shows on the terminal.
    fn clear_pane_area(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        context: &TtyCommandContext,
        area: Rect,
        bg: Colour,
    ) {
        let Some((columns, rows)) = context.clamp_area(
            area.origin
                .x,
            area.origin
                .y,
            area.size
                .width,
            area.size
                .height,
        ) else {
            return;
        };
        let area = Rect {
            origin: Point {
                x: columns.start,
                y: rows.start,
            },
            size: Size {
                width: columns.length,
                height: rows.length,
            },
        };
        self.clear_area(out, context, area, bg);
    }

    /// Draws one target row through the terminal's viewport and current overlay ranges.
    fn draw_pane(&mut self, out: &mut TtyOutputContext<'_>, context: &TtyCommandContext, py: u32) {
        let width = context
            .size()
            .width;
        crate::log_debug!("tty_draw_pane: {} {py}", LogBytes(out.name()));
        if !context
            .flags
            .contains(TtyContextFlags::WINDOW_BIGGER)
        {
            let (Some(x), Some(y)) = (context.terminal_x(0), context.terminal_y(py)) else {
                return;
            };
            self.check_overlay_range(out, x, y, width);
            for_each_range(self, out, |tty, out, range| {
                let column = range.px - x;
                tty.draw_line(
                    out,
                    context.drawing_screen(),
                    Point {
                        x: column,
                        y: py,
                    },
                    range.nx,
                    Point {
                        x: range.px,
                        y,
                    },
                    Some(context.cell_style()),
                );
            });
            return;
        }
        let Some((columns, row)) = context.clamp_line(0, py, width) else {
            return;
        };
        self.check_overlay_range(out, columns.start, row, columns.length);
        for_each_range(self, out, |tty, out, range| {
            let column = columns.skip + range.px - columns.start;
            tty.draw_line(
                out,
                context.drawing_screen(),
                Point {
                    x: column,
                    y: py,
                },
                range.nx,
                Point {
                    x: range.px,
                    y: row,
                },
                Some(context.cell_style()),
            );
        });
    }

    /// Draws a screen line by collecting alike cells into runs and clearing blank runs.
    fn draw_line(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        screen: &dyn DrawingSource,
        source: Point,
        mut count: u32,
        destination: Point,
        style: Option<TtyCellStyle<'_>>,
    ) {
        let Point {
            x: mut px,
            y: py,
        } = source;
        let Point {
            x: mut atx,
            y: aty,
        } = destination;
        let style = style.unwrap_or_else(|| TtyCellStyle::default().with_hyperlinks(screen.hyperlinks()));
        let defaults = style.defaults();
        let draw_clear = |tty: &mut Tty,
                          out: &mut TtyOutputContext<'_>,
                          x: u32,
                          y: u32,
                          count: u32,
                          background: Colour,
                          wrapped: bool| {
            if count == 0 {
                return;
            }
            let (has_clear_to_end, has_clear_to_start, has_clear_characters) = {
                let term = tty.term();
                (term.has(TtyCode::TTYC_EL), term.has(TtyCode::TTYC_EL1), term.has(TtyCode::TTYC_ECH))
            };
            if !out.overlay_checks_content() && !wrapped && count >= 10 && !tty.fake_bce(defaults, background) {
                let width = tty
                    .size()
                    .width;
                if (x >= width || count >= width - x) && has_clear_to_end {
                    tty.cursor_output(out, x, y);
                    tty.put_code(out, TtyCode::TTYC_EL);
                    return;
                }
                if x == 0 && has_clear_to_start {
                    tty.cursor_output(out, x + count - 1, y);
                    tty.put_code(out, TtyCode::TTYC_EL1);
                    return;
                }
                if has_clear_characters {
                    tty.cursor_output(out, x, y);
                    tty.put_code_i(out, TtyCode::TTYC_ECH, count as i32);
                    return;
                }
            }
            if x != 0 || !wrapped {
                tty.cursor_output(out, x, y);
            }
            match count {
                1 => tty.put_byte(out, b' '),
                2 => tty.put_text(out, b"  ", 2),
                _ => tty.repeat_space(out, count),
            }
        };
        crate::log_debug!("tty_draw_line: px={px} py={py} nx={count} atx={atx} aty={aty}");

        // Step 1: clip to the terminal and to the cells the line stores.
        let width = self
            .size()
            .width;
        if atx >= width {
            return;
        }
        if count >= width - atx {
            count = width - atx;
        }
        if count == 0 {
            return;
        }
        let end = screen
            .width()
            .min(screen.stored_cell_count(py));
        crate::log_debug!(
            "tty_draw_line: drawing {px}-{},{py} (end {end}) at {atx},{aty}; defaults: fg={}, bg={}",
            px + count,
            i32::from(defaults.foreground),
            i32::from(defaults.background)
        );
        let saved_no_cursor = self.flags() & TtyFlags::NO_CURSOR;
        self.insert_flags(TtyFlags::NO_CURSOR);
        self.update_mode_output(out, self.mode(), screen.mode());
        self.region_off_output(out);
        self.margin_off_output(out);
        let mut last = GRID_DEFAULT_CELL;
        last.background = defaults.background;
        self.default_attributes(out, Colour::Default, style);

        'draw: {
            // Step 2: leading padding belongs to a wide character left of `px`; clear its background.
            let mut padding = 0;
            for x in px..px + count {
                if !screen
                    .cell(x, py)
                    .flags
                    .contains(CellFlags::PADDING)
                {
                    break;
                }
                padding += 1;
            }
            if padding != 0 {
                let mut owner = None;
                for x in (0..=px).rev() {
                    let cell = screen.cell(x, py);
                    if !cell
                        .flags
                        .contains(CellFlags::PADDING)
                    {
                        owner = Some(cell);
                        break;
                    }
                }
                let background = match owner {
                    None => defaults.background,
                    Some(owner) => {
                        if owner
                            .flags
                            .contains(CellFlags::SELECTED)
                            && let Some(selected) = screen.selected_cell(&owner)
                        {
                            selected.background
                        } else {
                            owner.background
                        }
                    }
                };
                self.execute_output(out, TtyOutputCommand::Attributes(&last, style));
                crate::log_debug!("tty_draw_line: clearing {padding} padding cells");
                draw_clear(self, out, atx, aty, padding, background, false);
                if padding == end {
                    break 'draw;
                }
                atx += padding;
                px += padding;
                count -= padding;
            }

            // C also treats an unknown cursor as past the previous line's end and preserves its wrap.
            let mut wrapped = false;
            if py != 0
                && atx == 0
                && self
                    .cursor_column()
                    .is_none_or(|x| x >= width)
                && count == width
            {
                wrapped = screen
                    .line_flags(py - 1)
                    .contains(LineFlags::WRAPPED);
            }

            // Step 3: collect alike cells and emit each run when the next run starts.
            let mut index = 0;
            let mut run_start = 0;
            let mut pending = Vec::with_capacity(LINE_BUFFER_SIZE);
            let mut pending_width = 0;
            let mut current_state = DrawState::First;
            loop {
                let next_state;
                let empty;
                let drawn;
                if index == count {
                    empty = 0;
                    next_state = DrawState::Done;
                    drawn = GRID_DEFAULT_CELL;
                } else {
                    if index > count {
                        crate::fatalx!("position {index} > width {count}");
                    }
                    if px >= end || index >= end - px {
                        empty = count - index;
                        drawn = GRID_DEFAULT_CELL;
                    } else {
                        let cell = screen.cell(px + index, py);
                        empty = clearable_cells(&cell, &last, count - index);
                        if empty != 0 {
                            drawn = cell;
                        } else {
                            let shown = self.check_codeset_for(&cell, out.flags());
                            drawn = if shown
                                .flags
                                .contains(CellFlags::SELECTED)
                                && let Some(selected) = screen.selected_cell(&shown)
                            {
                                selected
                            } else {
                                shown
                            };
                        }
                    }
                    next_state = if empty != 0 {
                        DrawState::Empty
                    } else if current_state == DrawState::First {
                        DrawState::Same
                    } else if drawn.looks_like(&last) {
                        if drawn
                            .character
                            .len()
                            > LINE_BUFFER_SIZE - pending.len()
                        {
                            DrawState::Flush
                        } else {
                            DrawState::Same
                        }
                    } else if current_state == DrawState::New1 {
                        DrawState::New2
                    } else {
                        DrawState::New1
                    };
                }
                crate::log_debug!(
                    "tty_draw_line: cell {} empty {empty}, bg {}; state: current {}, next {}",
                    px + index,
                    // C printed the colour with %u.
                    i32::from(drawn.background) as u32,
                    current_state.name(),
                    next_state.name()
                );
                if next_state != current_state {
                    if current_state == DrawState::Empty {
                        self.execute_output(out, TtyOutputCommand::Attributes(&last, style));
                        draw_clear(self, out, atx + run_start, aty, index - run_start, last.background, wrapped);
                        wrapped = false;
                    } else if next_state != DrawState::Same && !pending.is_empty() {
                        self.execute_output(out, TtyOutputCommand::Attributes(&last, style));
                        let run_x = atx + index - pending_width;
                        if run_x != 0 || !wrapped {
                            self.cursor_output(out, run_x, aty);
                        }
                        if !last
                            .attributes
                            .contains(CellAttributes::CHARSET)
                        {
                            self.put_text(out, &pending, pending_width);
                        } else {
                            for &byte in &pending {
                                self.put_byte(out, byte);
                            }
                        }
                        pending.clear();
                        pending_width = 0;
                        wrapped = false;
                    }
                    run_start = index;
                }
                if next_state != DrawState::Empty {
                    pending.extend_from_slice(
                        drawn
                            .character
                            .as_bytes(),
                    );
                    pending_width += u32::from(
                        drawn
                            .character
                            .width(),
                    );
                }
                if next_state == DrawState::Done {
                    break;
                }
                current_state = next_state;
                last = drawn;
                index += if empty != 0 {
                    empty
                } else {
                    u32::from(
                        drawn
                            .character
                            .width(),
                    )
                };
            }
        }
        self.remove_flags(TtyFlags::NO_CURSOR);
        self.insert_flags(saved_no_cursor);
        self.update_mode_output(out, self.mode(), screen.mode());
    }

    /// Resolves an ACS character without retaining a borrow of the terminal description.
    pub(crate) fn acs_drawing(&self, flags: ClientFlags, character: u8) -> Option<AcsDrawing> {
        if self
            .term()
            .needs_acs(flags)
        {
            return self
                .term()
                .acs_mapping(character)
                .map(AcsDrawing::Terminal);
        }
        tty_acs_get(character)
    }

    /// Redraws a small scroll region line by line; obscured or large regions use the target redraw.
    pub(super) fn redraw_region(&mut self, out: &mut TtyOutputContext<'_>, context: &TtyCommandContext) {
        let name = LogBytes(out.name());
        let large = context.scroll_lower < context.scroll_upper
            || context.scroll_lower - context.scroll_upper
                >= context
                    .size()
                    .height
                    / 2;
        if large
            || context
                .flags
                .contains(TtyContextFlags::PANE_OBSCURED)
        {
            crate::log_debug!("tty_redraw_region: {name} large region redraw", name = name);
            out.redraw_target();
            return;
        }
        crate::log_debug!(
            "tty_redraw_region: {name} small region redraw ({}-{})",
            context.scroll_upper,
            context.scroll_lower,
            name = name,
        );
        for row in context.scroll_upper..=context.scroll_lower {
            self.draw_pane(out, context, row);
        }
    }

    /// Whether any part of this terminal cell remains uncovered by an overlay.
    pub(super) fn check_overlay(&mut self, out: &mut TtyOutputContext<'_>, column: u32, row: u32) -> bool {
        self.check_overlay_range(out, column, row, 1);
        !out.ranges(self)
            .is_empty()
    }

    /// Reuses the visible-range list for a span checked against the current overlay.
    pub(super) fn check_overlay_range(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        column: u32,
        row: u32,
        width: u32,
    ) {
        out.check_ranges(
            self,
            Point {
                x: column,
                y: row,
            },
            width,
        );
    }

    /// Switches OSC 8 hyperlinks only when the requested link and known screen links require it.
    pub(super) fn hyperlink(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        cell: &Cell,
        hyperlinks: Option<&Hyperlinks>,
    ) {
        if cell.link
            == self
                .attributes
                .current()
                .link
        {
            return;
        }
        self.attributes
            .current_mut()
            .link = cell.link;
        let Some(hyperlinks) = hyperlinks else { return };
        let hyperlink = cell
            .link
            .and_then(|link| hyperlinks.get(link));
        let (external_id, uri) = match hyperlink.as_deref() {
            None => (b"".as_slice(), b"".as_slice()),
            Some(hyperlink) => (hyperlink.external_id(), hyperlink.uri()),
        };
        let expanded = self
            .term()
            .string_ss(out.tparm_variables(), TtyCode::TTYC_HLS, external_id, uri);
        self.put_bytes(out, &expanded);
    }

    /// Changes cursor colour only when its resolved RGB value differs from the cache.
    pub(super) fn force_cursor_colour_output(&mut self, out: &mut TtyOutputContext<'_>, colour: Colour) {
        let rgb = out
            .map_theme_colour(colour)
            .to_rgb();
        let colour = rgb.map_or(Colour::Unset, |(r, g, b)| Colour::Rgb(r, g, b));
        if colour
            == self
                .cursor
                .colour()
        {
            return;
        }
        // Colours without an RGB value reset the terminal's cursor colour.
        if let Some((r, g, b)) = rgb {
            let spec = format!("rgb:{r:02x}/{g:02x}/{b:02x}");
            self.put_code_s(out, TtyCode::TTYC_CS, spec.as_bytes());
        } else {
            self.put_code(out, TtyCode::TTYC_CR);
        }
        self.cursor
            .set_colour(colour);
    }

    /// Resets emitted attributes and hyperlinks, then remembers the default cell.
    pub(super) fn reset_output(&mut self, out: &mut TtyOutputContext<'_>) {
        let cell = *self
            .attributes
            .current();
        if cell != GRID_DEFAULT_CELL {
            if cell
                .link
                .is_some()
            {
                self.put_code_ss(out, TtyCode::TTYC_HLS, b"", b"");
            }
            if cell
                .attributes
                .contains(CellAttributes::CHARSET)
                && self
                    .term()
                    .needs_acs(out.flags())
            {
                self.put_code(out, TtyCode::TTYC_RMACS);
            }
            self.put_code(out, TtyCode::TTYC_SGR0);
            *self
                .attributes
                .current_mut() = GRID_DEFAULT_CELL;
        }
        self.attributes
            .remember(GRID_DEFAULT_CELL);
    }

    /// Invalidates all drawing caches before restoring the started terminal's known state.
    pub(super) fn invalidate_output(&mut self, out: &mut TtyOutputContext<'_>) {
        self.attributes
            .invalidate();
        self.cursor_x = None;
        self.cursor
            .set_row(None);
        self.cursor
            .invalidate_region();
        if !self
            .flags
            .contains(TtyFlags::STARTED)
        {
            self.mode = ScreenMode::CURSOR;
            return;
        }
        if self
            .term()
            .flags()
            .contains(TermFlags::DECSLRM)
        {
            self.put_code(out, TtyCode::TTYC_ENMG);
        }
        self.put_code(out, TtyCode::TTYC_SGR0);
        self.mode = ScreenMode::ALL_MODES;
        self.update_mode_output(out, ScreenMode::CURSOR, None);
        self.cursor_output(out, 0, 0);
        self.region_off_output(out);
        self.margin_off_output(out);
    }

    /// Restores the scroll region to the terminal's full height.
    fn region_off_output(&mut self, out: &mut TtyOutputContext<'_>) {
        if let Some(last_row) = self.last_row() {
            self.region_output(out, 0, last_row);
        }
    }

    /// Updates the scroll-region cache and output together when the terminal supports it.
    pub(super) fn region_output(&mut self, out: &mut TtyOutputContext<'_>, upper: u32, lower: u32) {
        let region = self
            .cursor
            .region();
        if region.lower == lower && region.upper == upper {
            return;
        }
        if !self
            .term()
            .has(TtyCode::TTYC_CSR)
        {
            return;
        }
        self.cursor
            .set_region(upper, lower);
        // Setting a region may wrap a cursor past the last column; bring it back first.
        if self
            .cursor_x
            .is_none_or(|x| x >= self.width)
        {
            self.cursor_output(
                out,
                0,
                self.cursor
                    .row()
                    .unwrap_or(0),
            );
        }
        self.put_code_ii(out, TtyCode::TTYC_CSR, upper as i32, lower as i32);
        self.cursor_x = None;
        self.cursor
            .set_row(None);
    }

    /// Restores horizontal margins to the terminal's full width.
    pub(super) fn margin_off_output(&mut self, out: &mut TtyOutputContext<'_>) {
        if let Some(last_column) = self.last_column() {
            self.margin_output(out, 0, last_column);
        }
    }

    /// Updates horizontal margins and forgets the cursor position they invalidate.
    pub(super) fn margin_output(&mut self, out: &mut TtyOutputContext<'_>, left: u32, right: u32) {
        if !self
            .term()
            .flags()
            .contains(TermFlags::DECSLRM)
        {
            return;
        }
        let region = self
            .cursor
            .region();
        if region.left == left && region.right == right {
            return;
        }
        self.put_code_ii(out, TtyCode::TTYC_CSR, region.upper as i32, region.lower as i32);
        self.cursor
            .set_margins(left, right);
        if left == 0 && Some(right) == self.last_column() {
            self.put_code(out, TtyCode::TTYC_CLMG);
        } else {
            self.put_code_ii(out, TtyCode::TTYC_CMG, left as i32, right as i32);
        }
        self.cursor_x = None;
        self.cursor
            .set_row(None);
    }

    /// Moves the cached terminal cursor, choosing a short relative sequence when possible.
    pub(super) fn cursor_output(&mut self, out: &mut TtyOutputContext<'_>, mut column: u32, row: u32) {
        if self
            .flags
            .contains(TtyFlags::BLOCK)
        {
            return;
        }
        let (old_column, old_row) = (
            self.cursor_x,
            self.cursor
                .row(),
        );
        // The automatic-margin space is a valid cached position, not an instruction to move.
        if Some(column) == old_column && Some(row) == old_row && column == self.width {
            return;
        }
        let Some(last_column) = self.last_column() else { return };
        if column > last_column {
            crate::log_debug!("tty_cursor: x too big {column} > {last_column}");
            column = last_column;
        }
        if Some(column) == old_column && Some(row) == old_row {
            return;
        }
        // C compares an unknown row as UINT_MAX; its next relative row is therefore zero.
        let relative_row = old_row.unwrap_or(cursor::UNKNOWN_ROW);
        if !matches!(old_column, Some(x) if x <= last_column
            && cursor::try_relative_motion(self, out, x, relative_row, column, row))
        {
            self.put_code_ii(out, TtyCode::TTYC_CUP, row as i32, column as i32);
        }
        self.cursor_x = Some(column);
        self.cursor
            .set_row(Some(row));
    }

    /// Queues bytes or counts them as discarded, preserving the output log boundary.
    pub(super) fn add(&mut self, out: &mut TtyOutputContext<'_>, bytes: &[u8]) {
        out.add(
            &mut self.output,
            self.flags
                .contains(TtyFlags::BLOCK),
            bytes,
        );
    }

    /// Resumes output once the blocked terminal has discarded less than its redraw budget.
    fn block_timer_expired(&mut self, out: &mut TtyOutputContext<'_>) {
        let discarded = self
            .output
            .discarded();
        crate::log_debug!("{}: {} discarded", LogBytes(out.name()), discarded);
        out.redraw();
        out.discard(discarded);
        // CSI 8 t supplies unbounded u32 dimensions; C computes the budget modulo u32.
        let limit = self
            .width
            .wrapping_mul(self.height)
            / 8
            + 1;
        if discarded < limit as usize {
            self.flags
                .remove(TtyFlags::BLOCK);
            self.invalidate_output(out);
            return;
        }
        self.output
            .reset_discarded();
        out.rearm_block();
    }

    /// Blocks a terminal whose pending output reaches its size-based redraw budget.
    fn block_maybe(&mut self, out: &mut TtyOutputContext<'_>) -> bool {
        let size = self.output_len();
        if size == 0 {
            self.flags
                .remove(TtyFlags::NO_BLOCK);
        } else if self
            .flags
            .contains(TtyFlags::NO_BLOCK)
        {
            return false;
        }
        // CSI 8 t supplies unbounded u32 dimensions; C computes the budget modulo u32.
        let limit = self
            .width
            .wrapping_mul(self.height)
            .wrapping_mul(8)
            .wrapping_add(1);
        if size < limit as usize {
            return false;
        }
        if self
            .flags
            .contains(TtyFlags::BLOCK)
        {
            return true;
        }
        self.flags
            .insert(TtyFlags::BLOCK);
        crate::log_debug!("{}: can't keep up, {size} discarded", LogBytes(out.name()));
        let submitted = self
            .native
            .discard_submitted();
        let owner = self
            .output
            .clear();
        out.discard(submitted + owner);
        self.output
            .reset_discarded();
        out.rearm_block();
        true
    }

    /// Starts synchronized output once, unless this terminal is blocked.
    pub(super) fn sync_start(&mut self, out: &mut TtyOutputContext<'_>) -> TtyEffects {
        if self
            .flags
            .intersects(TtyFlags::BLOCK | TtyFlags::SYNCING)
        {
            return out.effects();
        }
        self.flags
            .insert(TtyFlags::SYNCING);
        if self
            .term()
            .has(TtyCode::TTYC_SYNC)
        {
            crate::log_debug!("{} sync start", LogBytes(out.name()));
            self.put_code_i(out, TtyCode::TTYC_SYNC, 1);
        }
        out.effects()
    }

    /// Ends synchronized output once, unless this terminal is blocked.
    fn sync_end(&mut self, out: &mut TtyOutputContext<'_>) -> TtyEffects {
        if self
            .flags
            .contains(TtyFlags::BLOCK)
            || !self
                .flags
                .contains(TtyFlags::SYNCING)
        {
            return out.effects();
        }
        self.flags
            .remove(TtyFlags::SYNCING);
        if self
            .term()
            .has(TtyCode::TTYC_SYNC)
        {
            crate::log_debug!("{} sync end", LogBytes(out.name()));
            self.put_code_i(out, TtyCode::TTYC_SYNC, 2);
        }
        out.effects()
    }

    /// Uses the repeat capability when available, otherwise emits its single-step equivalent.
    pub(super) fn emulate_repeat(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        code: TtyCode,
        single: TtyCode,
        count: u32,
    ) {
        if self
            .term()
            .has(code)
        {
            self.put_code_i(out, code, count as i32);
        } else {
            for _ in 0..count {
                self.put_code(out, single);
            }
        }
    }

    pub(crate) fn execute_output(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        command: TtyOutputCommand<'_>,
    ) -> i32 {
        match command {
            TtyOutputCommand::Bytes(bytes) => self.put_bytes(out, bytes),
            TtyOutputCommand::Code(code) => self.put_code(out, code),
            TtyOutputCommand::CodeStrings(code, a, b) => self.put_code_ss(out, code, a, b),
            TtyOutputCommand::Status(code, bytes) => self.put_status_string(out, code, bytes),
            TtyOutputCommand::Progress(&ProgressBar {
                state,
                progress,
            }) => {
                if self
                    .term()
                    .has(TtyCode::TTYC_SPB)
                {
                    self.put_code_ii(out, TtyCode::TTYC_SPB, state.osc_parameter(), progress);
                }
            }
            TtyOutputCommand::Block => return i32::from(self.block_maybe(out)),
            TtyOutputCommand::BlockExpired => self.block_timer_expired(out),
            TtyOutputCommand::Mode(mode, screen) => self.update_mode_output(out, mode, screen),
            TtyOutputCommand::Reset => self.reset_output(out),
            TtyOutputCommand::Invalidate => self.invalidate_output(out),
            TtyOutputCommand::RegionOff => self.region_off_output(out),
            TtyOutputCommand::MarginOff => self.margin_off_output(out),
            TtyOutputCommand::Cursor(x, y) => self.cursor_output(out, x, y),
            TtyOutputCommand::Attributes(cell, style) => self.attributes_output(out, cell, style),
            TtyOutputCommand::Cell(cell, style) => self.cell_output(out, cell, style),
            TtyOutputCommand::Command(command, context) => {
                command.execute(self, out, context);
            }
            TtyOutputCommand::SyncStart => {
                self.sync_start(out);
            }
            TtyOutputCommand::SyncEnd => {
                self.sync_end(out);
            }
            TtyOutputCommand::Selection(clip, data) => {
                self.set_selection(out, clip, data);
            }
            TtyOutputCommand::DrawLine {
                screen,
                source,
                count,
                destination,
                style,
            } => {
                self.draw_line(out, screen, source, count, destination, style);
            }
            TtyOutputCommand::SendRequests(now) => self.send_requests(out, now),
            TtyOutputCommand::RepeatRequests(now, force) => {
                return i32::from(self.repeat_requests(out, now, force));
            }
            TtyOutputCommand::ClipboardQuery => return i32::from(self.clipboard_query(out)),
            TtyOutputCommand::Start(clear_on_attach) => self.start_output(out, clear_on_attach),
            TtyOutputCommand::Features {
                extended_keys,
                focus_events,
            } => self.feature_output(out, extended_keys, focus_events),
            TtyOutputCommand::Resize {
                size,
                cell_pixels,
                queryable,
            } => self.resize_output(out, size, cell_pixels, queryable),
        }
        0
    }

    pub(crate) fn apply_output_effects(&mut self, core: &crate::app::core::CoreState, effects: TtyEffects) {
        if let Some(deadline) = effects.block_deadline {
            let owner = self
                .native
                .deadline_owner()
                .expect("TTY deadline operation before resource registration");
            let order = self
                .deadlines
                .order(core, DeadlineKind::TtyBlock);
            core.arm(owner, DeadlineKind::TtyBlock, order, deadline);
        }
    }

    pub(crate) fn default_attributes(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        background: Colour,
        style: TtyCellStyle<'_>,
    ) {
        let cell = Cell {
            background,
            ..GRID_DEFAULT_CELL
        };
        self.attributes_output(out, &cell, style);
    }

    pub(crate) fn put_bytes(&mut self, out: &mut TtyOutputContext<'_>, bytes: &[u8]) {
        if !bytes.is_empty() {
            self.add(out, bytes);
        }
    }

    pub(crate) fn put_code(&mut self, out: &mut TtyOutputContext<'_>, code: TtyCode) {
        let bytes = self
            .term
            .as_deref()
            .expect("opened tty has no terminal description")
            .string(code)
            .to_bytes();
        if !bytes.is_empty() {
            out.add(
                &mut self.output,
                self.flags
                    .contains(TtyFlags::BLOCK),
                bytes,
            );
        }
    }

    pub(crate) fn put_code_i(&mut self, out: &mut TtyOutputContext<'_>, code: TtyCode, a: i32) {
        if a >= 0 {
            let expanded = self
                .term()
                .string_i(out.tparm_variables(), code, a);
            self.put_bytes(out, &expanded);
        }
    }

    pub(crate) fn put_code_ii(&mut self, out: &mut TtyOutputContext<'_>, code: TtyCode, a: i32, b: i32) {
        if a >= 0 && b >= 0 {
            let expanded = self
                .term()
                .string_ii(out.tparm_variables(), code, a, b);
            self.put_bytes(out, &expanded);
        }
    }

    pub(crate) fn put_code_iii(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        code: TtyCode,
        a: i32,
        b: i32,
        c: i32,
    ) {
        if a >= 0 && b >= 0 && c >= 0 {
            let expanded = self
                .term()
                .string_iii(out.tparm_variables(), code, a, b, c);
            self.put_bytes(out, &expanded);
        }
    }

    pub(crate) fn put_code_s(&mut self, out: &mut TtyOutputContext<'_>, code: TtyCode, bytes: &[u8]) {
        let expanded = self
            .term()
            .string_s(out.tparm_variables(), code, bytes);
        self.put_bytes(out, &expanded);
    }

    pub(crate) fn put_code_ss(&mut self, out: &mut TtyOutputContext<'_>, code: TtyCode, a: &[u8], b: &[u8]) {
        let expanded = self
            .term()
            .string_ss(out.tparm_variables(), code, a, b);
        self.put_bytes(out, &expanded);
    }

    fn put_status_string(&mut self, out: &mut TtyOutputContext<'_>, start: TtyCode, bytes: &[u8]) {
        if self
            .term()
            .has(start)
            && self
                .term()
                .has(TtyCode::TTYC_FSL)
        {
            self.put_code(out, start);
            self.put_bytes(out, bytes);
            self.put_code(out, TtyCode::TTYC_FSL);
        }
    }

    pub(crate) fn repeat_space(&mut self, out: &mut TtyOutputContext<'_>, count: u32) {
        const SPACES: [u8; 500] = [b' '; 500];
        let mut remaining = count as usize;
        while remaining > SPACES.len() {
            self.put_text(out, &SPACES, SPACES.len() as u32);
            remaining -= SPACES.len();
        }
        if remaining != 0 {
            self.put_text(out, &SPACES[..remaining], remaining as u32);
        }
    }

    pub(crate) fn put_byte(&mut self, out: &mut TtyOutputContext<'_>, byte: u8) {
        let no_am = self
            .term()
            .flags()
            .contains(TermFlags::NO_AM);
        if no_am && is_printable(byte) && self.cursor.row().is_some()
            && self.cursor.row() == self.last_row()
            // A CSI size reply may put the cursor at u32::MAX.
            && self.cursor_x.is_some_and(|x| x.wrapping_add(1) >= self.width)
        {
            return;
        }
        let drawing = if self
            .attributes
            .current()
            .attributes
            .contains(CellAttributes::CHARSET)
        {
            self.acs_drawing(out.flags(), byte)
        } else {
            None
        };
        match drawing {
            Some(drawing) => self.add(out, drawing.as_ref()),
            None => self.add(out, &[byte]),
        }
        if !is_printable(byte) {
            return;
        }
        if self
            .cursor_x
            .is_none_or(|x| x >= self.width)
        {
            self.cursor_x = Some(1);
            if self
                .cursor
                .row()
                != Some(
                    self.cursor
                        .region()
                        .lower,
                )
            {
                // The outer terminal may report u32::MAX rows.
                self.cursor
                    .set_row(Some(
                        self.cursor
                            .row()
                            .map_or(0, |row| row.wrapping_add(1)),
                    ));
            }
            if no_am {
                self.put_code_ii(
                    out,
                    TtyCode::TTYC_CUP,
                    self.cursor
                        .row()
                        .unwrap_or(0) as i32,
                    1,
                );
            }
        } else {
            self.cursor_x = self
                .cursor_x
                .map(|x| x + 1);
        }
    }

    pub(crate) fn put_text(&mut self, out: &mut TtyOutputContext<'_>, bytes: &[u8], width: u32) {
        let mut length = bytes.len();
        if self
            .term()
            .flags()
            .contains(TermFlags::NO_AM)
            && self
                .cursor
                .row()
                .is_some()
            && self
                .cursor
                .row()
                == self.last_row()
            && self
                .cursor_x
                .is_some_and(|x| (x as u64) + length as u64 >= u64::from(self.width))
        {
            length = self
                .width
                .saturating_sub(
                    self.cursor_x
                        .unwrap_or(0),
                )
                .saturating_sub(1) as usize;
        }
        self.add(out, &bytes[..length]);
        self.advance_cursor(width);
    }

    pub(crate) fn new() -> Self {
        Self {
            model: None,
            client_key: None,
            last_requests: 0,
            width: 80,
            height: 24,
            xpixel: 0,
            ypixel: 0,
            cursor_x: None,
            cursor: cursor::TtyCursor::new(),
            window_bigger: false,
            offset_x: 0,
            offset_y: 0,
            offset_width: 0,
            offset_height: 0,
            mode: ScreenMode::empty(),
            fg: None,
            bg: None,
            output: output::TtyOutput::default(),
            deadlines: deadlines::TtyDeadlines::default(),
            tio: None,
            r: VisibleRanges::default(),
            attributes: attributes::TtyAttributes::new(),
            flags: TtyFlags::empty(),
            term: None,
            mouse_last_x: 0,
            mouse_last_y: 0,
            mouse_last_b: 0,
            mouse_drag: TtyMouseDrag {
                slider_grab: Some(0),
                ..TtyMouseDrag::default()
            },
            key_trie: Box::default(),
            input: Vec::new(),
            native: Box::default(),
        }
    }

    pub(crate) fn output_len(&self) -> usize {
        let native = &self.native;
        self.output
            .len(native.progress())
    }

    pub(crate) fn submit_output(&mut self) {
        let native = &self.native;
        self.output
            .submit(native.output(), native.progress());
    }

    pub(crate) fn term(&self) -> &TermCaps {
        self.term
            .as_deref()
            .expect("opened tty has no terminal description")
    }

    /// Requests startup on the next transport-driver turn.
    pub(crate) fn request_start(&mut self) {
        self.native
            .request_start();
    }

    /// Records the outer terminal's reported cell and pixel dimensions without clamping them.
    pub(crate) fn set_size(&mut self, size: Size, cell_pixels: Size) {
        self.width = size.width;
        self.height = size.height;
        self.xpixel = cell_pixels.width;
        self.ypixel = cell_pixels.height;
    }

    pub(crate) fn term_mut(&mut self) -> &mut TermCaps {
        self.term
            .as_deref_mut()
            .expect("opened tty has no terminal description")
    }

    /// Whether the tty is open, i.e. has its terminal description.
    pub(crate) fn has_term(&self) -> bool {
        self.term
            .is_some()
    }

    pub(crate) fn install_term(&mut self, term: Box<TermCaps>) {
        self.term = Some(term);
    }

    pub(crate) fn take_term(&mut self) -> Option<Box<TermCaps>> {
        self.term
            .take()
    }

    pub(crate) fn flags(&self) -> TtyFlags {
        self.flags
    }

    pub(crate) fn insert_flags(&mut self, flags: TtyFlags) {
        self.flags
            .insert(flags);
    }

    pub(crate) fn remove_flags(&mut self, flags: TtyFlags) {
        self.flags
            .remove(flags);
    }

    /// The outer terminal's size in cells.
    pub(crate) fn size(&self) -> Size {
        Size {
            width: self.width,
            height: self.height,
        }
    }

    /// The size of one cell in pixels, zero when the terminal has not reported it.
    pub(crate) fn cell_pixels(&self) -> Size {
        Size {
            width: self.xpixel,
            height: self.ypixel,
        }
    }

    pub(crate) fn mode(&self) -> ScreenMode {
        self.mode
    }

    /// The outer terminal's reported default colours.
    pub(crate) fn reported_colours(&self) -> (Option<Colour>, Option<Colour>) {
        (self.fg, self.bg)
    }

    /// Commits a colour reply snapshot, returning whether the background changed for theme detection.
    pub(crate) fn record_colours(
        &mut self,
        flags: TtyFlags,
        foreground: Option<Colour>,
        background: Option<Colour>,
    ) -> bool {
        let changed = self.bg != background;
        (self.flags, self.fg, self.bg) = (flags, foreground, background);
        changed
    }

    /// Borrows the independent decoder state together, without moving input out during dispatch.
    pub(crate) fn key_decoder_parts(&mut self) -> (&KeyTrie, &mut TtyFlags, Option<&Termios>, &mut Vec<u8>) {
        (
            &self.key_trie,
            &mut self.flags,
            self.tio
                .as_ref(),
            &mut self.input,
        )
    }

    /// The terminal's saved modes, including the configured erase character.
    pub(crate) fn saved_termios(&self) -> Option<&Termios> {
        self.tio
            .as_ref()
    }

    /// The bytes still awaiting key decoding.
    pub(crate) fn input(&self) -> &[u8] {
        &self.input
    }

    /// Replaces the key table prepared from terminal capabilities and user keys.
    pub(crate) fn replace_key_trie(&mut self, trie: KeyTrie) {
        *self.key_trie = trie;
    }

    /// The most recent mouse report, used to recognize legacy motion and release reports.
    pub(crate) fn last_mouse(&self) -> (u32, u32, u32) {
        (self.mouse_last_x, self.mouse_last_y, self.mouse_last_b)
    }

    /// Commits the position and button decoded from a mouse report.
    pub(crate) fn record_mouse(&mut self, x: u32, y: u32, button: u32) {
        (self.mouse_last_x, self.mouse_last_y, self.mouse_last_b) = (x, y, button);
    }

    /// The cached outer-terminal cursor column, unknown until an explicit position is written.
    pub(crate) fn cursor_column(&self) -> Option<u32> {
        self.cursor_x
    }

    /// Appends bytes read from the terminal to the undecoded key input.
    pub(crate) fn feed_input(&mut self, bytes: &[u8]) {
        self.input
            .extend_from_slice(bytes);
    }

    pub(crate) fn native(&self) -> &TtyNative {
        &self.native
    }

    pub(crate) fn native_mut(&mut self) -> &mut TtyNative {
        &mut self.native
    }

    /// Whether a mouse button is held down over the client.
    pub(crate) fn is_dragging(&self) -> bool {
        self.mouse_drag
            .button
            .is_some()
    }

    /// The held button plus one, zero when no drag is in progress (logged as C's `mouse_drag_flag`).
    pub(crate) fn drag_button(&self) -> i32 {
        self.mouse_drag
            .button
            .map_or(0, |button| button as i32 + 1)
    }

    /// Records a drag event: the first one of a drag fixes its origin.
    pub(crate) fn note_drag(&mut self, button: u32, at: Point) {
        if !self.is_dragging() {
            self.mouse_drag
                .origin = at;
        }
        self.mouse_drag
            .button = Some(button & mouse_button::BUTTON_MASK);
    }

    /// Ends the drag and forgets its handlers, pane and scrollbar grab.
    pub(crate) fn end_drag(&mut self) {
        self.mouse_drag
            .update = None;
        self.mouse_drag
            .release = None;
        self.mouse_drag
            .button = None;
        self.mouse_drag
            .scrolling = false;
        self.mouse_drag
            .slider_grab = None;
        self.mouse_drag
            .last_pane = None;
    }

    /// A drag that started on `pane` loses its pane, handler and scrollbar grab when the pane goes away.
    pub(crate) fn forget_mouse_pane(&mut self, pane: u32) {
        if self.last_mouse_pane() != Some(pane) {
            return;
        }
        self.mouse_drag
            .last_pane = None;
        self.mouse_drag
            .update = None;
        self.mouse_drag
            .scrolling = false;
    }

    /// Whether the drag is scrolling a pane through its scrollbar slider.
    pub(crate) fn is_slider_scrolling(&self) -> bool {
        self.mouse_drag
            .scrolling
    }

    /// Starts scrolling through the slider, keeping the grab row of a scroll already in progress.
    pub(crate) fn grab_slider(&mut self, grab: i32) {
        if self
            .mouse_drag
            .scrolling
        {
            return;
        }
        self.mouse_drag
            .scrolling = true;
        self.mouse_drag
            .slider_grab = Some(grab);
    }

    pub(crate) fn drag_update(&self) -> Option<MouseDragFn> {
        self.mouse_drag
            .update
    }

    pub(crate) fn drag_release(&self) -> Option<MouseDragFn> {
        self.mouse_drag
            .release
    }

    /// Installs or clears the handler a command or mode gives the rest of a drag.
    pub(crate) fn set_drag_update(&mut self, update: Option<MouseDragFn>) {
        self.mouse_drag
            .update = update;
    }

    pub(crate) fn set_drag_release(&mut self, release: Option<MouseDragFn>) {
        self.mouse_drag
            .release = release;
    }

    /// Where the current drag started.
    pub(crate) fn drag_origin(&self) -> Point {
        self.mouse_drag
            .origin
    }

    /// The public ID of the pane the current drag started on.
    pub(crate) fn last_mouse_pane(&self) -> Option<u32> {
        self.mouse_drag
            .last_pane
    }

    pub(crate) fn set_last_mouse_pane(&mut self, pane: u32) {
        // C stores this ID in a signed int, so high-bit IDs read back as its absent-pane sentinel.
        self.mouse_drag
            .last_pane = (pane <= i32::MAX as u32).then_some(pane);
    }

    /// The slider row the pointer grabbed when a scrollbar drag began, `-1` before one.
    pub(crate) fn slider_grab(&self) -> i32 {
        self.mouse_drag
            .slider_grab
            .unwrap_or(-1)
    }

    pub(crate) fn set_client_identity(&mut self, model: CoreHandle, client_key: ClientKey) {
        self.model = Some(model);
        self.client_key = Some(client_key);
    }

    pub(super) fn last_column(&self) -> Option<u32> {
        self.width
            .checked_sub(1)
    }

    pub(super) fn last_row(&self) -> Option<u32> {
        self.height
            .checked_sub(1)
    }

    pub(super) fn full_width(&self, context: &TtyCommandContext) -> bool {
        context
            .terminal_offset()
            .x
            == 0
            && context
                .size()
                .width
                >= self.width
    }

    /// Resets the drawing state and saves the descriptor's terminal settings,
    /// failing with `ENOTTY` when it is not a terminal.
    pub fn initialize_from_fd(&mut self, fd: BorrowedFd<'_>) -> io::Result<()> {
        if !fd.is_terminal() {
            return Err(rustix::io::Errno::NOTTY.into());
        }
        self.cursor
            .set_style(CursorStyle::Default);
        self.cursor
            .set_colour(Colour::Unset);
        self.bg = None;
        self.fg = None;
        self.mouse_drag
            .last_pane = None;
        self.tio = Some(tcgetattr(fd)?);
        Ok(())
    }

    /// Removes the current epoch's deadlines synchronously; an unregistered terminal has none.
    pub(crate) fn retire_deadlines(&self, core: &crate::app::core::CoreState) {
        if let Some(owner) = self
            .native
            .deadline_owner()
        {
            core.remove_deadline_owner(owner);
        }
    }

    pub(super) fn stop(
        &mut self,
        core: &crate::app::core::CoreState,
        clear_on_attach: bool,
        client_flags: ClientFlags,
    ) {
        if !self
            .flags
            .contains(TtyFlags::STARTED)
        {
            self.retire_deadlines(core);
            return;
        }
        self.flags
            .remove(TtyFlags::STARTED | TtyFlags::BLOCK);
        self.retire_deadlines(core);
        let restore_plan =
            lifecycle::tty_restore_plan(core.tparm_variables(), self, clear_on_attach, client_flags);
        self.native
            .request_suspend(restore_plan);
    }

    pub(super) fn request_close(
        &mut self,
        core: &crate::app::core::CoreState,
        clear_on_attach: bool,
        client_flags: ClientFlags,
        notify_peer: bool,
    ) {
        if self
            .native
            .is_closed()
        {
            return;
        }
        if self
            .flags
            .contains(TtyFlags::STARTED)
        {
            self.stop(core, clear_on_attach, client_flags);
        } else if !self
            .native
            .has_restore_plan()
        {
            let plan = lifecycle::tty_restore_plan(core.tparm_variables(), self, clear_on_attach, client_flags);
            self.native
                .prepare_restore(plan);
        }
        self.native
            .request_close(notify_peer);
    }

    pub(super) fn send_requests(&mut self, out: &mut TtyOutputContext<'_>, now: i64) {
        if !self
            .flags
            .contains(TtyFlags::STARTED)
        {
            return;
        }
        let flags = self
            .term()
            .flags();
        if flags.contains(TermFlags::VT100_LIKE) {
            for (received, query) in [
                (TtyFlags::HAVE_DA, b"\x1b[c".as_slice()),
                (TtyFlags::HAVE_DA2, b"\x1b[>c"),
                (TtyFlags::HAVE_XDA, b"\x1b[>q"),
                (TtyFlags::HAVE_SYNC, b"\x1b[?2026$p"),
            ] {
                if !self
                    .flags
                    .contains(received)
                {
                    self.put_bytes(out, query);
                }
            }
            self.put_bytes(out, requests::COLOUR_QUERIES);
            self.flags
                .insert(TtyFlags::WAIT_BACKGROUND | TtyFlags::WAIT_FOREGROUND);
        } else {
            self.flags
                .insert(TtyFlags::ALL_REQUESTS);
        }
        self.last_requests = now;
    }

    fn start_output(&mut self, out: &mut TtyOutputContext<'_>, clear_on_attach: bool) {
        if clear_on_attach {
            self.put_code(out, TtyCode::TTYC_SMCUP);
            self.put_code(out, TtyCode::TTYC_CLEAR);
        } else if let Some(last_row) = self.last_row() {
            // The outer terminal can report u32::MAX rows in a size reply.
            let scrolled_rows = self
                .height
                .wrapping_add(1);
            self.put_code_ii(out, TtyCode::TTYC_CSR, 0, last_row as i32);
            self.put_code_ii(out, TtyCode::TTYC_CUP, 0, last_row as i32);
            if self
                .term()
                .has(TtyCode::TTYC_INDN)
            {
                self.put_code_i(out, TtyCode::TTYC_INDN, scrolled_rows as i32);
            } else if self
                .term()
                .has(TtyCode::TTYC_IND)
            {
                for _ in 0..scrolled_rows {
                    self.put_code(out, TtyCode::TTYC_IND);
                }
            } else {
                self.put_code(out, TtyCode::TTYC_CLEAR);
            }
        } else {
            self.put_code(out, TtyCode::TTYC_CLEAR);
        }
        self.put_code(out, TtyCode::TTYC_SMKX);
        if self
            .term()
            .needs_acs(out.flags())
        {
            crate::log_debug!("{}: using capabilities for ACS", LogBytes(out.name()));
            self.put_code(out, TtyCode::TTYC_ENACS);
        } else {
            crate::log_debug!("{}: using UTF-8 for ACS", LogBytes(out.name()));
        }
        self.put_code(out, TtyCode::TTYC_CNORM);
        if self
            .term()
            .has(TtyCode::TTYC_KMOUS)
        {
            self.put_bytes(out, b"\x1b[?1000l\x1b[?1002l\x1b[?1003l");
            self.put_bytes(out, b"\x1b[?1006l\x1b[?1005l");
        }
        if self
            .term()
            .has(TtyCode::TTYC_ENBP)
        {
            self.put_code(out, TtyCode::TTYC_ENBP);
        }
        if self
            .term()
            .flags()
            .contains(TermFlags::VT100_LIKE)
        {
            self.put_bytes(out, b"\x1b[?2031h\x1b[?996n");
        }
        crate::log_debug!("{}: start timer started", LogBytes(out.name()));
        self.flags
            .insert(TtyFlags::STARTED);
        self.invalidate_output(out);
        if self
            .cursor
            .colour()
            != Colour::Unset
        {
            self.force_cursor_colour_output(out, Colour::Unset);
        }
        self.mouse_drag
            .button = None;
        self.mouse_drag
            .update = None;
        self.mouse_drag
            .release = None;
    }

    fn feature_output(&mut self, out: &mut TtyOutputContext<'_>, extended_keys: bool, focus_events: bool) {
        let flags = self
            .term()
            .flags();
        if flags.contains(TermFlags::DECSLRM) {
            self.put_code(out, TtyCode::TTYC_ENMG);
        }
        if extended_keys {
            self.put_code(out, TtyCode::TTYC_ENEKS);
        }
        if focus_events {
            self.put_code(out, TtyCode::TTYC_ENFCS);
        }
        if flags.contains(TermFlags::VT100_LIKE) {
            self.put_bytes(out, b"\x1b[?7727h");
        }
        out.redraw();
        self.invalidate_output(out);
    }

    fn resize_output(&mut self, out: &mut TtyOutputContext<'_>, size: Size, cell_pixels: Size, queryable: bool) {
        if queryable
            && (cell_pixels.width == 0 || cell_pixels.height == 0)
            && self
                .flags
                .contains(TtyFlags::OPENED)
            && !self
                .flags
                .contains(TtyFlags::WINSIZE_QUERY)
            && self
                .term()
                .flags()
                .contains(TermFlags::VT100_LIKE)
        {
            self.put_bytes(out, b"\x1b[18t\x1b[14t");
            self.flags
                .insert(TtyFlags::WINSIZE_QUERY);
        }
        crate::log_debug!(
            "tty_resize: {} now {}x{} ({}x{})",
            LogBytes(out.name()),
            size.width,
            size.height,
            cell_pixels.width,
            cell_pixels.height
        );
        self.set_size(size, cell_pixels);
        self.invalidate_output(out);
    }

    pub(super) fn repeat_requests(&mut self, out: &mut TtyOutputContext<'_>, now: i64, force: bool) -> bool {
        // A backward wall-clock step keeps C's unsigned elapsed-seconds comparison.
        let seconds = (now - self.last_requests) as u32;
        if !self
            .flags
            .contains(TtyFlags::STARTED)
        {
            return false;
        }
        if !force && seconds <= requests::TTY_REQUEST_LIMIT {
            crate::log_debug!("{}: not repeating requests ({seconds} seconds)", LogBytes(out.name()));
            return false;
        }
        crate::log_debug!(
            "{}: {}repeating requests ({seconds} seconds)",
            LogBytes(out.name()),
            if force { "(force) " } else { "" }
        );
        self.last_requests = now;
        let flags = self
            .term()
            .flags();
        if flags.contains(TermFlags::VT100_LIKE) {
            self.put_bytes(out, requests::COLOUR_QUERIES);
            self.flags
                .insert(TtyFlags::WAIT_BACKGROUND | TtyFlags::WAIT_FOREGROUND);
        }
        crate::log_debug!("{}: start timer started", LogBytes(out.name()));
        true
    }

    pub(super) fn clipboard_query(&mut self, out: &mut TtyOutputContext<'_>) -> bool {
        if !self
            .flags
            .contains(TtyFlags::STARTED)
            || self
                .flags
                .contains(TtyFlags::OSC52_QUERY)
        {
            return false;
        }
        self.put_code_ss(out, TtyCode::TTYC_MS, b"", b"?");
        self.flags
            .insert(TtyFlags::OSC52_QUERY);
        true
    }

    /// Disarms one deadline without retiring the other deadlines of this terminal epoch.
    pub(crate) fn cancel_deadline(&self, core: &crate::app::core::CoreState, kind: DeadlineKind) {
        let owner = self
            .native
            .deadline_owner()
            .expect("TTY deadline operation before resource registration");
        core.disarm(owner, kind);
    }

    pub(crate) fn arm_deadline(
        &mut self,
        core: &crate::app::core::CoreState,
        kind: DeadlineKind,
        delay: Duration,
    ) {
        let owner = self
            .native
            .deadline_owner()
            .expect("TTY deadline operation before resource registration");
        let order = self
            .deadlines
            .order(core, kind);
        core.arm(owner, kind, order, Instant::now() + delay);
    }

    pub(super) fn finish_close(&mut self, core: &crate::app::core::CoreState) {
        self.retire_deadlines(core);
        if self
            .flags
            .contains(TtyFlags::OPENED)
        {
            drop(
                self.term
                    .take(),
            );
            *self.key_trie = KeyTrie::default();
            self.flags &= !TtyFlags::OPENED;
        }
        self.r = VisibleRanges::default();
        self.input
            .clear();
        self.output
            .clear();
    }
}

impl Tty {
    pub(crate) fn fake_bce(&self, cell: &Cell, background: Colour) -> bool {
        !self
            .term()
            .flag(TtyCode::TTYC_BCE)
            && (!background.is_default_or_terminal()
                || !cell
                    .background
                    .is_default_or_terminal())
    }

    fn needs_codeset(cell: &Cell) -> bool {
        !(cell
            .character
            .len()
            == 1
            && cell
                .character
                .first_byte()
                < 0x7f)
            && !cell
                .flags
                .contains(CellFlags::TAB)
    }

    pub(crate) fn check_codeset_for(&self, cell: &Cell, flags: ClientFlags) -> Cell {
        if !Self::needs_codeset(cell) || flags.intersects(ClientFlags::UTF8) {
            return *cell;
        }
        let mut drawn = *cell;
        if let Some(acs) = tty_acs_reverse_get(&cell.character) {
            drawn.character = Utf8Char::from_byte(acs);
            drawn
                .attributes
                .insert(CellAttributes::CHARSET);
            return drawn;
        }
        let underscores = usize::from(
            cell.character
                .width(),
        )
        .min(Utf8Char::CAPACITY);
        drawn
            .character
            .set_bytes(&[b'_'; Utf8Char::CAPACITY][..underscores]);
        drawn
    }

    pub(super) fn dim_default_colour_for(&self, colour: Colour, foreground: bool, theme: ClientTheme) -> Colour {
        if !colour.is_default_or_terminal() {
            return colour;
        }
        if let Some(reported) = if foreground { self.fg } else { self.bg } {
            return reported;
        }
        let (light, dark) = (Colour::Basic(AnsiColour::White), Colour::Basic(AnsiColour::Black));
        if theme == ClientTheme::THEME_DARK {
            return if foreground { light } else { dark };
        }
        if theme == ClientTheme::THEME_LIGHT {
            return if foreground { dark } else { light };
        }
        colour
    }

    /// Copies the current viewport without exposing the terminal's cached fields.
    pub(crate) fn window_view(&self) -> (bool, Rect) {
        let viewport = self.viewport();
        (viewport.window_bigger, viewport.area)
    }

    pub(crate) fn viewport(&self) -> TtyViewport {
        TtyViewport {
            window_bigger: self.window_bigger,
            area: Rect {
                origin: Point {
                    x: self.offset_x,
                    y: self.offset_y,
                },
                size: Size {
                    width: self.offset_width,
                    height: self.offset_height,
                },
            },
        }
    }

    /// Whether the terminal will wrap to the requested pane position without an explicit cursor move.
    pub(super) fn will_wrap(&self, context: &TtyCommandContext, position: Point) -> bool {
        let term = self.term();
        let offset = context.terminal_offset();
        context.flags.contains(TtyContextFlags::WRAPPED)
            && self.full_width(context)
            && !term.flags().contains(TermFlags::NO_AM)
            && offset.x + position.x as i32 == 0
            && i64::from(offset.y + position.y as i32) == i64::from(self.cursor.row().map_or(0, |row| row + 1))
            // C also treats its unknown-column sentinel as past the right edge.
            && self.cursor_x.is_none_or(|x| x >= self.width)
            && self.cursor.row() != Some(self.cursor.region().lower)
    }

    pub(super) fn advance_cursor(&mut self, width: u32) {
        let end = match self.cursor_x {
            // Terminal-reported dimensions can wrap independently of bounded pane sizes.
            Some(x) => x.wrapping_add(width),
            None => {
                let Some(end) = width.checked_sub(1) else { return };
                end
            }
        };
        if end > self.width {
            let next_x = end - self.width;
            if next_x > self.width {
                self.cursor_x = None;
                self.cursor
                    .set_row(None);
            } else {
                self.cursor_x = Some(next_x);
                // The outer terminal may report u32::MAX rows.
                self.cursor
                    .set_row(Some(
                        self.cursor
                            .row()
                            .map_or(0, |row| row.wrapping_add(1)),
                    ));
            }
        } else {
            self.cursor_x = Some(end);
        }
    }
}

bitflags::bitflags! {
    /// A client terminal's state (tmux `TTY_*`). The bit values are tmux's.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct TtyFlags: u32 {
        /// Keep the cursor hidden whatever the screen asks for.
        const NO_CURSOR = 0x1;
        /// Do not redraw: something (a message, a menu) holds the terminal.
        const FREEZE = 0x2;
        /// A partial key sequence is waiting for its escape timer.
        const KEY_TIMER = 0x4;
        /// Output that must not be discarded (a clipboard set, a raw string)
        /// is queued: skip the blocking check until the backlog drains.
        const NO_BLOCK = 0x8;
        const STARTED = 0x10;
        const OPENED = 0x20;
        /// An OSC 52 clipboard query is waiting for its reply.
        const OSC52_QUERY = 0x40;
        /// Too much output is pending: discard until the terminal catches up.
        const BLOCK = 0x80;
        /// The primary device attributes (DA) reply has arrived.
        const HAVE_DA = 0x100;
        /// The extended device attributes (XDA) reply has arrived.
        const HAVE_XDA = 0x200;
        /// A synchronized update is open on the terminal.
        const SYNCING = 0x400;
        /// The secondary device attributes (DA2) reply has arrived.
        const HAVE_DA2 = 0x800;
        /// A window size query is waiting for its reply.
        const WINSIZE_QUERY = 0x1000;
        /// Waiting for the terminal's foreground colour report.
        const WAIT_FOREGROUND = 0x2000;
        /// Waiting for the terminal's background colour report.
        const WAIT_BACKGROUND = 0x4000;
        /// The terminal is inside a bracketed paste.
        const BRACKET_PASTE = 0x8000;
        /// The synchronized output mode (DECRQM 2026) reply has arrived.
        const HAVE_SYNC = 0x10000;
        /// Every reply to the startup requests has arrived.
        const ALL_REQUESTS = Self::HAVE_DA.bits()
            | Self::HAVE_DA2.bits()
            | Self::HAVE_XDA.bits()
            | Self::HAVE_SYNC.bits();
    }
}

/// The state of a run of cells being drawn alike.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DrawState {
    First,
    Flush,
    New1,
    New2,
    Empty,
    Same,
    Done,
}

impl DrawState {
    fn name(self) -> &'static str {
        match self {
            Self::First => "FIRST",
            Self::Flush => "FLUSH",
            Self::New1 => "NEW1",
            Self::New2 => "NEW2",
            Self::Empty => "EMPTY",
            Self::Same => "SAME",
            Self::Done => "DONE",
        }
    }
}

/// Bytes collected for one run before it is written out.
const LINE_BUFFER_SIZE: usize = 1000;

/// How many cells can be cleared instead of written, bounded by the remaining span.
fn clearable_cells(cell: &Cell, last: &Cell, available: u32) -> u32 {
    let width = u32::from(
        cell.character
            .width(),
    );
    if width > available {
        return available;
    }
    if cell
        .flags
        .contains(CellFlags::PADDING)
        || width == 0
    {
        return 1;
    }
    if cell
        .flags
        .contains(CellFlags::SELECTED)
    {
        return 0;
    }
    if cell.background != last.background
        || !cell
            .attributes
            .is_empty()
        || cell
            .link
            .is_some()
    {
        return 0;
    }
    if cell
        .flags
        .contains(CellFlags::CLEARED)
    {
        1
    } else if cell
        .flags
        .contains(CellFlags::TAB)
    {
        width
    } else if cell
        .character
        .as_bytes()
        == b" "
    {
        1
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod theme_defaults {
        use super::*;

        /// Given no reported colours, when dimming defaults, then the theme selects opposite foreground and background.
        #[test]
        fn theme_reports_select_default_colours_without_changing_explicit_colours() {
            let tty = Tty::new();
            let light = Colour::Basic(AnsiColour::White);
            let dark = Colour::Basic(AnsiColour::Black);
            for (theme, foreground, background) in [
                (ClientTheme::THEME_UNKNOWN, Colour::Default, Colour::Default),
                (ClientTheme::THEME_DARK, light, dark),
                (ClientTheme::THEME_LIGHT, dark, light),
            ] {
                assert_eq!(tty.dim_default_colour_for(Colour::Default, true, theme), foreground);
                assert_eq!(tty.dim_default_colour_for(Colour::Default, false, theme), background);
                let explicit = Colour::Rgb(12, 34, 56);
                assert_eq!(tty.dim_default_colour_for(explicit, true, theme), explicit);
                assert_eq!(tty.dim_default_colour_for(explicit, false, theme), explicit);
            }
        }
    }

    mod interface_state {
        use super::*;

        /// Given empty input, when many binary fragments arrive, then growth preserves their order.
        #[test]
        fn feeding_fragments_grows_without_changing_bytes() {
            // Given
            let mut tty = Tty::new();
            let fragment = b"\x1b[\xff\0m";
            // When
            tty.feed_input(b"");
            for _ in 0..1024 {
                tty.feed_input(fragment);
            }
            // Then
            assert_eq!(tty.input(), fragment.repeat(1024), "fragment order changed during growth");
        }

        /// Given unrelated flags, when cursor hiding is saved and restored, then only NO_CURSOR is restored.
        #[test]
        fn cursor_restore_preserves_other_flag_changes() {
            // Given
            for hidden in [TtyFlags::empty(), TtyFlags::NO_CURSOR] {
                let mut tty = Tty::new();
                tty.insert_flags(hidden | TtyFlags::WINSIZE_QUERY);
                let saved = tty.flags() & TtyFlags::NO_CURSOR;
                // When
                tty.insert_flags(TtyFlags::NO_CURSOR | TtyFlags::KEY_TIMER);
                tty.remove_flags(TtyFlags::WINSIZE_QUERY | TtyFlags::NO_CURSOR);
                tty.insert_flags(saved);
                // Then
                assert_eq!(tty.flags(), hidden | TtyFlags::KEY_TIMER, "initial cursor flags {hidden:?}");
            }
        }

        /// Given fragmented non-UTF-8 terminal input, when fed, then bytes append without replacing the buffer.
        #[test]
        fn feeding_input_preserves_bytes_and_reuses_capacity() {
            // Given
            let mut tty = Tty::new();
            tty.feed_input(b"\x1b[\xff");
            tty.input
                .reserve(16);
            let allocation = tty
                .input
                .as_ptr();
            // When
            tty.feed_input(b"\0m");
            // Then
            assert_eq!(tty.input, b"\x1b[\xff\0m");
            assert_eq!(
                tty.input
                    .as_ptr(),
                allocation,
                "available capacity is reused"
            );
        }
    }

    mod mouse_drag {
        use super::*;

        fn handle_drag(_: &crate::app::core::CoreState, _: ClientKey, _: &MouseEvent) {}

        /// Given a moving drag, when more motion arrives, then its first origin and slider grab stay fixed.
        #[test]
        fn motion_preserves_the_first_origin_and_slider_grab() {
            // Given
            let mut tty = Tty::new();
            let origin = Point {
                x: 3,
                y: 7,
            };
            tty.note_drag(0, origin);
            tty.grab_slider(4);
            // When
            tty.note_drag(
                2,
                Point {
                    x: 11,
                    y: 13,
                },
            );
            tty.grab_slider(9);
            // Then
            assert!(tty.is_dragging());
            assert_eq!(tty.drag_button(), 3);
            assert_eq!(tty.drag_origin(), origin);
            assert!(tty.is_slider_scrolling());
            assert_eq!(tty.slider_grab(), 4);
        }

        /// Given a drag with both handlers, when its pane vanishes, then only the pane's update and scroll end.
        #[test]
        fn forgetting_a_pane_preserves_release_and_origin_until_drag_ends() {
            // Given
            let mut tty = Tty::new();
            let origin = Point {
                x: 5,
                y: 8,
            };
            tty.note_drag(1, origin);
            tty.set_last_mouse_pane(42);
            tty.set_drag_update(Some(handle_drag));
            tty.set_drag_release(Some(handle_drag));
            tty.grab_slider(6);
            // When / Then
            tty.forget_mouse_pane(41);
            assert_eq!(tty.last_mouse_pane(), Some(42));
            assert!(
                tty.drag_update()
                    .is_some()
            );
            assert!(tty.is_slider_scrolling());
            tty.forget_mouse_pane(42);
            assert_eq!(tty.last_mouse_pane(), None);
            assert!(
                tty.drag_update()
                    .is_none()
            );
            assert!(
                tty.drag_release()
                    .is_some()
            );
            assert!(!tty.is_slider_scrolling());
            assert_eq!(tty.slider_grab(), 6);
            assert_eq!(tty.drag_origin(), origin);
            assert!(tty.is_dragging());
            // When / Then
            tty.end_drag();
            assert!(!tty.is_dragging());
            assert_eq!(tty.drag_button(), 0);
            assert!(
                tty.drag_release()
                    .is_none()
            );
            assert_eq!(tty.slider_grab(), -1);
            assert_eq!(tty.drag_origin(), origin);
        }
    }

    mod reported_size {
        use super::*;

        /// Given a terminal size reply, when recorded, then all dimensions stay unmodified, including zero.
        #[test]
        fn dimensions_are_not_clamped() {
            // Given
            let mut tty = Tty::new();
            let size = Size {
                width: 0,
                height: u32::MAX,
            };
            let cell_pixels = Size {
                width: 7,
                height: 13,
            };
            // When
            tty.set_size(size, cell_pixels);
            // Then
            assert_eq!((tty.width, tty.height), (size.width, size.height), "reported size {size:?}");
            assert_eq!((tty.xpixel, tty.ypixel), (7, 13), "reported cell pixels {cell_pixels:?}");
        }
    }

    #[test]
    fn new_tty_preserves_unopened_state() {
        let tty = Tty::new();
        assert_eq!((tty.width, tty.height, tty.xpixel, tty.ypixel), (80, 24, 0, 0));
        assert_eq!(
            (
                tty.cursor_x,
                tty.cursor
                    .row()
            ),
            (None, None)
        );
        assert_eq!(
            tty.cursor
                .style(),
            CursorStyle::Default
        );
        assert_eq!(
            tty.cursor
                .colour(),
            Colour::Unset
        );
        assert_eq!((tty.fg, tty.bg), (None, None));
        assert!(
            tty.flags
                .is_empty()
        );
        assert!(
            tty.mode
                .is_empty()
        );
        assert_eq!(
            *tty.attributes
                .current(),
            Cell::ZEROED
        );
        assert_eq!(
            *tty.attributes
                .last(),
            Cell::ZEROED
        );
        assert_eq!(
            tty.attributes
                .current()
                .underline_colour,
            Cell::ZEROED.underline_colour
        );
        assert_ne!(
            *tty.attributes
                .current(),
            GRID_DEFAULT_CELL
        );
        assert!(
            tty.term
                .is_none()
        );
        assert!(
            tty.tio
                .is_none()
        );
        assert!(
            tty.input
                .is_empty()
        );
        assert!(
            tty.r
                .as_slice()
                .is_empty()
        );
        assert_eq!(tty.last_mouse_pane(), None);
        assert_eq!(
            tty.native
                .resource(),
            None
        );
        assert_eq!(
            tty.native
                .source(),
            None
        );
        assert_eq!(
            tty.native
                .deadline_owner(),
            None
        );
        assert_eq!(tty.output_len(), 0);
    }
}
