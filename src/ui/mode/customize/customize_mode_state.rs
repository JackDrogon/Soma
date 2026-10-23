use crate::config::config_globals::ConfigGlobals;
use crate::config::key_bindings::{KeyBinding, KeyBindings, KeyTable, KeyTableRef};
use crate::emulator::screen::Screen;
use crate::emulator::style_links::StyleHyperlinkStore;
use crate::emulator::writer_borrow::WriterBorrow;
use crate::format::{FormatDrawInputs, FormatFlags, FormatTag, FormatTree, format_true};
use crate::kernel::key::Key;
use crate::kernel::sort::SortCriteria;
use crate::kernel::target::ResolvedTarget;
use crate::mux::SessionChoice;
use crate::mux::mux_state::MuxState;
use crate::ui::UiBorrow;
use crate::ui::mode::list::{
    ModePane, ModeTree, ModeTreeHelp, ObjectTag, TreeDraw, TreeItem, TreeMode, TreeNodeId,
};
use crate::ui::mode::{ModeBorrow, ModeCtx, state::ModeStateScreen};
use crate::ui::pane::editor_completion::SpawnEditorState;
use crate::ui::prompt::PromptFlags;
use bstr::{BStr, BString};
use std::cell::RefCell;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ptr;
use std::rc::{Rc, Weak};

use super::customize_environment::window_customize_write_environment_value;
use super::customize_item::{CustomizeItem, CustomizeItemKind, CustomizeOptionKind, CustomizeScope};
use super::customize_options::window_customize_parent_value;
use super::customize_options::window_customize_snapshot_option;
use super::customize_options::{CustomizeGroup, CustomizeOptions};
use super::customize_owner::{
    CustomizeOwner, CustomizeOwnerName, window_customize_owner, window_customize_scope_text,
};
use super::customize_presentation::CustomizePresentation;
use super::lifecycle::{WINDOW_CUSTOMIZE_HELP_LINES, WINDOW_CUSTOMIZE_MENU_ITEMS};
use super::option_snapshot::CustomizeOptionSnapshot;
use super::scope_owner::CustomizeScopeOwner;
use crate::config::options::{OptionFlags, OptionKind, OptionScope};
use crate::emulator::screen_write::ScreenWriter;
use crate::format::PrettyTime;
use crate::kernel::cell::{Cell, GRID_DEFAULT_CELL};
use crate::kernel::colour::{Colour, ThemeColour};
use crate::kernel::error::bytes::ByteWriter;
use crate::kernel::geometry::{Point, Size};
use crate::kernel::style::Style;
use crate::language::CmdListPrint;
use crate::platform::TimeLocale;
use crate::platform::bytes::built_bytes;

/// Pane-installed customize state, mirroring `struct window_customize_modedata`.
/// Owns the tree handle and optional editor; row and prompt snapshots refer back weakly.
/// Callback snapshots share the tree but never duplicate ownership of an active editor.
pub struct CustomizeModeState {
    pane: ModePane,
    tree: ModeTree,
    weak: Weak<RefCell<CustomizeModeState>>,
    editor: Option<Box<SpawnEditorState>>,
    presentation: CustomizePresentation,
    prompt_flags: PromptFlags,
    menu_items: [(&'static [u8], Key); 11],
    fs: ResolvedTarget,
    change: CustomizeChange,
}

/// Environment rows and their preview share the same owner revalidation rules.
/// Borrows UI inputs and a detached mode snapshot; entries become owned data before format expansion.
struct CustomizeEnvironment<'a> {
    ui: UiBorrow<'a>,
    mode: &'a CustomizeModeState,
}

impl<'a> CustomizeEnvironment<'a> {
    /// Binds environment operations to live UI inputs and a mode snapshot without taking a store borrow.
    fn new(ui: UiBorrow<'a>, mode: &'a CustomizeModeState) -> Self {
        Self {
            ui,
            mode,
        }
    }

    /// Port of `window_customize_build_environment()`: snapshots entries, then adds filtered environment rows.
    /// A cleared entry gets a removal label and no value text. Changed-only presentation skips the group;
    /// the supplied owner must be valid, and format expansion runs after its borrow ends.
    fn build_environment(
        &self,
        title: &[u8],
        tag: u64,
        (scope, owner): CustomizeScopeOwner,
        tree: &mut FormatTree,
        filter: Option<&BStr>,
        target: &ResolvedTarget,
    ) {
        // Step 1: snapshot the owner before formats can reenter its environment store.
        if self
            .mode
            .presentation
            .hides_defaults()
        {
            return;
        }
        let entries = owner.with_environment(
            self.ui
                .mux()
                .globals(),
            self.ui
                .mux()
                .mux(),
            |environment| {
                environment
                    .entries()
                    .map(|entry| {
                        (
                            entry
                                .name()
                                .to_owned(),
                            entry.value(),
                            entry.is_hidden(),
                            (2_u64 << 62)
                                | entry
                                    .name()
                                    .as_ptr()
                                    .expose_provenance() as u64,
                        )
                    })
                    .collect::<Vec<_>>()
            },
        );
        let top = self
            .mode
            .tree
            .add(None, TreeItem::None, ObjectTag::Value(tag), title, None, false);
        self.mode
            .tree
            .disable_tag(top);
        // Step 2: establish group-wide formats before filtering individual entries.
        self.prepare_environment_formats(tree, scope, target);
        // Step 3: append each accepted snapshot in the environment's byte order.
        for entry in entries {
            self.add_environment_row(top, (scope, owner), entry, tree, filter);
        }
    }

    /// Installs the scope formats shared by every row of `window_customize_build_environment()`.
    /// No environment borrow survives here; pane scope requires a complete window/pane target.
    ///
    /// # Panics
    /// Panics if a pane-scoped target lacks its window or pane identity.
    fn prepare_environment_formats(
        &self,
        tree: &mut FormatTree,
        scope: CustomizeScope,
        target: &ResolvedTarget,
    ) {
        let global = (scope == CustomizeScope::GlobalEnvironment) as i32;
        tree.add(b"is_option", |message| message.bytes(b"0"));
        tree.add(b"is_key", |message| message.bytes(b"0"));
        tree.add(b"is_environment", |message| message.bytes(b"1"));
        tree.add(b"environment_is_global", |message| write!(message, "{global}"));
        let pane_base_index = if scope == CustomizeScope::Pane {
            let window = target
                .window
                .expect("customize pane window");
            target
                .pane
                .expect("customize pane");
            Some(
                self.ui
                    .formats()
                    .options(crate::config::options::OptionOwner::Window(window))
                    .number(b"pane-base-index") as u32,
            )
        } else {
            None
        };
        let scope_text = window_customize_scope_text(
            self.ui
                .mux()
                .mux(),
            scope,
            target,
            pane_base_index,
        );
        tree.add(b"environment_scope", |message| message.bytes(&scope_text));
    }

    /// Filters one owned environment snapshot and appends its weak-linked row under the existing group.
    /// Row phase of `window_customize_build_environment()`; removed values keep their leading-minus label.
    fn add_environment_row(
        &self,
        top: TreeNodeId,
        (scope, owner): CustomizeScopeOwner,
        (name, value, hidden, item_tag): (BString, Option<BString>, bool, u64),
        tree: &mut FormatTree,
        filter: Option<&BStr>,
    ) {
        tree.add(b"environment_name", |message| message.bytes(&name));
        tree.add(b"environment_hidden", |message| write!(message, "{}", hidden as i32));
        tree.add(b"environment_removed", |message| write!(message, "{}", value.is_none() as i32));
        let value_bytes: &[u8] = match &value {
            Some(value) => value,
            None => b"",
        };
        tree.add(b"environment_value", |message| message.bytes(value_bytes));
        if let Some(filter) = filter {
            let expanded = tree.expand(filter);
            if !format_true(&expanded) {
                return;
            }
        }
        let mut item = self
            .mode
            .new_item();
        item.set_type(CustomizeItemKind::Environment);
        item.set_scope(scope);
        item.set_owner(owner);
        item.set_environ_hidden(hidden);
        item.set_name(name.clone());
        let display_name = if value.is_none() {
            let mut display_name = Vec::with_capacity(name.len() + 1);
            display_name.push(b'-');
            display_name.extend_from_slice(&name);
            BString::from(display_name)
        } else {
            name
        };
        let text = value.map(|_| {
            tree.expand(
                self.mode
                    .presentation
                    .format(),
            )
        });
        self.mode
            .tree
            .add(
                Some(top),
                TreeItem::Customize(Rc::from(item)),
                ObjectTag::Value(item_tag),
                &display_name,
                text.as_ref()
                    .map(|value| value.as_ref() as &[u8]),
                false,
            );
    }
}

/// Environment preview over a revalidated row and concrete read-only stores.
struct EnvironmentPreview;

impl EnvironmentPreview {
    /// Previews scope, visibility, local value and the live global fallback in their original order.
    /// The caller validates the owner before this step; a missing entry or exhausted height stops drawing.
    fn draw(
        globals: &ConfigGlobals,
        mux: &MuxState,
        item: &CustomizeItem,
        ctx: &mut ScreenWriter<'_>,
        sx: u32,
        sy: u32,
    ) {
        let origin = ctx
            .screen()
            .cursor();
        let size = Size {
            width: sx,
            height: sy,
        };
        // Step 1: snapshot the entry before writing any preview text.
        let name = item
            .name()
            .as_slice();
        let entry = item
            .owner()
            .with_environment(globals, mux, |environment| {
                environment
                    .find(name)
                    .map(|entry| (entry.is_hidden(), entry.value()))
            });
        let Some((hidden, value)) = entry else {
            return;
        };
        // Step 2: describe scope and visibility, retaining the original blank-line height guard.
        if !Self::draw_description(ctx, origin, size, item.scope(), hidden) {
            return;
        }
        // Step 3: show the local value before looking up a session variable's global fallback.
        if !window_customize_write_environment_value(
            ctx,
            origin.x,
            sx,
            preview_remaining_rows(ctx, origin, size),
            value,
            b"Variable value: ",
            b"Variable is removed.",
        ) {
            return;
        }
        if item.scope() != CustomizeScope::SessionEnvironment {
            return;
        }
        let global_owner = CustomizeOwner::new(CustomizeOwnerName::GlobalEnvironment);
        let parent = global_owner.with_environment(globals, mux, |environment| {
            environment
                .find(name)
                .map(|entry| entry.value())
        });
        let Some(parent_value) = parent else {
            return;
        };
        window_customize_write_environment_value(
            ctx,
            origin.x,
            sx,
            preview_remaining_rows(ctx, origin, size),
            parent_value,
            b"Global value: ",
            b"Global variable is removed.",
        );
    }

