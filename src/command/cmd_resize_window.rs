use crate::command::arguments::parse_number;
use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::error::{CommandError, Error, NumberArgument};
use crate::mux::resize::{WINDOW_MAXIMUM, WINDOW_MINIMUM, WindowResizes, WindowSizePolicy, default_window_size};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
pub static CMD_RESIZE_WINDOW_ENTRY: CommandEntry = CommandEntry {
    name: c"resize-window",
    alias: Some(c"resizew"),
    args: ArgumentParseSpec {
        template: c"aADLRt:Ux:y:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-aADLRU] [-x width] [-y height] [-t target-window] [adjustment]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_resize_window_exec,
};
fn cmd_resize_window_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let target = ctx.target();
    let core = ctx.core();
    let window_key = target
        .window_key()
        .expect("resize window key");
    let adjust = if arguments.count() == 0 {
        1
    } else {
        let adjustment = arguments
            .string(0)
            .expect("the argument count was checked");
        match parse_number(adjustment, 1, i64::from(i32::MAX)) {
            Ok(adjustment) => adjustment as u32,
            Err(refusal) => {
                let error = Error::from(CommandError::ArgumentsNumber {
                    argument: NumberArgument::Adjustment,
                    refusal,
                });
                ctx.report(&error);
                return Err(error);
            }
        }
    };
    let (mut sx, mut sy) = core.with_registry(|registry| {
        let window = registry
            .window(window_key)
            .expect("resize window is registered");
        let size = window.size();
        (size.width, size.height)
    });
    if arguments.flag_count(b'x') != 0 {
        sx = match arguments.number(b'x', WINDOW_MINIMUM as i64, WINDOW_MAXIMUM as i64) {
            Ok(width) => width as u32,
            Err(refusal) => {
                let error = Error::from(CommandError::ArgumentsNumber {
                    argument: NumberArgument::Width,
                    refusal,
                });
                ctx.report(&error);
                return Err(error);
            }
        };
    }
    if arguments.flag_count(b'y') != 0 {
        sy = match arguments.number(b'y', WINDOW_MINIMUM as i64, WINDOW_MAXIMUM as i64) {
            Ok(height) => height as u32,
            Err(refusal) => {
                let error = Error::from(CommandError::ArgumentsNumber {
                    argument: NumberArgument::Height,
                    refusal,
                });
                ctx.report(&error);
                return Err(error);
            }
        };
    }
    if arguments.flag_count(b'L') != 0 {
        if sx >= adjust {
            sx -= adjust;
        }
    } else if arguments.flag_count(b'R') != 0 {
        sx += adjust;
    } else if arguments.flag_count(b'U') != 0 {
        if sy >= adjust {
            sy -= adjust;
        }
    } else if arguments.flag_count(b'D') != 0 {
        sy += adjust;
    }
    if arguments.flag_count(b'A') != 0 {
        let size = default_window_size(
            ctx.core(),
            None,
            target
                .session_key()
                .expect("resize session key"),
            target.window_key(),
            Some(WindowSizePolicy::Largest),
        );
        sx = size.width;
        sy = size.height;
    } else if arguments.flag_count(b'a') != 0 {
        let size = default_window_size(
            ctx.core(),
            None,
            target
                .session_key()
                .expect("resize session key"),
            target.window_key(),
            Some(WindowSizePolicy::Smallest),
        );
        sx = size.width;
        sy = size.height;
    }
    core.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("resize window is registered");
        window
            .options_mut()
            .set_number(b"window-size", WindowSizePolicy::Manual as i64);
        window.set_manual_size(crate::geometry::Size {
            width: sx,
            height: sy,
        });
    });
    WindowResizes::new(core).recalculate(window_key, true);
    Ok(CmdFlow::Normal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Message;

    mod client_size_selection {
        use super::*;
        use crate::app::driver::{RoleDriver, run_role};
        use crate::app::server_client::{
            ClientFlags, test_support::register_test_client_with_flags_and_session,
        };
        use crate::command::cmd::CmdList;
        use crate::command::cmd_queue::{QueueState, QueueStateFlags, cmdq_get_command, cmdq_next};
        use crate::command::command_queues::CommandQueues;
        use crate::config::options::{OPTIONS_TABLE, OptionScope};
        use crate::geometry::Size;
        use std::rc::Rc;

        /// Given two attached terminals, when -A or -a resizes, then the command commits the selected policy size.
        #[test]
        fn largest_and_smallest_flags_select_client_sizes_and_manual_policy() {
            run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = RoleDriver::start(owner).unwrap();
                for definition in OPTIONS_TABLE {
                    // Command defaults parse text and would re-enter the borrowed option store.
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
                let session = crate::app::server_client::test_support::session(core, b"resize");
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
                        .set_active(Some(pane));
                });
                crate::mux::layout::layout_init(core, window, pane);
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
                let large = Size {
                    width: 120,
                    height: 40,
                };
                let small = Size {
                    width: 70,
                    height: 20,
                };
                for size in [large, small] {
                    let client = register_test_client_with_flags_and_session(
                        core,
                        b"resize",
                        ClientFlags::TERMINAL,
                        Some(session),
                    );
                    core.with_registry_mut(|registry| {
                        let client = registry
                            .client_mut(client)
                            .unwrap();
                        client
                            .tty_mut()
                            .set_size(size, Size::default());
                    });
                }
                let mut target = crate::command::cmd_find::FindState::default();
                target.fill_from_winlink(core, link, FindFlags::empty());
                for (text, expected) in [
                    (b"resize-window -A".as_slice(), large),
                    (b"resize-window -a".as_slice(), small),
                    (b"resize-window -Aa".as_slice(), large),
                ] {
                    // When
                    let list = CmdList::parse(core, text, None)
                        .unwrap_or_else(|error| panic!("{}", String::from_utf8_lossy(&error.message())));
                    let state = Rc::new(QueueState::new(core, Some(&target), None, QueueStateFlags::NO_HOOKS));
                    CommandQueues::new(core).append(None, cmdq_get_command(list, Some(state)));
                    assert_eq!(cmdq_next(None, &mut driver.io_context()), 1, "command {text:?}");

                    // Then
                    core.with_registry(|registry| {
                        let window = registry
                            .window(window)
                            .unwrap();
                        assert_eq!(window.manual_size(), expected, "command {text:?}");
                        assert_eq!(window.size(), expected, "applied command {text:?}");
                        let policy = window
                            .options()
                            .get_only(b"window-size")
                            .unwrap();
                        assert_eq!(policy.required_number(b"window-size"), 2, "manual policy {text:?}");
                    });
                }
            })
            .unwrap();
        }
    }
}
