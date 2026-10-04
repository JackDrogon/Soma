use crate::app::server_actions::ServerActions;
use crate::app::tmux::{check_name, clean_name};
use crate::command::arguments::Args;
use crate::command::cmd::{CmdEntryFlags, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::CmdCtx;
use crate::config::options::OptionOwner;
use crate::error::{Error, MuxError, WinLinkIndexFormat};
use crate::events::{Events, Notification, NotificationData};
use crate::format::FormatTree;
use crate::mux::layout::{
    PaneBorderLines, layout_close_pane, layout_fix_panes, layout_floating_args_parse, layout_init,
    layout_remove_tile,
};
use crate::mux::window::{PaneFlags, WindowFlags, window_fire_pane_moved};
use crate::ui::window_border::WindowBorder;
use bstr::BString;
use std::ffi::CStr;
use std::mem;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

pub const BREAK_PANE_TEMPLATE: &CStr = c"#{session_name}:#{window_index}.#{pane_index}";
pub static CMD_BREAK_PANE_ENTRY: CommandEntry = CommandEntry {
    name: c"break-pane",
    alias: Some(c"breakp"),
    args: ArgumentParseSpec {
        template: c"abdPF:n:s:t:Wx:X:y:Y:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-abdPW] [-F format] [-n window-name] [-s src-pane] [-t dst-window] [-x width] [-y height] [-X x-position] [-Y y-position]",
    source: CommandTargetSpec {
        flag: Some(b's'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::WINDOW_INDEX,
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_break_pane_exec,
};
fn cmd_break_pane_float(ctx: &CmdCtx<'_, '_>, arguments: &Args) -> CmdResult {
    let core = ctx.core();
    let source = ctx.source();
    let window_key = source
        .window_key()
        .expect("floating window key");
    let pane_key = source
        .pane_key()
        .expect("floating pane key");
    let lines = PaneBorderLines::from_option(
        core.options(OptionOwner::Window(window_key))
            .number(b"pane-border-lines"),
    );
    let geometry = core.with_registry(|registry| {
        let window = source
            .window_in(registry)
            .expect("floating window must be live");
        let pane = source
            .pane_in(registry)
            .expect("floating pane must be live");
        if pane.is_floating(window.layout()) {
            return Err(Error::from(MuxError::PaneAlreadyFloating));
        }
        // A zoom hides every other pane's layout cell, so the cell is only read after this check.
        if window
            .flags()
            .contains(WindowFlags::ZOOMED)
        {
            return Err(Error::from(MuxError::LayoutFloatZoomed));
        }
        let cell = pane
            .layout_cell()
            .expect("pane must have a layout cell");
        Ok((
            cell,
            window
                .layout()
                .floating_geometry(cell),
        ))
    });
    let (cell, floating_geometry) = match geometry {
        Ok(geometry) => geometry,
        Err(error) => {
            ctx.report(&error);
            return Err(error);
        }
    };
    let floating_geometry =
        match layout_floating_args_parse(core, ctx.item_id(), arguments, lines, window_key, floating_geometry) {
            Ok(geometry) => geometry,
            Err(cause) => {
                let error = Error::from(MuxError::LayoutFloat {
                    cause: Box::new(cause),
                });
                ctx.report(&error);
                return Err(error);
            }
        };
    core.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("floating window must be live");
        window
            .layout_mut()
            .set_floating_geometry(cell, floating_geometry);
    });
    layout_remove_tile(core, window_key, cell);
    core.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("floating window must be live");
        window
            .layout_mut()
            .set_geometry(cell, floating_geometry);
        window
            .layout_mut()
            .set_floating(cell, true);
        window.move_pane_in_z_order(pane_key, 0);
    });
    if arguments.flag_count(b'd') == 0 {
        core.windows()
            .set_active_pane(window_key, pane_key, true);
    }
    core.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("floating window must be live");
        window.fix_layout_offsets();
    });
    layout_fix_panes(core, window_key, None);
    Events::new(core).fire(Notification::WindowLayoutChanged(NotificationData::for_window(core, window_key)));
    ServerActions::new(core).redraw_window(window_key);
    Ok(CmdFlow::Normal)
}
fn cmd_break_pane_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let core = ctx.core();
    let actions = ServerActions::new(core);
    let arguments = command.args();
    let mut current = ctx.current_target();
    let target = ctx.target();
    let source = ctx.source();
    let target_client = ctx.target_client_key();
    let source_session = source
        .session_key()
        .expect("source session key");
    let destination_session = target
        .session_key()
        .expect("destination session key");
    let source_link = source
        .winlink_key()
        .expect("source link key");
    let source_window = source
        .window_key()
        .expect("source window key");
    let pane_key = source
        .pane_key()
        .expect("source pane key");
    let mut index = target.index();
    let name = arguments.get(b'n');
    let detached = arguments.flag_count(b'd') != 0;
    let (old_index, modal) = core.with_registry(|registry| {
        let winlink = source
            .winlink_in(registry)
            .expect("source link must be live");
        let window = source
            .window_in(registry)
            .expect("source window must be live");
        (winlink.index(), window.modal_key() == Some(pane_key))
    });
    if modal {
        let error = Error::from(MuxError::PaneModal);
        ctx.report(&error);
        return Err(error);
    }
    if arguments.flag_count(b'W') != 0 {
        return cmd_break_pane_float(ctx, arguments);
    }
    if let Some(name) = name
        && !check_name(name)
    {
        let error = Error::from(MuxError::WindowNameInvalid {
            name: BString::from(name),
        });
        ctx.report(&error);
        return Err(error);
    }
    let before = arguments.flag_count(b'b') != 0;
    if arguments.flag_count(b'a') != 0 || before {
        let link = match target.winlink_key() {
            Some(key) => Some(key),
            None => core.with_registry(|registry| {
                target
                    .session_in(registry)
                    .expect("destination session must be live")
                    .current_key()
            }),
        };
        // tmux fails these two without a message.
        let link = link.ok_or_else(|| Error::from(MuxError::WinLinkMissing))?;
        index = Some(
            core.with_registry_mut(|registry| {
                registry
                    .winlinks_mut()
                    .shuffle_winlinks_up(destination_session, link, before)
            })
            .ok_or_else(|| Error::from(MuxError::WinLinkShuffleFull))?,
        );
    }
    actions.unzoom_window(source_window);
    let pane_count = core.with_registry(|registry| {
        let window = registry
            .window_storage(source_window)
            .expect("source window disappeared");
        window.count_panes(registry, true)
    });

    // A lone pane moves its existing window; otherwise transfer it into a new window.
    let destination_link = if pane_count == 1 {
        if let Err(cause) =
            actions.link_window(source_session, source_link, destination_session, index, false, !detached)
        {
            ctx.report(&cause);
            return Err(cause);
        }
        if let Some(name) = name {
            core.windows()
                .set_name(source_window, name, false);
            core.with_registry_mut(|registry| {
                let window = registry
                    .window_storage_mut(source_window)
                    .expect("linked window disappeared");
                window
                    .options_mut()
                    .set_number(b"automatic-rename", 0);
            });
        }
        actions.unlink_window(source_session, source_link);
        let (link, destination_index) = core
            .with_registry(|registry| {
                let session = registry
                    .session(destination_session)
                    .expect("destination session disappeared");
                let link = registry
                    .winlinks()
                    .winlink_by_window(session.windows(), source_window)?;
                let winlink = registry
                    .winlink(link)
                    .expect("destination link disappeared");
                Some((link, winlink.index()))
            })
            .ok_or_else(|| Error::from(MuxError::WinLinkMissing))?;
        window_fire_pane_moved(core, pane_key, source_window, old_index, source_window, destination_index);
        link
    } else {
        if let Some(index) = index {
            let index_in_use = core.with_registry(|registry| {
                let session = registry
                    .session(destination_session)
                    .expect("destination session disappeared");
                session
                    .winlink_at_index(index)
                    .is_some()
            });
            if index_in_use {
                let error = Error::from(MuxError::WinLinkIndexInUse {
                    index,
                    format: WinLinkIndexFormat::Label,
                });
                ctx.report(&error);
                return Err(error);
            }
        }
        let (pane_id, previous_key, next_key) = core.with_registry_mut(|registry| {
            let pane_id = registry
                .pane(pane_key)
                .expect("source pane disappeared")
                .id();
            let window = registry
                .window_storage_mut(source_window)
                .expect("source window disappeared");
            let previous = window.ordered_pane_neighbor(window.panes(), pane_key, false);
            let next = window.ordered_pane_neighbor(window.panes(), pane_key, true);
            window.remove_pane_order(pane_key);
            (pane_id, previous, next)
        });
        ServerActions::new(core).remove_pane(pane_id);
        core.windows()
            .lose_pane(source_window, pane_key, previous_key, next_key);
        layout_close_pane(core, pane_key);
        let (size, pixels) = core.with_registry(|registry| {
            let window = registry
                .window_storage(source_window)
                .expect("source window disappeared");
            (window.size(), window.pixels())
        });
        let window_key = core
            .windows()
            .create_window(size.width, size.height, pixels.width, pixels.height);
        core.with_registry_mut(|registry| {
            registry
                .pane_mut(pane_key)
                .expect("source pane disappeared")
                .move_to_window(window_key);
        });
        core.windows()
            .retain_window(window_key, b"cmd_break_pane_exec");
        core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane_key)
                .expect("source pane disappeared");
            pane.insert_flags(PaneFlags::STYLECHANGED | PaneFlags::THEMECHANGED);
            let window = registry
                .window_mut(window_key)
                .expect("new window disappeared");
            window.insert_pane_at(0, 0, pane_key);
            window.set_active(Some(pane_key));
            window.set_latest_client(target_client);
            if let Some(name) = name {
                window.rename(
                    clean_name(core.utf8(), name, false).expect("validated window name must be cleanable"),
                );
                window
                    .options_mut()
                    .set_number(b"automatic-rename", 0);
            }
        });
        if name.is_none() {
            let default_name = core
                .windows()
                .default_name(window_key);
            core.with_registry_mut(|registry| {
                registry
                    .window_mut(window_key)
                    .expect("new window disappeared")
                    .rename(default_name);
            });
        }
        WindowBorder::new(core).set_fill_cells(window_key);
        let attach_index = match index {
            Some(index) => index,
            None => {
                (-1 - core
                    .options(OptionOwner::Session(destination_session))
                    .number(b"base-index")) as i32
            }
        };
        let link = core
            .sessions()
            .attach(destination_session, window_key, attach_index)
            .expect("validated destination index must accept the new window");
        layout_init(core, window_key, pane_key);

        // Option reads have no callbacks, so the palette can be moved out while preserving application overrides.
        let mut palette = core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane_key)
                .expect("source pane disappeared");
            pane.insert_flags(PaneFlags::CHANGED);
            mem::take(pane.colour_palette_mut())
        });
        palette.update_from_options(core, OptionOwner::Pane(pane_key));
        core.with_registry_mut(|registry| {
            *registry
                .pane_mut(pane_key)
                .expect("source pane disappeared")
                .colour_palette_mut() = palette;
        });
        core.windows()
            .release_window(window_key, b"cmd_break_pane_exec");
        Events::new(core).fire(Notification::WindowCreated(NotificationData::for_window(core, window_key)));
        let destination_index = core.with_registry(|registry| {
            registry
                .winlink(link)
                .expect("destination link disappeared")
                .index()
        });
        window_fire_pane_moved(core, pane_key, source_window, old_index, window_key, destination_index);
        if !detached {
            let destination_index = core.with_registry(|registry| {
                registry
                    .winlink(link)
                    .expect("destination link disappeared")
                    .index()
            });
            core.sessions()
                .select(destination_session, destination_index);
            current.fill_from_session(core, destination_session, FindFlags::empty());
            ctx.set_current_target(current);
        }
        actions.redraw_session(source_session);
        if source_session != destination_session {
            actions.redraw_session(destination_session);
        }
        actions.status_session_group(source_session);
        if source_session != destination_session {
            actions.status_session_group(destination_session);
        }
        link
    };
    if arguments.flag_count(b'P') != 0 {
        let template = arguments
            .get(b'F')
            .map_or(BREAK_PANE_TEMPLATE.to_bytes(), AsRef::as_ref);
        let expanded = FormatTree::expand_single(
            core,
            ctx.item_id(),
            template,
            target_client,
            Some(destination_session),
            Some(destination_link),
            Some(pane_key),
        );
        ctx.print_data(&expanded);
    }
    Ok(CmdFlow::Normal)
}
