use crate::app::server_client::{ClientFlags, ClientView, server_client_get_cwd};
use crate::command::cmd_attach_session::{AttachRequest, cmd_attach_session};
pub use crate::command::cmd_find::FindState;
use crate::config::options::OptionStore;
use crate::environment::Environment;
use crate::error::{ClientError, CommandError, Error, MuxError, NumberArgument};
use crate::mux::resize::parse_window_size;
use crate::mux::session::SessionInit;
pub use crate::process::proc::MessageType;
use rustix::termios::tcgetattr;
use std::ffi::CStr;
use std::ptr;

use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::format::FormatTree;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::app::tmux::{check_name, clean_name};
use crate::command::cmd::{CMD_TARGET_SESSION_USAGE, CmdEntryFlags};
use crate::command::cmd_queue::QueueStateFlags;
use crate::config::cfg::{ConfigState, cfg_show_causes};
use crate::config::options::{OptionOwner, OptionScope, number as option_number, string as option_string};
use crate::events::{Events, Notification, NotificationData};
use crate::mux::spawn::{SpawnContext, spawn_window};
use crate::platform::bytes::c_string_bytes;
use bstr::BString;

pub const NEW_SESSION_TEMPLATE: &CStr = c"#{session_name}:";
pub static CMD_NEW_SESSION_ENTRY: CommandEntry = CommandEntry {
    name: c"new-session",
    alias: Some(c"new"),
    args: ArgumentParseSpec {
        template: c"Ac:dDe:EF:f:n:Ps:t:x:Xy:",
        lower: 0,
        upper: u32::MAX,
        cb: None,
    },
    usage: c"[-AdDEPX] [-c start-directory] [-e environment] [-F format] [-f flags] [-n window-name] [-s session-name] [-t target-session] [-x width] [-y height] [shell-command [argument ...]]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::START_SERVER,
    exec: cmd_new_session_exec,
};
pub static CMD_HAS_SESSION_ENTRY: CommandEntry = CommandEntry {
    name: c"has-session",
    alias: Some(c"has"),
    args: ArgumentParseSpec {
        template: c"t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_TARGET_SESSION_USAGE,
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_new_session_exec,
};

fn cmd_new_session_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let core = ctx.core();
    let mut current = ctx.current_target();
    let target = ctx.target();
    let client_key = ctx.client_key();
    let client_view = client_key.map(|key| ClientView::new(core, key));
    let item = ctx.item_id();
    let expand_name_format =
        |format| FormatTree::expand_single(core, item, format, client_key, None, None, None);
    let mut grouped_session_key = None;
    let mut session_group_key = None;
    let mut window_name: Option<BString> = None;
    let mut session_name: Option<BString> = None;
    let mut group_prefix: Option<BString> = None;
    let count = arguments.count();
    let mut hook_target = FindState::default();
    if ptr::eq(command.entry(), &CMD_HAS_SESSION_ENTRY) {
        return Ok(CmdFlow::Normal);
    }
    if arguments.flag_count(b't') != 0 && (count != 0 || arguments.flag_count(b'n') != 0) {
        let error = Error::from(CommandError::ArgumentsTargetConflict);
        ctx.report(&error);
        return Err(error);
    }
    if let Some(name_format) = arguments.get(b'n') {
        let expanded = expand_name_format(name_format);
        if !check_name(&expanded) {
            let error = Error::from(MuxError::WindowNameInvalid {
                name: expanded,
            });
            ctx.report(&error);
            return Err(error);
        }
        window_name = clean_name(core.utf8(), &expanded, false);
    }
    if let Some(name_format) = arguments.get(b's') {
        let expanded = expand_name_format(name_format);
        if !check_name(&expanded) {
            let error = Error::from(MuxError::SessionNameInvalid {
                name: expanded,
            });
            ctx.report(&error);
            return Err(error);
        }
        session_name = clean_name(core.utf8(), &expanded, false);
    }
    if arguments.flag_count(b'A') != 0 {
        let existing_session = if let Some(name) = &session_name {
            ctx.core()
                .sessions()
                .find(name)
        } else {
            ctx.core()
                .with_registry(|registry| {
                    target
                        .session_in(registry)
                        .and_then(|session| session.key())
                })
        };
        if let Some(session) = existing_session {
            let session_name = ctx
                .core()
                .with_registry(|registry| {
                    registry
                        .session(session)
                        .expect("existing session is live")
                        .name()
                        .to_owned()
                });
            return cmd_attach_session(
                ctx,
                AttachRequest {
                    target: Some(&session_name),
                    detach_others: arguments.flag_count(b'D') != 0,
                    kill_others: arguments.flag_count(b'X') != 0,
                    cwd: arguments
                        .get(b'c')
                        .map(AsRef::as_ref),
                    keep_environment: arguments.flag_count(b'E') != 0,
                    flags: arguments
                        .get(b'f')
                        .map(AsRef::as_ref),
                    ..Default::default()
                },
            );
        }
    }
    if let Some(duplicate_name) = &session_name
        && core
            .sessions()
            .find(duplicate_name)
            .is_some()
    {
        let error = Error::from(MuxError::SessionDuplicate {
            name: duplicate_name.clone(),
        });
        ctx.report(&error);
        return Err(error);
    }
    let group = arguments.get(b't');
    if let Some(group) = group {
        (grouped_session_key, session_group_key, group_prefix) = core.with_registry(|registry| {
            let session = target.session_in(registry);
            let session_key = session.and_then(|session| session.key());
            let group_key = match session_key {
                Some(key) => registry
                    .session_records()
                    .group_for(key),
                None => registry.group_key(c_string_bytes(group)),
            };
            let prefix = match group_key {
                Some(key) => Some(
                    registry
                        .group(key)
                        .expect("indexed group is registered")
                        .name()
                        .into(),
                ),
                None => session.map(|session| {
                    session
                        .name()
                        .to_owned()
                }),
            };
            (session_key, group_key, prefix)
        });
        if group_prefix.is_none() {
            if !check_name(group) {
                let error = Error::from(MuxError::SessionGroupNameInvalid {
                    name: BString::from(group),
                });
                ctx.report(&error);
                return Err(error);
            }
            group_prefix = clean_name(core.utf8(), group, false);
        }
    }
    let detached = arguments.flag_count(b'd') != 0 || client_key.is_none();
    let (is_control, previous_session, client_fd, tty_resource) = match &client_view {
        Some(view) => view.read(|client| {
            (
                client
                    .flags()
                    .contains(ClientFlags::CONTROL),
                client.session_key(),
                client.fd(),
                client
                    .tty()
                    .native()
                    .resource(),
            )
        }),
        None => (false, None, None, None),
    };
    let already_attached = core.with_registry(|registry| {
        previous_session
            .and_then(|key| registry.session(key))
            .is_some()
    });
    let session_cwd = match arguments.get(b'c') {
        Some(cwd_format) => expand_name_format(cwd_format),
        None => server_client_get_cwd(core, client_key, None),
    };
    let save_termios = !detached && !already_attached && client_fd.is_some() && !is_control;
    if save_termios
        && client_view
            .as_ref()
            .expect("attached client exists")
            .is_nested()
    {
        let error = Error::from(ClientError::ConnectionNested);
        ctx.report(&error);
        return Err(error);
    }

    let (session_termios, sx, sy, mut dsx, mut dsy) = {
        let session_termios = if save_termios {
            let resources = ctx
                .io()
                .resources();
            let fd = resources
                .descriptor(tty_resource.expect("live client fd has a TTY resource"))
                .expect("client TTY resource has a descriptor");
            Some(match tcgetattr(fd) {
                Ok(settings) => settings,
                Err(error) => crate::fatal!(error, "tcgetattr failed"),
            })
        } else {
            None
        };
        if !detached && !already_attached {
            let key = client_key.expect("attached client exists");
            if let Err(open_cause) = ClientView::new(core, key).open() {
                let error = crate::error::Error::from(crate::error::TtyError::TerminalOpen {
                    cause: Box::new(open_cause),
                });
                ctx.report(&error);
                return Err(error);
            }
        }
        // Opening the terminal can update its size, so read the tty only after it succeeds.
        let (client_width, client_height) = match &client_view {
            Some(view) => view.read(|client| {
                let size = client
                    .tty()
                    .size();
                (size.width, size.height)
            }),
            None => (80, 24),
        };
        let parse_dimension = |flag, default_value, client_value, argument| -> crate::error::Result<u32> {
            let parsed = if arguments.flag_count(flag) == 0 {
                Ok(default_value)
            } else if matches!(arguments.get(flag), Some(value) if value == b"-") {
                Ok(client_value)
            } else {
                arguments
                    .number(flag, 1, i64::from(u16::MAX))
                    .map(|value| value as u32)
            };
            parsed.map_err(|refusal| {
                let error = Error::from(CommandError::ArgumentsNumber {
                    argument,
                    refusal,
                });
                ctx.report(&error);
                error
            })
        };
        let dsx = parse_dimension(b'x', 80, client_width, NumberArgument::Width)?;
        let dsy = parse_dimension(b'y', 24, client_height, NumberArgument::Height)?;
        let (mut sx, mut sy) = (0u32, 0u32);
        if !detached && !is_control {
            sx = client_width;
            sy = client_height;
            if sy > 0 && option_number(core, OptionOwner::GlobalSession, b"status") != 0 {
                sy -= 1;
            }
        } else {
            let default_size = option_string(core, OptionOwner::GlobalSession, b"default-size");
            let parsed = parse_window_size(&default_size);
            if let Some(size) = parsed {
                sx = size.width;
                sy = size.height;
            }
            if parsed.is_none() || arguments.flag_count(b'x') != 0 {
                sx = dsx;
            }
            if parsed.is_none() || arguments.flag_count(b'y') != 0 {
                sy = dsy;
            }
        }
        (session_termios, sx.max(1), sy.max(1), dsx, dsy)
    };
    let mut options = Box::new(OptionStore::new(Some(OptionScope::SESSION)));
    if arguments.flag_count(b'x') != 0 || arguments.flag_count(b'y') != 0 {
        if arguments.flag_count(b'x') == 0 {
            dsx = sx;
        }
        if arguments.flag_count(b'y') == 0 {
            dsy = sy;
        }
        let default_size = format!("{dsx}x{dsy}");
        options.set_string(b"default-size", default_size.as_bytes(), false);
    }
    let mut environment = Box::<Environment>::default();
    if let Some(view) = &client_view
        && arguments.flag_count(b'E') == 0
    {
        view.read(|client| {
            environment.update_from(core.options(OptionOwner::GlobalSession), client.environ());
        });
    }
    for value in arguments.flag_values(b'e') {
        let variable = value
            .string()
            .expect("environment flag must be a string");
        environment.put(variable, false);
    }
    let session_key = core
        .sessions()
        .create(SessionInit {
            prefix: group_prefix
                .as_ref()
                .map(|value| value.as_slice()),
            name: session_name
                .as_ref()
                .map(|value| value.as_slice()),
            cwd: Some(&session_cwd),
            environment,
            options,
            termios: session_termios,
        });
    let mut spawn = core.with_registry(|registry| {
        SpawnContext::new(Some(
            registry
                .session(session_key)
                .expect("new session is registered"),
        ))
    });
    spawn.set_name(window_name);
    spawn.set_arguments(arguments);
    spawn.set_index(None);
    spawn.set_cwd(
        arguments
            .get(b'c')
            .map(BString::from),
    );
    spawn.set_flags(Default::default());
    let spawn_client = if detached { None } else { client_key };
    if let Err(cause) = spawn_window(core, &mut spawn, Some(ctx.item_id()), spawn_client) {
        core.sessions()
            .destroy(session_key, false, "cmd_new_session_exec");
        let error = Error::from(MuxError::WindowCreate {
            cause: Box::new(cause),
        });
        ctx.report(&error);
        return Err(error);
    }
    if let Some(group) = group {
        if session_group_key.is_none() {
            if let Some(grouped_session_key) = grouped_session_key {
                let name = core.with_registry(|registry| {
                    registry
                        .session(grouped_session_key)
                        .expect("group target is registered")
                        .name()
                        .to_owned()
                });
                let key = core
                    .session_groups()
                    .ensure(&name);
                core.session_groups()
                    .add(key, grouped_session_key);
                session_group_key = Some(key);
            } else {
                session_group_key = Some(
                    core.session_groups()
                        .ensure(group),
                );
            }
        }
        // The spawned current window must exist before joining and synchronizing the group.
        core.session_groups()
            .add(session_group_key.expect("group was ensured"), session_key);
        core.session_groups()
            .synchronize_to(session_key);
        let first_index = core.with_registry(|registry| {
            let session = registry
                .session(session_key)
                .expect("created session is registered");
            let first = session
                .winlink_keys()
                .next()
                .expect("spawned session has a window");
            registry
                .winlink(first)
                .expect("first winlink is registered")
                .index()
        });
        core.sessions()
            .select(session_key, first_index);
    }
    Events::new(core).fire(Notification::SessionCreated(NotificationData::for_session(core, session_key)));
    if !detached {
        let view = client_view
            .as_ref()
            .expect("attached client exists");
        if let Some(flags) = arguments.get(b'f') {
            view.set_flags(flags);
        }
        if already_attached {
            let previous = view.read(|client| client.session_key());
            let previous = core.with_registry(|registry| {
                previous.and_then(|key| {
                    registry
                        .session(key)?
                        .key()
                })
            });
            if previous.is_some() {
                view.update(|client| client.set_last_session_key(previous));
            }
        } else if !view.read(|client| {
            client
                .flags()
                .contains(ClientFlags::CONTROL)
        }) {
            let _ = view.send(MessageType::MSG_READY, &[]);
        }
        view.set_session(Some(session_key));
        if !ctx
            .flags()
            .contains(QueueStateFlags::REPEAT)
        {
            view.set_key_table(None);
        }
    }
    if arguments.flag_count(b'P') != 0 {
        let template = arguments
            .get(b'F')
            .map_or(NEW_SESSION_TEMPLATE.to_bytes(), AsRef::as_ref);
        let current_winlink = core.with_registry(|registry| {
            registry
                .session(session_key)
                .expect("new session is registered")
                .current_key()
        });
        let expanded = FormatTree::expand_single(
            core,
            ctx.item_id(),
            template,
            client_key,
            Some(session_key),
            current_winlink,
            None,
        );
        ctx.print_data(&expanded);
    }
    if !detached {
        client_view
            .as_ref()
            .expect("attached client exists")
            .update(|client| {
                client.mark_attached(true);
            });
    }
    if arguments.flag_count(b'd') == 0 {
        current.fill_from_session(core, session_key, FindFlags::empty());
        ctx.set_current_target(current);
    }
    hook_target.fill_from_session(core, session_key, FindFlags::empty());
    ctx.insert_hook(Some(&hook_target), |name| name.bytes(b"after-new-session"));
    if core.with_config_state(ConfigState::is_finished) {
        cfg_show_causes(core, Some(session_key));
    }
    Ok(CmdFlow::Normal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::core::test_support::test_core;
    use crate::app::server_client::test_support::session;
    use crate::error::Message;

    mod command_errors {
        use super::*;
        use crate::command::arguments::ArgString;
        use crate::command::cmd::test_support::parse_command;
        use crate::command::cmd::{ArgValue, CmdList};
        use crate::command::cmd_queue::{QueueState, cmdq_get_command, cmdq_next};
        use std::rc::Rc;

        /// Runs argv against a real queue and observes the public control error frame and message bytes.
        fn assert_failures(cases: &[(Vec<&[u8]>, &[u8])], flags: ClientFlags, populated: bool) {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = test_core();
                let core = owner.shared_state();
                crate::command::test_support::initialize_options(&core);
                if !flags.contains(ClientFlags::CONTROL) {
                    core.global_session_options()
                        .borrow_mut()
                        .set_number(b"display-time", 0);
                }
                let client = crate::control::test_support::queued_client(&core);
                let mut target = FindState::default();
                if populated {
                    let session = session(&core, b"existing");
                    let (window, _, _) = crate::mux::layout::test_support::split_window(&core, 80, 24);
                    let link = core
                        .sessions()
                        .attach(session, window, 0)
                        .unwrap();
                    core.with_registry_mut(|registry| {
                        registry
                            .session_mut(session)
                            .unwrap()
                            .set_current_key(Some(link));
                    });
                    ClientView::new(&core, client).set_session(Some(session));
                    target.fill_from_winlink(&core, link, FindFlags::empty());
                }
                core.with_registry_mut(|registry| {
                    registry
                        .client_mut(client)
                        .unwrap()
                        .apply_flags(flags | ClientFlags::UTF8, ClientFlags::empty());
                });
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                for (argv, expected) in cases {
                    let before = crate::control::test_support::replies(&core, client).len();
                    let mut values: Vec<_> = argv
                        .iter()
                        .map(|word| ArgValue::String(ArgString::from(*word)))
                        .collect();
                    let command = parse_command(&mut values, None, 0, Default::default()).unwrap();
                    let mut list = CmdList::new(&core);
                    list.append(command);
                    let state = Rc::new(QueueState::new(&core, Some(&target), None, QueueStateFlags::NO_HOOKS));
                    core.command_queues()
                        .append(Some(client), cmdq_get_command(Rc::new(list), Some(state)));

                    // When
                    assert_eq!(cmdq_next(Some(client), &mut driver.io_context()), 1, "{argv:?}");

                    // Then
                    let replies = crate::control::test_support::replies(&core, client);
                    let replies = &replies[before..];
                    if flags.contains(ClientFlags::CONTROL) {
                        assert!(
                            replies
                                .iter()
                                .any(|line| line.as_slice() == *expected),
                            "{argv:?}: {replies:?}"
                        );
                        assert!(
                            replies
                                .iter()
                                .any(|line| line.starts_with(b"%error ")),
                            "{argv:?}: {replies:?}"
                        );
                    } else {
                        let mut status_text = expected.to_vec();
                        status_text[0].make_ascii_uppercase();
                        ClientView::new(&core, client).read(|client| {
                            assert_eq!(
                                client
                                    .message_string()
                                    .map(AsRef::as_ref),
                                Some(status_text.as_slice())
                            );
                            assert_eq!(client.exit_status(), 0);
                        });
                    }
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given invalid names and conflicts, when session commands run, then their original bytes are reported.
        #[test]
        fn names_and_conflicts_keep_bytes() {
            assert_failures(
                &[
                    (
                        vec![b"new-session".as_slice(), b"-t", b"existing", b"-n", b"window"],
                        b"command or window name given with target".as_slice(),
                    ),
                    (vec![b"new-session", b"-n", b"bad-\xff"], b"invalid window name: bad-\xff"),
                    (vec![b"new-session", b"-s", b"bad:\xff"], b"invalid session name: bad:\xff"),
                    (vec![b"new-session", b"-s", b"existing"], b"duplicate session: existing"),
                    (vec![b"new-session", b"-t", b"bad:\xff"], b"invalid session group name: bad:\xff"),
                    (vec![b"rename-session", b"bad:\xff"], b"invalid session name: bad:\xff"),
                ],
                ClientFlags::CONTROL,
                true,
            );
        }

        /// Given malformed sort, numeric and size arguments, when queued, then errors retain their framing.
        #[test]
        fn argument_errors_keep_frames() {
            assert_failures(
                &[
                    (vec![b"list-sessions".as_slice(), b"-O", b"invalid"], b"invalid sort order".as_slice()),
                    (vec![b"list-clients", b"-O", b"invalid"], b"invalid sort order"),
                    (vec![b"switch-client", b"-O", b"invalid"], b"invalid sort order"),
                    (vec![b"switch-client", b"-T", b"missing-\xff"], b"table missing-\xff doesn't exist"),
                    (vec![b"switch-client", b"-l"], b"can't find last session"),
                    (vec![b"kill-session", b"-f", b"1"], b"-f only valid with -a"),
                    (vec![b"refresh-client", b"-C", b"bad"], b"bad size argument"),
                    (vec![b"refresh-client", b"-C", b"0,24"], b"size too small or too big"),
                    (vec![b"refresh-client", b"-c", b"0"], b"adjustment too small"),
                    (vec![b"new-session", b"-x", b"0"], b"width too small"),
                    (vec![b"new-session", b"-y", b"bad"], b"height invalid"),
                ],
                ClientFlags::CONTROL,
                true,
            );
        }

        /// Given no sessions, when attaching, then the command reports no sessions and fails.
        #[test]
        fn empty_server_refuses_attach() {
            assert_failures(&[(vec![b"attach-session"], b"no sessions")], ClientFlags::CONTROL, false);
        }

        /// Given a read-only client, when detaching all peers, then the restriction is reported without detaching.
        #[test]
        fn read_only_detach_refused() {
            assert_failures(
                &[(vec![b"detach-client", b"-a"], b"client is read-only")],
                ClientFlags::CONTROL | ClientFlags::READ_ONLY,
                true,
            );
        }

        /// Given a non-control client, when setting control dimensions, then the command fails with the original text.
        #[test]
        fn control_client_required() {
            assert_failures(
                &[(vec![b"refresh-client", b"-C", b"80,24"], b"not a control client")],
                ClientFlags::empty(),
                true,
            );
        }
    }

    mod terminal_capture {
        use super::*;
        use crate::app::server_client::server_client_dispatch;
        use crate::command::cmd::CmdList;
        use crate::command::cmd_queue::{cmdq_get_command, cmdq_next};
        use crate::ipc::codec::WIRE_HEADER_LEN;
        use crate::ipc::owned::{PeerMessage, PeerMessageHeader};
        use crate::process::proc::MessageType;
        use crate::runtime::witness::Descriptor;
        use std::os::fd::AsRawFd;

        /// Given a live PTY on a nonterminal client, when creating a session, then termios is read before open fails.
        #[test]
        fn a_live_pty_reaches_the_terminal_open_error_without_creating_a_session() {
            crate::app::driver::run_role(|| async {
                // Given
                let core = test_core();
                let root = core.shared_state();
                crate::command::test_support::initialize_options(&root);
                let client = crate::control::test_support::queued_client(&root);
                let pty = crate::platform::pty::open_pty(None, None).unwrap();
                let fd = pty
                    .slave
                    .as_raw_fd();
                let mut driver = crate::app::driver::RoleDriver::start(core).unwrap();
                crate::config::cfg::test_support::finish_loading(&mut driver.io_context());
                for (message_type, descriptor) in [
                    (MessageType::MSG_IDENTIFY_STDIN, Some(Descriptor::owned(pty.slave))),
                    (MessageType::MSG_IDENTIFY_DONE, None),
                ] {
                    let mut message = PeerMessage::from_parts(
                        PeerMessageHeader {
                            message_type: u32::from(message_type),
                            encoded_len: WIRE_HEADER_LEN as u32,
                            peer_id: 0,
                            process_id: 0,
                        },
                        Vec::new(),
                        descriptor,
                    );
                    server_client_dispatch(client, Some(&mut message), &mut driver);
                }
                root.with_registry_mut(|registry| {
                    let client = registry
                        .client_mut(client)
                        .unwrap();
                    assert_eq!(client.fd(), Some(fd), "identify did not register the PTY");
                    assert!(
                        client
                            .tty()
                            .native()
                            .resource()
                            .is_some(),
                        "identify left no TTY resource"
                    );
                    client.apply_flags(ClientFlags::empty(), ClientFlags::TERMINAL);
                });
                let commands = CmdList::parse(&root, b"new-session -s termios-capture -X", None)
                    .unwrap_or_else(|error| panic!("new-session fixture: {:?}", error.message()));
                root.command_queues()
                    .append(Some(client), cmdq_get_command(commands, None));
                // When
                let completed = cmdq_next(Some(client), &mut driver.io_context());
                // Then
                assert_eq!(completed, 1, "new-session did not finish its open failure");
                assert_eq!(
                    root.sessions()
                        .find(b"termios-capture"),
                    None
                );
                root.with_registry(|registry| {
                    assert_eq!(
                        registry
                            .client(client)
                            .unwrap()
                            .exit_status(),
                        1,
                        "open failure did not set exit status"
                    );
                });
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod session_lookup {
        use super::*;

        /// Given a non-UTF-8 session name, when looking it up, then bytes and C-string termination are preserved.
        #[test]
        fn lookup_preserves_name_bytes_and_stops_at_nul() {
            // Given
            let core = test_core();
            let key = session(&core, b"named-\xff");

            // When / Then
            assert_eq!(
                core.sessions()
                    .find(b"named-\xff"),
                Some(key)
            );
            assert_eq!(
                core.sessions()
                    .find(b"named-\xff\0ignored"),
                Some(key)
            );
            assert_eq!(
                core.sessions()
                    .find(b"missing"),
                None
            );
        }

        /// Given an empty or populated target, when resolving a session, then only the registered target exists.
        #[test]
        fn session_target_resolves_only_registered_sessions() {
            // Given
            let core = test_core();
            let key = session(&core, b"group-source");
            let mut target = FindState::EMPTY;
            assert!(core.with_registry(|registry| {
                target
                    .session_in(registry)
                    .is_none()
            }));

            // When
            core.with_registry(|registry| target.set_session(registry.session(key)));

            // Then
            core.with_registry(|registry| {
                let resolved = target
                    .session_in(registry)
                    .expect("target session exists");
                assert_eq!(resolved.key(), Some(key));
                assert_eq!(resolved.name(), b"group-source");
                assert_eq!(
                    registry
                        .session_records()
                        .group_for(key),
                    None
                );
            });
        }
    }
}
