use super::*;
use crate::geometry::{Point, Size};
use crate::ui::mode_tree::TreeDraw;

/// Preview drawing over a detached mode snapshot, never a RefCell borrow.
pub(super) struct CustomizeDraw<'a> {
    mode: &'a CustomizeModeState,
}

impl<'a> CustomizeDraw<'a> {
    pub(super) fn new(mode: &'a CustomizeModeState) -> Self {
        Self {
            mode,
        }
    }
}

pub(super) fn window_customize_write_hook_fire(
    ctx: &mut ScreenWriter<'_>,
    cx: u32,
    sx: u32,
    sy: u32,
    fire_count: u32,
    fire_time: i64,
) -> i32 {
    if fire_time != 0 {
        let time = PrettyTime::new(fire_time, false).format(
            ctx.core()
                .time_locale(),
        );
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
pub(super) fn window_customize_draw_waiting(context: &ModeCtx<'_>) {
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
    tree.draw_waiting(context.core(), Some(pid));
}
enum PreviewExample<'a> {
    Foreground(Colour),
    Style {
        value: &'a [u8],
        colour_only: bool,
    },
}

fn window_customize_draw_example(
    draw: &mut TreeDraw<'_>,
    core: &CoreState,
    origin: Point,
    size: Size,
    label: &[u8],
    example: PreviewExample<'_>,
    tree: &mut FormatTree,
) -> bool {
    let mut cell = GRID_DEFAULT_CELL;
    match example {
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
                core.with_style_hyperlinks(|links| style.parse(links, GRID_DEFAULT_CELL, &expanded))
                    .is_ok()
            };
            if parsed {
                cell = style.cell;
            }
        }
    }
    draw.write(core, |ctx| {
        let draw_y = size.height
            - (ctx
                .screen()
                .cursor_y()
                - origin.y);
        if !ctx.write_text(origin.x, size.width, draw_y, true, &GRID_DEFAULT_CELL, |out| out.bytes(label)) {
            return false;
        }
        let draw_y = size.height
            - (ctx
                .screen()
                .cursor_y()
                - origin.y);
        ctx.write_text(origin.x, size.width, draw_y, false, &cell, |out| out.bytes(b"EXAMPLE"))
    })
}

/// Each labelled value consumes the lines left after earlier preview writes.
fn write_preview_value(
    draw: &mut TreeDraw<'_>,
    core: &CoreState,
    origin: Point,
    size: Size,
    label: &[u8],
    build: impl FnOnce(&mut ByteWriter),
) -> bool {
    draw.write(core, |writer| {
        let remaining = size.height
            - (writer
                .screen()
                .cursor_y()
                - origin.y);
        window_customize_write_value(writer, origin.x, size.width, remaining, 0, label, build) != 0
    })
}

