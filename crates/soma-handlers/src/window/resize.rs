use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_kernel::error::{CommandError, Error, NumberArgument, Result};
use soma_kernel::geometry::Size;
use soma_kernel::number::parse_number;
use soma_kernel::option_choices::WindowSizePolicy;
use soma_kernel::queue_item::QueueFlow;
use soma_language::command::Command;
use soma_mux::window::window::{WINDOW_MAXIMUM, WINDOW_MINIMUM};
use soma_server::window_resizes::{WindowResizes, default_window_size};

pub(crate) const CMD_RESIZE_WINDOW_EXEC: CmdExec = cmd_resize_window_exec;
/// Executes `resize-window`, port of `cmd_resize_window_exec()` in `cmd-resize-window.c`.
/// Validates adjustment and `-x`/`-y`, applies directional (`-LRUD`) or largest/smallest-client (`-A`/`-a`)
/// sizing to `-t`, switches to manual window-size policy, and recalculates it. Numeric failures are reported.
/// # Panics
/// Panics if the resolved session/window or a counted adjustment argument is absent.
/// # Errors
/// Reports and returns invalid adjustment, width or height before committing manual sizing.
fn cmd_resize_window_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let target = ctx.target();
    let command_pack = ctx.command_borrow();
    let window_key = target
        .window_key()
        .expect("resize window key");
    // Step 1: reject numeric arguments before changing the window's sizing policy.
    let (
        adjust,
        Size {
            width: mut sx,
            height: mut sy,
        },
    ) = requested_window_dimensions(command, ctx)?;
    // Step 2: apply direction first, then let client-size selection override both dimensions.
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
            command_pack.server(),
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
            command_pack.server(),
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
    // Step 3: commit the manual policy and dimensions together before recalculation.
    command_pack
        .mux()
        .with_registry_mut(|registry| {
            let window = registry
                .window_mut(window_key)
                .expect("resize window is registered");
            window
                .options_mut()
                .set_number(b"window-size", WindowSizePolicy::Manual as i64);
            window.set_manual_size(Size {
                width: sx,
                height: sy,
            });
        });
    WindowResizes::new(command_pack.server()).recalculate(window_key, true);
    Ok(QueueFlow::Normal)
}

/// Reads adjustment, width and height in the validation order of `cmd_resize_window_exec()`.
/// Unspecified dimensions retain the live window size; this does not mutate the window.
/// # Panics
/// Panics if the queue-resolved window is absent.
/// # Errors
/// Reports and returns the first invalid adjustment, width or height.
fn requested_window_dimensions(command: &Command, ctx: &CmdCtx<'_, '_>) -> Result<(u32, Size)> {
    let arguments = command.args();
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
    let window = ctx
        .target()
        .window_key()
        .expect("resize window key");
    let command_pack = ctx.command_borrow();
    let mut size = command_pack
        .mux()
        .with_registry(|registry| {
            registry
                .window(window)
                .expect("resize window is registered")
                .size()
        });
    for (flag, dimension, argument) in
        [(b'x', &mut size.width, NumberArgument::Width), (b'y', &mut size.height, NumberArgument::Height)]
    {
        if arguments.flag_count(flag) == 0 {
            continue;
        }
        *dimension = match arguments.number(flag, WINDOW_MINIMUM as i64, WINDOW_MAXIMUM as i64) {
            Ok(value) => value as u32,
            Err(refusal) => {
                let error = Error::from(CommandError::ArgumentsNumber {
                    argument,
                    refusal,
                });
                ctx.report(&error);
                return Err(error);
            }
        };
    }
    Ok((adjust, size))
}

#[cfg(test)]
mod tests {
    use soma_kernel::error::Message;

    mod client_size_selection {
        use std::rc::Rc;

        use soma_command::queue::queues::cmdq_next;
        use soma_command::target::find_state::FindState;
        use soma_config::options::schema::OptionScope;
        use soma_config::options::table::OPTIONS_TABLE;
        use soma_kernel::client_flags::ClientFlags;
        use soma_kernel::geometry::Size;
        use soma_kernel::target::FindFlags;
        use soma_queue::queue_item_batch::cmdq_get_command;
        use soma_queue::queue_state::{QueueState, QueueStateFlags};
        use soma_test_harness::local_runtime::run_local as run_role;

        use super::*;
        use crate::test_fixtures::IoFixture;
        use crate::test_fixtures::root::clients::{
            self as test_fixtures, register_test_client_with_flags_and_session,
        };

        /// Given two attached terminals, when -A or -a resizes, then the command commits the selected policy size.
        #[test]
        fn largest_and_smallest_flags_select_client_sizes_and_manual_policy() {
            use soma_command::parser;
            use soma_server::{layout_fix, pane_create, session_links, window_lifecycle};

            use crate::test_fixtures as command_test_support;
            use crate::test_fixtures::live_snapshot;
            run_role(|| async {
                // Given
                let owner = command_test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mux = core.mux_borrow();
                let mut driver = IoFixture::start(owner).unwrap();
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
                        mux.globals()
                            .global_options()
                    } else if definition
                        .scope
                        .contains(OptionScope::SESSION)
                    {
                        mux.globals()
                            .global_session_options()
                    } else {
                        mux.globals()
                            .global_window_options()
                    };
                    store
                        .borrow_mut()
                        .set_default(definition, None);
                }
                let session = test_fixtures::session(core, b"resize");
                let window = window_lifecycle::create_window(core.server_borrow(), 80, 24, 0, 0);
                let pane = pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default());
                mux.with_registry_mut(|registry| {
                    registry
                        .window_mut(window)
                        .unwrap()
                        .set_active(Some(pane));
                });
                layout_fix::init(core.server_borrow(), window, pane);
                let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                mux.with_registry_mut(|registry| {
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
                    core.client_borrow()
                        .with_clients_mut(|clients| {
                            let client = clients
                                .client_mut(client)
                                .unwrap();
                            client
                                .tty_mut()
                                .set_size(size, Size::default());
                        });
                }
                let mut target = FindState::default();
                mux.with_registry(|registry| target.fill_from_winlink(registry, link, FindFlags::empty()));
                for (text, expected) in [
                    (b"resize-window -A".as_slice(), large),
                    (b"resize-window -a".as_slice(), small),
                    (b"resize-window -Aa".as_slice(), large),
                ] {
                    // When
                    let list = parser::entry::parse(core.command_borrow(), text, None)
                        .unwrap_or_else(|error| panic!("{}", String::from_utf8_lossy(&error.message())));
                    let state = Rc::new(mux.with_registry(|registry| {
                        QueueState::new(live_snapshot(&target, registry), None, QueueStateFlags::NO_HOOKS)
                    }));
                    core.client_borrow()
                        .admission()
                        .append(None, cmdq_get_command(list, Some(state)));
                    assert_eq!(
                        cmdq_next(core.command_borrow(), None, &mut driver.io_context()),
                        1,
                        "command {text:?}"
                    );

                    // Then
                    mux.with_registry(|registry| {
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
