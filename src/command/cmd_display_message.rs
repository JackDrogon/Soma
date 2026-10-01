use std::ffi::CStr;

use bstr::BString;

use crate::app::server_client::server_client_print;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_find::cmd_find_best_client;
use crate::format::FormatContext;
use crate::format::FormatTree;
use crate::format::json;
use crate::mux::window::PaneInputRequest;
use crate::ui::status::status_message_set;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
pub use crate::platform::libc_bindings::UINT_MAX;

pub const FORMAT_VERBOSE: i32 = 0x8;
pub const FORMAT_NONE: i32 = 0;
pub const DISPLAY_MESSAGE_TEMPLATE: &CStr =
    c"[#{session_name}] #{window_index}:#{window_name}, current pane #{pane_index} - (%H:%M %d-%b-%y)";

pub static cmd_display_message_entry: CommandEntry = CommandEntry {
    name: c"display-message",
    alias: Some(c"display"),
    args: ArgumentParseSpec {
        template: c"aCc:d:jlINpt:F:v",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-aCIjlNpv] [-c target-client] [-d delay] [-F format] [-t target-pane] [message]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK
        .union(CmdEntryFlags::CLIENT_C_FLAG)
        .union(CmdEntryFlags::CLIENT_CAN_FAIL),
    exec: cmd_display_message_exec,
};
/// What C's `cmdq_print` printed for a format key with no value: the tree
/// passed NULL to `%s`, which this platform's `printf` renders as `(null)`. An
/// empty value is a value and stays empty.
const NO_VALUE_TEXT: &[u8] = b"(null)";

fn cmd_display_message_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    let arguments = command.args();
    let target = ctx.target();
    let target_client = ctx.target_client_key();
    let session = target.session_key();
    let mut delay: i32 = -1;
    let Nflag = arguments.flag_count(b'N') as i32;
    let Cflag = arguments.flag_count(b'C') as i32;
    let count = arguments.count();
    if arguments.flag_count(b'I') != 0 && arguments.flag_count(b'j') == 0 {
        let Some(pane) = target.pane_key() else {
            return Ok(CmdFlow::Normal);
        };
        return match PaneInputRequest::start(ctx.core(), pane, ctx.item_id()) {
            Err(cause) => {
                ctx.error_fmt(|message| message.bytes(cause.as_bytes()));
                Err(CmdError)
            }
            Ok(false) => Ok(CmdFlow::Normal),
            Ok(true) => Ok(CmdFlow::Wait),
        };
    }
    if arguments.flag_count(b'F') != 0 && count != 0 {
        ctx.error_fmt(|message| message.bytes(b"only one of -F or argument must be given"));
        return Err(CmdError);
    }
    if arguments.flag_count(b'd') != 0 {
        match arguments.number(b'd', 0, UINT_MAX as i64) {
            Ok(value) => delay = value as i32,
            Err(cause) => {
                ctx.error_fmt(|message| {
                    message.bytes(b"delay ");
                    message.bytes(cause);
                });
                return Err(CmdError);
            }
        }
    }
    let template: &[u8] = if count != 0 {
        arguments
            .string(0)
            .expect("one positional argument is present")
    } else {
        match arguments.get(b'F') {
            Some(template) => template,
            None if arguments.flag_count(b'j') != 0 => b"",
            None => DISPLAY_MESSAGE_TEMPLATE.to_bytes(),
        }
    };
    let target_matches = ctx
        .core()
        .with_registry(|registry| {
            target_client
                .and_then(|key| registry.client(key))
                .is_some_and(|client| client.session_key() == session)
        });
    let client = if target_matches {
        target_client
    } else if let Some(session) = session {
        cmd_find_best_client(ctx.core(), session)
    } else {
        None
    };
    let flags = if arguments.flag_count(b'v') != 0 {
        FORMAT_VERBOSE
    } else {
        0
    };
    let mut ft = FormatTree::new_for_keys(
        ctx.core(),
        FormatContext::Jobs,
        ctx.client_key(),
        ctx.item_id(),
        FORMAT_NONE,
        flags,
    );
    ft.defaults(client, target.session_key(), target.winlink_key(), target.pane_key());
    let tree = &mut *ft;
    if arguments.flag_count(b'a') != 0 && arguments.flag_count(b'j') == 0 {
        tree.each(|key, value| {
            ctx.print_fmt(|message| {
                message.bytes(key);
                message.bytes(b"=");
                message.bytes(match value {
                    Some(value) => value,
                    None => NO_VALUE_TEXT,
                });
            });
        });
        return Ok(CmdFlow::Normal);
    }
    let mut msg = if arguments.flag_count(b'l') != 0 {
        BString::from(template)
    } else {
        tree.expand_time(template)
    };
    if arguments.flag_count(b'j') != 0 {
        let node = match json::parse(&msg) {
            Ok(node) => node,
            Err(error) => {
                ctx.error_fmt(|message| message.bytes(&error));
                return Err(CmdError);
            }
        };
        msg = json::to_string(&node);
    }
    if ctx
        .client_key()
        .is_none()
    {
        ctx.error_fmt(|message| message.bytes(&msg));
    } else if arguments.flag_count(b'p') != 0 {
        ctx.print_data(&msg);
    } else if ctx
        .core()
        .with_registry(|registry| {
            target_client
                .and_then(|key| registry.client(key))
                .is_some_and(|client| {
                    client
                        .flags
                        .contains(crate::app::server_client::ClientFlags::CONTROL)
                })
        })
    {
        let mut output = b"%message ".to_vec();
        output.extend_from_slice(&msg);
        server_client_print(ctx.core(), target_client, false, &output);
    } else if target_client.is_some() {
        status_message_set(ctx.core(), target_client, delay, 0, Nflag, Cflag, |message| message.bytes(&msg));
    }
    Ok(CmdFlow::Normal)
}
