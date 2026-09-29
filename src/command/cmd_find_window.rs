use crate::command::arguments::{ArgValue, Args};
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdFlow, CmdResult, Command};
pub use crate::mux::window::Pane;
use crate::mux::window::window_pane_set_mode;
use crate::platform::bytes::build_c_string_or_fatal;
use std::ptr;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};
use crate::ui::window_tree::window_tree_mode;

use crate::command::cmd::CmdEntryFlags;
pub static cmd_find_window_entry: CommandEntry = CommandEntry {
    name: c"find-window",
    alias: Some(c"findw"),
    args: ArgumentParseSpec {
        template: c"CiNrt:TZ",
        lower: 1,
        upper: 1,
        cb: None,
    },
    usage: c"[-CiNrTZ] [-t target-pane] match-string",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_find_window_exec,
};
unsafe fn cmd_find_window_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    // SAFETY: command arguments remain alive and immutable for this synchronous handler.
    let arguments = &*cmd_get_args((&raw const *command).cast_mut());
    let target = ctx.target();
    let mut wp: *mut Pane = target.pane();
    let search = arguments
        .string(0)
        .expect("find-window requires one argument");
    let mut suffix = "";
    let mut star = "*";
    let mut content = arguments.flag_count(b'C') != 0;
    let mut name = arguments.flag_count(b'N') != 0;
    let mut title = arguments.flag_count(b'T') != 0;
    if arguments.flag_count(b'r') != 0 {
        star = "";
    }
    if arguments.flag_count(b'r') != 0 && arguments.flag_count(b'i') != 0 {
        suffix = "/ri";
    } else if arguments.flag_count(b'r') != 0 {
        suffix = "/r";
    } else if arguments.flag_count(b'i') != 0 {
        suffix = "/i";
    }
    // No field selected means search content, name and title, as the C command did.
    if !content && !name && !title {
        title = true;
        name = true;
        content = true;
    }
    // `%s` stopped at the first NUL; the C string builder does the same.
    let matched = build_c_string_or_fatal(|value| value.bytes(search));
    let matched = matched.as_bytes();
    // Two pieces wrap in `#{||:}`; three nest the last pair the same way.
    let filter = build_c_string_or_fatal(|out| {
        let count = u8::from(content) + u8::from(name) + u8::from(title);
        if count > 1 {
            out.bytes(b"#{||:");
        }
        let mut written = 0u8;
        if content {
            write!(out, "#{{C{suffix}:");
            out.bytes(matched);
            out.bytes(b"}");
            written += 1;
        }
        if name {
            if written != 0 {
                out.bytes(if count == 3 && written == 1 { b",#{||:" } else { b"," });
            }
            write!(out, "#{{m{suffix}:{star}");
            out.bytes(matched);
            write!(out, "{star},#{{window_name}}}}");
            written += 1;
        }
        if title {
            if written != 0 {
                out.bytes(b",");
            }
            write!(out, "#{{m{suffix}:{star}");
            out.bytes(matched);
            write!(out, "{star},#{{pane_title}}}}");
        }
        if count == 3 {
            out.bytes(b"}");
        }
        if count > 1 {
            out.bytes(b"}");
        }
    });
    let mut new_args = Args::default();
    if arguments.flag_count(b'Z') != 0 {
        new_args.set(b'Z', None, false);
    }
    new_args.set(b'f', Some(ArgValue::from(filter.as_c_str())), false);
    window_pane_set_mode(
        wp,
        ptr::null_mut(),
        &raw const window_tree_mode,
        Some(ctx.item_id()),
        target,
        &raw mut new_args,
    );
    Ok(CmdFlow::Normal)
}
