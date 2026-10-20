//! Immediate queue admission and error delivery for one prepared hook (tmux `hooks.c`).

use super::ServerBorrow;
use crate::events::hooks::{HookInvocation, HookStep};
use crate::kernel::error::{Error, Message};
use crate::kernel::queue_item::QueueItemId;
use crate::language::CmdListPrint;
use crate::platform::log::{LogBytes, log_get_level};
use crate::queue::{QueueItemKind, cmdq_get_command};
use std::rc::Rc;

/// Ports `hooks_insert()` insertion/reporting and `hooks_insert_one()` after synchronous hook parsing.
/// Each inserted tail becomes the next anchor; errors retain that anchor's client and command source.
pub fn execute(server: ServerBorrow<'_>, invocation: HookInvocation) {
    let clients = server.clients();
    let HookInvocation {
        mut anchor,
        state,
        steps,
    } = invocation;
    for step in steps {
        match step {
            HookStep::Insert(list) => {
                // Step 1: log and admit this list before advancing to the next ordered effect.
                if log_get_level() != 0 {
                    let formats = state.formats();
                    let name = formats
                        .get(b"hook".as_slice())
                        .expect("hook state has its name");
                    let printed = list.print(CmdListPrint::empty());
                    crate::log_debug!(
                        "hooks_insert_one: hook {} is: {}",
                        LogBytes::new(name),
                        LogBytes::new(&printed),
                    );
                }
                let batch = cmdq_get_command(list, Some(Rc::clone(&state)));
                anchor = Some(match anchor {
                    Some(anchor) => clients
                        .admission()
                        .insert_after(anchor, batch),
                    None => clients
                        .admission()
                        .append(None, batch),
                });
            }
            HookStep::Report(error) => report(server, anchor, &error),
        }
    }
}

/// Delivers `hooks_insert()` parse errors using the last inserted item's `cmdq_error()` provenance.
fn report(server: ServerBorrow<'_>, anchor: Option<QueueItemId>, error: &Error) {
    let clients = server.clients();
    // Step 1: keep the command alive beyond the queue-store borrow.
    let (client, command) = match anchor {
        Some(anchor) => clients
            .queue()
            .with_item(anchor, |item| {
                let command = match item.kind() {
                    QueueItemKind::Command {
                        list,
                        index,
                    } => Some((Rc::clone(list), *index)),
                    QueueItemKind::Continuation(_) => None,
                };
                (item.client(), command)
            }),
        None => (None, None),
    };
    // Step 2: report without a queue borrow, leaving the insertion anchor unchanged.
    let command = command
        .as_ref()
        .map(|(list, index)| &list.commands()[*index]);
    super::queue_reports::report_error(server, client, command, |message| error.write_message(message));
}
