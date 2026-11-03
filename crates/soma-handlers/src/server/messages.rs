use soma_client::client_registry::ClientRegistry;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_command::queue::queues::CommandQueues;
use soma_error::error::bytes::build_bytes;
use soma_format::format_tree::FormatTree;
use soma_id::model_key::ClientKey;
use soma_id::queue_item::QueueFlow;
use soma_job::job_registry::job_summaries;
use soma_language::command::Command;
use soma_text::c_string::c_string_bytes;
use soma_tty::term::{TERM_CAPABILITY_COUNT, TtyCode};
use soma_tty::term_id::TermId;

pub(crate) const SHOW_MESSAGES_TEMPLATE: &[u8] = b"#{t/p:message_time}: #{message_text}";
pub(crate) const CMD_SHOW_MESSAGES_EXEC: CmdExec = cmd_show_messages_exec;
/// Owned terminal diagnostic lines: a header followed by capability descriptions, safe to print
/// after releasing the registry borrow that located the terminal's client owner.
type TerminalSnapshot = Vec<Vec<u8>>;

/// Captures terminal descriptions newest-first, optionally restricted to a live client.
/// Orphan terminal registrations are skipped; an absent client filter falls back to all owned terminals.
// Terminal creation order differs from client registration order; the list's IDs only identify owned terms.
fn terminal_snapshots(
    terms: &[TermId],
    clients: &ClientRegistry,
    only: Option<ClientKey>,
) -> Vec<TerminalSnapshot> {
    let only = only.filter(|&key| {
        clients
            .client(key)
            .is_some()
    });
    let client_keys = clients.client_keys();
    let mut snapshots = Vec::with_capacity(terms.len());
    for &registered in terms {
        let owner = client_keys
            .iter()
            .find_map(|&key| {
                let client = clients.client(key)?;
                let tty = client.tty();
                if !tty.has_term() {
                    return None;
                }
                let term = tty.term();
                (term.term_id() == Some(registered)).then_some((key, client, term))
            });
        let Some((key, client, term)) = owner else { continue };
        if only.is_some_and(|only| only != key) {
            continue;
        }
        let flags = term.flags();
        let header = build_bytes(|message| {
            write!(message, "Terminal {}: ", snapshots.len());
            message.bytes(term.name());
            message.bytes(b" for ");
            message.bytes(client.name());
            write!(message, ", flags=0x{:x}:", flags.bits());
        });
        let mut lines = Vec::with_capacity(TERM_CAPABILITY_COUNT + 1);
        lines.push(header);
        lines.extend(TtyCode::all().map(|code| term.describe(code)));
        snapshots.push(lines);
    }
    snapshots
}

/// Executes `show-messages`, port of `cmd_show_messages_exec()` in `cmd-show-messages.c`.
/// Prints terminal diagnostics (`-T`, optionally `-t`) and/or jobs (`-J`), otherwise formats a newest-first
/// owned message-log snapshot so expansion/output can re-enter server state without a storage borrow.
fn cmd_show_messages_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let mut done = false;
    let mut blank = 0;
    if arguments.flag_count(b'T') != 0 {
        let only = if arguments.flag_count(b't') != 0 {
            ctx.target_client_key()
        } else {
            None
        };
        let terms = command_pack
            .clients()
            .tty()
            .terms_newest_first();
        let terminals = command_pack
            .clients()
            .with_clients(|clients| terminal_snapshots(&terms, clients, only));
        for terminal in &terminals {
            for line in terminal {
                ctx.print_data(c_string_bytes(line));
            }
        }
        blank = i32::from(!terminals.is_empty());
        done = true;
    }
    if arguments.flag_count(b'J') != 0 {
        let item = ctx.item_id();
        // Upstream `job_print_summary()`: a blank separator only when jobs exist; absent fd/PID print -1.
        let lines: Vec<Vec<u8>> = ctx
            .io()
            .with_jobs(|jobs| {
                job_summaries(jobs)
                    .enumerate()
                    .map(|(number, job)| {
                        let descriptor = job
                            .descriptor
                            .unwrap_or(-1);
                        let pid = job
                            .pid
                            .map_or(-1, i64::from);
                        let status = job.status;
                        build_bytes(|message| {
                            write!(message, "Job {number}: ");
                            message.bytes(job.command);
                            write!(message, " [fd={descriptor}, pid={pid}, status={status}]");
                        })
                    })
                    .collect()
            });
        if blank != 0 && !lines.is_empty() {
            CommandQueues::new(command_pack)
                .item(item)
                .print_data(b"");
        }
        for line in &lines {
            CommandQueues::new(command_pack)
                .item(item)
                .print_data(c_string_bytes(line));
        }
        done = true;
    }
    if done {
        return Ok(QueueFlow::Normal);
    }
    let mut tree = FormatTree::from_target(command_pack.formats(), ctx.item_id());
    // Formatting may run callbacks, so iterate an owned snapshot without borrowing the log.
    let messages = command_pack
        .ui()
        .message_log()
        .newest_first();
    for message in messages {
        tree.add(b"message_text", |value| {
            value.bytes(
                message
                    .text
                    .as_slice(),
            )
        });
        tree.add(b"message_number", |value| write!(value, "{}", message.number));
        tree.add_time(
            b"message_time",
            message
                .time
                .as_second(),
        );
        let expanded = tree.expand(SHOW_MESSAGES_TEMPLATE);
        ctx.print_data(&expanded);
    }
    Ok(QueueFlow::Normal)
}

