use std::borrow::Cow;

use bstr::BString;
use soma_format::draw::width::format_width;
use soma_format::format_tree::FormatTree;
use soma_kernel::cell::{Cell, GRID_DEFAULT_CELL};
use soma_kernel::style::{Align, Style};
use soma_kernel::target::ResolvedTarget;
use soma_text::width::width_table::WidthTable;

use super::prompt_flags::PromptFlags;
use super::prompt_kind::PromptKind;

/// Measured label/input/completion placement, mirroring `struct prompt_layout`.
/// Coordinates and widths are terminal columns; `input_offset` is the horizontal scroll within input,
/// while content/input/cursor positions are absolute columns in the supplied drawing area.
#[derive(Copy, Clone, Default)]
pub(super) struct PromptLayout {
    pub content_x: u32,
    pub content_width: u32,
    pub label_width: u32,
    pub input_x: u32,
    pub cursor_x: u32,
    pub input_offset: u32,
    pub input_width: u32,
}

/// Layout projection with owned input and borrowed-or-owned label/style formats.
/// Keeps cursor and input widths in columns so layout need not borrow the editable prompt during expansion.
pub(super) struct PromptLayoutData<'a> {
    pub state: ResolvedTarget,
    pub input: Vec<u8>,
    pub flags: PromptFlags,
    pub r#type: PromptKind,
    pub style: Cell,
    pub style_text: Cow<'a, [u8]>,
    pub string: Cow<'a, [u8]>,
    pub message_format: Cow<'a, [u8]>,
    pub cursor: u32,
    pub input_width: u32,
    pub completion_width: Option<u32>,
}

impl<'a> PromptLayoutData<'a> {
    /// Detaches borrowed format text while retaining the captured target, input and measurements unchanged.
    pub(super) fn into_owned(self) -> PromptLayoutData<'static> {
        let style_text = self
            .style_text
            .into_owned();
        let string = self
            .string
            .into_owned();
        let message_format = self
            .message_format
            .into_owned();
        PromptLayoutData {
            style_text: Cow::Owned(style_text),
            string: Cow::Owned(string),
            message_format: Cow::Owned(message_format),
            state: self.state,
            input: self.input,
            flags: self.flags,
            r#type: self.r#type,
            style: self.style,
            cursor: self.cursor,
            input_width: self.input_width,
            completion_width: self.completion_width,
        }
    }

    /// Expands and parses the chosen prompt style, updating hyperlink storage during successful parsing.
    /// Port of `prompt_effective_style()`; parse failure restores the captured base cell's style.
    fn effective_style(&self, style: &mut Style, tree: &mut FormatTree<'_>) {
        let cell = self.style;
        *style = Style::from(cell);
        let expanded = tree.expand_time(&self.style_text);
        if style
            .parse(tree.style_links(), GRID_DEFAULT_CELL, &expanded)
            .is_err()
        {
            *style = Style::from(cell);
        }
    }
    /// Expands style, label and message format in order, then measures aligned and horizontally scrolled input.
    /// Port of `prompt_layout()`; returns an empty layout for zero area width after expansion has occurred.
    /// Format callbacks may reenter the root; `style` receives the resolved style and coordinates use columns.
    pub(super) fn layout<'tree>(
        &self,
        widths: &WidthTable,
        create_tree: impl FnOnce(&ResolvedTarget) -> Box<FormatTree<'tree>>,
        area_x: u32,
        area_width: u32,
        style: &mut Style,
    ) -> (BString, PromptLayout) {
        let prompt = self;
        let mut layout = PromptLayout::default();
        let mut tree = prompt_format_tree(create_tree(&prompt.state), prompt);
        prompt.effective_style(style, &mut tree);
        let message = tree.expand_time(&prompt.string);
        tree.add(b"message", |formatted| formatted.bytes(&message));
        let expanded = tree.expand_time(&prompt.message_format);
        if area_width == 0 {
            return (expanded, layout);
        }
        layout.label_width = format_width(widths, &expanded).min(area_width);
        let cursor = prompt.cursor;
        let mut input_width = prompt.input_width;
        if prompt
            .flags
            .contains(PromptFlags::QUOTE_NEXT)
        {
            input_width += 1;
        }
        let available = area_width - layout.label_width;
        if available == 0 {
            layout.cursor_x = layout.label_width;
        } else {
            let (offset, width) = if cursor >= available {
                (cursor - available + 1, available)
            } else {
                (0, input_width.min(available))
            };
            layout.input_offset = offset;
            layout.input_width = width;
            layout.cursor_x = layout.label_width + cursor - offset;
        }
        layout.content_width = layout.label_width + layout.input_width;
        if layout.cursor_x < area_width
            && let Some(completion_width) = prompt.completion_width
        {
            let width = completion_width.min(area_width - layout.cursor_x);
            layout.content_width = layout
                .content_width
                .max(layout.cursor_x + width);
        }
        layout.content_width = layout
            .content_width
            .min(area_width);
        let slack = area_width - layout.content_width;
        layout.content_x = area_x
            + match style.align {
                Align::Centre | Align::AbsoluteCentre => slack / 2,
                Align::Right => slack,
                _ => 0,
            };
        layout.input_x = layout.content_x + layout.label_width;
        layout.cursor_x += layout.content_x;
        (expanded, layout)
    }
}

/// Adds the prompt input, upstream flag/type names and vi command-mode marker to its target format tree.
/// Port of `prompt_format_tree()`; later expansion may invoke callbacks against the live owner.
fn prompt_format_tree<'tree>(
    mut tree: Box<FormatTree<'tree>>,
    prompt: &PromptLayoutData<'_>,
) -> Box<FormatTree<'tree>> {
    tree.add(b"prompt_input", |message| message.bytes(&prompt.input));
    let flag_names = prompt
        .flags
        .format_names();
    tree.add(b"prompt_flags", |message| message.bytes(&flag_names));
    tree.add(b"prompt_type", |message| {
        message.bytes(
            prompt
                .r#type
                .name()
                .as_bytes(),
        )
    });
    if prompt
        .flags
        .contains(PromptFlags::COMMAND_MODE)
    {
        tree.add(b"command_prompt", |message| message.bytes(b"1"));
    } else {
        tree.add(b"command_prompt", |message| message.bytes(b"0"));
    }
    tree
}