    /// Writes scope and hidden status, then reserves the value gap without changing the caller's writer lease.
    /// Description phase of `window_customize_draw_environment()`; false stops all subsequent value writes.
    fn draw_description(
        ctx: &mut ScreenWriter<'_>,
        origin: Point,
        size: Size,
        scope: CustomizeScope,
        hidden: bool,
    ) -> bool {
        let (cx, cy) = (origin.x, origin.y);
        let (sx, sy) = (size.width, size.height);
        let scope = if scope == CustomizeScope::GlobalEnvironment {
            b"global".as_slice()
        } else {
            b"session".as_slice()
        };
        if !ctx.write_text(cx, sx, sy, false, &GRID_DEFAULT_CELL, |out| {
            out.bytes(b"This is a ");
            out.bytes(scope);
            out.bytes(b" environment variable.");
        }) {
            return false;
        }
        if hidden
            && !ctx.write_text(
                cx,
                sx,
                sy - (ctx
                    .screen()
                    .cursor_y()
                    - cy),
                false,
                &GRID_DEFAULT_CELL,
                |out| out.bytes(b"This variable is hidden."),
            )
        {
            return false;
        }
        ctx.cursor_move(
            Some(cx),
            Some(
                ctx.screen()
                    .cursor_y()
                    + 1,
            ),
            false,
        );
        ctx.screen()
            .cursor_y()
            < cy + sy - 1
    }
}

/// Customize previews over a detached mode snapshot, never a live mode-state borrow.
/// The snapshot must remain alive through the draw callback; screen leases end at each leaf write.
/// Carries the drawing role of upstream `window_customize_modedata`.
struct CustomizeDraw<'a> {
    mode: &'a CustomizeModeState,
}

impl<'a> CustomizeDraw<'a> {
    /// Borrows the callback snapshot without extending the live mode's lifetime.
    fn new(mode: &'a CustomizeModeState) -> Self {
        Self {
            mode,
        }
    }

    /// Dispatches the selected row preview, or does nothing for an empty selection.
    /// Key/environment writers run under a leaf lease; option formats expand outside those leases.
    /// Port of `window_customize_draw()`.
    fn draw(
        &self,
        ui: UiBorrow<'_>,
        item: Option<&CustomizeItem>,
        draw: &mut TreeDraw<'_>,
        width: u32,
        height: u32,
    ) {
        let Some(item) = item else {
            return;
        };
        match item.r#type() {
            CustomizeItemKind::Key => {
                let write_key = |writer: &mut ScreenWriter<'_>| {
                    let bindings = ui
                        .clients()
                        .bindings();
                    let Some(binding) = item.binding(bindings) else {
                        return;
                    };
                    CustomizeKeyDraw::new(&binding).draw_key(bindings, writer, width, height)
                };
                ui.with_writer(|borrow| draw.write(borrow, write_key));
            }
            CustomizeItemKind::Environment => {
                let write_environment = |writer: &mut ScreenWriter<'_>| {
                    if ui.with_mode(|input| {
                        self.mode
                            .check_item(input, item, None)
                    }) != 0
                    {
                        EnvironmentPreview::draw(
                            ui.mux()
                                .globals(),
                            ui.mux()
                                .mux(),
                            item,
                            writer,
                            width,
                            height,
                        );
                    }
                };
                ui.with_writer(|borrow| draw.write(borrow, write_environment));
            }
            CustomizeItemKind::Option => self.draw_option(ui, item, draw, width, height),
        }
    }

    /// Validates and snapshots the selected option, then draws description, array, value and inherited phases.
    /// Stops for stale items, whole arrays or exhausted height. Formats are created before the description
    /// and expanded only at the original value/example stages, outside screen leases.
    /// Port of `window_customize_draw_option()`; defaults are suppressed for entries and unchanged values.
    fn draw_option(&self, ui: UiBorrow<'_>, item: &CustomizeItem, draw: &mut TreeDraw<'_>, sx: u32, sy: u32) {
        let formats = ui.formats();
        let origin = draw.cursor();
        let size = Size {
            width: sx,
            height: sy,
        };
        let mut space: &[u8] = b"";
        let mut unit: &[u8] = b"";
        let mut choices = Vec::new();
        let mut target = ResolvedTarget::ZEROED;
        if ui.with_mode(|input| {
            self.mode
                .check_item(input, item, Some(&mut target))
        }) == 0
        {
            return;
        }
        let name = item
            .name()
            .as_slice();
        let array_key = item.array_key();
        let Some(option) = window_customize_snapshot_option(ui, item.owner(), name, array_key, false) else {
            return;
        };
        let definition = option.definition;
        let is_hook = definition.is_some_and(|definition| {
            definition
                .flags
                .contains(OptionFlags::HOOK)
        });
        let is_user_hook = name.first() == Some(&b'@')
            && crate::events::Events::new(
                ui.events()
                    .dispatch(),
            )
            .is_hook_event(name);
        let is_any_hook = is_hook || option.is_monitor || is_user_hook;
        if let Some(option_unit) = definition.and_then(|definition| definition.unit) {
            space = b" ";
            unit = option_unit.as_bytes();
        }
        let default_value = definition
            .filter(|_| array_key.is_none())
            .map(|definition| definition.default_to_string(formats.characters()))
            .filter(|default| default != &option.value);
        let mut ft = FormatTree::from_state(formats, None, None, target);
        let preview = OptionPreview {
            option: &option,
            origin,
            size,
            space,
            unit,
            is_hook,
            is_user_hook,
            is_any_hook,
        };

        if !ui.with_writer(|borrow| preview.draw_description(borrow, draw))
            || !ui.with_writer(|borrow| preview.draw_array(borrow, *formats.time_locale(), draw, array_key))
        {
            return;
        }
        if !ui.with_writer(|borrow| {
            preview.draw_value(borrow, *formats.time_locale(), draw, &mut ft, &mut choices)
        }) || !ui.with_writer(|borrow| preview.draw_examples(borrow, formats.style_links(), draw, &mut ft))
        {
            return;
        }
        let default = default_value
            .as_ref()
            .map(|value| value.as_slice());
        if ui.with_writer(|borrow| preview.draw_default(borrow, draw, default)) {
            self.draw_inherited(ui, draw, item, &target, &preview);
        }
    }

    /// Resolves inherited values only after the preview's final gap fits, retaining live parent lookups.
    /// Window output precedes the global read; neither value is frozen before format expansion.
    fn draw_inherited(
        &self,
        ui: UiBorrow<'_>,
        draw: &mut TreeDraw<'_>,
        item: &CustomizeItem,
        target: &ResolvedTarget,
        preview: &OptionPreview<'_>,
    ) {
        let option = preview.option;
        let (window_owner, global_owner) = preview.inherited_owners(
            ui.mux()
                .mux(),
            item.scope(),
        );
        let name = item
            .name()
            .as_slice();
        if let Some(value) = window_customize_parent_value(
            ui.mux()
                .globals(),
            ui.mux()
                .mux(),
            ui.formats()
                .characters(),
            option.owner,
            window_owner,
            name,
        ) {
            let index = ui
                .mux()
                .with_registry(|registry| {
                    registry
                        .winlink(target.winlink?)
                        .map(|link| link.index())
                });
            let label = built_bytes(|label| {
                write!(label, "Window value (from window {}): ", index.expect("customize window link"))
            });
            if !ui.with_writer(|borrow| preview.draw_inherited_value(borrow, draw, &label, &value)) {
                return;
            }
        }
        if let Some(value) = window_customize_parent_value(
            ui.mux()
                .globals(),
            ui.mux()
                .mux(),
            ui.formats()
                .characters(),
            option.owner,
            global_owner,
            name,
        ) {
            ui.with_writer(|borrow| preview.draw_inherited_value(borrow, draw, b"Global value: ", &value));
        }
    }
}

/// Borrowed inputs shared by the option-preview phases of `window_customize_draw_option()`.
/// The owned option snapshot stays with the entry; no option-store or screen borrow spans a phase.
/// `origin` and `size` remain fixed while each leaf write measures the cursor's consumed rows.
struct OptionPreview<'a> {
    option: &'a CustomizeOptionSnapshot,
    origin: Point,
    size: Size,
    space: &'a [u8],
    unit: &'a [u8],
    is_hook: bool,
    is_user_hook: bool,
    is_any_hook: bool,
}