#[cfg(test)]
mod tests {
    use bstr::BString;
    use soma_tty::client_terminal::ClientTerminal;
    use soma_tty::term::{TermDiscoveryInput, tty_term_create};

    use super::*;
    use crate::test_fixtures::root::PaneFixture;
    use crate::test_fixtures::root::clients::register_test_client;

    /// Given two clients and an unowned term, when listed, then owned terms follow creation order and target keys.
    #[test]
    fn terminals_are_listed_newest_first() {
        use soma_runtime::runtime_startup;
        // Given
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(0);
        let core = fixture.core();
        let clients = core.client_borrow();
        let first = register_test_client(core, b"first\xff");
        let second = register_test_client(core, b"second\xfe");
        let capabilities = [BString::from(b"clear=clear"), BString::from(b"cup=cursor")];
        for (key, name) in [(first, b"first\xff".as_slice()), (second, b"second\xfe")] {
            let term = tty_term_create(
                clients.tty(),
                &mut ClientTerminal::new(),
                TermDiscoveryInput {
                    client_name: name,
                    name,
                    capabilities: &capabilities,
                    colorterm: None,
                    configured_features: Vec::new(),
                    overrides: Vec::new(),
                },
            )
            .term
            .expect("usable terminal snapshot");
            clients.with_clients_mut(|clients| {
                let client = clients
                    .client_mut(key)
                    .unwrap();
                client
                    .tty_mut()
                    .install_term(term);
            });
        }
        let _unowned = tty_term_create(
            clients.tty(),
            &mut ClientTerminal::new(),
            TermDiscoveryInput {
                client_name: b"first\xff",
                name: b"unowned",
                capabilities: &capabilities,
                colorterm: None,
                configured_features: Vec::new(),
                overrides: Vec::new(),
            },
        )
        .term
        .expect("unowned terminal");

        // When
        let terms = clients
            .tty()
            .terms_newest_first();
        let all = clients.with_clients(|clients| terminal_snapshots(&terms, clients, None));
        let terms = clients
            .tty()
            .terms_newest_first();
        let filtered = clients.with_clients(|clients| terminal_snapshots(&terms, clients, Some(first)));

        // Then
        let headers: Vec<_> = all
            .iter()
            .map(|terminal| terminal[0].as_slice())
            .collect();
        assert_eq!(
            headers,
            [
                b"Terminal 0: second\xfe for second\xfe, flags=0x2:".as_slice(),
                b"Terminal 1: first\xff for first\xff, flags=0x2:",
            ],
            "newest owned terminal first"
        );
        assert!(all[0][0].ends_with(b" for second\xfe, flags=0x2:"), "raw client name");
        assert_eq!(all[0].len(), TERM_CAPABILITY_COUNT + 1, "header and all capability codes retained");
        assert!(all[0][0].ends_with(b"flags=0x2:"), "missing am sets NO_AM");
        assert_eq!(filtered.len(), 1, "target key selects one terminal");
        assert!(filtered[0][0].starts_with(b"Terminal 0: first\xff for "), "target terminal name");
        assert!(filtered[0][0].ends_with(b" for first\xff, flags=0x2:"), "target client name");
        let code = TtyCode::TTYC_CLEAR.index();
        let expected = format!("{code:4}: clear: (string) clear");
        assert_eq!(filtered[0][code + 1], expected.as_bytes(), "capability description bytes");

        // FNV-1a pins the independently verified listing without duplicating its capability table.
        let descriptions = &filtered[0][1..];
        assert_eq!(descriptions.len(), 236, "fixed terminal capability list");
        let mut digest = 0xcbf29ce484222325_u64;
        for line in descriptions {
            for &byte in line
                .iter()
                .chain(b"\n")
            {
                digest ^= u64::from(byte);
                digest = digest.wrapping_mul(0x100000001b3);
            }
        }
        assert_eq!(digest, 0x3cf1bb7a469f0171, "all show-messages -T capability bytes and ordering");
    }
}
