use std::ffi::CStr;

use bstr::BString;

use crate::app::server_actions::ServerActions;
use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::command::command_queues::CommandQueues;
use crate::command::target_finder::TargetFinder;
use crate::error::{CommandError, Error, NumberArgument};
use crate::format::FormatTree;
use crate::format::json;
use crate::format::{FormatContext, FormatFlags, FormatTag};
use crate::mux::window::PaneInputRequest;
use crate::ui::status::status_message_set;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;

pub const DISPLAY_MESSAGE_TEMPLATE: &CStr =
    c"[#{session_name}] #{window_index}:#{window_name}, current pane #{pane_index} - (%H:%M %d-%b-%y)";

pub static CMD_DISPLAY_MESSAGE_ENTRY: CommandEntry = CommandEntry {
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
    let mut delay = None;
    let ignore_keys = arguments.flag_count(b'N') != 0;
    let no_freeze = arguments.flag_count(b'C') != 0;
    let count = arguments.count();
    if arguments.flag_count(b'I') != 0 && arguments.flag_count(b'j') == 0 {
        let Some(pane) = target.pane_key() else {
            return Ok(CmdFlow::Normal);
        };
        return match PaneInputRequest::start(ctx.core(), pane, ctx.item_id()) {
            Err(cause) => {
                ctx.report(&cause);
                Err(cause)
            }
            Ok(false) => Ok(CmdFlow::Normal),
            Ok(true) => Ok(CmdFlow::Wait),
        };
    }
    if arguments.flag_count(b'F') != 0 && count != 0 {
        let error = Error::from(CommandError::ArgumentsFormatConflict);
        ctx.report(&error);
        return Err(error);
    }
    if arguments.flag_count(b'd') != 0 {
        match arguments.number(b'd', 0, i64::from(u32::MAX)) {
            Ok(value) => {
                let value = u32::try_from(value).expect("delay is bounded by UINT_MAX");
                // C converts -d through int: UINT_MAX selects display-time; other wrapped values stay negative.
                delay = (value != u32::MAX).then(|| i32::from_ne_bytes(value.to_ne_bytes()));
            }
            Err(refusal) => {
                let error = Error::from(CommandError::ArgumentsNumber {
                    argument: NumberArgument::Delay,
                    refusal,
                });
                ctx.report(&error);
                return Err(error);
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
        ctx.core()
            .with_registry(|registry| TargetFinder::new(registry).best_client(session))
    } else {
        None
    };
    let flags = if arguments.flag_count(b'v') != 0 {
        FormatFlags::VERBOSE
    } else {
        FormatFlags::empty()
    };
    let mut ft = FormatTree::new_for_keys(
        ctx.core(),
        FormatContext::Jobs,
        ctx.client_key(),
        ctx.item_id(),
        FormatTag::None,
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
                ctx.report(&error);
                return Err(error);
            }
        };
        msg = node.to_bytes();
    }
    if ctx
        .client_key()
        .is_none()
    {
        // Not a failure: without a client tmux sends the message down the error path (cmdq_error).
        CommandQueues::new(ctx.core()).report_error(None, Some(ctx.command()), |message| message.bytes(&msg));
    } else if arguments.flag_count(b'p') != 0 {
        ctx.print_data(&msg);
    } else if ctx
        .core()
        .with_registry(|registry| {
            target_client
                .and_then(|key| registry.client(key))
                .is_some_and(|client| {
                    client
                        .flags()
                        .contains(crate::app::server_client::ClientFlags::CONTROL)
                })
        })
    {
        let mut output = b"%message ".to_vec();
        output.extend_from_slice(&msg);
        ServerActions::new(ctx.core()).print_client(target_client, false, &output);
    } else if target_client.is_some() {
        status_message_set(ctx.core(), target_client, delay, false, ignore_keys, no_freeze, |message| {
            message.bytes(&msg)
        });
    }
    Ok(CmdFlow::Normal)
}

#[cfg(test)]
mod tests {
    use super::*;

    mod status_messages {
        use super::*;
        use crate::app::driver::{RoleDriver, run_role};
        use crate::app::server_client::{ClientFlags, test_support};
        use crate::command::arguments::{ArgString, ArgValue};
        use crate::command::cmd::CmdList;
        use crate::command::cmd::test_support::parse_command;
        use crate::command::cmd_queue::{QueueState, QueueStateFlags, cmdq_get_command, cmdq_next};
        use crate::command::command_queues::CommandQueues;
        use crate::config::options::{OPTIONS_TABLE, OptionScope};
        use crate::runtime::deadline::{DeadlineKind, DeadlineOwner};
        use crate::terminal::tty::TtyFlags;
        use std::rc::Rc;
        use std::time::Duration;

