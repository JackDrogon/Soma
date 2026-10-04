use crate::app::core::CoreState;
use crate::app::paste::{paste_free_bytes, paste_get, paste_get_top};
use crate::command::arguments::ArgumentParseSpec;
use crate::command::cmd::{
    CmdEntryFlags, CmdFlow, CmdResult, Command, CommandEntry, CommandTargetSpec, FindFlags, TargetKind,
};
use crate::error::{Error, MuxError, PasteBufferLookup, ServerError};
use crate::mux::model::PaneKey;
use crate::mux::window::PaneFlags;
use crate::platform::compat::vis::VisFlags;
use crate::terminal::screen::ScreenMode;
use bstr::BString;
use std::borrow::Cow;

pub static CMD_PASTE_BUFFER_ENTRY: CommandEntry = CommandEntry {
    name: c"paste-buffer",
    alias: Some(c"pasteb"),
    args: ArgumentParseSpec {
        template: c"db:prSs:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-dprS] [-s separator] [-b buffer-name] [-t target-pane]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_paste_buffer_exec,
};
fn write_paste_bytes(core: &CoreState, key: PaneKey, bytes: &[u8], literal: bool) {
    let bytes = if literal {
        Cow::Borrowed(bytes)
    } else {
        Cow::Owned(
            core.utf8()
                .strvis(bytes, VisFlags::SAFE | VisFlags::NOSLASH),
        )
    };
    core.with_registry_mut(|registry| {
        registry
            .pane_mut(key)
            .expect("paste pane disappeared")
            .write(&bytes);
    });
}
fn cmd_paste_buffer_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let core = ctx.core();
    let key = ctx
        .target()
        .pane_key()
        .expect("paste target has a pane");
    let (exited, flags) = core.with_registry(|registry| {
        let pane = registry
            .pane(key)
            .expect("paste pane disappeared");
        (pane.has_exited(), pane.flags())
    });
    if exited {
        let error = Error::from(MuxError::PaneExited);
        ctx.report(&error);
        return Err(error);
    }
    let buffer = match arguments.get(b'b') {
        None => paste_get_top(core),
        Some(buffer_name) => {
            let Some(buffer) = paste_get(core, buffer_name) else {
                let error = Error::from(ServerError::PasteBufferMissing {
                    lookup: PasteBufferLookup::Named(BString::from(buffer_name)),
                });
                ctx.report(&error);
                return Err(error);
            };
            Some(buffer)
        }
    };
    let Some(buffer) = buffer else {
        return Ok(CmdFlow::Normal);
    };
    if !flags.contains(PaneFlags::INPUTOFF) {
        let separator: &[u8] = match arguments.get(b's') {
            Some(value) => value,
            None if arguments.flag_count(b'r') != 0 => b"\n",
            None => b"\r",
        };
        let literal = arguments.flag_count(b'S') != 0;
        let bracket_paste = |marker: &[u8]| {
            if arguments.flag_count(b'p') != 0
                && core.with_registry(|registry| {
                    let mode = registry
                        .pane(key)
                        .expect("paste pane disappeared")
                        .with_screen(|screen| screen.mode());
                    mode.contains(ScreenMode::BRACKET_PASTE)
                })
            {
                write_paste_bytes(core, key, marker, true);
            }
        };
        bracket_paste(b"\x1B[200~");
        let data = buffer.data();
        for line in data.split_inclusive(|byte| *byte == b'\n') {
            let has_separator = line.ends_with(b"\n");
            let text = if has_separator { &line[..line.len() - 1] } else { line };
            write_paste_bytes(core, key, text, literal);
            if has_separator {
                write_paste_bytes(core, key, separator, true);
            }
        }
        bracket_paste(b"\x1B[201~");
    }
    if arguments.flag_count(b'd') != 0 {
        paste_free_bytes(core, buffer.name(), buffer.order());
    }
    Ok(CmdFlow::Normal)
}
