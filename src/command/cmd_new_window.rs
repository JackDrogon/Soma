pub use crate::command::cmd_find::FindState;
use std::ffi::CStr;

use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::error::{CommandError, Error, MuxError};
use crate::format::FormatTree;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::app::server_actions::ServerActions;
use crate::app::tmux::{check_name, clean_name};
use crate::mux::resize::WindowResizes;
use crate::mux::session::WindowSelection;
use crate::mux::spawn::spawn_window;
use crate::mux::spawn::{SpawnContext, SpawnFlags};
use bstr::BString;
pub const NEW_WINDOW_TEMPLATE: &CStr = c"#{session_name}:#{window_index}.#{pane_index}";
use crate::command::cmd::CmdEntryFlags;
pub static CMD_NEW_WINDOW_ENTRY: CommandEntry = CommandEntry {
    name: c"new-window",
    alias: Some(c"neww"),
    args: ArgumentParseSpec {
        template: c"abc:de:EF:kn:PSt:",
        lower: 0,
        upper: u32::MAX,
        cb: None,
    },
    usage: c"[-abdEkPS] [-c start-directory] [-e environment] [-F format] [-n window-name] [-t target-window] [shell-command [argument ...]]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::WINDOW_INDEX,
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_new_window_exec,
};
fn cmd_new_window_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let core = ctx.core();
    let client_key = ctx.client_key();
    let mut current = ctx.current_target();
    let target = ctx.target();
    let session_key = target
        .session_key()
        .expect("resolved target has a session");
    let mut winlink_key = target.winlink_key();
    let index = target.index();
    let count = arguments.count();
    let mut window_name = None;
    let has_empty_command = matches!(arguments.string(0), Some(value) if value.is_empty());
    if arguments.flag_count(b'E') != 0 && count != 0 && (count != 1 || !has_empty_command) {
        let error = Error::from(CommandError::ArgumentsEmptyPaneCommand);
        ctx.report(&error);
        return Err(error);
    }
    if let Some(name_format) = arguments.get(b'n') {
        let expanded = FormatTree::expand_single(
            core,
            ctx.item_id(),
            name_format,
            client_key,
            Some(session_key),
            None,
            None,
        );
        if !check_name(&expanded) {
            let error = Error::from(MuxError::WindowNameInvalid {
                name: expanded,
            });
            ctx.report(&error);
            return Err(error);
        }
        window_name = clean_name(core.utf8(), &expanded, false);
    }

    let mut existing_winlink = None;
    if arguments.flag_count(b'S') != 0 {
        if let Some(index) = index {
            existing_winlink = core.with_registry(|registry| {
                registry
                    .session(session_key)
                    .expect("target session is registered")
                    .winlink_at_index(index)
            });
        } else if let Some(window_name) = &window_name {
            let expanded = FormatTree::expand_single(
                core,
                ctx.item_id(),
                window_name,
                client_key,
                Some(session_key),
                None,
                None,
            );
            let matching_link = core.with_registry(|registry| {
                let session = registry
                    .session(session_key)
                    .expect("target session is registered");
                let mut matching_link = None;
                for key in session.winlink_keys() {
                    let winlink = registry
                        .winlink(key)
                        .expect("target winlink is registered");
                    let window_key = winlink
                        .window_key()
                        .expect("winlink has a window");
                    let window = registry
                        .window(window_key)
                        .expect("linked window is registered");
                    if window.name() != expanded.as_slice() {
                        continue;
                    }
                    if matching_link.is_some() {
                        return Err(Error::from(MuxError::WindowNameAmbiguous {
                            name: BString::from(window_name.as_slice()),
                        }));
                    }
                    matching_link = Some(key);
                }
                Ok(matching_link)
            });
            existing_winlink = match matching_link {
                Ok(key) => key,
                Err(error) => {
                    ctx.report(&error);
                    return Err(error);
                }
            };
            winlink_key = None;
        }
    }
    if let Some(winlink) = existing_winlink {
        if arguments.flag_count(b'd') != 0 {
            return Ok(CmdFlow::Normal);
        }
        if core
            .sessions()
            .set_current(session_key, Some(winlink))
            == WindowSelection::Changed
        {
            ServerActions::new(core).redraw_session(session_key);
        }
        if let Some(client) = client_key {
            core.with_registry_mut(|registry| {
                if registry
                    .client_session(client)
                    .is_none()
                {
                    return;
                }
                let session = registry
                    .session(session_key)
                    .expect("target session is live");
                let current = session
                    .current_key()
                    .expect("target session has a current window");
                let winlink = registry
                    .winlink(current)
                    .expect("current winlink is live");
                let window = winlink
                    .window_key()
                    .expect("current winlink has a window");
                registry
                    .window_mut(window)
                    .expect("current window is live")
                    .set_latest_client(Some(client));
            });
        }
        WindowResizes::new(core).recalculate_all(false);
        return Ok(CmdFlow::Normal);
    }

    let before = arguments.flag_count(b'b') != 0;
    let index = if arguments.flag_count(b'a') != 0 || before {
        let shuffled = match winlink_key {
            Some(winlink) => core.with_registry_mut(|registry| {
                registry
                    .winlinks_mut()
                    .shuffle_winlinks_up(session_key, winlink, before)
            }),
            None => None,
        };
        shuffled.or(index)
    } else {
        index
    };
    let mut spawn = core.with_registry(|registry| SpawnContext::new(target.session_in(registry)));
    spawn.set_name(window_name);
    spawn.set_index(index);
    spawn.set_cwd(
        arguments
            .get(b'c')
            .map(BString::from),
    );
    spawn.set_arguments(arguments);
    spawn.add_environment(arguments);
    if arguments.flag_count(b'E') != 0 || count == 1 && has_empty_command {
        spawn.insert_flags(SpawnFlags::EMPTY);
    }
    if arguments.flag_count(b'd') != 0 {
        spawn.insert_flags(SpawnFlags::DETACHED);
    }
    if arguments.flag_count(b'k') != 0 {
        spawn.insert_flags(SpawnFlags::KILL);
    }
    let new_winlink = match spawn_window(core, &mut spawn, Some(ctx.item_id()), ctx.target_client_key()) {
        Ok(key) => key,
        Err(cause) => {
            let error = Error::from(MuxError::WindowCreate {
                cause: Box::new(cause),
            });
            ctx.report(&error);
            return Err(error);
        }
    };
    let current_link = core.with_registry(|registry| {
        registry
            .session(session_key)
            .expect("spawn session is live")
            .current_key()
    });
    if arguments.flag_count(b'd') == 0 || current_link == Some(new_winlink) {
        current.fill_from_winlink(core, new_winlink, FindFlags::empty());
        ctx.set_current_target(current);
        ServerActions::new(core).redraw_session_group(session_key);
    } else {
        ServerActions::new(core).status_session_group(session_key);
    }
    if arguments.flag_count(b'P') != 0 {
        let template = arguments
            .get(b'F')
            .map_or(NEW_WINDOW_TEMPLATE.to_bytes(), AsRef::as_ref);
        let active_pane = core.with_registry(|registry| {
            let winlink = registry
                .winlink(new_winlink)
                .expect("new window link is live");
            let window_key = winlink
                .window_key()
                .expect("new window key");
            let window = registry
                .window(window_key)
                .expect("new window is live");
            window.active_key()
        });
        let expanded = FormatTree::expand_single(
            core,
            ctx.item_id(),
            template,
            ctx.target_client_key(),
            Some(session_key),
            Some(new_winlink),
            active_pane,
        );
        ctx.print_data(&expanded);
    }
    let mut new_target = FindState::default();
    new_target.fill_from_winlink(core, new_winlink, FindFlags::empty());
    ctx.insert_hook(Some(&new_target), |name| name.bytes(b"after-new-window"));
    Ok(CmdFlow::Normal)
}