impl OptionPreview<'_> {
    /// Writes description, scope and monitor text in upstream order, stopping before later stages on overflow.
    /// Preserves the blank-line guard and each screen lease of `window_customize_draw_option()`.
    fn draw_description(&self, writer: WriterBorrow<'_>, draw: &mut TreeDraw<'_>) -> bool {
        let option = self.option;
        let definition = option.definition;
        let (origin, size) = (self.origin, self.size);
        let (cx, cy) = (origin.x, origin.y);
        let (sx, sy) = (size.width, size.height);
        let description = match definition {
            Some(definition) => definition
                .text
                .as_bytes(),
            None if option.is_monitor => b"This hook runs when a monitor changes.",
            None if self.is_user_hook => b"This hook doesn't have a description.",
            None => b"This option doesn't have a description.",
        };
        if !draw.write(writer, |ctx| {
            ctx.write_text(cx, sx, sy, false, &GRID_DEFAULT_CELL, |out| out.bytes(description))
        }) {
            return false;
        }
        skip_preview_line(draw, writer, cx);
        let cursor = draw.cursor();
        if cursor.y >= cy + sy - 1 {
            return false;
        }
        let option_scope: &[u8] = match definition.map(|definition| definition.scope) {
            None => b"user",
            Some(scope) if scope.contains(OptionScope::WINDOW.union(OptionScope::PANE)) => b"window and pane",
            Some(scope) if scope.contains(OptionScope::WINDOW) => b"window",
            Some(scope) if scope.contains(OptionScope::SESSION) => b"session",
            Some(_) => b"server",
        };
        if !draw.write(writer, |ctx| {
            ctx.write_text(cx, sx, preview_remaining_rows(ctx, origin, size), false, &GRID_DEFAULT_CELL, |out| {
                if option.is_monitor {
                    out.bytes(b"This is a monitor hook.");
                } else if self.is_user_hook {
                    out.bytes(b"This is a user hook.");
                } else {
                    out.bytes(b"This is a ");
                    out.bytes(option_scope);
                    out.bytes(if self.is_hook { b" hook." } else { b" option." });
                }
            })
        }) {
            return false;
        }
        if let Some(monitor) = option
            .monitor
            .as_ref()
            && !write_preview_value(draw, writer, origin, size, b"Monitor: ", |out| out.bytes(monitor))
        {
            return false;
        }
        true
    }

    /// Writes array metadata; false finishes whole arrays or stops on overflow, true continues to a value.
    /// A whole array hook also writes its fire history; hook entries omit the array-option sentence.
    /// Array phase of `window_customize_draw_option()`, without format expansion.
    fn draw_array(
        &self,
        writer: WriterBorrow<'_>,
        locale: TimeLocale,
        draw: &mut TreeDraw<'_>,
        array_key: Option<&[u8]>,
    ) -> bool {
        let option = self.option;
        let is_array = option
            .definition
            .is_some_and(|definition| {
                let flags = definition.flags;
                flags.contains(OptionFlags::ARRAY)
            });
        if !is_array {
            return true;
        }
        let (origin, size) = (self.origin, self.size);
        let cx = origin.x;
        let sx = size.width;
        if self.is_hook {
            if array_key.is_some() {
                return true;
            }
            if !draw.write(writer, |ctx| {
                ctx.write_text(
                    cx,
                    sx,
                    preview_remaining_rows(ctx, origin, size),
                    false,
                    &GRID_DEFAULT_CELL,
                    |out| out.bytes(b"This is an array hook."),
                )
            }) {
                return false;
            }
            draw.write(writer, |ctx| {
                let remaining = preview_remaining_rows(ctx, origin, size);
                window_customize_write_hook_fire(
                    locale,
                    ctx,
                    cx,
                    sx,
                    remaining,
                    option.fire_count,
                    option.fire_time,
                )
            });
            return false;
        }
        if !draw.write(writer, |ctx| {
            ctx.write_text(cx, sx, preview_remaining_rows(ctx, origin, size), false, &GRID_DEFAULT_CELL, |out| {
                if let Some(array_key) = array_key {
                    out.bytes(b"This is an array option, key ");
                    out.bytes(array_key);
                    out.bytes(b".");
                } else {
                    out.bytes(b"This is an array option.");
                }
            })
        }) {
            return false;
        }
        array_key.is_some()
    }

    /// Writes the value, hook history, expansion and choices, returning false at the first height failure.
    /// The string expansion follows the value write even when its result is unchanged; the caller's choice
    /// buffer retains its original lifetime. Value phase of `window_customize_draw_option()`.
    fn draw_value(
        &self,
        writer: WriterBorrow<'_>,
        locale: TimeLocale,
        draw: &mut TreeDraw<'_>,
        ft: &mut FormatTree,
        choices: &mut Vec<u8>,
    ) -> bool {
        let option = self.option;
        let definition = option.definition;
        let (origin, size) = (self.origin, self.size);
        let (cx, cy) = (origin.x, origin.y);
        let (sx, sy) = (size.width, size.height);
        let (space, unit) = (self.space, self.unit);
        skip_preview_line(draw, writer, cx);
        let cursor = draw.cursor();
        if cursor.y >= cy + sy - 1 {
            return false;
        }
        let label: &[u8] = if self.is_any_hook {
            b"Hook command: "
        } else {
            b"Option value: "
        };
        if !write_preview_value(draw, writer, origin, size, label, |out| {
            write_value_with_unit(out, &option.value, space, unit)
        }) {
            return false;
        }
        if self.is_any_hook
            && draw.write(writer, |ctx| {
                let remaining = preview_remaining_rows(ctx, origin, size);
                window_customize_write_hook_fire(
                    locale,
                    ctx,
                    cx,
                    sx,
                    remaining,
                    option.fire_count,
                    option.fire_time,
                )
            }) == 0
        {
            return false;
        }
        if definition.is_none_or(|definition| definition.kind == OptionKind::String) {
            let tree = &mut *ft;
            let expanded = tree.expand(&option.value);
            if expanded.as_slice()
                != option
                    .value
                    .as_slice()
                && !write_preview_value(draw, writer, origin, size, b"This expands to: ", |out| {
                    out.bytes(&expanded)
                })
            {
                return false;
            }
        }
        if let Some(definition) = definition.filter(|definition| definition.kind == OptionKind::Choice) {
            choices.clear();
            for (index, choice) in definition
                .choices
                .iter()
                .enumerate()
            {
                if index != 0 {
                    choices.extend_from_slice(b", ");
                }
                choices.extend_from_slice(choice.as_bytes());
            }
            if !write_preview_value(draw, writer, origin, size, b"Available values are: ", |out| {
                out.bytes(choices)
            }) {
                return false;
            }
        }
        true
    }

    /// Draws numeric-colour, colour-text and style examples in their independent upstream flag order.
    /// Each style expands before its screen lease; false stops subsequent examples and default/inherited writes.
    /// Example phase of `window_customize_draw_option()`.
    fn draw_examples(
        &self,
        writer: WriterBorrow<'_>,
        links: &StyleHyperlinkStore,
        draw: &mut TreeDraw<'_>,
        ft: &mut FormatTree,
    ) -> bool {
        let option = self.option;
        let Some(definition) = option.definition else {
            return true;
        };
        let flags = definition.flags;
        let (origin, size) = (self.origin, self.size);
        if definition.kind == OptionKind::Colour {
            let number = option
                .number
                .expect("colour option has no number") as i32;
            let foreground = Colour::try_from(number).expect("colour options hold encoded colours");
            let drawn = PreviewExample::Foreground(foreground).draw(draw, writer, links, origin, size, ft);
            if !drawn {
                return false;
            }
        }
        if flags.contains(OptionFlags::COLOUR) {
            let drawn = PreviewExample::Style {
                value: &option.value,
                colour_only: true,
            }
            .draw(draw, writer, links, origin, size, ft);
            if !drawn {
                return false;
            }
        }
        if flags.contains(OptionFlags::STYLE) {
            let drawn = PreviewExample::Style {
                value: &option.value,
                colour_only: false,
            }
            .draw(draw, writer, links, origin, size, ft);
            if !drawn {
                return false;
            }
        }
        true
    }

    /// Writes a differing scalar default and reserves the inheritance gap.
    /// Returns whether the caller may prepare inherited values at the original height guard.
    fn draw_default(
        &self,
        writer: WriterBorrow<'_>,
        draw: &mut TreeDraw<'_>,
        default_value: Option<&[u8]>,
    ) -> bool {
        let (origin, size) = (self.origin, self.size);
        let (cx, cy) = (origin.x, origin.y);
        let sy = size.height;
        let (space, unit) = (self.space, self.unit);
        if let Some(default_value) = default_value
            && !write_preview_value(draw, writer, origin, size, b"The default is: ", |out| {
                write_value_with_unit(out, default_value, space, unit)
            })
        {
            return false;
        }
        skip_preview_line(draw, writer, cx);
        let cursor = draw.cursor();
        cursor.y < cy + sy
    }

    /// Resolves scalar window/global parents without querying inheritance for arrays.
    /// Parent-resolution phase of `window_customize_draw_option()`; each owner lookup is live.
    fn inherited_owners(
        &self,
        mux: &MuxState,
        scope: CustomizeScope,
    ) -> (Option<CustomizeOwner>, Option<CustomizeOwner>) {
        let option = self.option;
        let is_array = option
            .definition
            .is_some_and(|definition| {
                definition
                    .flags
                    .contains(OptionFlags::ARRAY)
            });
        if is_array {
            return (None, None);
        }
        match scope {
            CustomizeScope::Pane => {
                let window_owner = option
                    .owner
                    .parent(mux);
                let global_owner = window_owner.and_then(|owner| owner.parent(mux));
                (window_owner, global_owner)
            }
            CustomizeScope::Window | CustomizeScope::Session => (
                None,
                option
                    .owner
                    .parent(mux),
            ),
            _ => (None, None),
        }
    }

    /// Writes an already resolved parent value using the live cursor x and fixed preview y budget.
    fn draw_inherited_value(
        &self,
        writer: WriterBorrow<'_>,
        draw: &mut TreeDraw<'_>,
        label: &[u8],
        value: &[u8],
    ) -> bool {
        let origin = Point {
            x: draw
                .cursor()
                .x,
            y: self
                .origin
                .y,
        };
        write_preview_value(draw, writer, origin, self.size, label, |out| {
            write_value_with_unit(out, value, self.space, self.unit)
        })
    }
}