impl CustomizeDraw<'_> {
    pub(super) fn draw_option(
        &self,
        core: &CoreState,
        item: &CustomizeItem,
        draw: &mut TreeDraw<'_>,
        sx: u32,
        sy: u32,
    ) {
        let origin = draw.cursor();
        let (cx, cy) = (origin.x, origin.y);
        let size = Size {
            width: sx,
            height: sy,
        };
        let mut space: &[u8] = b"";
        let mut unit: &[u8] = b"";
        let mut choices = Vec::new();
        let mut target = FindState::default();
        if self
            .mode
            .check_item(core, item, Some(&mut target))
            == 0
        {
            return;
        }
        let name = item
            .name
            .as_slice();
        let array_key = item.array_key();
        let Some(option) = window_customize_snapshot_option(core, item.owner, name, array_key, false) else {
            return;
        };
        let definition = option.definition;
        let is_hook = definition.is_some_and(|definition| {
            definition
                .flags
                .contains(OptionFlags::HOOK)
        });
        let is_user_hook = name.first() == Some(&b'@') && crate::events::Events::new(core).is_hook_event(name);
        let is_any_hook = is_hook || option.is_monitor || is_user_hook;
        if let Some(option_unit) = definition.and_then(|definition| definition.unit) {
            space = b" ";
            unit = option_unit.as_bytes();
        }
        let default_value = definition
            .filter(|_| array_key.is_none())
            .map(|definition| definition.default_to_string(core.utf8()))
            .filter(|default| default != &option.value);
        let mut ft = FormatTree::from_state(core, None, None, &target);
        let description = match definition {
            Some(definition) => definition
                .text
                .as_bytes(),
            None if option.is_monitor => b"This hook runs when a monitor changes.",
            None if is_user_hook => b"This hook doesn't have a description.",
            None => b"This option doesn't have a description.",
        };
        if !draw.write(core, |ctx| {
            ctx.write_text(cx, sx, sy, false, &GRID_DEFAULT_CELL, |out| out.bytes(description))
        }) {
            return;
        }
        draw.write(core, |ctx| {
            ctx.cursor_move(
                Some(cx),
                Some(
                    ctx.screen()
                        .cursor_y()
                        + 1,
                ),
                false,
            )
        });
        if draw
            .cursor()
            .y
            >= cy + sy - 1
        {
            return;
        }
        let option_scope: &[u8] = match definition.map(|definition| definition.scope) {
            None => b"user",
            Some(scope) if scope.contains(OptionScope::WINDOW.union(OptionScope::PANE)) => b"window and pane",
            Some(scope) if scope.contains(OptionScope::WINDOW) => b"window",
            Some(scope) if scope.contains(OptionScope::SESSION) => b"session",
            Some(_) => b"server",
        };
        if !draw.write(core, |ctx| {
            ctx.write_text(
                cx,
                sx,
                sy - (ctx
                    .screen()
                    .cursor_y()
                    - cy),
                false,
                &GRID_DEFAULT_CELL,
                |out| {
                    if option.is_monitor {
                        out.bytes(b"This is a monitor hook.");
                    } else if is_user_hook {
                        out.bytes(b"This is a user hook.");
                    } else {
                        out.bytes(b"This is a ");
                        out.bytes(option_scope);
                        out.bytes(if is_hook { b" hook." } else { b" option." });
                    }
                },
            )
        }) {
            return;
        }
        if let Some(monitor) = option
            .monitor
            .as_ref()
            && !write_preview_value(draw, core, origin, size, b"Monitor: ", |out| out.bytes(monitor))
        {
            return;
        }
        if definition.is_some_and(|definition| {
            definition
                .flags
                .contains(OptionFlags::ARRAY)
        }) {
            if is_hook {
                if array_key.is_none() {
                    if !draw.write(core, |ctx| {
                        ctx.write_text(
                            cx,
                            sx,
                            sy - (ctx
                                .screen()
                                .cursor_y()
                                - cy),
                            false,
                            &GRID_DEFAULT_CELL,
                            |out| out.bytes(b"This is an array hook."),
                        )
                    }) {
                        return;
                    }
                    draw.write(core, |ctx| {
                        window_customize_write_hook_fire(
                            ctx,
                            cx,
                            sx,
                            sy - (ctx
                                .screen()
                                .cursor_y()
                                - cy),
                            option.fire_count,
                            option.fire_time,
                        )
                    });
                    return;
                }
            } else if let Some(array_key) = array_key {
                if !draw.write(core, |ctx| {
                    ctx.write_text(
                        cx,
                        sx,
                        sy - (ctx
                            .screen()
                            .cursor_y()
                            - cy),
                        false,
                        &GRID_DEFAULT_CELL,
                        |out| {
                            out.bytes(b"This is an array option, key ");
                            out.bytes(array_key);
                            out.bytes(b".");
                        },
                    )
                }) {
                    return;
                }
            } else if !draw.write(core, |ctx| {
                ctx.write_text(
                    cx,
                    sx,
                    sy - (ctx
                        .screen()
                        .cursor_y()
                        - cy),
                    false,
                    &GRID_DEFAULT_CELL,
                    |out| out.bytes(b"This is an array option."),
                )
            }) {
                return;
            }
            if array_key.is_none() {
                return;
            }
        }
        draw.write(core, |ctx| {
            ctx.cursor_move(
                Some(cx),
                Some(
                    ctx.screen()
                        .cursor_y()
                        + 1,
                ),
                false,
            )
        });
        if draw
            .cursor()
            .y
            >= cy + sy - 1
        {
            return;
        }
        if is_any_hook {
            if !write_preview_value(draw, core, origin, size, b"Hook command: ", |out| {
                write_value_with_unit(out, &option.value, space, unit)
            }) {
                return;
            }
            if draw.write(core, |ctx| {
                window_customize_write_hook_fire(
                    ctx,
                    cx,
                    sx,
                    sy - (ctx
                        .screen()
                        .cursor_y()
                        - cy),
                    option.fire_count,
                    option.fire_time,
                )
            }) == 0
            {
                return;
            }
        } else if !write_preview_value(draw, core, origin, size, b"Option value: ", |out| {
            write_value_with_unit(out, &option.value, space, unit)
        }) {
            return;
        }
        if definition.is_none_or(|definition| definition.kind == OptionKind::String) {
            let tree = &mut *ft;
            let expanded = tree.expand(&option.value);
            if expanded.as_slice()
                != option
                    .value
                    .as_slice()
                && !write_preview_value(draw, core, origin, size, b"This expands to: ", |out| {
                    out.bytes(&expanded)
                })
            {
                return;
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
            if !write_preview_value(draw, core, origin, size, b"Available values are: ", |out| {
                out.bytes(&choices)
            }) {
                return;
            }
        }
        if definition.is_some_and(|definition| definition.kind == OptionKind::Colour) {
            let foreground = Colour::try_from(
                option
                    .number
                    .expect("colour option has no number") as i32,
            )
            .expect("colour options hold encoded colours");
            let drawn = window_customize_draw_example(
                draw,
                core,
                origin,
                size,
                b"This is a colour option: ",
                PreviewExample::Foreground(foreground),
                &mut ft,
            );
            if !drawn {
                return;
            }
        }
        if definition.is_some_and(|definition| {
            definition
                .flags
                .contains(OptionFlags::COLOUR)
        }) {
            let drawn = window_customize_draw_example(
                draw,
                core,
                origin,
                size,
                b"This is a colour option: ",
                PreviewExample::Style {
                    value: &option.value,
                    colour_only: true,
                },
                &mut ft,
            );
            if !drawn {
                return;
            }
        }
        if definition.is_some_and(|definition| {
            definition
                .flags
                .contains(OptionFlags::STYLE)
        }) {
            let drawn = window_customize_draw_example(
                draw,
                core,
                origin,
                size,
                b"This is a style option: ",
                PreviewExample::Style {
                    value: &option.value,
                    colour_only: false,
                },
                &mut ft,
            );
            if !drawn {
                return;
            }
        }
        if let Some(default_value) = default_value.as_ref()
            && !write_preview_value(draw, core, origin, size, b"The default is: ", |out| {
                write_value_with_unit(out, default_value, space, unit)
            })
        {
            return;
        }
        draw.write(core, |ctx| {
            ctx.cursor_move(
                Some(cx),
                Some(
                    ctx.screen()
                        .cursor_y()
                        + 1,
                ),
                false,
            )
        });
        if draw
            .cursor()
            .y
            < cy + sy
        {
            let is_array = definition.is_some_and(|definition| {
                definition
                    .flags
                    .contains(OptionFlags::ARRAY)
            });
            let (window_owner, global_owner) = if is_array {
                (None, None)
            } else {
                match item.scope {
                    CustomizeScope::Pane => {
                        let window_owner = option
                            .owner
                            .parent(core);
                        let global_owner = window_owner.and_then(|owner| owner.parent(core));
                        (window_owner, global_owner)
                    }
                    CustomizeScope::Window | CustomizeScope::Session => (
                        None,
                        option
                            .owner
                            .parent(core),
                    ),
                    _ => (None, None),
                }
            };
            if let Some(window_value) = window_customize_parent_value(core, option.owner, window_owner, name) {
                let index = core.with_registry(|registry| {
                    registry
                        .winlink(target.winlink_key()?)
                        .map(|link| link.index())
                });
                let label = build_c_string(|label| {
                    write!(label, "Window value (from window {}): ", index.expect("customize window link"))
                });
                let value_origin = Point {
                    x: draw
                        .cursor()
                        .x,
                    y: cy,
                };
                if !write_preview_value(draw, core, value_origin, size, label.to_bytes(), |out| {
                    write_value_with_unit(out, &window_value, space, unit)
                }) {
                    return;
                }
            }
            if let Some(global_value) = window_customize_parent_value(core, option.owner, global_owner, name) {
                let value_origin = Point {
                    x: draw
                        .cursor()
                        .x,
                    y: cy,
                };
                write_preview_value(draw, core, value_origin, size, b"Global value: ", |out| {
                    write_value_with_unit(out, &global_value, space, unit)
                });
            }
        }
    }
}

impl CustomizeDraw<'_> {
    pub(super) fn draw(
        &self,
        core: &CoreState,
        item: Option<&CustomizeItem>,
        draw: &mut TreeDraw<'_>,
        width: u32,
        height: u32,
    ) {
        let Some(item) = item else {
            return;
        };
        match item.r#type {
            CustomizeItemKind::Key => {
                draw.write(core, |writer| CustomizeKeyDraw::new(item).draw_key(writer, width, height));
            }
            CustomizeItemKind::Environment => {
                draw.write(core, |writer| {
                    CustomizeEnvironment::new(core, self.mode).draw_environment(item, writer, width, height)
                });
            }
            CustomizeItemKind::Option => self.draw_option(core, item, draw, width, height),
        }
    }
}
