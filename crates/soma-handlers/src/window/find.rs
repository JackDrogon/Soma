use bstr::BString;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_error::error::sink_bytes::built_bytes;
use soma_id::queue_item::QueueFlow;
use soma_interaction::mode::entry::ModeEntry;
use soma_language::arg_value::ArgValue;
use soma_language::args::Args;
use soma_language::command::Command;
use soma_text::c_string::c_string_bytes;
use soma_ui::mode::tree::window_tree_mode_state::WINDOW_TREE_MODE;

pub(crate) const CMD_FIND_WINDOW_EXEC: CmdExec = cmd_find_window_exec;
/// Executes `find-window`, port of `cmd_find_window_exec()` in `cmd-find-window.c`.
/// Builds a tree-mode filter for content/name/title (`-C`/`-N`/`-T`, all by default), with `-r` regex,
/// `-i` case folding, and `-Z` zoom, then enters that mode in the resolved `-t` pane.
///
/// # Panics
/// Panics if argument validation or queue target resolution did not provide the search and pane.
/// # Errors
/// This handler always completes normally after installing the mode.
fn cmd_find_window_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let target = ctx.target();
    // Step 1: build the filter before entering tree mode, which consumes its argument snapshot.
    let filter = window_search_filter(arguments);
    let mut new_args = Args::default();
    if arguments.flag_count(b'Z') != 0 {
        new_args.set(b'Z', None, false);
    }
    new_args.set(b'f', Some(ArgValue::from(&filter)), false);
    // Step 2: install the mode only after all search arguments are owned.
    ModeEntry::new(ctx.command_borrow()).set_pane(
        target
            .pane_key()
            .expect("find-window target has a pane"),
        None,
        &WINDOW_TREE_MODE,
        Some(ctx.item_id()),
        Some(&target.snapshot()),
        Some(&mut new_args),
    );
    Ok(QueueFlow::Normal)
}

/// Builds the content/name/title filter from `cmd_find_window_exec()` without entering a mode.
/// Search bytes retain C-string truncation; the returned filter owns its bytes.
/// # Panics
/// Panics if the command parser did not supply the required search argument.
fn window_search_filter(arguments: &Args) -> BString {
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
    // `%s` stopped at the first NUL before the surrounding filter was appended.
    let matched = c_string_bytes(search);
    // Two pieces wrap in `#{||:}`; three nest the last pair the same way.
    built_bytes(|out| {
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
    })
}