/// Writes snapshotted hook counts and, when nonzero, the last-fire time in the core's locale.
/// Advances the writer cursor and returns zero if the text does not fit the remaining `sy` rows.
/// Port of `window_customize_write_hook_fire()`; monitor counts are resolved before drawing.
fn window_customize_write_hook_fire(
    locale: TimeLocale,
    ctx: &mut ScreenWriter<'_>,
    cx: u32,
    sx: u32,
    sy: u32,
    fire_count: u32,
    fire_time: i64,
) -> i32 {
    if fire_time != 0 {
        let time = PrettyTime::new(fire_time, false).format(locale);
        return i32::from(ctx.write_text(cx, sx, sy, false, &GRID_DEFAULT_CELL, |out| {
            write!(out, "This hook has been fired {fire_count} times, last ");
            out.bytes(&time);
            out.bytes(b".");
        }));
    }
    i32::from(ctx.write_text(cx, sx, sy, false, &GRID_DEFAULT_CELL, |out| {
        write!(out, "This hook has been fired {fire_count} times.")
    }))
}
/// Writes a labelled value: the label in the default cell, then the value in
/// the dimmer one this mode uses for everything a user can change.
///
/// Reports whether both parts fitted in the `sy` lines left.
/// Advances the cursor; `build` runs only if the label fits, with `more` controlling continuation.
/// Port of `window_customize_write_value()`.
pub(super) fn window_customize_write_value(
    ctx: &mut ScreenWriter<'_>,
    cx: u32,
    sx: u32,
    mut sy: u32,
    more: i32,
    label: &[u8],
    build: impl FnOnce(&mut ByteWriter),
) -> i32 {
    let cursor_y = ctx
        .screen()
        .cursor_y();
    if sy == 0 {
        return 0;
    }
    if !ctx.write_text(cx, sx, sy, true, &GRID_DEFAULT_CELL, |out| out.bytes(label)) {
        return 0;
    }
    sy -= ctx
        .screen()
        .cursor_y()
        - cursor_y;
    let cell = Cell {
        foreground: Colour::Theme(ThemeColour::LightGrey),
        ..GRID_DEFAULT_CELL
    };
    i32::from(ctx.write_text(cx, sx, sy, more != 0, &cell, build))
}

/// Appends a value followed by its unit, the shape every value line in the
/// option view shares. An option with no unit carries empty strings for both
/// the separator and the unit, so the line reads the same either way.
fn write_value_with_unit(out: &mut ByteWriter, value: &[u8], space: &[u8], unit: &[u8]) {
    out.bytes(value);
    out.bytes(space);
    out.bytes(unit);
}
/// A numeric foreground or borrowed style value for upstream's option `EXAMPLE` cell.
/// Style bytes are expanded only when this example stage is reached, without a store borrow.
enum PreviewExample<'a> {
    Foreground(Colour),
    Style {
        value: &'a [u8],
        colour_only: bool,
    },
}

impl PreviewExample<'_> {
    /// Expands and parses a style before leasing the screen, retaining link puts on parse failure.
    /// Writes the label then `EXAMPLE`, recomputing height between them; false stops on overflow.
    fn draw(
        self,
        draw: &mut TreeDraw<'_>,
        writer: WriterBorrow<'_>,
        links: &StyleHyperlinkStore,
        origin: Point,
        size: Size,
        tree: &mut FormatTree,
    ) -> bool {
        let label: &[u8] = match self {
            Self::Style {
                colour_only: false,
                ..
            } => b"This is a style option: ",
            _ => b"This is a colour option: ",
        };
        let mut cell = GRID_DEFAULT_CELL;
        match self {
            PreviewExample::Foreground(foreground) => cell.foreground = foreground,
            PreviewExample::Style {
                value,
                colour_only,
            } => {
                let expanded = tree.expand(value);
                let mut style = Style::from(GRID_DEFAULT_CELL);
                let parsed = if colour_only {
                    style
                        .parse_colour(GRID_DEFAULT_CELL, &expanded)
                        .is_ok()
                } else {
                    style
                        .parse(links, GRID_DEFAULT_CELL, &expanded)
                        .is_ok()
                };
                if parsed {
                    cell = style.cell;
                }
            }
        }
        draw.write(writer, |ctx| {
            let draw_y = preview_remaining_rows(ctx, origin, size);
            if !ctx.write_text(origin.x, size.width, draw_y, true, &GRID_DEFAULT_CELL, |out| out.bytes(label)) {
                return false;
            }
            let draw_y = preview_remaining_rows(ctx, origin, size);
            ctx.write_text(origin.x, size.width, draw_y, false, &cell, |out| out.bytes(b"EXAMPLE"))
        })
    }
}

/// Writes a labelled value using the height left by earlier preview writes, under one screen lease.
/// Returns false on overflow; extracted from `window_customize_draw_option()`.
fn write_preview_value(
    draw: &mut TreeDraw<'_>,
    writer: WriterBorrow<'_>,
    origin: Point,
    size: Size,
    label: &[u8],
    build: impl FnOnce(&mut ByteWriter),
) -> bool {
    draw.write(writer, |writer| {
        let remaining = preview_remaining_rows(writer, origin, size);
        window_customize_write_value(writer, origin.x, size.width, remaining, 0, label, build) != 0
    })
}

/// Measures rows left from the fixed preview origin at the current leaf-write cursor.
/// Uses the upstream height arithmetic without clipping; callers stop after failed writes.
fn preview_remaining_rows(writer: &ScreenWriter<'_>, origin: Point, size: Size) -> u32 {
    size.height
        - (writer
            .screen()
            .cursor_y()
            - origin.y)
}

/// Leaves the upstream blank line between preview stages, releasing the screen before any next guard.
/// Advances only the cursor; callers retain their distinct remaining-height checks.
fn skip_preview_line(draw: &mut TreeDraw<'_>, writer: WriterBorrow<'_>, x: u32) {
    draw.write(writer, |ctx| {
        let next_y = ctx
            .screen()
            .cursor_y()
            + 1;
        ctx.cursor_move(Some(x), Some(next_y), false)
    });
}

/// Key preview over the binding snapshot resolved inside the caller's existing writer lease.
struct CustomizeKeyDraw<'a> {
    binding: &'a KeyBinding,
}

impl<'a> CustomizeKeyDraw<'a> {
    /// Borrows the current binding without pinning its table or resolving its default early.
    fn new(binding: &'a KeyBinding) -> Self {
        Self {
            binding,
        }
    }

    /// Port of `window_customize_draw_key()`: writes note, table, repeat and command details in that order.
    /// Insufficient height stops writing; the default is looked up only after the current command fits.
    fn draw_key(&self, bindings: &KeyBindings, ctx: &mut ScreenWriter<'_>, sx: u32, sy: u32) {
        let origin = ctx
            .screen()
            .cursor();
        let size = Size {
            width: sx,
            height: sy,
        };
        let binding = self.binding;
        // Fit the note and table/repeat description before printing either command.
        if !self.draw_note(ctx, origin, size) || !self.draw_table_and_repeat(ctx, origin, size) {
            return;
        }
        // Print the current command before resolving its live default.
        let cmd = binding
            .command_list()
            .print(CmdListPrint::empty());
        if window_customize_write_value(
            ctx,
            origin.x,
            sx,
            preview_remaining_rows(ctx, origin, size),
            0,
            b"Command: ",
            |out| out.bytes(&cmd),
        ) == 0
        {
            return;
        }
        let default_binding = KeyTableRef::lookup(bindings, binding.table_name(), false).and_then(|table| {
            let default = table
                .table()
                .default_binding_cloned(binding.key());
            table.release();
            default
        });
        if let Some(default_binding) = default_binding {
            let default_cmd = default_binding
                .command_list()
                .print(CmdListPrint::empty());
            if cmd != default_cmd {
                window_customize_write_value(
                    ctx,
                    origin.x,
                    sx,
                    preview_remaining_rows(ctx, origin, size),
                    0,
                    b"The default is: ",
                    |out| out.bytes(&default_cmd),
                );
            }
        }
    }

    /// Writes the binding note and its trailing period, then reserves the original description gap.
    /// Note phase of `window_customize_draw_key()`; false prevents all later preview writes.
    fn draw_note(&self, ctx: &mut ScreenWriter<'_>, origin: Point, size: Size) -> bool {
        let (cx, cy) = (origin.x, origin.y);
        let (sx, sy) = (size.width, size.height);
        let note: &[u8] = match self
            .binding
            .note()
        {
            Some(note) => note,
            None => b"There is no note for this key.",
        };
        let period: &[u8] = if !note.is_empty() && note.last() != Some(&b'.') {
            b"."
        } else {
            b""
        };
        if !ctx.write_text(cx, sx, sy, false, &GRID_DEFAULT_CELL, |out| {
            out.bytes(note);
            out.bytes(period);
        }) {
            return false;
        }
        ctx.cursor_move(
            Some(cx),
            Some(
                ctx.screen()
                    .cursor_y()
                    + 1,
            ),
            false,
        );
        ctx.screen()
            .cursor_y()
            < cy + sy - 1
    }