#[cfg(test)]
mod tests {
    mod error_exits {
        use crate::app::driver::{RoleDriver, run_role};
        use crate::app::server_actions::ServerActions;
        use crate::app::server_client::test_support;
        use crate::command::arguments::{ArgString, ArgValue};
        use crate::command::cmd::test_support::parse_command;
        use crate::command::cmd::{CmdList, FindFlags};
        use crate::command::cmd_find::FindState;
        use crate::command::cmd_queue::{QueueState, QueueStateFlags, cmdq_get_command, cmdq_next};
        use crate::command::command_queues::CommandQueues;
        use crate::geometry::Size;
        use std::rc::Rc;

        /// An attached client and three equally named windows, reached through production operations.
        fn assert_reports(cases: &[(&[&[u8]], &[u8])]) {
            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                crate::command::test_support::initialize_options(core);
                let mut driver = RoleDriver::start(owner).unwrap();
                crate::config::cfg::test_support::finish_loading(&mut driver.io_context());
                let session = test_support::session(core, b"errors");
                let mut target = FindState::default();
                for index in 0..3 {
                    let window = core
                        .windows()
                        .create_window(80, 24, 0, 0);
                    let pane = core
                        .panes()
                        .add(window, None, 0, Default::default());
                    crate::mux::layout::layout_init(core, window, pane);
                    let link = core
                        .sessions()
                        .attach(session, window, index)
                        .unwrap();
                    core.windows()
                        .set_name(window, b"duplicate", false);
                    core.with_registry_mut(|registry| {
                        registry
                            .window_mut(window)
                            .unwrap()
                            .set_active(Some(pane));
                    });
                    if index == 0 {
                        core.with_registry_mut(|registry| {
                            registry
                                .session_mut(session)
                                .unwrap()
                                .set_current_key(Some(link));
                        });
                        target.fill_from_winlink(core, link, FindFlags::empty());
                    }
                }
                let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
                let client = crate::app::server_client::create_client_from_fd(core, socket.into(), &mut driver);
                crate::app::server_client::ClientView::new(core, client).set_session(Some(session));
                core.with_registry_mut(|registry| {
                    registry
                        .client_mut(client)
                        .unwrap()
                        .tty_mut()
                        .set_size(
                            Size {
                                width: 80,
                                height: 24,
                            },
                            Size::default(),
                        );
                });
                for &(argv, expected) in cases {
                    // Given
                    let mut values: Vec<_> = argv
                        .iter()
                        .map(|word| ArgValue::String(ArgString::from(*word)))
                        .collect();
                    let command = parse_command(&mut values, None, 0, Default::default()).unwrap();
                    let mut list = CmdList::new(core);
                    list.append(command);
                    let state = Rc::new(QueueState::new(core, Some(&target), None, QueueStateFlags::NO_HOOKS));
                    let before = ServerActions::new(core)
                        .messages_newest_first()
                        .len();
                    CommandQueues::new(core).append(Some(client), cmdq_get_command(Rc::new(list), Some(state)));

                    // When
                    assert_eq!(cmdq_next(Some(client), &mut driver.io_context()), 1, "argv {argv:?}");

                    // Then
                    let messages = ServerActions::new(core).messages_newest_first();
                    assert_eq!(messages.len(), before + 2, "argv {argv:?}: one command and one report");
                    let mut capitalized = expected.to_vec();
                    capitalized[0].make_ascii_uppercase();
                    assert_eq!(
                        messages[0]
                            .text
                            .as_slice(),
                        [b" message: ".as_slice(), &capitalized].concat(),
                        "argv {argv:?}"
                    );
                    core.with_registry(|registry| {
                        let client = registry
                            .client(client)
                            .unwrap();
                        assert_eq!(
                            client.message_string(),
                            Some(bstr::BStr::new(&capitalized)),
                            "argv {argv:?}"
                        );
                    });
                    assert_eq!(
                        cmdq_next(Some(client), &mut driver.io_context()),
                        0,
                        "argv {argv:?}: queue drained"
                    );
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given invalid window operations, when queued, then each reports the exact refusal once.
        #[test]
        fn window_refusals_report_once() {
            assert_reports(&[
                (&[b"new-window", b"-E", b"echo"], b"command cannot be given for empty pane"),
                (&[b"new-window", b"-n", b"bad\xff"], b"invalid window name: bad\xff"),
                (&[b"new-window", b"-S", b"-n", b"duplicate"], b"multiple windows named duplicate"),
                (&[b"rename-window", b"bad\xff"], b"invalid window name: bad\xff"),
                (&[b"kill-window", b"-f", b"1"], b"-f only valid with -a"),
                (&[b"unlink-window"], b"window only linked to one session"),
                (&[b"next-window", b"-a"], b"no next window"),
                (&[b"previous-window", b"-a"], b"no previous window"),
                (&[b"last-window"], b"no last window"),
                (&[b"select-window", b"-T"], b"no last window"),
                (&[b"list-windows", b"-O", b"invalid"], b"invalid sort order"),
            ]);
        }

        /// Given invalid UI arguments, when queued, then raw argument bytes and report counts are preserved.
        #[test]
        fn ui_refusals_preserve_bytes() {
            assert_reports(&[
                (&[b"choose-tree", b"-O", b"invalid"], b"invalid sort order"),
                (&[b"display-message", b"-F", b"format", b"extra"], b"only one of -F or argument must be given"),
                (&[b"show-prompt-history", b"-T", b"bad\xff"], b"invalid type: bad\xff"),
                (&[b"clear-prompt-history", b"-T", b"bad\xff"], b"invalid type: bad\xff"),
                (&[b"command-prompt", b"-T", b"bad\xff"], b"unknown type: bad\xff"),
                (&[b"confirm-before", b"-c", b"\xff", b"list-windows"], b"invalid confirm key"),
                (&[b"display-menu", b"item"], b"not enough arguments"),
                (
                    &[b"display-menu", b"-b", b"bad\xff", b"item", b"a", b"list-windows"],
                    b"menu-border-lines unknown value: bad\xff",
                ),
                (&[b"display-popup", b"-b", b"bad\xff"], b"popup-border-lines unknown value: bad\xff"),
            ]);
        }

        /// Given malformed shell delay or command names, when queued, then the refusal remains byte-identical.
        #[test]
        fn shell_and_command_refusals() {
            assert_reports(&[
                (&[b"run-shell", b"-d", b"bad\xff"], b"invalid delay time: bad\xff"),
                (&[b"list-commands", b"bad\xff"], b"unknown command: bad\xff"),
                (
                    &[b"list-commands", b"rename-"],
                    b"ambiguous command: rename-, could be: rename-session, rename-window",
                ),
            ]);
        }
    }
}