        /// Runs real display commands against an attached client with a distinctive session display-time.
        fn assert_message(command: &[u8], timer: Option<u64>, ignore_keys: bool, no_freeze: bool, seed: bool) {
            run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = RoleDriver::start(owner).unwrap();
                for definition in OPTIONS_TABLE {
                    if definition
                        .kind
                        .is_command()
                    {
                        continue;
                    }
                    let store = if definition
                        .scope
                        .contains(OptionScope::SERVER)
                    {
                        core.global_options()
                    } else if definition
                        .scope
                        .contains(OptionScope::SESSION)
                    {
                        core.global_session_options()
                    } else {
                        core.global_window_options()
                    };
                    store
                        .borrow_mut()
                        .set_default(core, definition);
                }
                let session = test_support::session(core, b"display");
                let window = core
                    .windows()
                    .create_window(80, 24, 0, 0);
                let pane = core
                    .panes()
                    .add(window, None, 0, Default::default());
                core.with_registry_mut(|registry| {
                    registry
                        .window_mut(window)
                        .unwrap()
                        .set_active(Some(pane))
                });
                crate::mux::layout::layout_init(core, window, pane);
                let link = core
                    .sessions()
                    .attach(session, window, 0)
                    .unwrap();
                core.with_registry_mut(|registry| {
                    let session = registry
                        .session_mut(session)
                        .unwrap();
                    session.set_current_key(Some(link));
                    session
                        .options_mut()
                        .set_number(b"display-time", 137);
                });
                let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
                let client = crate::app::server_client::create_client_from_fd(core, socket.into(), &mut driver);
                core.with_registry_mut(|registry| {
                    registry
                        .client_mut(client)
                        .unwrap()
                        .apply_flags(ClientFlags::TERMINAL, ClientFlags::empty());
                });
                crate::app::server_client::ClientView::new(core, client).set_session(Some(session));
                let mut target = crate::command::cmd_find::FindState::default();
                target.fill_from_winlink(core, link, FindFlags::empty());
                let execute = |text: &[u8], driver: &mut RoleDriver| {
                    let mut values: Vec<_> = text
                        .split(|byte| *byte == b' ')
                        .map(|word| ArgValue::String(ArgString::from(word)))
                        .collect();
                    let command = parse_command(&mut values, None, 0, Default::default())
                        .unwrap_or_else(|error| panic!("display fixture: {error:?}"));
                    let mut list = CmdList::new(core);
                    list.append(command);
                    let state = Rc::new(QueueState::new(core, Some(&target), None, QueueStateFlags::NO_HOOKS));
                    CommandQueues::new(core).append(Some(client), cmdq_get_command(Rc::new(list), Some(state)));
                    assert_eq!(cmdq_next(Some(client), &mut driver.io_context()), 1, "command {text:?}");
                };
                if seed {
                    execute(b"display-message -l -N -d 4294967294 seed", &mut driver);
                }

                // When
                let before = tokio::time::Instant::now();
                execute(command, &mut driver);
                let after = tokio::time::Instant::now();

                // Then
                core.with_registry(|registry| {
                    let client = registry
                        .client(client)
                        .unwrap();
                    assert_eq!(
                        client.message_string(),
                        Some(bstr::BStr::new(b"#[fg=red]raw\xff")),
                        "command {command:?}"
                    );
                    assert_eq!(client.message_ignore_keys(), ignore_keys, "command {command:?}");
                    assert!(!client.message_ignore_styles(), "display commands parse styles");
                    assert_eq!(
                        client
                            .tty()
                            .flags()
                            .contains(TtyFlags::FREEZE),
                        !no_freeze,
                        "command {command:?}"
                    );
                    assert!(
                        client
                            .tty()
                            .flags()
                            .contains(TtyFlags::NO_CURSOR),
                        "command {command:?}"
                    );
                });
                assert_eq!(
                    core.is_armed(DeadlineOwner::Client(client), DeadlineKind::ClientMessage),
                    timer.is_some()
                );
                if let Some(milliseconds) = timer {
                    let cutoff = core.deadline_revision_cutoff();
                    assert_eq!(core.pop_due(before + Duration::from_millis(milliseconds - 1), cutoff), None);
                    let due = core
                        .pop_due(after + Duration::from_millis(milliseconds), cutoff)
                        .unwrap();
                    assert_eq!(due.owner, DeadlineOwner::Client(client));
                    assert_eq!(due.kind, DeadlineKind::ClientMessage);
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given no -d, when displaying a message, then its deadline uses the session's display-time.
        #[test]
        fn omitted_delay_uses_display_time() {
            assert_message(b"display-message -l #[fg=red]raw\xff", Some(137), false, false, false);
        }

        /// Given -d UINT_MAX, when converted through C int semantics, then it also uses display-time.
        #[test]
        fn unsigned_maximum_uses_display_time() {
            assert_message(
                b"display-message -l -N -d 4294967295 #[fg=red]raw\xff",
                Some(137),
                true,
                false,
                false,
            );
        }

        /// Given another wrapped delay, when displayed, then keys are ignored without a deadline.
        #[test]
        fn wrapped_negative_delay_updates_keys_without_a_timer() {
            assert_message(b"display-message -l -N -d 2147483648 #[fg=red]raw\xff", None, true, false, false);
        }

        /// Given enabled keys, when -N is supplied with zero delay, then the existing policy stays enabled.
        #[test]
        fn zero_delay_does_not_enable_ignore_keys() {
            assert_message(b"display-message -l -N -d 0 #[fg=red]raw\xff", None, false, false, false);
        }

        /// Given ignored keys, when zero delay replaces the message, then the previous policy stays ignored.
        #[test]
        fn zero_delay_preserves_ignored_keys() {
            assert_message(b"display-message -l -d 0 #[fg=red]raw\xff", None, true, false, true);
        }

        /// Given -N and -C, when a timed message is displayed, then keys are ignored but the tty is not frozen.
        #[test]
        fn ignore_keys_and_no_freeze_are_independent_flags() {
            assert_message(b"display-message -l -N -C -d 23 #[fg=red]raw\xff", Some(23), true, true, false);
        }
    }
}