    /// Writes table and repeat details under the existing writer lease, stopping before commands on overflow.
    /// Description phase of `window_customize_draw_key()`; preserves the second blank-line guard.
    fn draw_table_and_repeat(&self, ctx: &mut ScreenWriter<'_>, origin: Point, size: Size) -> bool {
        let (cx, cy) = (origin.x, origin.y);
        let (sx, sy) = (size.width, size.height);
        if !ctx.write_text(
            cx,
            sx,
            sy - (ctx
                .screen()
                .cursor_y()
                - cy),
            false,
            &GRID_DEFAULT_CELL,
            |out| {
                out.bytes(b"This key is in the ");
                out.bytes(
                    self.binding
                        .table_name(),
                );
                out.bytes(b" table.");
            },
        ) {
            return false;
        }
        if window_customize_write_value(
            ctx,
            cx,
            sx,
            sy - (ctx
                .screen()
                .cursor_y()
                - cy),
            0,
            b"Repeat: ",
            |out| {
                out.bytes(
                    if self
                        .binding
                        .repeat()
                    {
                        b"on".as_slice()
                    } else {
                        b"off".as_slice()
                    },
                );
            },
        ) == 0
        {
            return false;
        }
        ctx.cursor_move(
            Some(cx),
            Some(
                ctx.screen()
                    .cursor_y()
                    + 1,
            ),
            false,
        );
        ctx.screen()
            .cursor_y()
            < cy + sy - 1
    }
}

/// Draws the editor-waiting overlay, or does nothing when no editor is active.
/// Releases the mode-state borrow before the tree draws; port of `window_customize_draw_waiting()`.
pub fn window_customize_draw_waiting(context: &ModeCtx<'_>) {
    let state = context.state::<CustomizeModeState>();
    let (tree, pid) = {
        let state = state.borrow();
        let Some(editor) = state
            .editor
            .as_deref()
        else {
            return;
        };
        (
            state
                .tree
                .clone(),
            editor.pid(),
        )
    };
    let ui = context.ui();
    ui.with_writer(|borrow| {
        tree.draw_waiting_with_inputs(
            borrow,
            &FormatDrawInputs {
                style_links: ui
                    .formats()
                    .style_links(),
                screen_resources: ui.screen_resources(),
            },
            Some(pid),
        )
    });
}

/// Key-table rows are built from binding snapshots rather than live binding addresses.
/// Borrows a detached mode snapshot; rows retain table names and keys, not binding ownership.
struct CustomizeKeys<'a> {
    mode: &'a CustomizeModeState,
}

/// Port of `window_customize_key_is_changed()`: compares repeat, note and printed commands with defaults.
/// A binding with no default is always changed, independently of its allocation identity.
fn binding_differs_from_default(table: &KeyTable, binding: &KeyBinding) -> bool {
    let Some(default_binding) = table.default_binding_cloned(binding.key()) else {
        return true;
    };
    binding.repeat() != default_binding.repeat()
        || binding.note() != default_binding.note()
        || binding
            .command_list()
            .print(CmdListPrint::empty())
            != default_binding
                .command_list()
                .print(CmdListPrint::empty())
}
// Stable across rebind: table name and key, not the binding allocation. Bit 60
// stays clear of option tags (bits 62-63); the low two bits carry the row part.
/// Binding-row component encoded in the low two tag bits; the binding parent uses zero.
#[derive(Clone, Copy, Debug)]
enum CustomizeKeyPart {
    Binding,
    Command,
    Note,
    Repeat,
}

/// Derives a rebuild-stable table/key tag with bit 60 set and the low two bits reserved for row parts.
/// Unlike upstream `window_customize_key_tag()`, this identity does not depend on a binding allocation.
fn key_tag(table: &[u8], key: Option<Key>, part: CustomizeKeyPart) -> u64 {
    let mut hasher = DefaultHasher::new();
    (table, key.map(u64::from)).hash(&mut hasher);
    0x1000_0000_0000_0000 | (hasher.finish() & 0x0fff_ffff_ffff_fffc) | part as u64
}
impl<'a> CustomizeKeys<'a> {
    /// Binds key-row construction to the mode's shared tree and presentation choices.
    fn new(mode: &'a CustomizeModeState) -> Self {
        Self {
            mode,
        }
    }

    /// Port of `window_customize_build_keys()`: adds filtered binding parents and command/note/repeat children.
    /// Uses the mode's display format and default-hiding policy; removes an empty group only in changed-only mode.
    /// `target` supplies the format context, while the borrowed table supplies owned binding snapshots.
    fn build_keys(&self, ui: UiBorrow<'_>, kt: &KeyTable, filter: Option<&BStr>, target: &ResolvedTarget) {
        // Step 1: create the untaggable table group and its independent format context.
        let mut count = 0;
        let top = self.add_table_group(kt);
        let mut tree = FormatTree::new(ui.formats(), None, None, FormatTag::None, FormatFlags::empty());
        tree.defaults_by_key(None, target.session, target.winlink, target.pane);
        tree.add(b"is_option", |message| message.bytes(b"0"));
        tree.add(b"is_key", |message| message.bytes(b"1"));
        tree.add(b"is_environment", |message| message.bytes(b"0"));
        // Step 2: filter live binding snapshots before adding their parent and detail rows.
        for binding in kt.bindings() {
            if self
                .mode
                .presentation
                .hides_defaults()
                && !binding_differs_from_default(kt, &binding)
            {
                continue;
            }
            let key_name = binding
                .key()
                .name(
                    ui.formats()
                        .characters(),
                    false,
                );
            tree.add(b"key", |message| message.bytes(&key_name));
            if let Some(note) = binding.note() {
                tree.add(b"key_note", |message| message.bytes(note));
            }
            if let Some(filter) = filter {
                let expanded = tree.expand(filter);
                if !format_true(&expanded) {
                    continue;
                }
            }
            let mut item = self
                .mode
                .new_item();
            item.set_type(CustomizeItemKind::Key);
            item.set_scope(CustomizeScope::Key);
            item.set_table(BString::from(kt.name()));
            item.set_key(binding.key());
            item.set_name(key_name);
            let item = Rc::from(item);
            let expanded = tree.expand(
                self.mode
                    .presentation
                    .format(),
            );
            let tag = key_tag(kt.name(), Some(binding.key()), CustomizeKeyPart::Binding);
            let row = ObjectTag::Value(tag);
            let child = self
                .mode
                .tree
                .add(Some(top), TreeItem::Customize(Rc::clone(&item)), row, &expanded, None, false);
            self.add_binding_details(&binding, item, child, tag);
            count += 1;
        }
        // Step 3: remove empty groups only in changed-only presentation, as upstream does.
        if self
            .mode
            .presentation
            .hides_defaults()
            && count == 0
        {
            self.mode
                .tree
                .remove(top);
        }
    }

    /// Adds the `Key Table - <name>` group row, which cannot be tagged.
    fn add_table_group(&self, kt: &KeyTable) -> TreeNodeId {
        let mut title = Vec::with_capacity(
            kt.name()
                .len()
                + 12,
        );
        title.extend_from_slice(b"Key Table - ");
        title.extend_from_slice(kt.name());
        let tag = ObjectTag::Value(key_tag(kt.name(), None, CustomizeKeyPart::Binding));
        let top = self
            .mode
            .tree
            .add(None, TreeItem::None, tag, &title, None, false);
        self.mode
            .tree
            .disable_tag(top);
        top
    }

    /// Adds command, note and repeat children in the order of `window_customize_build_keys()`.
    /// Consumes the row snapshot at the final child; each value retains its original style prefix.
    fn add_binding_details(
        &self,
        binding: &KeyBinding,
        item: Rc<CustomizeItem>,
        parent: TreeNodeId,
        identity: u64,
    ) {
        let command = binding
            .command_list()
            .print(CmdListPrint::empty());
        let mut text = b"#[fg=themelightgrey]#[ignore]".to_vec();
        text.extend_from_slice(&command);
        // The binding tag leaves the low bits clear for its child rows.
        self.add_key_detail(
            parent,
            Rc::clone(&item),
            identity | CustomizeKeyPart::Command as u64,
            b"Command",
            &text,
        );
        let mut text = b"#[fg=themelightgrey]#[ignore]".to_vec();
        if let Some(note) = binding.note() {
            text.extend_from_slice(note);
        }
        self.add_key_detail(parent, Rc::clone(&item), identity | CustomizeKeyPart::Note as u64, b"Note", &text);
        let flag = if binding.repeat() {
            b"on".as_slice()
        } else {
            b"off".as_slice()
        };
        let mut text = b"#[fg=themelightgrey]#[ignore]".to_vec();
        text.extend_from_slice(flag);
        self.add_key_detail(parent, item, identity | CustomizeKeyPart::Repeat as u64, b"Repeat", &text);
    }

    /// Installs an expanded, untaggable binding-detail child with parent presentation.
    /// Detail-row phase of `window_customize_build_keys()`; the supplied parent must already exist.
    fn add_key_detail(
        &self,
        parent: TreeNodeId,
        item: Rc<CustomizeItem>,
        identity: u64,
        label: &[u8],
        text: &[u8],
    ) {
        let tree = &self
            .mode
            .tree;
        let node = tree.add(
            Some(parent),
            TreeItem::Customize(item),
            ObjectTag::Value(identity),
            label,
            Some(text),
            true,
        );
        tree.draw_as_parent(node);
        tree.disable_tag(node);
    }
}

