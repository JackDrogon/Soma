use crate::app::core::CoreState;
use crate::app::server_actions::ServerActions;
pub use crate::command::cmd_find::FindState;
use crate::terminal::tty_keys::MouseEvent;
use std::ffi::CStr;
use std::ptr;

use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::config::options::{OptionDef, OptionOwner};
use crate::format::{FormatTree, format_single_from_target};
use crate::mux::PaneId;
use crate::mux::layout::{layout_close_pane, layout_fix_panes, layout_get_floating_cell, layout_get_tiled_cell};
use crate::mux::spawn::{SpawnContext, SpawnFlags, spawn_pane};
use crate::mux::window::PaneInputRequest;
use crate::mux::window::{MIN_PANE_SIZE, PaneBorderLines, WindowFlags};

use crate::events::{Events, Notification, NotificationData};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

pub const SPLIT_WINDOW_TEMPLATE: &CStr = c"#{session_name}:#{window_index}.#{pane_index}";
use crate::command::cmd::CmdEntryFlags;
pub static CMD_NEW_PANE_ENTRY: CommandEntry = CommandEntry {
    name: c"new-pane",
    alias: Some(c"newp"),
    args: ArgumentParseSpec {
        template: c"AbB:Cc:Dde:EfF:hIkl:KLMm:Op:PR:s:S:t:T:vWx:X:y:Y:Z",
        lower: 0,
        upper: u32::MAX,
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
pub static CMD_SPLIT_WINDOW_ENTRY: CommandEntry = CommandEntry {
    name: c"split-window",
    alias: Some(c"splitw"),
    args: ArgumentParseSpec {
        template: c"bB:c:de:EfF:hIkl:m:p:PR:s:S:t:T:vWZ",
        lower: 0,
        upper: u32::MAX,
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
                pane.is_floating(window.layout()),
                window.modal_key(),
                window.flags(),
                window.active_pane_is_over_zoom(registry),
            )
        });
    let mut new_pane_key = None;
    let mut new_target = FindState::default();
    let event = ctx.key_event();
    let mut flags = SpawnFlags::empty();
    let count = arguments.count();
    if ptr::eq(command.entry(), &CMD_NEW_PANE_ENTRY) {
        is_floating = arguments.flag_count(b'L') == 0;
    } else {
        if !is_visible {
            restore_zoom = false;
        }
        if !restore_zoom
            && ctx
                .core()
                .windows()
                .unzoom(target_window_key, true)
        {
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
                    (pane.is_floating(window.layout()), window.modal_key(), window.flags())
                });
        }
        flags.insert(SpawnFlags::SPLIT);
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
        flags.insert(SpawnFlags::FLOATING);
    }
    if arguments.flag_count(b'h') != 0 {
        flags.insert(SpawnFlags::HORIZONTAL);
    }
    if arguments.flag_count(b'b') != 0 {
        flags.insert(SpawnFlags::BEFORE);
    }
    if arguments.flag_count(b'f') != 0 {
        flags.insert(SpawnFlags::FULLSIZE);
    }
    if arguments.flag_count(b'd') != 0 {
        flags.insert(SpawnFlags::DETACHED);
    }
    if arguments.flag_count(b'Z') != 0 {
        flags.insert(SpawnFlags::ZOOM);
    }
    if arguments.flag_count(b'O') != 0 {
        flags.insert(SpawnFlags::MODAL | SpawnFlags::FLOATOVERZOOM);
    }
    if is_floating && arguments.flag_count(b'A') != 0 {
        flags.insert(SpawnFlags::FLOATOVERZOOM);
    }
    if window_flags.contains(WindowFlags::ZOOMED) && flags.contains(SpawnFlags::FLOATOVERZOOM) {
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
        flags.insert(SpawnFlags::EMPTY);
    }
    let lines = if let Some(border_lines) = arguments.get(b'B') {
        let definition = OptionDef::find(b"pane-border-lines").expect("pane-border-lines is in the schema");
        match definition.choice_index(border_lines) {
            Ok(choice) => PaneBorderLines::from_option(choice as i64),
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
        PaneBorderLines::from_option(
            ctx.core()
                .options(OptionOwner::Window(target_window_key))
                .number(b"pane-border-lines"),
        )
    };
    let selected_cell = if flags.contains(SpawnFlags::FLOATING) {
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
                ctx.core()
                    .windows()
                    .pop_zoom(target_window_key);
            }
            return Err(CmdError);
        }
    };
    let mut spawn = ctx
        .core()
        .with_registry(|registry| {
            let mut spawn = SpawnContext::new(target.session_in(registry));
            spawn.set_winlink(target.winlink_in(registry));
            spawn.set_pane(target.pane_in(registry));
            spawn
        });
    spawn.set_layout_cell(layout_cell);
    spawn.set_arguments(arguments);
    spawn.add_environment(arguments);
    spawn.set_index(None);
    spawn.set_cwd(
        arguments
            .get(b'c')
            .map(|cwd| cwd.to_owned()),
    );
    spawn.set_flags(flags);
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
                            pane.insert_flags(crate::mux::window::PaneFlags::CAPTUREALLKEYS);
                        }
                        if arguments.flag_count(b'C') != 0 && arguments.flag_count(b'O') != 0 {
                            pane.insert_flags(crate::mux::window::PaneFlags::CLOSEONCLICK);
                        }
                        if arguments.flag_count(b'D') != 0 && arguments.flag_count(b'O') != 0 {
                            pane.insert_flags(crate::mux::window::PaneFlags::CLOSEONCANCEL);
                        }
                        if let Some(style) = arguments.get(b's') {
                            let options = pane.options_mut();
                            options.set_string(b"window-style", style, false);
                            options.set_string(b"window-active-style", style, false);
                            pane.insert_flags(
                                crate::mux::window::PaneFlags::REDRAW
                                    | crate::mux::window::PaneFlags::STYLECHANGED
                                    | crate::mux::window::PaneFlags::THEMECHANGED,
                            );
                        }
                        if let Some(style) = arguments.get(b'S') {
                            let options = pane.options_mut();
                            options.set_string(b"pane-active-border-style", style, false);
                        }
                        if let Some(style) = arguments.get(b'R') {
                            let options = pane.options_mut();
                            options.set_string(b"pane-border-style", style, false);
                        }
                        if arguments.flag_count(b'B') != 0 {
                            let options = pane.options_mut();
                            options.set_number(b"pane-border-lines", lines.choice());
                        }
                        if arguments.flag_count(b'k') != 0 || arguments.flag_count(b'm') != 0 {
                            let options = pane.options_mut();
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
                if !flags.contains(SpawnFlags::DETACHED) {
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
                if restore_zoom || !flags.contains(SpawnFlags::FLOATING) && arguments.flag_count(b'O') == 0 {
                    let pane_window_key = ctx
                        .core()
                        .with_registry(|registry| {
                            let pane = target
                                .pane_in(registry)
                                .expect("split pane is live");
                            pane.window_key()
                                .expect("split window key")
                        });
                    ctx.core()
                        .windows()
                        .pop_zoom(pane_window_key);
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
                                .id()
                                .get();
                            let client = registry
                                .client_mut(
                                    ctx.target_client_key()
                                        .expect("drag client key"),
                                )
                                .expect("drag client is live");
                            client
                                .tty_mut()
                                .set_last_mouse_pane(pane_id);
                            client
                                .tty_mut()
                                .set_drag_update(Some(cmd_split_window_mouse_resize));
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
                                .set_wait_item(Some(ctx.item_id()));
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
                    .id()
            });
        ServerActions::new(ctx.core()).remove_pane(pane_id);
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
        ctx.core()
            .windows()
            .remove_pane(pane_window_key, pane_key);
    }
    if restore_zoom || !flags.contains(SpawnFlags::FLOATING) {
        let pane_window_key = ctx
            .core()
            .with_registry(|registry| {
                let pane = target
                    .pane_in(registry)
                    .expect("split pane is live");
                pane.window_key()
                    .expect("split window key")
            });
        ctx.core()
            .windows()
            .pop_zoom(pane_window_key);
    }
    Err(CmdError)
}
fn cmd_split_window_mouse_resize(core: &CoreState, client: crate::mux::model::ClientKey, mouse: &MouseEvent) {
    let (last_pane, origin) = core.with_registry(|registry| {
        let tty = registry
            .client(client)
            .expect("drag client is registered")
            .tty();
        (tty.last_mouse_pane(), tty.drag_origin())
    });
    let Some(last_pane) = last_pane else { return };
    let (drag_x, drag_y) = (origin.x, origin.y);
    let target = core.with_registry(|registry| {
        let pane_key = registry.pane_key_by_id(PaneId::new(last_pane))?;
        let pane = registry.pane(pane_key)?;
        let window_key = pane
            .window_key()
            .expect("drag pane has a window");
        let window = registry
            .window(window_key)
            .expect("drag window is registered");
        pane.is_floating(window.layout())
            .then_some((pane_key, window_key, pane.layout_cell()))
    });
    let Some((pane_key, window_key, layout_cell)) = target else {
        core.with_registry_mut(|registry| {
            registry
                .client_mut(client)
                .expect("drag client is registered")
                .tty_mut()
                .set_drag_update(None);
        });
        return;
    };
    let lines = PaneBorderLines::from_option(
        core.options(crate::config::options::OptionOwner::Pane(pane_key))
            .number(b"pane-border-lines"),
    );
    let border = u32::from(lines != PaneBorderLines::PANE_LINES_NONE);
    // External mouse coordinates can wrap before the signed drag comparison.
    let x = mouse
        .x
        .wrapping_add(mouse.offset_x) as i32;
    let mut y = mouse
        .y
        .wrapping_add(mouse.offset_y) as i32;
    if mouse.status_at == Some(0) && y >= mouse.status_lines as i32 {
        y -= mouse.status_lines as i32;
    } else if let Some(status_at) = mouse.bottom_status_row()
        && y >= status_at as i32
    {
        y = status_at as i32 - 1;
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
        width = if width <= 2 { MIN_PANE_SIZE } else { width - 2 };
        height = if height <= 2 { MIN_PANE_SIZE } else { height - 2 };
    }
    core.with_registry_mut(|registry| {
        registry
            .window_mut(window_key)
            .expect("drag window is registered")
            .layout_mut()
            .set_size(
                layout_cell.expect("pane must have a layout cell"),
                width.max(MIN_PANE_SIZE),
                height.max(MIN_PANE_SIZE),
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

    mod spawn_targets {
        use super::*;

        /// Given registered targets, when preparing a spawn, then their keys survive the borrow and empty targets clear them.
        #[test]
        fn registry_targets_preserve_and_clear_spawn_keys() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let (window, pane, _) = crate::mux::layout::test_support::split_window(&core, 81, 24);
            let session = crate::app::server_client::test_support::session(&core, b"split");
            let winlink = core.with_registry_mut(|registry| {
                crate::mux::window::WinLinksMut::new(registry)
                    .add_winlink(session, 0)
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

        /// Given no drag pane, when a split drag continues, then the installed handler is left unchanged.
        #[test]
        fn an_unset_pane_keeps_the_drag_handler() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let client = crate::app::server_client::test_support::register_test_client(&core, b"split");
            core.with_registry_mut(|registry| {
                registry
                    .client_mut(client)
                    .unwrap()
                    .tty_mut()
                    .set_drag_update(Some(cmd_split_window_mouse_resize));
            });

            // When
            cmd_split_window_mouse_resize(&core, client, &MouseEvent::default());

            // Then
            core.with_registry(|registry| {
                let tty = registry
                    .client(client)
                    .unwrap()
                    .tty();
                assert_eq!(tty.last_mouse_pane(), None, "unset drag pane acquired an ID");
                assert!(
                    tty.drag_update()
                        .is_some(),
                    "unset pane cleared the drag handler"
                );
            });
        }

        /// Given a tiled pane, when a floating split drag reaches it, then the callback stops without resizing it.
        #[test]
        fn tiled_panes_stop_floating_drags_without_changing_geometry() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let (_, pane, _) = crate::mux::layout::test_support::split_window(&core, 81, 24);
            let client = crate::app::server_client::test_support::register_test_client(&core, b"split");
            let (id, size, position) = core.with_registry(|registry| {
                let pane = registry
                    .pane(pane)
                    .unwrap();
                (
                    pane.id()
                        .get(),
                    pane.size(),
                    pane.position(),
                )
            });
            core.with_registry_mut(|registry| {
                let _ = registry.index_pane(pane);
                let tty = registry
                    .client_mut(client)
                    .unwrap()
                    .tty_mut();
                tty.set_last_mouse_pane(id);
                tty.set_drag_update(Some(cmd_split_window_mouse_resize));
            });

            // When
            cmd_split_window_mouse_resize(&core, client, &MouseEvent::default());

            // Then
            core.with_registry(|registry| {
                let pane = registry
                    .pane(pane)
                    .unwrap();
                assert_eq!((pane.size(), pane.position()), (size, position), "tiled pane was resized");
                assert!(
                    registry
                        .client(client)
                        .unwrap()
                        .tty()
                        .drag_update()
                        .is_none(),
                    "tiled drag stayed active"
                );
            });
        }

        /// Given a deleted drag pane, when the drag continues, then the callback is cleared.
        #[test]
        fn missing_panes_stop_floating_drags() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let client = crate::app::server_client::test_support::register_test_client(&core, b"split");
            core.with_registry_mut(|registry| {
                let tty = registry
                    .client_mut(client)
                    .unwrap()
                    .tty_mut();
                tty.set_last_mouse_pane(42);
                tty.set_drag_update(Some(cmd_split_window_mouse_resize));
            });
            let mouse = MouseEvent::default();
            // When
            cmd_split_window_mouse_resize(&core, client, &mouse);
            // Then
            assert!(
                core.with_registry(|registry| registry
                    .client(client)
                    .unwrap()
                    .tty()
                    .drag_update()
                    .is_none()),
                "missing pane kept a drag callback"
            );
        }
    }
}
