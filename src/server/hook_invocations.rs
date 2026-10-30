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

#[cfg(test)]
mod tests {
    mod explicit_run {
        use crate::config::options::OptionOwner;
        use crate::events::hooks::{HookMonitor, Hooks};
        use crate::events::monitor::MonitorRef;
        use crate::server::test_support as S;

        /// Given a named hook, when explicitly run with a NUL suffix, then only that hook records one fire.
        #[test]
        fn named_run_records_a_fire_without_creating_monitor_statistics() {
            crate::runtime::test_support::run_local(|| async {
                // Given
                let fixture = S::ServerFixture::new();
                let server = fixture.borrow();
                crate::config::test_support::install_non_command_defaults(
                    server
                        .mux()
                        .globals(),
                );
                let globals = server
                    .mux()
                    .globals();
                globals
                    .global_session_options()
                    .borrow_mut()
                    .set_string(b"@run", b"display-message pinned", false);
                let item = server
                    .clients()
                    .admission()
                    .append(
                        None,
                        crate::queue::cmdq_get_command(
                            crate::queue::test_support::empty_command_list(
                                server
                                    .clients()
                                    .queue()
                                    .list_groups(),
                                server
                                    .mux()
                                    .widths(),
                            ),
                            None,
                        ),
                    );

                // When
                if let Some(invocation) = Hooks::new(server.events()).run(item, b"@run\0ignored") {
                    crate::server::hook_invocations::execute(server, invocation);
                }

                // Then
                server
                    .formats()
                    .options(OptionOwner::GlobalSession)
                    .with_entry(b"@run", |option| {
                        let option = option.expect("named hook still exists");
                        let monitor = option
                            .monitor()
                            .and_then(|monitor| {
                                HookMonitor::new(
                                    server
                                        .events()
                                        .hook_monitors(),
                                    monitor,
                                )?
                                .key()
                            })
                            .map(|key| {
                                MonitorRef::new(
                                    server
                                        .events()
                                        .monitors(),
                                    key,
                                )
                            });
                        assert_eq!(option.fire_count(), 1, "explicit hook did not fire once");
                        assert_eq!(
                            monitor.map_or(0, |monitor| monitor.fire_count(option.name())),
                            0,
                            "ordinary hook gained monitor count"
                        );
                        assert_eq!(
                            monitor.map_or(0, |monitor| monitor.fire_time(option.name())),
                            0,
                            "ordinary hook gained monitor time"
                        );
                    });
                // Queue ownership requires discarding the origin and inserted commands before fixture cleanup.
                crate::queue::test_support::discard_global_queue(
                    server
                        .clients()
                        .queue(),
                );
            })
            .expect("role runtime starts");
        }
    }
}