impl CustomizeModeState {
    /// Builds the not-yet-installed state for `tree`, sharing its pane identity and the mode's menu.
    /// The weak row link stays empty until the installer has the shared state allocation.
    pub fn new(
        tree: ModeTree,
        format: Option<&BStr>,
        prompt_flags: PromptFlags,
        target: ResolvedTarget,
    ) -> Self {
        Self {
            pane: tree.pane_handle(),
            tree,
            weak: Weak::new(),
            editor: None,
            presentation: CustomizePresentation::new(format),
            prompt_flags,
            menu_items: WINDOW_CUSTOMIZE_MENU_ITEMS,
            fs: target,
            change: CustomizeChange::Unset,
        }
    }

    /// Borrows the shared tree without retaining a mode-state borrow on its behalf.
    pub fn tree(&self) -> &ModeTree {
        &self.tree
    }

    /// Borrows the weak link used when constructing deferred row snapshots.
    pub fn weak(&self) -> &Weak<RefCell<CustomizeModeState>> {
        &self.weak
    }

    /// Installs the weak link after the mode has its shared state allocation.
    pub fn set_weak(&mut self, weak: Weak<RefCell<CustomizeModeState>>) {
        self.weak = weak;
    }

    /// Borrows the active editor cancellation handle, if an editor is running.
    pub fn editor(&self) -> &Option<Box<SpawnEditorState>> {
        &self.editor
    }

    /// Replaces the editor cancellation handle after spawning or completing an editor.
    pub fn set_editor(&mut self, editor: Option<Box<SpawnEditorState>>) {
        self.editor = editor;
    }

    /// Takes the editor cancellation handle before teardown, leaving no active editor.
    pub(crate) fn take_editor(&mut self) -> Option<Box<SpawnEditorState>> {
        self.editor
            .take()
    }

    /// Borrows the format and visibility choices used to build rows.
    pub(crate) fn presentation(&self) -> &CustomizePresentation {
        &self.presentation
    }

    /// Mutably borrows visibility choices before the caller rebuilds the tree.
    pub fn presentation_mut(&mut self) -> &mut CustomizePresentation {
        &mut self.presentation
    }

    /// Returns the flags applied when installing confirmation prompts.
    pub fn prompt_flags(&self) -> PromptFlags {
        self.prompt_flags
    }

    /// Returns the mutation selected for confirmation.
    pub fn change(&self) -> CustomizeChange {
        self.change
    }

    /// Sets the mutation before installing its confirmation prompt.
    pub fn set_change(&mut self, change: CustomizeChange) {
        self.change = change;
    }

    /// Compares row allocation identity with the selected customize item, not its name or value.
    pub fn is_current_item(&self, item: &CustomizeItem) -> bool {
        let current = self
            .tree
            .current_item()
            .customize();
        current
            .as_ref()
            .is_some_and(|current| ptr::eq(current.as_ref(), item))
    }

    /// Copies callback inputs and shares the tree so callers can release the live state borrow before reentry.
    /// The editor is deliberately omitted: only the installed state owns its cancellation handle.
    pub fn callback_snapshot(&self) -> Self {
        Self {
            pane: self.pane,
            tree: self
                .tree
                .clone(),
            weak: self
                .weak
                .clone(),
            editor: None,
            presentation: self
                .presentation
                .clone(),
            prompt_flags: self.prompt_flags,
            menu_items: self.menu_items,
            fs: self.fs,
            change: self.change,
        }
    }

    /// Allocates a blank owned row with this mode's weak callback identity.
    pub(crate) fn new_item(&self) -> Box<CustomizeItem> {
        Box::new(CustomizeItem::new(
            self.weak
                .clone(),
        ))
    }

    /// Reuses the saved relationship only while live; otherwise resolves from the mode pane at this call.
    ///
    /// # Panics
    /// The mode pane must be registered and belong to a live window.
    pub fn resolve_target(&self, input: ModeBorrow<'_>) -> ResolvedTarget {
        let registry = input
            .mux()
            .borrow_registry();
        if registry.target_is_live(&self.fs) {
            return self.fs;
        }
        let pane = self
            .pane
            .key()
            .expect("customize pane");
        registry
            .targets()
            .pane_target(pane, SessionChoice::MostRecent)
            .unwrap_or(ResolvedTarget::EMPTY)
    }

    /// Resolve the mode target again before using an item whose owner may have disappeared.
    /// Port of `window_customize_check_item()`; fills `target` when supplied and returns
    /// one only when the row owner still matches the scope resolved from that target.
    pub fn check_item(
        &self,
        input: ModeBorrow<'_>,
        item: &CustomizeItem,
        target: Option<&mut ResolvedTarget>,
    ) -> i32 {
        let mut own_target = ResolvedTarget::ZEROED;
        let target = match target {
            Some(target) => target,
            None => &mut own_target,
        };
        *target = self.resolve_target(input);
        let owner = item.owner();
        (owner == window_customize_owner(item.scope(), target)) as i32
    }

    /// Port of `window_customize_build()`: appends option, hook, environment and key-table groups in that order.
    /// Refreshes the command target when necessary and releases store borrows before expanding row formats.
    fn build(&self, ui: UiBorrow<'_>, filter: Option<&BStr>) {
        // Step 1: resolve owners and append option/hook groups using their shared format context.
        let target = ui.with_mode(|input| self.resolve_target(input));
        let server_owners = [(CustomizeScope::Server, CustomizeOwner::new(CustomizeOwnerName::Server))];
        let session_owners = [
            (CustomizeScope::GlobalSession, CustomizeOwner::new(CustomizeOwnerName::GlobalSession)),
            (CustomizeScope::Session, window_customize_owner(CustomizeScope::Session, &target)),
        ];
        let window_owners = [
            (CustomizeScope::GlobalWindow, CustomizeOwner::new(CustomizeOwnerName::GlobalWindow)),
            (CustomizeScope::Window, window_customize_owner(CustomizeScope::Window, &target)),
            (CustomizeScope::Pane, window_customize_owner(CustomizeScope::Pane, &target)),
        ];
        let mut format = FormatTree::from_state(ui.formats(), None, None, target);
        format.add(b"is_option", |message| message.bytes(b"1"));
        format.add(b"is_key", |message| message.bytes(b"0"));
        format.add(b"is_environment", |message| message.bytes(b"0"));
        let options = CustomizeOptions::new(ui, self);
        options.build_options(
            CustomizeGroup {
                title: b"Server Options",
                tag: (3u64 << 62) | ((OPTIONS_TABLE_SERVER << 1) as u64) | 1,
            },
            &server_owners,
            &mut format,
            filter,
            &target,
            CustomizeOptionKind::Options,
        );
        options.build_options(
            CustomizeGroup {
                title: b"Session Options",
                tag: (3u64 << 62) | ((OPTIONS_TABLE_SESSION << 1) as u64) | 1,
            },
            &session_owners,
            &mut format,
            filter,
            &target,
            CustomizeOptionKind::Options,
        );
        options.build_options(
            CustomizeGroup {
                title: b"Window & Pane Options",
                tag: (3u64 << 62) | ((OPTIONS_TABLE_WINDOW << 1) as u64) | 1,
            },
            &window_owners,
            &mut format,
            filter,
            &target,
            CustomizeOptionKind::Options,
        );
        options.build_options(
            CustomizeGroup {
                title: b"Session Hooks",
                tag: (3u64 << 62) | (1u64 << 8) | ((OPTIONS_TABLE_SESSION << 1) as u64) | 1,
            },
            &session_owners,
            &mut format,
            filter,
            &target,
            CustomizeOptionKind::Hooks,
        );
        options.build_options(
            CustomizeGroup {
                title: b"Window & Pane Hooks",
                tag: (3u64 << 62) | (1u64 << 8) | ((OPTIONS_TABLE_WINDOW << 1) as u64) | 1,
            },
            &window_owners,
            &mut format,
            filter,
            &target,
            CustomizeOptionKind::Hooks,
        );
        // Step 2: reuse those formats for environment groups, then release them before key tables.
        self.build_environment_groups(ui, &mut format, filter, &target);
        drop(format);
        // Step 3: key tables have their own format context, as in the upstream build order.
        self.build_key_tables(ui, filter, &target);
    }

    /// Builds nonempty key tables with the fresh format context retained by `window_customize_build()`.
    /// Runs only after the option/environment format context has been released.
    fn build_key_tables(&self, ui: UiBorrow<'_>, filter: Option<&BStr>, target: &ResolvedTarget) {
        let mut format = FormatTree::from_state(ui.formats(), None, None, *target);
        format.add(b"is_environment", |message| message.bytes(b"0"));
        let keys = CustomizeKeys::new(self);
        for lease in KeyTableRef::all(
            ui.clients()
                .bindings(),
        ) {
            let table = lease.table();
            if !table
                .bindings()
                .is_empty()
            {
                keys.build_keys(ui, table, filter, target);
            }
            lease.release();
        }
    }

    /// Appends global then session environment groups to the option/hook format context.
    /// Environment phase of `window_customize_build()`; the target must retain its session owner.
    fn build_environment_groups(
        &self,
        ui: UiBorrow<'_>,
        format: &mut FormatTree,
        filter: Option<&BStr>,
        target: &ResolvedTarget,
    ) {
        let environment = CustomizeEnvironment::new(ui, self);
        environment.build_environment(
            b"Global Environment",
            (3u64 << 62) | (2u64 << 8) | 1,
            (CustomizeScope::GlobalEnvironment, CustomizeOwner::new(CustomizeOwnerName::GlobalEnvironment)),
            format,
            filter,
            target,
        );
        environment.build_environment(
            b"Session Environment",
            (3u64 << 62) | (2u64 << 8) | 3,
            (
                CustomizeScope::SessionEnvironment,
                window_customize_owner(CustomizeScope::SessionEnvironment, target),
            ),
            format,
            filter,
            target,
        );
    }
}

