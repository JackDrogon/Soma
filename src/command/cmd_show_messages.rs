use crate::app::core::CoreState;
use crate::app::server::server_messages_newest_first;
use crate::mux::model::ClientKey;
use crate::platform::bytes::{c_string_bytes, try_build_bytes};
use nix::errno::Errno;
use std::ptr::NonNull;

use crate::command::cmd::{CmdFlow, CmdResult, Command};
pub use crate::format::FormatTree;
use crate::process::job::job_print_summary;
use crate::terminal::tty_term::{TERM_CAPABILITY_COUNT, TtyCode, tty_term_describe};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::CommandTargetSpec;

use crate::command::cmd::CmdEntryFlags;
pub const SHOW_MESSAGES_TEMPLATE: &[u8] = b"#{t/p:message_time}: #{message_text}";
pub static cmd_show_messages_entry: CommandEntry = CommandEntry {
    name: c"show-messages",
    alias: Some(c"showmsgs"),
    args: ArgumentParseSpec {
        template: c"JTt:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-JT] [-t target-client]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK
        .union(CmdEntryFlags::CLIENT_T_FLAG)
        .union(CmdEntryFlags::CLIENT_CAN_FAIL),
    exec: cmd_show_messages_exec,
};
type TerminalSnapshot = Vec<Vec<u8>>;

// Terminal creation order differs from client registration order; addresses only identify owned terms.
fn terminal_snapshots(core: &CoreState, only: Option<ClientKey>) -> Vec<TerminalSnapshot> {
    let terms = core.terms_newest_first();
    core.with_registry(|registry| {
        let only = only.filter(|&key| {
            registry
                .client(key)
                .is_some()
        });
        let clients = registry.client_keys();
        let mut snapshots = Vec::with_capacity(terms.len());
        for address in terms {
            let owner = clients
                .iter()
                .find_map(|&key| {
                    let client = registry.client(key)?;
                    let term = client
                        .tty
                        .term
                        .as_deref()?;
                    (NonNull::from(term) == address).then_some((key, client, term))
                });
            let Some((key, client, term)) = owner else { continue };
            if only.is_some_and(|only| only != key) {
                continue;
            }
            let flags = term.flags;
            let header = match try_build_bytes(|message| {
                write!(message, "Terminal {}: ", snapshots.len());
                message.bytes(&term.name);
                message.bytes(b" for ");
                message.bytes(client.name());
                write!(message, ", flags=0x{:x}:", flags.bits());
            }) {
                Ok(header) => header,
                Err(_) => crate::fatal!(Errno::ENOMEM, "xvasprintf"),
            };
            let mut lines = Vec::with_capacity(TERM_CAPABILITY_COUNT + 1);
            lines.push(header);
            for code in 0..TERM_CAPABILITY_COUNT as u32 {
                lines.push(tty_term_describe(term, TtyCode(code)));
            }
            snapshots.push(lines);
        }
        snapshots
    })
}

fn cmd_show_messages_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let mut done = false;
    let mut blank = 0;
    if arguments.flag_count(b'T') != 0 {
        let only = if arguments.flag_count(b't') != 0 {
            ctx.target_client_key()
        } else {
            None
        };
        let terminals = terminal_snapshots(ctx.core(), only);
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
        job_print_summary(ctx.io(), item, blank);
        done = true;
    }
    if done {
        return Ok(CmdFlow::Normal);
    }
    let mut tree = FormatTree::from_target(ctx.core(), ctx.item_id());
    // Formatting may run callbacks, so iterate an owned snapshot without borrowing server state.
    for message in server_messages_newest_first(ctx.core()) {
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
                .tv_sec,
        );
        let expanded = tree.expand(SHOW_MESSAGES_TEMPLATE);
        ctx.print_data(&expanded);
    }
    Ok(CmdFlow::Normal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::input::test_support::PaneFixture;
    use crate::terminal::tty_term::tty_term_create;
    use bstr::BString;

    /// Given two clients and an unowned term, when listed, then owned terms follow creation order and target keys.
    #[test]
    fn terminals_are_listed_newest_first() {
        // Given
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(2);
        let core = fixture.core();
        let clients = core.with_registry(|registry| registry.client_keys());
        let first = clients[0];
        let second = clients[1];
        let capabilities = [BString::from(b"clear=clear"), BString::from(b"cup=cursor")];
        for (key, name) in [(first, b"first\xff".as_slice()), (second, b"second\xfe")] {
            let term = tty_term_create(core, key, name, &capabilities).expect("usable terminal snapshot");
            core.with_registry_mut(|registry| {
                let client = registry
                    .client_mut(key)
                    .unwrap();
                client.name = Some(name.into());
                client
                    .tty
                    .term = Some(term);
            });
        }
        let _unowned = tty_term_create(core, first, b"unowned", &capabilities).expect("unowned terminal");

        // When
        let all = terminal_snapshots(core, None);
        let filtered = terminal_snapshots(core, Some(first));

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
        let code = TtyCode::TTYC_CLEAR.0 as usize;
        let expected = format!("{code:4}: clear: (string) clear");
        assert_eq!(filtered[0][code + 1], expected.as_bytes(), "capability description bytes");
    }
}
