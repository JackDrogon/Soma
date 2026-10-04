use crate::app::log::LogBytes;
use crate::app::server_client::{ClientView, server_client_get_cwd};
use crate::app::tmux::checkshell;
use crate::config::key_string::Key;
use crate::environment::Environment;

use bstr::BString;

use crate::command::arguments::Args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::CmdCtx;
use crate::config::options::{OptionOwner, number as option_number, string as option_string};
use crate::format::{FormatTree, format_single_from_target};
use crate::geometry::{Point, Rect, Size};
use crate::mux::model::ClientKey;
use crate::process::job::JobCommand;
use crate::terminal::style::RangeType;
pub use crate::ui::menu::{BoxLines, Menu};
use crate::ui::menu::{MenuFlags, MenuItemSpec, menu_display};
use crate::ui::popup::{PopupFlags, PopupState, popup_display};

pub use crate::command::arguments::{ArgumentParseKind, ArgumentParseSpec};
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
use crate::platform::compat::strtonum::{StrtonumError, strtonum};
use crate::platform::is_c_space;

pub static CMD_DISPLAY_MENU_ENTRY: CommandEntry = CommandEntry {
    name: c"display-menu",
    alias: Some(c"menu"),
    args: ArgumentParseSpec {
        template: c"b:c:C:H:s:S:MOt:T:x:y:",
        lower: 1,
        upper: u32::MAX,
        cb: Some(cmd_display_menu_args_parse),
    },
    usage: c"[-MO] [-b border-lines] [-c target-client] [-C starting-choice] [-H selected-style] [-s style] [-S border-style] [-t target-pane] [-T title] [-x position] [-y position] name [key] [command] ...",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK.union(CmdEntryFlags::CLIENT_C_FLAG),
    exec: cmd_display_menu_exec,
};
pub static CMD_DISPLAY_POPUP_ENTRY: CommandEntry = CommandEntry {
    name: c"display-popup",
    alias: Some(c"popup"),
    args: ArgumentParseSpec {
        template: c"Bb:Cc:d:e:Eh:kNs:S:t:T:w:x:y:",
        lower: 0,
        upper: u32::MAX,
        cb: None,
    },
    usage: c"[-BCEkN] [-b border-lines] [-c target-client] [-d start-directory] [-e environment] [-h height] [-s style] [-S border-style] [-t target-pane] [-T title] [-w width] [-x position] [-y position] [shell-command [argument ...]]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK.union(CmdEntryFlags::CLIENT_C_FLAG),
    exec: cmd_display_popup_exec,
};
fn cmd_display_menu_args_parse(
    arguments: &Args,
    index: usize,
) -> Result<ArgumentParseKind, crate::command::arguments::ArgsError> {
    let mut argument_index = 0;
    let mut r#type;
    loop {
        r#type = ArgumentParseKind::ARGS_PARSE_STRING;
        if argument_index == index {
            break;
        }
        let value = arguments
            .string(argument_index)
            .expect("argument index is in range");
        argument_index += 1;
        if value.is_empty() {
            continue;
        }
        r#type = ArgumentParseKind::ARGS_PARSE_STRING;
        let key_index = argument_index;
        argument_index += 1;
        if key_index == index {
            break;
        }
        r#type = ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING;
        let command_index = argument_index;
        argument_index += 1;
        if command_index == index {
            break;
        }
    }
    Ok(r#type)
}
fn popup_clamp_position(position: i64, size: u32, client_size: u32) -> u32 {
    let last = client_size.saturating_sub(size);
    position.clamp(0, i64::from(last)) as u32
}

fn position_number(text: &[u8]) -> i64 {
    let start = text
        .iter()
        .position(|byte| !is_c_space(*byte))
        .unwrap_or(text.len());
    let number = match &text[start..] {
        [b'-' | b'+', rest @ ..] => rest,
        rest => rest,
    };
    let digits = number
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    let end = text.len() - number.len() + digits;
    match strtonum(&text[..end], i64::MIN, i64::MAX) {
        Ok(value) => value,
        Err(StrtonumError::TooSmall) => i64::MIN,
        Err(StrtonumError::TooLarge) => i64::MAX,
        Err(StrtonumError::Invalid) => 0,
    }
}

fn add_position_numbers(tree: &mut FormatTree, numbers: &[(&[u8], i64)]) {
    for &(name, number) in numbers {
        tree.add(name, |message| write!(message, "{number}"));
    }
}

/// Both coordinate spaces use the same aliases, decimal prefixes and bottom-relative y position.
fn expanded_position(
    tree: &mut FormatTree,
    arguments: &Args,
    size: Size,
    bounds: Size,
    log_name: &str,
) -> Point {
    let x_format: &[u8] = match arguments.get(b'x') {
        None => b"#{popup_centre_x}",
        Some(value) if value == b"C" => b"#{popup_centre_x}",
        Some(value) if value == b"R" => b"#{popup_pane_right}",
        Some(value) if value == b"P" => b"#{popup_pane_left}",
        Some(value) if value == b"M" => b"#{popup_mouse_centre_x}",
        Some(value) if value == b"L" => b"#{popup_last_x}",
        Some(value) if value == b"W" => b"#{popup_window_status_line_x}",
        Some(value) => value,
    };
    let expanded_x = tree.expand(x_format);
    let x = popup_clamp_position(position_number(&expanded_x), size.width, bounds.width);
    crate::log_debug!(
        "{}: -x: {} = {} = {} (-w {})",
        log_name,
        LogBytes::new(x_format),
        LogBytes::new(&expanded_x),
        x,
        size.width
    );
    let y_format: &[u8] = match arguments.get(b'y') {
        None => b"#{popup_centre_y}",
        Some(value) if value == b"C" => b"#{popup_centre_y}",
        Some(value) if value == b"P" => b"#{popup_pane_bottom}",
        Some(value) if value == b"M" => b"#{popup_mouse_top}",
        Some(value) if value == b"L" => b"#{popup_last_y}",
        Some(value) if value == b"S" => b"#{popup_status_line_y}",
        Some(value) if value == b"W" => b"#{popup_window_status_line_y}",
        Some(value) => value,
    };
    let expanded_y = tree.expand(y_format);
    let number = position_number(&expanded_y);
    let number = if number < i64::from(size.height) {
        0
    } else {
        number - i64::from(size.height)
    };
    let y = popup_clamp_position(number, size.height, bounds.height);
    crate::log_debug!(
        "{}: -y: {} = {} = {} (-h {})",
        log_name,
        LogBytes::new(y_format),
        LogBytes::new(&expanded_y),
        y,
        size.height
    );
    Point {
        x,
        y,
    }
}

/// Copies positioning inputs before format expansion can re-enter the command or redraw a status line.
struct DisplayPosition {
    client: Size,
    viewport: Rect,
    window: Size,
    pane: Rect<i32>,
    last: Point,
    status_at: Option<u32>,
    status_lines: u32,
    status_position: u32,
    window_status: Option<Point>,
}

impl DisplayPosition {
    fn from_client(ctx: &CmdCtx<'_, '_>, client: ClientKey) -> Self {
        let target = ctx.target();
        let status_at = ctx
            .core()
            .status_line()
            .at_line(client);
        let status_lines = ctx
            .core()
            .status_line()
            .line_size(client);
        let (window, pane, last, client_size, viewport, window_status) = ctx
            .core()
            .with_registry(|registry| {
                let window = registry
                    .window(
                        target
                            .window_key()
                            .expect("display target window key"),
                    )
                    .expect("display window is live");
                let pane = registry
                    .pane(
                        target
                            .pane_key()
                            .expect("display target pane key"),
                    )
                    .expect("display pane is live");
                let winlink = registry
                    .winlink(
                        target
                            .winlink_key()
                            .expect("display target link key"),
                    )
                    .expect("display link is live");
                let client = registry
                    .client(client)
                    .expect("display client is live");
                let window_status = client
                    .status_line()
                    .entries()[..status_lines as usize]
                    .iter()
                    .enumerate()
                    .find_map(|(row, entry)| {
                        let range = entry
                            .ranges()
                            .iter()
                            .find(|range| {
                                range.range_type == RangeType::Window
                                    && range.range_argument == winlink.index() as u32
                            })?;
                        Some(Point {
                            x: range.start,
                            y: row as u32,
                        })
                    });
                (
                    window.size(),
                    Rect {
                        origin: pane.position(),
                        size: pane.size(),
                    },
                    window.menu_last(),
                    client
                        .tty()
                        .size(),
                    client
                        .tty()
                        .viewport()
                        .area,
                    window_status,
                )
            });
        let session = target
            .session_key()
            .expect("display target session key");
        Self {
            client: client_size,
            viewport,
            window,
            pane,
            last,
            status_at,
            status_lines,
            status_position: option_number(ctx.core(), OptionOwner::Session(session), b"status-position") as u32,
            window_status,
        }
    }

    fn popup(&self, ctx: &CmdCtx<'_, '_>, arguments: &Args, size: Size) -> Option<Point> {
        let Size {
            width,
            height,
        } = size;
        let client = self.client;
        if width > client.width || height > client.height {
            return None;
        }
        let mut format_tree = FormatTree::from_target(ctx.core(), ctx.item_id());
        let tree = &mut *format_tree;
        let lines = self.status_lines;
        let top = if self.status_at == Some(0) { lines } else { 0 };
        // A terminal size reply can make the popup height span u32, so adding status rows may wrap.
        if self
            .status_at
            .is_some()
        {
            if let Some(range) = self.window_status {
                let row = if self.status_position == 0 {
                    (range.y + 1).wrapping_add(height)
                } else {
                    (client.height - lines).wrapping_add(range.y)
                };
                add_position_numbers(
                    tree,
                    &[
                        (b"popup_window_status_line_x", i64::from(range.x)),
                        (b"popup_window_status_line_y", i64::from(row)),
                    ],
                );
            }
            let row = if self.status_position == 0 {
                lines.wrapping_add(height)
            } else {
                client.height - lines
            };
            add_position_numbers(tree, &[(b"popup_status_line_y", i64::from(row))]);
        }

        // A zero-sized external tty and a pane outside its viewport retain C's unsigned coordinate arithmetic.
        let centre_x = (i64::from(
            client
                .width
                .wrapping_sub(1),
        ) / 2
            - i64::from(width / 2))
        .max(0);
        let centre_y = client
            .height
            .wrapping_sub(1)
            / 2
            + height / 2;
        let centre_y = if centre_y >= client.height {
            client.height - height
        } else {
            centre_y
        };
        let origin = self
            .pane
            .origin;
        let pane_size = self
            .pane
            .size;
        let offset = self
            .viewport
            .origin;
        let pane_top = top
            .wrapping_add(origin.y as u32)
            .wrapping_sub(offset.y)
            .wrapping_add(height);
        let pane_top = if pane_top >= client.height {
            client.height - height
        } else {
            pane_top
        };
        let pane_bottom = top
            .wrapping_add(origin.y as u32)
            .wrapping_add(pane_size.height)
            .wrapping_sub(offset.y);
        let pane_left = (origin.x as u32).wrapping_sub(offset.x);
        let pane_right =
            (i64::from(origin.x) + i64::from(pane_size.width) - i64::from(offset.x) - i64::from(width)).max(0);
        add_position_numbers(
            tree,
            &[
                (
                    b"popup_last_x",
                    i64::from(
                        self.last
                            .x,
                    ),
                ),
                (
                    b"popup_last_y",
                    i64::from(
                        self.last
                            .y
                            .wrapping_add(height),
                    ),
                ),
                (b"popup_width", i64::from(width)),
                (b"popup_height", i64::from(height)),
                (b"popup_centre_x", centre_x),
                (b"popup_centre_y", i64::from(centre_y)),
                (b"popup_pane_top", i64::from(pane_top)),
                (b"popup_pane_bottom", i64::from(pane_bottom)),
                (b"popup_pane_left", i64::from(pane_left)),
                (b"popup_pane_right", pane_right),
            ],
        );
        let mouse = ctx
            .key_event()
            .m;
        if mouse.valid {
            // Mouse rows below the popup's half-height wrap before the signed clipping comparison.
            let centre_y = i64::from(
                mouse
                    .y
                    .wrapping_sub(height / 2),
            );
            let centre_y = if centre_y + i64::from(height) >= i64::from(client.height) {
                i64::from(client.height - height)
            } else {
                centre_y
            };
            let mouse_top = i64::from(mouse.y) + i64::from(height);
            let mouse_top = if mouse_top >= i64::from(client.height) {
                i64::from(
                    client
                        .height
                        .wrapping_sub(1),
                )
            } else {
                mouse_top
            };
            add_position_numbers(
                tree,
                &[
                    (b"popup_mouse_x", i64::from(mouse.x)),
                    (b"popup_mouse_y", i64::from(mouse.y)),
                    (b"popup_mouse_centre_x", (i64::from(mouse.x) - i64::from(width / 2)).max(0)),
                    (b"popup_mouse_centre_y", centre_y),
                    (b"popup_mouse_top", mouse_top),
                    (
                        b"popup_mouse_bottom",
                        i64::from(
                            mouse
                                .y
                                .wrapping_sub(height),
                        ),
                    ),
                ],
            );
        }
        Some(expanded_position(tree, arguments, size, client, "cmd_display_menu_get_popup_pos"))
    }
    fn menu(&self, ctx: &CmdCtx<'_, '_>, arguments: &Args, size: Size) -> Point {
        let Size {
            width,
            height,
        } = size;
        let window = self.window;
        let last = self.last;
        let max_y = if window.height > height {
            i64::from(window.height - height)
        } else {
            0
        };
        let offset = self
            .viewport
            .origin;
        let visible_height = self
            .viewport
            .size
            .height;
        let mut format_tree = FormatTree::from_target(ctx.core(), ctx.item_id());
        let tree = &mut *format_tree;
        if self
            .status_at
            .is_some()
            && self.status_lines != 0
        {
            let row = if self.status_position == 0 {
                height
            } else {
                window.height
            };
            if let Some(range) = self.window_status {
                add_position_numbers(
                    tree,
                    &[
                        (b"popup_window_status_line_x", i64::from(range.x + offset.x)),
                        (b"popup_window_status_line_y", i64::from(row)),
                    ],
                );
            }
            add_position_numbers(tree, &[(b"popup_status_line_y", i64::from(row))]);
        }

        let centre_x = ((i64::from(window.width) - 1) / 2 - i64::from(width / 2)).max(0);
        let centre_y = (i64::from(window.height) - 1) / 2 + i64::from(height / 2);
        let centre_y = if centre_y >= i64::from(window.height) {
            max_y
        } else {
            centre_y
        };
        let origin = self
            .pane
            .origin;
        let pane_size = self
            .pane
            .size;
        // Wraps like C: floating pane offsets may be negative relative to the window.
        let pane_top = i64::from((origin.y as u32).wrapping_add(height));
        let pane_top = if pane_top >= i64::from(window.height) {
            max_y
        } else {
            pane_top
        };
        add_position_numbers(
            tree,
            &[
                (b"popup_last_x", i64::from(last.x)),
                (b"popup_last_y", i64::from(last.y + height)),
                (b"popup_width", i64::from(width)),
                (b"popup_height", i64::from(height)),
                (b"popup_centre_x", centre_x),
                (b"popup_centre_y", centre_y),
                (b"popup_pane_top", pane_top),
                (b"popup_pane_bottom", i64::from((origin.y as u32).wrapping_add(pane_size.height))),
                (b"popup_pane_left", i64::from(origin.x as u32)),
                (
                    b"popup_pane_right",
                    (i64::from(origin.x) + i64::from(pane_size.width) - i64::from(width)).max(0),
                ),
            ],
        );
        let mouse = ctx
            .key_event()
            .m;
        if mouse.valid {
            // Mouse input plus the viewport remains unsigned; status rows are removed before placing a menu.
            let mouse_x = i64::from(
                mouse
                    .x
                    .wrapping_add(offset.x),
            );
            let mouse_y = if mouse.status_at == Some(0) {
                if mouse.y >= mouse.status_lines {
                    i64::from(mouse.y) - i64::from(mouse.status_lines) + i64::from(offset.y)
                } else {
                    i64::from(offset.y)
                }
            } else if mouse
                .bottom_status_row()
                .is_some_and(|row| mouse.y >= row)
            {
                i64::from(
                    offset
                        .y
                        .wrapping_add(visible_height)
                        .wrapping_sub(1),
                )
            } else {
                i64::from(
                    mouse
                        .y
                        .wrapping_add(offset.y),
                )
            };
            let centre_y = mouse_y - i64::from(height / 2);
            let centre_y = if centre_y + i64::from(height) >= i64::from(window.height) {
                max_y
            } else {
                centre_y
            };
            let mouse_top = mouse_y + i64::from(height);
            let mouse_top = if mouse_top >= i64::from(window.height) {
                i64::from(window.height - 1)
            } else {
                mouse_top
            };
            add_position_numbers(
                tree,
                &[
                    (b"popup_mouse_x", mouse_x),
                    (b"popup_mouse_y", mouse_y),
                    (b"popup_mouse_centre_x", (mouse_x - i64::from(width / 2)).max(0)),
                    (b"popup_mouse_centre_y", centre_y),
                    (b"popup_mouse_top", mouse_top),
                    (b"popup_mouse_bottom", (mouse_y - i64::from(height)).max(0)),
                ],
            );
        }
        expanded_position(tree, arguments, size, window, "cmd_display_menu_get_menu_pos")
    }
}
fn cmd_display_menu_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let target = ctx.target();
    let event = ctx.key_event();
    let client = ctx
        .target_client_key()
        .expect("menu client key");
    let starting_choice = match arguments.get(b'C') {
        None => 0,
        Some(choice) if choice == b"-" => -1,
        Some(_) => arguments
            .number(b'C', 0, i64::from(u32::MAX))
            .map_err(|cause| {
                ctx.error_fmt(|message| {
                    message.bytes(b"starting choice ");
                    message.bytes(cause);
                });
                CmdError
            })? as i32,
    };
    let title = match arguments.get(b'T') {
        Some(format) => format_single_from_target(ctx.core(), ctx.item_id(), format),
        None => BString::default(),
    };
    let core = ctx.core();
    let mut menu = Menu::new(core.utf8(), &title);
    let count = arguments.count();
    let mut index = 0;
    while index != count {
        let name = arguments
            .string(index)
            .expect("menu name index is in range");
        index += 1;
        let spec = if name.is_empty() {
            MenuItemSpec {
                name: b"",
                key: Key::NONE,
                command: None,
            }
        } else {
            if count - index < 2 {
                ctx.error_fmt(|message| message.bytes(b"not enough arguments"));
                return Err(CmdError);
            }
            let key_name = arguments
                .string(index)
                .expect("menu key index is in range");
            let key = Key::from_name(
                ctx.core()
                    .utf8(),
                key_name,
            )
            .unwrap_or(Key::UNKNOWN);
            let command = arguments
                .string(index + 1)
                .expect("menu command index is in range");
            index += 2;
            MenuItemSpec {
                name,
                key,
                command: Some(command),
            }
        };
        menu.add_item(ctx.core(), spec, Some(ctx.item_id()), client, Some(target));
    }
    if menu.count() == 0 {
        return Ok(CmdFlow::Normal);
    }

    let inputs = DisplayPosition::from_client(ctx, client);
    let position = inputs.menu(
        ctx,
        arguments,
        Size {
            width: menu.width() + 4,
            height: menu.count() + 2,
        },
    );
    let lines = if let Some(value) = arguments.get(b'b') {
        // The choice schema is fixed; no live window option borrow is needed to validate it.
        let definition =
            crate::config::options::OptionDef::find(b"menu-border-lines").expect("menu-border-lines schema");
        let choice = definition
            .choice_index(value)
            .map_err(|error| {
                ctx.error_fmt(|message| {
                    message.bytes(b"menu-border-lines ");
                    message.bytes(
                        error
                            .message()
                            .as_ref(),
                    );
                });
                CmdError
            })?;
        BoxLines::from_option(choice as i64)
    } else {
        BoxLines::BOX_LINES_DEFAULT
    };
    let mut flags = MenuFlags::empty();
    if arguments.flag_count(b'O') != 0 {
        flags |= MenuFlags::STAY_OPEN;
    }
    if !event
        .m
        .valid
        && arguments.flag_count(b'M') == 0
    {
        flags |= MenuFlags::NO_MOUSE;
    }
    let _ = menu_display(
        ctx.core(),
        menu,
        client,
        crate::ui::menu::MenuDisplayOptions {
            flags,
            starting_choice,
            event: Some(&event),
            position,
            lines,
            styles: [
                arguments
                    .get(b's')
                    .map(AsRef::as_ref),
                arguments
                    .get(b'H')
                    .map(AsRef::as_ref),
                arguments
                    .get(b'S')
                    .map(AsRef::as_ref),
            ],
            target: Some(target),
            callback: None,
        },
    );
    Ok(CmdFlow::Normal)
}
fn cmd_display_popup_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let target = ctx.target();
    let client = ctx
        .target_client_key()
        .expect("popup client key");
    let session = target.session_key();
    let (modify, control, client_size) = ctx
        .core()
        .with_registry(|registry| {
            let client = registry
                .client(client)
                .expect("popup client is live");
            (
                client.has_overlay(),
                client
                    .flags()
                    .contains(crate::app::server_client::ClientFlags::CONTROL),
                client
                    .tty()
                    .size(),
            )
        });
    let mut words: Vec<BString> = Vec::new();
    let mut lines: crate::ui::popup::BoxLines = crate::ui::popup::BoxLines::BOX_LINES_DEFAULT;
    let mut px: u32 = 0;
    let mut py: u32 = 0;
    let mut w: u32 = 0;
    let mut h: u32 = 0;
    let count = arguments.count();
    let mut environment: Option<Environment> = None;
    let mut cwd = BString::default();
    let mut shell_command: Option<BString> = None;
    if arguments.flag_count(b'C') != 0 {
        ClientView::new(ctx.core(), client).clear_overlay();
        return Ok(CmdFlow::Normal);
    }
    if control {
        return Ok(CmdFlow::Normal);
    }
    '_fail: {
        '_out: {
            if !modify {
                let dimension = |flag, limit: u32, name: &[u8]| {
                    if arguments.flag_count(flag) == 0 {
                        return Ok(limit / 2);
                    }
                    let value = arguments
                        .percentage(flag, 1, i64::from(limit), i64::from(limit))
                        .map_err(|cause| {
                            ctx.error_fmt(|message| {
                                message.bytes(name);
                                message.bytes(b" ");
                                message.bytes(cause);
                            });
                            CmdError
                        })?;
                    Ok(value as u32)
                };
                h = dimension(b'h', client_size.height, b"height")?.min(client_size.height);
                w = dimension(b'w', client_size.width, b"width")?.min(client_size.width);
                let position = DisplayPosition::from_client(ctx, client).popup(
                    ctx,
                    arguments,
                    Size {
                        width: w,
                        height: h,
                    },
                );
                match position {
                    None => break '_out,
                    Some(position) => {
                        (px, py) = (position.x, position.y);
                        if let Some(value) = arguments.get(b'd') {
                            cwd = format_single_from_target(ctx.core(), ctx.item_id(), value);
                        } else {
                            cwd = server_client_get_cwd(ctx.core(), Some(client), session);
                        }
                        let session_owner = OptionOwner::Session(
                            ctx.target()
                                .session_key()
                                .expect("popup target has a session"),
                        );
                        if count == 0 {
                            shell_command = Some(option_string(ctx.core(), session_owner, b"default-command"));
                        } else if count == 1 {
                            let command = arguments
                                .string(0)
                                .expect("one positional argument is present");
                            shell_command = Some(BString::from(command));
                        }
                        let use_default_shell = count <= 1
                            && match &shell_command {
                                Some(command) => command.is_empty(),
                                None => true,
                            };
                        if use_default_shell {
                            shell_command = None;
                            let mut shell = option_string(ctx.core(), session_owner, b"default-shell");
                            if !checkshell(&shell) {
                                shell = BString::from(b"/bin/sh");
                            }
                            words.push(shell);
                        } else {
                            words = arguments
                                .words()
                                .map(BString::from)
                                .collect();
                        }
                        if arguments.flag_count(b'e') >= 1 {
                            environment = Some(Environment::default());
                            let environment = environment
                                .as_mut()
                                .expect("popup environment was just created");
                            for value in arguments.flag_values(b'e') {
                                let variable = value
                                    .string()
                                    .expect("-e values are strings");
                                environment.put(variable, false);
                            }
                        }
                    }
                }
            }
            if arguments.flag_count(b'B') != 0 {
                lines = crate::ui::popup::BoxLines::BOX_LINES_NONE;
            } else if let Some(value) = arguments.get(b'b') {
                let definition = crate::config::options::OptionDef::find(b"popup-border-lines")
                    .expect("popup-border-lines has a schema entry");
                match definition.choice_index(value) {
                    Ok(choice) => {
                        lines = BoxLines::from_option(choice as i64);
                    }
                    Err(error) => {
                        ctx.error_fmt(|message| {
                            message.bytes(b"popup-border-lines ");
                            message.bytes(
                                error
                                    .message()
                                    .as_ref(),
                            );
                        });
                        break '_fail;
                    }
                }
            }
            let title = match arguments.get(b'T') {
                Some(format) => format_single_from_target(ctx.core(), ctx.item_id(), format),
                None => BString::default(),
            };
            let mut flags = if arguments.flag_count(b'N') != 0 || !modify {
                Some(PopupFlags::empty())
            } else {
                None
            };
            let mut close_flags = match arguments.flag_count(b'E') {
                0 => PopupFlags::empty(),
                1 => PopupFlags::CLOSE_EXIT,
                _ => PopupFlags::CLOSE_EXIT_ZERO,
            };
            if arguments.flag_count(b'k') != 0 {
                close_flags |= PopupFlags::CLOSE_ANY_KEY;
            }
            if !close_flags.is_empty() {
                *flags.get_or_insert(PopupFlags::empty()) |= close_flags;
            }
            if modify {
                PopupState::modify(
                    ctx.io(),
                    client,
                    Some(&title),
                    arguments
                        .get(b's')
                        .map(|value| value.as_ref()),
                    arguments
                        .get(b'S')
                        .map(|value| value.as_ref()),
                    lines,
                    flags,
                );
            } else {
                let style = arguments
                    .get(b's')
                    .map(|value| value.as_ref());
                let border_style = arguments
                    .get(b'S')
                    .map(|value| value.as_ref());
                let shell_command = match &shell_command {
                    Some(value) => JobCommand::Shell(value),
                    None => JobCommand::Argv(&words),
                };
                let item = Some(ctx.item_id());
                let session = target.session_key();
                let display_result = popup_display(
                    ctx.io(),
                    client,
                    crate::ui::popup::PopupDisplayOptions {
                        flags: flags.expect("new popups always set their close policy"),
                        lines,
                        item,
                        area: crate::geometry::Rect {
                            origin: crate::geometry::Point {
                                x: px,
                                y: py,
                            },
                            size: crate::geometry::Size {
                                width: w,
                                height: h,
                            },
                        },
                        environment: environment.as_ref(),
                        command: shell_command,
                        cwd: Some(&cwd),
                        title: Some(&title),
                        session,
                        styles: [style, border_style],
                    },
                );
                if display_result {
                    return Ok(CmdFlow::Wait);
                }
            }
        }
        return Ok(CmdFlow::Normal);
    }
    Err(CmdError)
}