impl ModeStateScreen for CustomizeModeState {
    fn read_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R {
        self.tree
            .with_screen(read)
    }

    fn with_screen_slot<R>(&mut self, access: impl FnOnce(&mut Option<Box<Screen>>) -> R) -> R {
        self.tree
            .with_screen_slot(access)
    }
}

/// Confirmed mutation to apply to current or tagged rows; mirrors `enum window_customize_change`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CustomizeChange {
    Unset,
    Reset,
}
pub const OPTIONS_TABLE_SERVER: i32 = 0x1;
pub const OPTIONS_TABLE_SESSION: i32 = 0x2;
pub const OPTIONS_TABLE_WINDOW: i32 = 0x4;
pub const WINDOW_CUSTOMIZE_DEFAULT_FORMAT: &str = "#{?is_option,#{?option_is_global,,#[reverse](#{option_scope})#[default] }#[fg=themelightgrey]#[ignore]#{option_value}#{?option_unit, #{option_unit},},#{?is_environment,#[fg=themelightgrey]#[ignore]#{environment_value},#{key}}}";

impl TreeMode for CustomizeModeState {
    fn has_preview() -> bool {
        true
    }

    /// Adapts `window_customize_build()` to tree callbacks without retaining the installed-state borrow.
    fn build(
        context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        _sort: &mut SortCriteria,
        _tag: &mut ObjectTag,
        filter: Option<&BStr>,
    ) {
        let state = context.state::<CustomizeModeState>();
        let snapshot = state
            .borrow()
            .callback_snapshot();
        snapshot.build(context.ui(), filter);
    }

    /// Port of `window_customize_draw()`: previews the selected resource through a borrow-free state snapshot.
    fn draw(
        context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        item: TreeItem,
        draw: &mut TreeDraw<'_>,
        width: u32,
        height: u32,
    ) {
        let state = context.state::<CustomizeModeState>();
        let snapshot = state
            .borrow()
            .callback_snapshot();
        let item = item.customize();
        CustomizeDraw::new(&snapshot).draw(context.ui(), item.as_deref(), draw, width, height);
    }

    /// Port of `window_customize_height()`: requests a fixed twelve-cell preview height.
    fn height(_context: &mut ModeCtx<'_>, _tree: &ModeTree, _screen_height: u32) -> Option<u32> {
        Some(12)
    }

