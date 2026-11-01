use std::borrow::Cow;
use std::rc;

use bstr::BString;
use soma_emulator::screen::default_cursor::CursorStyle;
use soma_emulator::screen::screen::ScreenMode;
use soma_emulator::screen_write::screen_writer::ScreenWriter;
use soma_format::draw::drawing::{FormatDrawInputs, format_draw};
use soma_format::format_borrow::FormatBorrow;
use soma_kernel::attributes::CellAttributes;
use soma_kernel::cell::Cell;
use soma_kernel::colour::colour::Colour;
use soma_kernel::style::Style;
use soma_platform::text_diagnostics::WidthTableExt;
use soma_text::utf8::utf8_char::Utf8Char;
use soma_text::width::width_table::WidthTable;

use super::prompt::prompt_target_formats;
use super::prompt_flags::PromptFlags;
use super::prompt_layout_data::{PromptLayout, PromptLayoutData};

/// Caller-supplied drawing area and output cursor column, in destination-screen coordinates.
/// Mirrors `struct prompt_draw_data`; `cursor_x` is committed by drawing for the owner's later TTY cursor update.
#[derive(Copy, Clone)]
pub struct PromptDrawContext {
    /// Destination column of the cursor, filled by drawing for the owner's later TTY update.
    pub cursor_x: u32,
    /// First destination column available for the label, input and completions.
    pub area_x: u32,
    /// Available width in terminal columns, including the label and input.
    pub area_width: u32,
    /// Zero-based destination-screen row on which the prompt is drawn.
    pub prompt_line: u32,
}

/// Read-only prompt data that can outlive its owner's borrow during format expansion.
/// Borrowed projections remain tied to the prompt; owned projections retain input, completion and cursor policy.
pub(crate) struct PromptDrawing<'a> {
    layout: PromptLayoutData<'a>,
    buffer: Cow<'a, [Utf8Char]>,
    completion: Option<Cow<'a, [u8]>>,
    cursor: (CursorStyle, ScreenMode, Colour),
}

/// Owned expanded label, measured layout and effective style for one prompt drawing area.
/// Preparation may run format callbacks; consuming this value for drawing needs no further format expansion.
pub(crate) struct PreparedPrompt {
    expanded: BString,
    layout: PromptLayout,
    style: Style,
}

impl<'a> PromptDrawing<'a> {
    /// Combines the captured layout, input, completions and cursor policy for drawing.
    pub(super) fn new(
        layout: PromptLayoutData<'a>,
        buffer: Cow<'a, [Utf8Char]>,
        completion: Option<Cow<'a, [u8]>>,
        cursor: (CursorStyle, ScreenMode, Colour),
    ) -> Self {
        Self {
            layout,
            buffer,
            completion,
            cursor,
        }
    }

    /// Detaches every borrowed component from the prompt, keeping the captured values unchanged.
    pub(super) fn into_owned(self) -> PromptDrawing<'static> {
        PromptDrawing::new(
            self.layout
                .into_owned(),
            Cow::Owned(
                self.buffer
                    .into_owned(),
            ),
            self.completion
                .map(|display| Cow::Owned(display.into_owned())),
            self.cursor,
        )
    }

    /// Resolves formats, style and layout for this area without modifying the destination screen.
    /// Call without an owner borrow because format callbacks can observe or replace the live prompt.
    pub(crate) fn prepare(
        &self,
        formats: FormatBorrow<'_>,
        widths: &WidthTable,
        drawing: &PromptDrawContext,
    ) -> PreparedPrompt {
        let mut style = Style::default();
        let (expanded, layout) = self
            .layout
            .layout(
                widths,
                |target| prompt_target_formats(formats, target),
                drawing.area_x,
                drawing.area_width,
                &mut style,
            );
        PreparedPrompt {
            expanded,
            layout,
            style,
        }
    }

    /// Writes a prepared prompt's fill, label, visible input and completion in order, setting cursor defaults.
    /// Drawing stage of `prompt_draw()`; `prepared` must match this projection and drawing area.
    /// Build drawing inputs after preparation so format callbacks precede resource-policy reads.
    /// Updates `drawing.cursor_x` without running further format-expansion callbacks.
    pub(crate) fn draw(
        &self,
        inputs: &FormatDrawInputs<'_>,
        writer: &mut ScreenWriter<'_>,
        drawing: &mut PromptDrawContext,
        prepared: PreparedPrompt,
    ) {
        // Step 1: apply prepared cursor defaults and fill before drawing any visible content.
        let area_x = drawing.area_x;
        let row = drawing.prompt_line;
        let area_width = drawing.area_width;
        let (cursor_style, cursor_mode, cursor_colour) = self.cursor;
        writer
            .screen_mut()
            .set_cursor_defaults(cursor_style, cursor_mode, cursor_colour);
        let PreparedPrompt {
            expanded,
            layout,
            style,
        } = prepared;
        let mut cell = style.cell;
        drawing.cursor_x = layout.cursor_x;
        writer.cursor_move(Some(area_x), Some(row), false);
        if style.fill != Colour::Default {
            writer.clear_character(area_width, style.fill);
        }
        if layout.content_width == 0 {
            return;
        }
        // Step 2: draw the label before clipping input, then overlay inline completions at the cursor.
        self.draw_content(inputs, writer, row, &expanded, &layout, &mut cell);
    }

    /// Draws the content phase of `prompt_draw()` using already prepared layout and style.
    /// Quote markers participate in input clipping; completions inherit the final input cell style.
    fn draw_content(
        &self,
        inputs: &FormatDrawInputs<'_>,
        writer: &mut ScreenWriter<'_>,
        row: u32,
        expanded: &[u8],
        layout: &PromptLayout,
        cell: &mut Cell,
    ) {
        writer.cursor_move(Some(layout.content_x), Some(row), false);
        if layout.label_width != 0 {
            format_draw(inputs, writer, cell, layout.label_width, expanded, None, false);
        }
        writer.cursor_move(Some(layout.input_x), Some(row), false);
        let mut width = 0;
        let cursor = self
            .layout
            .cursor;
        for character in self
            .buffer
            .as_ref()
        {
            if !prompt_redraw_quote(
                self.layout
                    .flags
                    .contains(PromptFlags::QUOTE_NEXT),
                cursor,
                layout,
                writer,
                &mut width,
                cell,
            ) {
                break;
            }
            if !prompt_redraw_character(
                writer,
                layout.input_offset,
                layout.input_width,
                &mut width,
                cell,
                character,
            ) {
                break;
            }
        }
        prompt_redraw_quote(
            self.layout
                .flags
                .contains(PromptFlags::QUOTE_NEXT),
            cursor,
            layout,
            writer,
            &mut width,
            cell,
        );
        prompt_draw_complete(
            self.completion
                .as_deref(),
            writer,
            layout.content_x,
            layout.content_width,
            layout.cursor_x,
            row,
            cell,
        );
    }
}

