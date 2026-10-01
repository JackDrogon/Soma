use crate::app::core::CoreState;
use crate::app::server_actions::ServerActions;
use crate::app::server_client::server_client_remove_pane;
pub use crate::command::cmd_find::FindState;
use crate::terminal::tty_keys::MouseEvent;
use std::ffi::CStr;
use std::ptr;

use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::config::options::{OptionDef, OptionOwner};
use crate::format::{FormatTree, format_single_from_target};
use crate::mux::PaneId;
use crate::mux::layout::{layout_close_pane, layout_fix_panes, layout_get_floating_cell, layout_get_tiled_cell};
use crate::mux::spawn::{SpawnContext, spawn_pane};
use crate::mux::window::PaneInputRequest;
use crate::mux::window::{PaneBorderLines, window_pop_zoom, window_remove_pane, window_unzoom};

use crate::events::{Events, Notification, NotificationData};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

pub const PANE_MINIMUM: i32 = 1 as i32;
pub const WINDOW_ZOOMED: i32 = 0x8 as i32;
pub const SPAWN_DETACHED: i32 = 0x2 as i32;
pub const SPAWN_BEFORE: i32 = 0x8 as i32;
pub const SPAWN_FULLSIZE: i32 = 0x20 as i32;
pub const SPAWN_EMPTY: i32 = 0x40 as i32;
pub const SPAWN_ZOOM: i32 = 0x80 as i32;
pub const SPAWN_FLOATING: i32 = 0x100 as i32;
pub const SPAWN_HORIZONTAL: i32 = 0x200 as i32;
pub const SPAWN_SPLIT: i32 = 0x400 as i32;
pub const SPAWN_MODAL: i32 = 0x800 as i32;
pub const SPAWN_FLOATOVERZOOM: i32 = 0x1000 as i32;
pub const SPLIT_WINDOW_TEMPLATE: &CStr = c"#{session_name}:#{window_index}.#{pane_index}";
use crate::command::cmd::CmdEntryFlags;
pub static cmd_new_pane_entry: CommandEntry = CommandEntry {
    name: c"new-pane",
    alias: Some(c"newp"),
    args: ArgumentParseSpec {
        template: c"AbB:Cc:Dde:EfF:hIkl:KLMm:Op:PR:s:S:t:T:vWx:X:y:Y:Z",
        lower: 0,
        upper: -1,
        cb: None,
    },
    usage: c"[-AbCDefhIkKLMOPvWZ] [-B border-lines] [-c start-directory] [-e environment] [-F format] [-l size] [-m message] [-p percentage] [-s style] [-S active-border-style] [-R inactive-border-style] [-T title] [-x width] [-y height] [-X x-position] [-Y y-position] [-t target-pane] [shell-command [argument ...]]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_split_window_exec,
};
pub static cmd_split_window_entry: CommandEntry = CommandEntry {
    name: c"split-window",
    alias: Some(c"splitw"),
    args: ArgumentParseSpec {
        template: c"bB:c:de:EfF:hIkl:m:p:PR:s:S:t:T:vWZ",
        lower: 0,
        upper: -1,
        cb: None,
    },
    usage: c"[-bdefhIklPvWZ] [-B border-lines] [-c start-directory] [-e environment] [-F format] [-l size] [-m message] [-p percentage] [-s style] [-S active-border-style] [-R inactive-border-style] [-T title] [-t target-pane] [shell-command [argument ...]]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_split_window_exec,
};
fn cmd_split_window_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let mut current = ctx.current_target();
    let target = ctx.target();
    let mut spawn = SpawnContext::default();
    let target_window_key = target
        .window_key()
        .expect("split window key");
    let target_pane_key = target
        .pane_key()
        .expect("split pane key");
    let (is_visible, mut is_floating, mut modal, mut window_flags, mut restore_zoom) = ctx
        .core()
        .with_registry(|registry| {
            let window = target
                .window_in(registry)
                .expect("split window is live");
            let pane = target
                .pane_in(registry)
                .expect("split pane is live");
            (
                pane.is_visible(window),
                pane.is_floating(&window.layout),
                window.modal_key(),
                window.flags,
                window.active_pane_is_over_zoom(registry),
            )
        });
    let mut new_pane_key = None;
    let mut new_target = FindState::default();
    let event = ctx.key_event();
    let mut flags = 0;
    let count = arguments.count();
    if ptr::eq(command.entry(), &cmd_new_pane_entry) {
        is_floating = arguments.flag_count(b'L') == 0;
    } else {
        if !is_visible {
            restore_zoom = false;
        }
        if !restore_zoom && window_unzoom(ctx.core(), target_window_key, true) {
            // Unzoom restores pane cells, so placement must read the restored layout.
            (is_floating, modal, window_flags) = ctx
                .core()
                .with_registry(|registry| {
                    let window = target
                        .window_in(registry)
                        .expect("split window is live");
                    let pane = target
                        .pane_in(registry)
                        .expect("split pane is live");
                    (pane.is_floating(&window.layout), window.modal_key(), window.flags)
                });
        }
        flags |= SPAWN_SPLIT;
    }
    if arguments.flag_count(b'O') != 0 {
        if !is_floating {
            ctx.error_fmt(|message| message.bytes(b"modal pane must be floating"));
            return Err(CmdError);
        }
        if modal.is_some() {
            ctx.error_fmt(|message| message.bytes(b"window already has a modal pane"));
            return Err(CmdError);
        }
    }
    if arguments.flag_count(b'M') != 0
        && is_floating
        && (!event
            .m
            .valid
            || ctx
                .target_client_key()
                .is_none())
    {
        return Ok(CmdFlow::Normal);
    }
    if is_floating {
        flags |= SPAWN_FLOATING;
    }
    if arguments.flag_count(b'h') != 0 {
        flags |= SPAWN_HORIZONTAL;
    }
    if arguments.flag_count(b'b') != 0 {
        flags |= SPAWN_BEFORE;
    }
    if arguments.flag_count(b'f') != 0 {
        flags |= SPAWN_FULLSIZE;
    }
    if arguments.flag_count(b'd') != 0 {
        flags |= SPAWN_DETACHED;
    }
    if arguments.flag_count(b'Z') != 0 {
        flags |= SPAWN_ZOOM;
    }
    if arguments.flag_count(b'O') != 0 {
        flags |= SPAWN_MODAL | SPAWN_FLOATOVERZOOM;
    }
    if is_floating && arguments.flag_count(b'A') != 0 {
        flags |= SPAWN_FLOATOVERZOOM;
    }
    if window_flags & WINDOW_ZOOMED != 0 && flags & SPAWN_FLOATOVERZOOM != 0 {
        restore_zoom = true;
    }
    let mut input = arguments.flag_count(b'I') != 0;
    let has_empty_command = matches!(arguments.string(0), Some(value) if value.is_empty());
    let empty = input || count == 1 && has_empty_command || arguments.flag_count(b'E') != 0;
    if empty && count != 0 && (count != 1 || !has_empty_command) {
        ctx.error_fmt(|message| message.bytes(b"command cannot be given for empty pane"));
        return Err(CmdError);
    }
    if empty {
        flags |= SPAWN_EMPTY;
    }
    let lines = if let Some(border_lines) = arguments.get(b'B') {
        let definition = OptionDef::find(b"pane-border-lines").expect("pane-border-lines is in the schema");
        match definition.choice_index(border_lines) {
            Ok(choice) => PaneBorderLines(choice as u32),
            Err(error) => {
                ctx.error_fmt(|message| {
                    message.bytes(b"pane-border-lines ");
                    message.bytes(
                        error
                            .message()
                            .as_ref(),
                    );
                });
                return Err(CmdError);
            }
        }
    } else {
        PaneBorderLines(
            ctx.core()
                .options(OptionOwner::Window(target_window_key))
                .number(b"pane-border-lines") as u32,
        )
    };
    let selected_cell = if flags & SPAWN_FLOATING != 0 {
        layout_get_floating_cell(
            ctx.core(),
            ctx.item_id(),
            arguments,
            lines,
            target_window_key,
            target_pane_key,
            flags,
        )
    } else {
        layout_get_tiled_cell(ctx.core(), ctx.item_id(), arguments, target_window_key, target_pane_key, flags)
    };
    let layout_cell = match selected_cell {
        Ok(cell) => Some(cell),
        Err(error) => {
            ctx.error_fmt(|message| message.bytes(&error));
            if restore_zoom {
                window_pop_zoom(ctx.core(), target_window_key);
            }
            return Err(CmdError);
        }
    };
    ctx.core()
        .with_registry(|registry| {
            spawn.set_session(target.session_in(registry));
            spawn.set_winlink(target.winlink_in(registry));
            spawn.set_pane(target.pane_in(registry));
        });
    spawn.layout_cell = layout_cell;
    spawn.set_arguments(arguments);
    let environment = &mut spawn.environment;
    for value in arguments.flag_values(b'e') {
        environment.put(
            value
                .string()
                .expect("environment flag must be a string"),
            false,
        );
    }
    spawn.index = -1;
    spawn.cwd = arguments
        .get(b'c')
        .map(|cwd| cwd.to_owned());
    spawn.flags = flags;
    '_fail: {
        match spawn_pane(ctx.core(), &mut spawn, Some(ctx.item_id()), ctx.target_client_key()) {
            Err(cause) => {
                ctx.error_fmt(|message| {
                    message.bytes(b"create pane failed: ");
                    message.bytes(&cause);
                });
            }
            Ok(pane_key) => {
                new_pane_key = Some(pane_key);
                ctx.core()
                    .with_registry_mut(|registry| {
                        let pane = registry
                            .pane_mut(pane_key)
                            .expect("new split pane is live");
                        if arguments.flag_count(b'K') != 0 && arguments.flag_count(b'O') != 0 {
                            pane.flags
                                .insert(crate::mux::window::PaneFlags::CAPTUREALLKEYS);
                        }
                        if arguments.flag_count(b'C') != 0 && arguments.flag_count(b'O') != 0 {
                            pane.flags
                                .insert(crate::mux::window::PaneFlags::CLOSEONCLICK);
                        }
                        if arguments.flag_count(b'D') != 0 && arguments.flag_count(b'O') != 0 {
                            pane.flags
                                .insert(crate::mux::window::PaneFlags::CLOSEONCANCEL);
                        }
                        if let Some(style) = arguments.get(b's') {
                            let options = &mut pane.options;
                            options.set_string(b"window-style", style, false);
                            options.set_string(b"window-active-style", style, false);
                            pane.flags
                                .insert(
                                    crate::mux::window::PaneFlags::REDRAW
                                        | crate::mux::window::PaneFlags::STYLECHANGED
                                        | crate::mux::window::PaneFlags::THEMECHANGED,
                                );
                        }
                        if let Some(style) = arguments.get(b'S') {
                            let options = &mut pane.options;
                            options.set_string(b"pane-active-border-style", style, false);
                        }
                        if let Some(style) = arguments.get(b'R') {
                            let options = &mut pane.options;
                            options.set_string(b"pane-border-style", style, false);
                        }
                        if arguments.flag_count(b'B') != 0 {
                            let options = &mut pane.options;
                            options.set_number(b"pane-border-lines", lines.0 as i64);
                        }
                        if arguments.flag_count(b'k') != 0 || arguments.flag_count(b'm') != 0 {
                            let options = &mut pane.options;
                            options.set_number(b"remain-on-exit", 3);
                            if let Some(format) = arguments.get(b'm') {
                                options.set_string(b"remain-on-exit-format", format, false);
                            }
                        }
                    });
                if let Some(title_format) = arguments.get(b'T') {
                    let title = format_single_from_target(ctx.core(), ctx.item_id(), title_format);
                    let window_key = ctx
                        .core()
                        .with_registry_mut(|registry| {
                            let pane = registry
                                .pane_mut(pane_key)
                                .expect("new split pane is live");
                            pane.base_mut()
                                .set_title(&title, false);
                            pane.window_key()
                                .expect("event window key")
                        });
                    let mut event = NotificationData::new();
                    new_target.fill_from_pane(ctx.core(), pane_key, FindFlags::empty());
                    event.set_target_keys(ctx.core(), &new_target);
                    event.set_pane_key(ctx.core(), b"pane", pane_key);
                    event.set_window_key(ctx.core(), b"window", window_key);
                    event.set(b"new_title", &title);
                    Events::new(ctx.core()).fire(Notification::PaneTitleChanged(event));
                }
                if input {
                    match PaneInputRequest::start(ctx.core(), pane_key, ctx.item_id()) {
                        Err(cause) => {
                            ctx.error_fmt(|message| message.bytes(cause.as_bytes()));
                            break '_fail;
                        }
                        Ok(false) => input = false,
                        Ok(true) => {}
                    }
                }
                if flags & SPAWN_DETACHED == 0 {
                    current.fill_from_winlink_pane(
                        ctx.core(),
                        target
                            .winlink_key()
                            .expect("split link key"),
                        pane_key,
                        FindFlags::empty(),
                    );
                    ctx.set_current_target(current);
                }
                if restore_zoom || flags & SPAWN_FLOATING == 0 && arguments.flag_count(b'O') == 0 {
                    let pane_window_key = ctx
                        .core()
                        .with_registry(|registry| {
                            let pane = target
                                .pane_in(registry)
                                .expect("split pane is live");
                            pane.window_key()
                                .expect("split window key")
                        });
                    window_pop_zoom(ctx.core(), pane_window_key);
                    ServerActions::new(ctx.core()).redraw_window(target_window_key);
                }
                ServerActions::new(ctx.core()).redraw_session(
                    target
                        .session_key()
                        .expect("target session key"),
                );
                if arguments.flag_count(b'M') != 0 && is_floating {
                    ctx.core()
                        .with_registry_mut(|registry| {
                            let pane_id = registry
                                .pane(pane_key)
                                .expect("new split pane is live")
                                .id
                                .get();
                            let client = registry
                                .client_mut(
                                    ctx.target_client_key()
                                        .expect("drag client key"),
                                )
                                .expect("drag client is live");
                            client
                                .tty
                                .mouse_last_pane = pane_id as i32;
                            client
                                .tty
                                .mouse_drag_update = Some(cmd_split_window_mouse_resize);
                        });
                    cmd_split_window_mouse_resize(
                        ctx.core(),
                        ctx.target_client_key()
                            .expect("drag client key"),
                        &event.m,
                    );
                    ctx.set_mouse_event(event.m);
                }
                if arguments.flag_count(b'P') != 0 {
                    let template = arguments
                        .get(b'F')
                        .map_or(SPLIT_WINDOW_TEMPLATE.to_bytes(), AsRef::as_ref);
                    let expanded = FormatTree::expand_single(
                        ctx.core(),
                        ctx.item_id(),
                        template,
                        ctx.target_client_key(),
                        target.session_key(),
                        target.winlink_key(),
                        Some(pane_key),
                    );
                    ctx.print_data(&expanded);
                }
                new_target.fill_from_winlink_pane(
                    ctx.core(),
                    target
                        .winlink_key()
                        .expect("split link key"),
                    pane_key,
                    FindFlags::empty(),
                );
                ctx.insert_hook(Some(&new_target), |name| name.bytes(b"after-split-window"));
                if input {
                    return Ok(CmdFlow::Wait);
                }
                if arguments.flag_count(b'W') != 0 {
                    ctx.core()
                        .with_registry_mut(|registry| {
                            registry
                                .pane_mut(pane_key)
                                .expect("new split pane is live")
                                .wait_item = Some(ctx.item_id());
                        });
                    return Ok(CmdFlow::Wait);
                }
                return Ok(CmdFlow::Normal);
            }
        }
    }
    if let Some(pane_key) = new_pane_key {
        let pane_id = ctx
            .core()
            .with_registry(|registry| {
                registry
                    .pane(pane_key)
                    .expect("new split pane is live")
                    .id
            });
        server_client_remove_pane(ctx.core(), pane_id);
        if !is_floating {
            layout_close_pane(ctx.core(), pane_key);
        }
        let pane_window_key = ctx
            .core()
            .with_registry(|registry| {
                let pane = target
                    .pane_in(registry)
                    .expect("split pane is live");
                pane.window_key()
                    .expect("split window key")
            });
        window_remove_pane(ctx.core(), pane_window_key, pane_key);
    }
    if restore_zoom || flags & SPAWN_FLOATING == 0 {
        let pane_window_key = ctx
            .core()
            .with_registry(|registry| {
                let pane = target
                    .pane_in(registry)
                    .expect("split pane is live");
                pane.window_key()
                    .expect("split window key")
            });
        window_pop_zoom(ctx.core(), pane_window_key);
    }
    Err(CmdError)
}
fn cmd_split_window_mouse_resize(core: &CoreState, client: crate::mux::model::ClientKey, mouse: &MouseEvent) {
    let (last_pane, drag_x, drag_y) = core.with_registry(|registry| {
        let tty = &registry
            .client(client)
            .expect("drag client is registered")
            .tty;
        (tty.mouse_last_pane, tty.mouse_drag_x, tty.mouse_drag_y)
    });
    if last_pane == -1 {
        return;
    }
    let target = core.with_registry(|registry| {
        let pane_key = registry.pane_key_by_id(PaneId::new(last_pane as u32))?;
        let pane = registry.pane(pane_key)?;
        let window_key = pane
            .window_key()
            .expect("drag pane has a window");
        let window = registry
            .window(window_key)
            .expect("drag window is registered");
        pane.is_floating(&window.layout)
            .then_some((pane_key, window_key, pane.layout_cell()))
    });
    let Some((pane_key, window_key, layout_cell)) = target else {
        core.with_registry_mut(|registry| {
            registry
                .client_mut(client)
                .expect("drag client is registered")
                .tty
                .mouse_drag_update = None;
        });
        return;
    };
    let lines = core
        .options(crate::config::options::OptionOwner::Pane(pane_key))
        .number(b"pane-border-lines");
    let border = u32::from(lines != i64::from(PaneBorderLines::PANE_LINES_NONE.0));
    // External mouse coordinates can wrap before the signed drag comparison.
    let x = mouse
        .x
        .wrapping_add(mouse.offset_x) as i32;
    let mut y = mouse
        .y
        .wrapping_add(mouse.offset_y) as i32;
    if mouse.status_at == 0 && y >= mouse.status_lines as i32 {
        y -= mouse.status_lines as i32;
    } else if mouse.status_at > 0 && y >= mouse.status_at {
        y = mouse.status_at - 1;
    }
    let (mut width, offset_x) = if x >= drag_x as i32 {
        (
            (x as u32)
                .wrapping_sub(drag_x)
                .wrapping_add(1),
            drag_x.wrapping_add(border) as i32,
        )
    } else {
        let width = drag_x
            .wrapping_sub(x as u32)
            .wrapping_add(1);
        let offset = drag_x
            .wrapping_sub(width)
            .wrapping_add(1) as i32;
        (width, offset + border as i32)
    };
    let (mut height, offset_y) = if y >= drag_y as i32 {
        (
            (y as u32)
                .wrapping_sub(drag_y)
                .wrapping_add(1),
            drag_y.wrapping_add(border) as i32,
        )
    } else {
        let height = drag_y
            .wrapping_sub(y as u32)
            .wrapping_add(1);
        let offset = drag_y
            .wrapping_sub(height)
            .wrapping_add(1) as i32;
        (height, offset + border as i32)
    };
    if border != 0 {
        width = if width <= 2 { PANE_MINIMUM as u32 } else { width - 2 };
        height = if height <= 2 { PANE_MINIMUM as u32 } else { height - 2 };
    }
    core.with_registry_mut(|registry| {
        registry
            .window_mut(window_key)
            .expect("drag window is registered")
            .layout
            .set_size(
                layout_cell.expect("pane must have a layout cell"),
                width.max(PANE_MINIMUM as u32),
                height.max(PANE_MINIMUM as u32),
                offset_x,
                offset_y,
            );
    });
    layout_fix_panes(core, window_key, None);
    ServerActions::new(core).redraw_window(window_key);
    ServerActions::new(core).redraw_window_borders(window_key);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::server_client::Client;

    mod spawn_targets {
        use super::*;

        /// Given registered targets, when preparing a spawn, then their keys survive the borrow and empty targets clear them.
        #[test]
        fn registry_targets_preserve_and_clear_spawn_keys() {
            // Given
            let core = crate::app::core::test_core();
            let (window, pane, _) = crate::mux::layout::test_support::split_window(&core, 81, 24);
            let session = crate::app::server_client::test_support::session(&core, b"split");
            let winlink = core.with_registry_mut(|registry| {
                crate::mux::window::WinLinksMut::new(registry)
                    .add_winlink(session, 0, core.handle())
                    .unwrap()
            });
            let mut target = FindState::default();
            let mut spawn = SpawnContext::default();

            // When
            core.with_registry(|registry| {
                target.set_session(registry.session(session));
                target.set_winlink(registry.winlink(winlink));
                target.set_window(registry.window(window));
                target.set_pane(registry.pane(pane));
                spawn.set_session(target.session_in(registry));
                spawn.set_winlink(target.winlink_in(registry));
                spawn.set_pane(target.pane_in(registry));
            });

            // Then
            assert_eq!(spawn.session_key(), Some(session), "spawn lost its session");
            assert_eq!(spawn.winlink_key(), Some(winlink), "spawn lost its winlink");
            assert_eq!(spawn.pane_key(), Some(pane), "spawn lost its placement pane");

            // When
            core.with_registry(|registry| {
                spawn.set_session(FindState::EMPTY.session_in(registry));
                spawn.set_winlink(FindState::EMPTY.winlink_in(registry));
                spawn.set_pane(FindState::EMPTY.pane_in(registry));
            });

            // Then
            assert_eq!(spawn.session_key(), None, "empty target kept a session");
            assert_eq!(spawn.winlink_key(), None, "empty target kept a winlink");
            assert_eq!(spawn.pane_key(), None, "empty target kept a pane");
        }
    }

    mod mouse_targets {
        use super::*;

        /// Given a deleted drag pane, when the drag continues, then the callback is cleared.
        #[test]
        fn missing_panes_stop_floating_drags() {
            // Given
            let core = crate::app::core::test_core();
            let mut client = Client::empty();
            client
                .tty
                .mouse_last_pane = 42;
            client
                .tty
                .mouse_drag_update = Some(cmd_split_window_mouse_resize);
            let client = core.with_registry_mut(|registry| {
                registry
                    .try_insert_client(Box::new(client))
                    .ok()
                    .unwrap()
            });
            let mouse = MouseEvent::default();
            // When
            cmd_split_window_mouse_resize(&core, client, &mouse);
            // Then
            assert!(
                core.with_registry(|registry| registry
                    .client(client)
                    .unwrap()
                    .tty
                    .mouse_drag_update
                    .is_none()),
                "missing pane kept a drag callback"
            );
        }
    }
}