#[cfg(test)]
mod tests {
    use super::*;

    mod status_position {
        use super::*;
        use crate::app::driver::{RoleDriver, run_role};
        use crate::app::server_client::{ClientFlags, test_support};
        use crate::command::cmd::CmdList;
        use crate::command::cmd_queue::{QueueState, QueueStateFlags, cmdq_get_command, cmdq_next};
        use crate::config::options::{OPTIONS_TABLE, OptionScope};
        use std::rc::Rc;

        /// Given absent, top and bottom status lines, when a menu expands their row, then the position keeps tmux's values.
        #[test]
        fn status_row_alias_distinguishes_absent_top_and_bottom() {
            run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let mut driver = RoleDriver::start(owner).unwrap();
                for definition in OPTIONS_TABLE {
                    if definition
                        .kind
                        .is_command()
                    {
                        continue;
                    }
                    let store = if definition
                        .scope
                        .contains(OptionScope::SERVER)
                    {
                        core.global_options()
                    } else if definition
                        .scope
                        .contains(OptionScope::SESSION)
                    {
                        core.global_session_options()
                    } else {
                        core.global_window_options()
                    };
                    store
                        .borrow_mut()
                        .set_default(&core, definition);
                }
                let session = test_support::session(&core, b"display-status");
                let window = core
                    .windows()
                    .create_window(20, 5, 0, 0);
                let pane = core
                    .panes()
                    .add(window, None, 0, Default::default());
                crate::mux::layout::layout_init(&core, window, pane);
                let link = core
                    .sessions()
                    .attach(session, window, 0)
                    .unwrap();
                let client = test_support::register_test_client_with_session(&core, b"display-client", session);
                core.with_registry_mut(|registry| {
                    registry
                        .session_mut(session)
                        .unwrap()
                        .set_current_key(Some(link));
                    registry
                        .window_mut(window)
                        .unwrap()
                        .set_active(Some(pane));
                    registry
                        .client_mut(client)
                        .unwrap()
                        .tty_mut()
                        .set_size(
                            Size {
                                width: 20,
                                height: 6,
                            },
                            Size::default(),
                        );
                });
                let mut target = crate::command::cmd_find::FindState::default();
                target.fill_from_winlink(&core, link, FindFlags::empty());
                for (hidden, position, lines, height, expected) in [
                    (true, 0, 1, 6, 0),
                    (false, 0, 1, 6, 3),
                    (false, 1, 1, 6, 5),
                    (false, 1, 2, 0, 5),
                    (false, 1, 1, 0, 0),
                ] {
                    core.with_registry_mut(|registry| {
                        let session = registry
                            .session_mut(session)
                            .unwrap();
                        session.set_status_geometry(lines, position);
                        session
                            .options_mut()
                            .set_number(b"status-position", i64::from(position));
                        let client = registry
                            .client_mut(client)
                            .unwrap();
                        client
                            .tty_mut()
                            .set_size(
                                Size {
                                    width: 20,
                                    height,
                                },
                                Size::default(),
                            );
                        client.apply_flags(
                            if hidden {
                                ClientFlags::STATUS_OFF
                            } else {
                                ClientFlags::empty()
                            },
                            if hidden {
                                ClientFlags::empty()
                            } else {
                                ClientFlags::STATUS_OFF
                            },
                        );
                    });
                    // When
                    let list = CmdList::parse(
                        &core,
                        b"display-menu -M -x '#{popup_status_line_y}' -y 0 item a ''",
                        None,
                    )
                    .unwrap_or_else(|error| {
                        panic!(
                            "{}",
                            error
                                .message()
                                .to_string_lossy()
                        )
                    });
                    let state = Rc::new(QueueState::new(&core, Some(&target), None, QueueStateFlags::NO_HOOKS));
                    core.command_queues()
                        .append(Some(client), cmdq_get_command(list, Some(state)));
                    assert_eq!(cmdq_next(Some(client), &mut driver.io_context()), 1);
                    // Then
                    let area = core.with_registry(|registry| {
                        registry
                            .window(window)
                            .unwrap()
                            .menu()
                            .unwrap()
                            .area()
                    });
                    assert_eq!(
                        area.origin
                            .x,
                        expected,
                        "hidden {hidden}, status position {position}, lines {lines}, height {height}"
                    );
                }
                crate::ui::menu::menu_close(&core, window);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod positioning {
        use super::*;

        /// Given a popup filling the client, when an extreme position is requested, then it stays at the origin.
        #[test]
        fn full_client_popups_clamp_both_signed_extremes() {
            // When / Then
            for position in [i64::MIN, -1, 0, 1, i64::MAX] {
                assert_eq!(popup_clamp_position(position, 80, 80), 0, "position {position}");
            }
        }

        /// Given a smaller popup, when positioned at its last fitting cell, then the boundary is inclusive.
        #[test]
        fn last_fitting_cell_is_inclusive() {
            // When / Then
            for (position, expected) in [(-1, 0), (0, 0), (69, 69), (70, 70), (71, 70)] {
                assert_eq!(popup_clamp_position(position, 10, 80), expected, "position {position}");
            }
        }

        /// Given an expanded position, when read as a number, then decimal prefixes and overflow match strtol.
        #[test]
        fn decimal_prefixes_keep_whitespace_sign_suffix_and_overflow() {
            // When / Then
            for (text, expected) in [
                (b" \t\x0b+17tail".as_slice(), 17),
                (b"-8\xff", -8),
                (b"42\0ignored", 42),
                (b"+", 0),
                (b"words", 0),
                (b"9223372036854775808", i64::MAX),
                (b"-9223372036854775809", i64::MIN),
            ] {
                assert_eq!(position_number(text), expected, "text {text:?}");
            }
        }
    }

    #[test]
    fn popup_pane_right_on_narrow_client_clips_to_last_fitting_column() {
        // -x R may expand from a window wider than the client.
        assert_eq!(popup_clamp_position(118, 3, 20), 17);
        assert_eq!(popup_clamp_position(-4, 3, 20), 0);
        assert_eq!(popup_clamp_position(2, 20, 20), 0);
    }
}