/// Writes one fully visible input character, advancing the accumulated column count even when skipped.
/// Port of `prompt_redraw_character()`; control bytes use two-column caret notation.
/// Returns `false` at the right clipping boundary or for a character crossing it, ending the draw loop.
fn prompt_redraw_character(
    writer: &mut ScreenWriter<'_>,
    offset: u32,
    visible_width: u32,
    width: &mut u32,
    cell: &mut Cell,
    character: &Utf8Char,
) -> bool {
    if *width < offset {
        *width += u32::from(character.width());
        return true;
    }
    if *width >= offset + visible_width {
        return false;
    }
    *width += u32::from(character.width());
    if *width > offset + visible_width {
        return false;
    }
    let byte = character.first_byte();
    if character.len() == 1 && (byte <= 0x1f || byte == 0x7f) {
        let caret = if byte == 0x7f { b'?' } else { byte | 0x40 };
        cell.character
            .set_bytes(&[b'^', caret]);
        cell.character
            .set_width(2);
    } else {
        cell.character
            .copy_from(character);
    }
    writer.write_cell(cell);
    true
}
/// Inserts the quote-next caret when drawing reaches the cursor's visible input column.
/// Port of `prompt_redraw_quote()`; propagates right-edge clipping as `false` and otherwise permits drawing.
fn prompt_redraw_quote(
    quoted: bool,
    cursor: u32,
    layout: &PromptLayout,
    writer: &mut ScreenWriter<'_>,
    width: &mut u32,
    cell: &mut Cell,
) -> bool {
    if quoted
        && cursor >= layout.input_offset
        && writer
            .screen()
            .cursor_x()
            == layout.input_x + cursor - layout.input_offset
    {
        return prompt_redraw_character(
            writer,
            layout.input_offset,
            layout.input_width,
            width,
            cell,
            &Utf8Char::from_byte(b'^'),
        );
    }
    true
}

/// Draws underlined completion bytes after the cursor within the available message area.
/// Port of `prompt_draw_complete()`; absent display or an out-of-area cursor does nothing, and partial glyphs stop.
fn prompt_draw_complete(
    display: Option<&[u8]>,
    ctx: &mut ScreenWriter<'_>,
    ax: u32,
    aw: u32,
    cx: u32,
    py: u32,
    base: &Cell,
) {
    let Some(display) = display else {
        return;
    };
    if cx < ax || cx - ax >= aw {
        return;
    }
    let available = aw - (cx - ax);
    let mut cell = *base;
    cell.attributes
        .insert(CellAttributes::UNDERSCORE);
    ctx.cursor_move(Some(cx), Some(py), false);
    let mut width = 0;
    let widths = rc::Rc::clone(
        ctx.screen()
            .grid()
            .widths(),
    );
    for character in widths.characters(display) {
        if character.is_empty() || width + u32::from(character.width()) > available {
            break;
        }
        cell.character = character;
        ctx.write_cell(&cell);
        width += u32::from(character.width());
    }
}
