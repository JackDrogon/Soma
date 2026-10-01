use std::ptr;

use crate::app::server_actions::ServerActions;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_find::find_target_bytes;
use crate::config::options::{OptionOwner, number as option_number};
use crate::mux::resize::recalculate_sizes;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
pub static cmd_move_window_entry: CommandEntry = CommandEntry {
    name: c"move-window",
    alias: Some(c"movew"),
    args: ArgumentParseSpec {
        template: c"abdkrs:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-abdkr] [-s src-window] [-t dst-window]",
    source: CommandTargetSpec {
        flag: Some(b's'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::empty(),
    exec: cmd_move_window_exec,
};
pub static cmd_link_window_entry: CommandEntry = CommandEntry {
    name: c"link-window",
    alias: Some(c"linkw"),
    args: ArgumentParseSpec {
        template: c"abdks:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-abdk] [-s src-window] [-t dst-window]",
    source: CommandTargetSpec {
        flag: Some(b's'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::empty(),
    exec: cmd_move_window_exec,
};
fn cmd_move_window_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let source = ctx.source();
    let current = ctx.current_target();
    let target_flag = arguments.get(b't');
    let find_target = |kind, flags| {
        find_target_bytes(ctx.core(), ctx.item_id(), current, target_flag.map(AsRef::as_ref), kind, flags)
    };
    if arguments.flag_count(b'r') != 0 {
        let target = find_target(TargetKind::Session, FindFlags::QUIET)?;
        ctx.core()
            .sessions()
            .renumber_windows(
                target
                    .session_key()
                    .expect("resolved target has a session"),
            );
        recalculate_sizes(ctx.core());
        ServerActions::new(ctx.core()).status_session(
            target
                .session_key()
                .expect("target session key"),
        );
        return Ok(CmdFlow::Normal);
    }
    let target = find_target(TargetKind::Window, FindFlags::WINDOW_INDEX)?;
    let source_session = source
        .session_key()
        .expect("source session key");
    let destination_session = target
        .session_key()
        .expect("destination session key");
    let mut index = target.index;
    let before = arguments.flag_count(b'b') != 0;
    if arguments.flag_count(b'a') != 0 || before {
        let link = match target.winlink_key() {
            Some(key) => Some(key),
            None => ctx
                .core()
                .with_registry(|registry| {
                    registry
                        .session(destination_session)
                        .expect("destination session is live")
                        .current_key()
                }),
        };
        index = match link {
            Some(link) => ctx
                .core()
                .with_registry_mut(|registry| {
                    registry
                        .winlinks_mut()
                        .shuffle_winlinks_up(
                            target
                                .session_key()
                                .expect("destination session key"),
                            link,
                            before,
                        )
                })
                .unwrap_or(-1),
            None => -1,
        };
        if index == -1 {
            return Err(CmdError);
        }
    }
    let destination_index = (index != -1).then_some(index);
    if let Err(cause) = ServerActions::new(ctx.core()).link_window(
        source
            .session_key()
            .expect("source session key"),
        source
            .winlink_key()
            .expect("source link key"),
        target
            .session_key()
            .expect("destination session key"),
        destination_index,
        arguments.flag_count(b'k') != 0,
        arguments.flag_count(b'd') == 0,
    ) {
        ctx.error_fmt(|message| message.bytes(&cause));
        return Err(CmdError);
    }
    if ptr::eq(command.entry(), &cmd_move_window_entry) {
        ServerActions::new(ctx.core()).unlink_window(
            source
                .session_key()
                .expect("source session key"),
            source
                .winlink_key()
                .expect("source link key"),
        );
    }
    if arguments.flag_count(b's') == 0
        && option_number(ctx.core(), OptionOwner::Session(source_session), b"renumber-windows") != 0
    {
        ctx.core()
            .sessions()
            .renumber_windows(
                source
                    .session_key()
                    .expect("resolved source has a session"),
            );
    }
    recalculate_sizes(ctx.core());
    Ok(CmdFlow::Normal)
}