    /// Port of `window_customize_help()`: supplies the fixed help width, item label and action lines.
    fn help(_context: &mut ModeCtx<'_>, _tree: &ModeTree) -> Option<ModeTreeHelp> {
        Some(ModeTreeHelp {
            width: 52,
            item: b"item",
            lines: &WINDOW_CUSTOMIZE_HELP_LINES,
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::app::core::CoreState;
    mod customize_environment {
        use super::super::{
            CustomizeChange, CustomizeEnvironment, CustomizeModeState, CustomizeOwner, CustomizeOwnerName,
            CustomizePresentation, CustomizeScope, FormatFlags, FormatTag, FormatTree, Key, ModePane,
            PromptFlags, ResolvedTarget,
        };
        use bstr::{BString, ByteSlice};
        use std::rc::Weak;

        mod listing {
            use super::*;
            use crate::ui::mode::list::test_support;
            use crate::ui::mode::list::test_support::row_names;

            /// Given ordered environment entries including a cleared value, when filtered, then row order and removal labels survive.
            #[test]
            fn filtering_keeps_byte_order_and_cleared_entry_labels() {
                // Given
                let core = crate::app::core::test_support::test_core();
                let owner = CustomizeOwner::new(CustomizeOwnerName::GlobalEnvironment);
                owner.with_environment_mut(
                    core.mux_borrow()
                        .globals(),
                    core.mux_borrow()
                        .mux(),
                    |environment| {
                        environment.set(b"Z", b"last", false);
                        environment.set(b"A", b"first", true);
                        environment.set(b"M", b"removed", false);
                        environment.clear(b"M");
                    },
                );
                let tree = test_support::tree();
                let mode = CustomizeModeState {
                    pane: ModePane::default(),
                    tree: tree.clone(),
                    weak: Weak::new(),
                    editor: None,
                    presentation: CustomizePresentation::new(None),
                    prompt_flags: PromptFlags::empty(),
                    menu_items: [(b"", Key::NONE); 11],
                    fs: ResolvedTarget::ZEROED,
                    change: CustomizeChange::Unset,
                };
                let mut format =
                    FormatTree::new(core.format_borrow(), None, None, FormatTag::None, FormatFlags::empty());
                // When
                CustomizeEnvironment::new(core.ui_borrow(), &mode).build_environment(
                    b"Environment",
                    1,
                    (CustomizeScope::GlobalEnvironment, owner),
                    &mut format,
                    Some(b"#{!=:#{environment_name},Z}".as_bstr()),
                    &ResolvedTarget::ZEROED,
                );
                // Then
                let names = row_names(&tree);
                assert_eq!(
                    names,
                    [BString::from("Environment"), BString::from("A"), BString::from("-M")],
                    "filtered rows {names:?}"
                );
            }
        }
    }

    mod customize_keys {
        use super::super::{CustomizeKeyPart, Key, key_tag};

        mod tags {
            use super::*;

            /// Given a table and key, when tags are assigned, then child kinds share the same stable base.
            #[test]
            fn child_kinds_only_change_the_low_two_bits() {
                // Given
                let table = b"table-\xff";
                let key = Key::from_char('x');
                let base = key_tag(table, Some(key), CustomizeKeyPart::Binding);
                for (part, value) in [
                    (CustomizeKeyPart::Binding, 0),
                    (CustomizeKeyPart::Command, 1),
                    (CustomizeKeyPart::Note, 2),
                    (CustomizeKeyPart::Repeat, 3),
                ] {
                    // When
                    let tag = key_tag(table, Some(key), part);
                    // Then
                    assert_eq!(tag, base + value, "part {part:?}");
                    assert_eq!(tag >> 62, 0, "key tags must not collide with option tags");
                }
            }
        }
    }

    use super::*;

    mod preview_goldens {
        use super::*;
        use crate::command::target::{FindFlags, FindState};
        use crate::emulator::grid::GridStringFlags;
        use crate::emulator::test_support::input::PaneFixture;
        use crate::language::Args;
        use crate::ui::mode::Modes;

        fn preview_mode(fixture: &PaneFixture) -> CustomizeModeState {
            let core = fixture.core();
            let pane = fixture.pane();
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    let window = registry
                        .pane(pane)
                        .unwrap()
                        .window_key()
                        .unwrap();
                    registry
                        .window_mut(window)
                        .unwrap()
                        .set_active_key(Some(pane));
                });
            let mut target = FindState::default();
            assert!(
                core.mux_borrow()
                    .with_registry(|registry| target.fill_from_pane(registry, pane, FindFlags::empty()))
            );
            let mut args = Args::default();
            assert!(crate::command::interaction::mode::entry::ModeEntry::new(core.command_borrow()).set_pane(
                pane,
                None,
                &super::super::super::lifecycle::WINDOW_CUSTOMIZE_MODE,
                None,
                Some(&target.snapshot()),
                Some(&mut args),
            ));
            let id = core
                .ui_borrow()
                .with_pane_ui(pane, |ui| {
                    ui.current_mode_id()
                        .unwrap()
                })
                .unwrap();
            Modes::new(core.ui_borrow())
                .with_mode(id, |context| {
                    context
                        .state::<CustomizeModeState>()
                        .borrow()
                        .callback_snapshot()
                })
                .unwrap()
        }

        fn preview_rows(core: &CoreState, tree: &ModeTree, tag: ObjectTag) -> Vec<BString> {
            tree.resize(core.ui_borrow(), 100, 40);
            assert!(tree.set_current(tag));
            tree.draw(core.ui_borrow());
            tree.with_screen(|screen| {
                (29..39)
                    .map(|y| {
                        let row = screen
                            .grid()
                            .string_cells(2, y, 96, None, GridStringFlags::empty(), None);
                        BString::from(row.trim_ascii_end())
                    })
                    .collect()
            })
        }

        #[test]
        fn option_preview_golden_preserves_expansion_and_inherited_values() {
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let mux = core.mux_borrow();
            let mode = preview_mode(&fixture);
            let owner = window_customize_owner(CustomizeScope::Pane, &mode.fs);
            let window = owner
                .parent(mux.mux())
                .unwrap();
            let global = window
                .parent(mux.mux())
                .unwrap();
            for (owner, value) in [(owner, b"#{pane_id}".as_slice()), (window, b"window"), (global, b"global")] {
                owner.with_options_mut(mux.globals(), mux.mux(), |options| {
                    options.set_string(b"@preview", value, false);
                });
            }
            mode.tree
                .rebuild(core.ui_borrow());
            mode.tree
                .expand(
                    core.ui_borrow(),
                    ObjectTag::Value((3u64 << 62) | ((OPTIONS_TABLE_WINDOW << 1) as u64) | 1),
                );
            let option =
                window_customize_snapshot_option(core.ui_borrow(), owner, b"@preview", None, false).unwrap();
            assert_eq!(
                preview_rows(core, &mode.tree, ObjectTag::Value(option.tag)),
                [
                    "This option doesn't have a description.",
                    "",
                    "This is a user option.",
                    "",
                    "Option value: #{pane_id}",
                    "This expands to: %0",
                    "",
                    "Window value (from window 0): window",
                    "Global value: global",
                    "",
                ]
                .map(BString::from)
            );
        }

        #[test]
        fn environment_preview_golden_preserves_hidden_empty_removed_and_global_values() {
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let mux = core.mux_borrow();
            let mode = preview_mode(&fixture);
            let owner = window_customize_owner(CustomizeScope::SessionEnvironment, &mode.fs);
            let global = CustomizeOwner::new(CustomizeOwnerName::GlobalEnvironment);
            global.with_environment_mut(mux.globals(), mux.mux(), |environment| {
                environment.set(b"PREVIEW", b"global", false);
            });
            for (value, removed, expected) in [
                (b"local".as_slice(), false, "Variable value: local"),
                (b"".as_slice(), false, "Variable value:"),
                (b"ignored".as_slice(), true, "Variable is removed."),
            ] {
                owner.with_environment_mut(mux.globals(), mux.mux(), |environment| {
                    environment.set(b"PREVIEW", value, true);
                    if removed {
                        environment.clear(b"PREVIEW");
                    }
                });
                mode.tree
                    .rebuild(core.ui_borrow());
                mode.tree
                    .expand(core.ui_borrow(), ObjectTag::Value((3u64 << 62) | (2u64 << 8) | 3));
                let node = {
                    let model = mode
                        .tree
                        .model()
                        .borrow();
                    let nodes = model
                        .items()
                        .snapshot_nodes();
                    nodes
                        .into_iter()
                        .find(|id| {
                            match model
                                .item(*id)
                                .itemdata()
                            {
                                TreeItem::Customize(item) => {
                                    item.name() == b"PREVIEW".as_slice()
                                        && item.scope() == CustomizeScope::SessionEnvironment
                                }
                                _ => false,
                            }
                        })
                        .unwrap()
                };
                let tag = mode
                    .tree
                    .model()
                    .reveal_search_result(node);
                assert_eq!(
                    preview_rows(core, &mode.tree, tag),
                    [
                        "This is a session environment variable.",
                        "This variable is hidden.",
                        "",
                        expected,
                        "Global value: global",
                        "",
                        "",
                        "",
                        "",
                        "",
                    ]
                    .map(BString::from)
                );
            }
        }

        #[test]
        fn key_preview_golden_preserves_notes_repeat_commands_and_defaults() {
            use crate::command::parser::parse;
            use crate::config::key_bindings::save_binding_defaults;

            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let mode = preview_mode(&fixture);
            let key = Key::from_char('x');
            let bindings = core
                .client_borrow()
                .bindings();
            let characters = core
                .format_borrow()
                .characters();
            let default = parse(core.command_borrow(), b"display-message default", None).unwrap();
            let changed = parse(core.command_borrow(), b"display-message changed", None).unwrap();
            bindings.add(characters, b"preview", key, None, false, Some(default.clone()));
            save_binding_defaults(bindings);
            for (note, repeat, commands, expected_note, expected_default) in [
                (
                    Some(b"Updated note".as_slice()),
                    true,
                    &changed,
                    "Updated note.",
                    "The default is: display-message default",
                ),
                (None, false, &default, "There is no note for this key.", ""),
                (Some(b"".as_slice()), false, &changed, "", "The default is: display-message default"),
                (Some(b"Ends.".as_slice()), false, &default, "Ends.", ""),
            ] {
                bindings.add(characters, b"preview", key, note, repeat, Some(commands.clone()));
                mode.tree
                    .rebuild(core.ui_borrow());
                let group = key_tag(b"preview", None, CustomizeKeyPart::Binding);
                mode.tree
                    .expand(core.ui_borrow(), ObjectTag::Value(group));
                let tag = key_tag(b"preview", Some(key), CustomizeKeyPart::Binding);
                let command = if expected_default.is_empty() {
                    "Command: display-message default"
                } else {
                    "Command: display-message changed"
                };
                assert_eq!(
                    preview_rows(core, &mode.tree, ObjectTag::Value(tag)),
                    [
                        expected_note,
                        "",
                        "This key is in the preview table.",
                        if repeat { "Repeat: on" } else { "Repeat: off" },
                        "",
                        command,
                        expected_default,
                        "",
                        "",
                        "",
                    ]
                    .map(BString::from)
                );
            }
        }

        #[test]
        fn waiting_screen_golden_preserves_centered_box_and_noop_guards() {
            use crate::ui::mode::list::test_support;

            let core = crate::app::core::test_support::test_core();
            let ui = core.ui_borrow();
            let tree = test_support::tree();
            for (width, height, pid, expected) in [
                (
                    35,
                    5,
                    Some(42),
                    vec![
                        "...................................",
                        "..lqqqqqqqqqqqqqqqqqqqqqqqqqqqqqk..",
                        "..x WAITING FOR EDITOR (PID 42) x..",
                        "..mqqqqqqqqqqqqqqqqqqqqqqqqqqqqqj..",
                        "...................................",
                    ],
                ),
                (30, 3, Some(42), vec![".............................."; 3]),
                (35, 2, Some(42), vec!["..................................."; 2]),
                (35, 5, None, vec!["..................................."; 5]),
            ] {
                tree.with_screen_mut(|screen| {
                    screen.init(ui.screen_resources(), width, height, 0);
                    ui.with_writer(|borrow| {
                        let mut writer = ScreenWriter::start(borrow, screen);
                        let dots = vec![b'.'; width as usize];
                        for y in 0..height {
                            writer.cursor_move(Some(0), Some(y), false);
                            writer.nputs_bytes(width as isize, &GRID_DEFAULT_CELL, &dots);
                        }
                        writer.finish();
                    });
                });
                tree.draw_waiting(ui, pid);
                tree.with_screen(|screen| {
                    let rows: Vec<_> = (0..height)
                        .map(|y| {
                            screen
                                .grid()
                                .string_cells(0, y, width, None, GridStringFlags::empty(), None)
                        })
                        .collect();
                    let expected: Vec<_> = expected
                        .into_iter()
                        .map(BString::from)
                        .collect();
                    assert_eq!(rows, expected);
                });
            }
        }
    }

    mod target_snapshots {
        use super::*;
        use crate::command::target::{FindFlags, FindState};
        use crate::emulator::test_support::input::PaneFixture;
        use crate::ui::mode::list::test_support;

        #[test]
        fn zeroed_target_matches_the_default_command_snapshot() {
            assert_eq!(ResolvedTarget::ZEROED, FindState::default().snapshot());
        }

        #[test]
        fn revalidation_preserves_saved_targets_and_fallback_owner_checks() {
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let mux = core.mux_borrow();
            let ui = core.ui_borrow();
            let pane = fixture.pane();
            let mode_pane = mux.with_registry_mut(|registry| {
                let pane_state = registry
                    .pane(pane)
                    .unwrap();
                let mode_pane = ModePane::new(pane_state);
                let window = pane_state
                    .window_key()
                    .unwrap();
                registry
                    .window_mut(window)
                    .unwrap()
                    .set_active_key(Some(pane));
                mode_pane
            });
            let mut legacy = FindState::default();
            assert!(mux.with_registry(|registry| legacy.fill_from_pane(registry, pane, FindFlags::empty())));
            let resolved = legacy.snapshot();
            let saved = ResolvedTarget {
                index: Some(-7),
                ..resolved
            };
            let mut mode = CustomizeModeState {
                pane: mode_pane,
                tree: test_support::tree(),
                weak: Weak::new(),
                editor: None,
                presentation: CustomizePresentation::new(None),
                prompt_flags: PromptFlags::empty(),
                menu_items: [(b"", Key::NONE); 11],
                fs: saved,
                change: CustomizeChange::Unset,
            };
            let mut item = mode.new_item();
            item.set_scope(CustomizeScope::SessionEnvironment);
            item.set_owner(window_customize_owner(item.scope(), &saved));
            let mut target = ResolvedTarget::ZEROED;
            assert_eq!(ui.with_mode(|input| mode.check_item(input, &item, Some(&mut target))), 1);
            assert_eq!(target, saved, "a live target retains its original index");
            assert_eq!(
                mode.callback_snapshot()
                    .fs,
                saved
            );

            mode.fs = ResolvedTarget::ZEROED;
            assert_eq!(ui.with_mode(|input| mode.check_item(input, &item, Some(&mut target))), 1);
            assert_eq!(target, resolved, "an invalid target uses the command pane resolver");
            assert_eq!(ui.with_mode(|input| mode.check_item(input, &item, None)), 1);
            assert_eq!(mode.fs, ResolvedTarget::ZEROED, "fallback does not replace the saved target");
            item.set_owner(CustomizeOwner::new(CustomizeOwnerName::GlobalEnvironment));
            assert_eq!(ui.with_mode(|input| mode.check_item(input, &item, Some(&mut target))), 0);
            assert_eq!(target, resolved, "a rejected owner still receives the resolved snapshot");

            let window = crate::server::window_lifecycle::create_window(core.server_borrow(), 20, 5, 0, 0);
            let unlinked_pane =
                crate::server::pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default());
            mode.pane = mux.with_registry(|registry| {
                ModePane::new(
                    registry
                        .pane(unlinked_pane)
                        .unwrap(),
                )
            });
            assert!(!mux.with_registry(|registry| legacy.fill_from_pane(
                registry,
                unlinked_pane,
                FindFlags::empty()
            )));
            item.set_scope(CustomizeScope::Server);
            item.set_owner(CustomizeOwner::new(CustomizeOwnerName::Server));
            assert_eq!(ui.with_mode(|input| mode.check_item(input, &item, Some(&mut target))), 1);
            assert_eq!(target, legacy.snapshot(), "a failed lookup retains the cleared command snapshot");
            assert_eq!(target.index, None);
        }
    }
}
