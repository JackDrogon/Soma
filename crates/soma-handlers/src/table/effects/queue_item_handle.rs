//! `queue::queue_item_handle` rules witnessed through real command effects.

mod buffer_failures {
    use std::rc::Rc;

    use soma_command::parser;
    use soma_command::queue::queues::cmdq_next;
    use soma_command::target::find_state::FindState;
    use soma_error::error::Message;
    use soma_language::arg_string::ArgString;
    use soma_language::arg_value::ArgValue;
    use soma_language::catalogue::registration;
    use soma_language::cmd_list::CmdList;
    use soma_language::target::FindFlags;
    use soma_queue::queue_item_batch::cmdq_get_command;
    use soma_queue::queue_state::{QueueState, QueueStateFlags};
    use soma_server::server_io::ServerIo;
    use soma_test_harness::local_runtime;

    use crate::test_fixtures::{CommandFixture, finish_loading, live_snapshot};

    /// Queues real argv bytes, with a same-group command that must be pruned after failure.
    fn assert_failure(
        core: &CommandFixture,
        words: &[&[u8]],
        current: Option<&FindState>,
        expected: &[u8],
        io: &mut ServerIo<'_>,
    ) {
        let mut values: Vec<_> = words
            .iter()
            .map(|word| ArgValue::String(ArgString::from(*word)))
            .collect();
        let mut list = CmdList::new(
            core.client_borrow()
                .queue()
                .list_groups(),
            core.mux_borrow()
                .widths(),
        );
        registration::append_parsed(&mut list, &mut values, None, 0, Default::default()).unwrap();
        let mut pruned = parser::entry::parse(core.command_borrow(), b"set-buffer -b pruned unreachable", None)
            .unwrap_or_else(|error| panic!("pruned command fixture: {:?}", error.message()));
        list.append_all(Rc::get_mut(&mut pruned).unwrap());
        let state = Rc::new(
            core.mux_borrow()
                .with_registry(|registry| {
                    QueueState::new(
                        current.and_then(|current| live_snapshot(current, registry)),
                        None,
                        QueueStateFlags::NO_HOOKS,
                    )
                }),
        );
        core.client_borrow()
            .admission()
            .append(None, cmdq_get_command(Rc::new(list), Some(state)));
        let ui = core.ui_borrow();
        let before = ui
            .message_log()
            .newest_first()
            .len();

        // When
        assert_eq!(cmdq_next(core.command_borrow(), None, io), 1, "command {words:?}");

        // Then
        let formats = core.format_borrow();
        assert!(
            formats
                .buffers()
                .get(b"pruned")
                .is_none(),
            "failed group continued: {words:?}"
        );
        let messages = ui
            .message_log()
            .newest_first();
        assert_eq!(messages.len(), before + 2, "report count for {words:?}");
        assert_eq!(
            messages[0]
                .text
                .as_slice(),
            [b"message: ".as_slice(), expected].concat()
        );
        assert!(
            messages[1]
                .text
                .starts_with(b"command: "),
            "command log missing for {words:?}"
        );
    }

    /// Given empty buffers and raw-byte names, when commands fail, then each reports once and prunes its group.
    #[test]
    fn lookup_wording_and_group_pruning() {
        use crate::test_fixtures;

        local_runtime::run_local(|| async {
            // Given
            let owner = test_fixtures::production_core();
            let root = owner.shared_state();
            let core = root.as_ref();
            test_fixtures::initialize_options(owner.mux_borrow());
            let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
            finish_loading(core.command_borrow(), &mut driver.io_context());
            let cases: &[(&[&[u8]], &[u8])] = &[
                (&[b"delete-buffer"], b"no buffer"),
                (&[b"delete-buffer", b"-b", b"missing-\xff"], b"unknown buffer: missing-\xff"),
                (&[b"set-buffer", b"-n", b"renamed"], b"no buffer"),
                (&[b"set-buffer", b"-b", b"missing-\xfe", b"-n", b"renamed"], b"unknown buffer: missing-\xfe"),
                (&[b"show-buffer"], b"no buffers"),
                (&[b"show-buffer", b"-b", b"missing-\xff"], b"no buffer missing-\xff"),
                (&[b"save-buffer", b"unused"], b"no buffers"),
                (&[b"save-buffer", b"-b", b"missing-\xfe", b"unused"], b"no buffer missing-\xfe"),
                (&[b"list-buffers", b"-O", b"invalid"], b"invalid sort order"),
            ];
            for &(words, expected) in cases {
                assert_failure(core, words, None, expected, &mut driver.io_context());
            }
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    /// Given a live pane and no buffers, when pasting, then unnamed absence is silent and named absence fails.
    /// An exited pane fails before buffer lookup, even when the requested buffer is also missing.
    #[test]
    fn pane_exit_precedes_buffer_lookup() {
        use std::os::unix::net;

        use soma_command::parser;
        use soma_server::session_links;

        use crate::test_fixtures;
        use crate::test_fixtures::root;
        use crate::test_fixtures::root::clients;

        local_runtime::run_local(|| async {
            // Given
            let owner = test_fixtures::production_core();
            test_fixtures::initialize_options(owner.mux_borrow());
            let root = owner.shared_state();
            let core = root.as_ref();
            let (window, pane, _) = root::split_window(core, 80, 24);
            let mux = core.mux_borrow();
            let (socket, _peer) = net::UnixStream::pair().unwrap();
            test_fixtures::install_pty(mux, pane, socket.into());
            let session = clients::session(core, b"buffers");
            let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
            session_links::set_current(core.server_borrow(), session, Some(link));
            let mut current = FindState::default();
            mux.with_registry(|registry| {
                current.fill_from_winlink_pane(registry, link, pane, FindFlags::empty())
            });
            let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
            finish_loading(core.command_borrow(), &mut driver.io_context());
            let list = parser::entry::parse(core.command_borrow(), b"paste-buffer", None)
                .unwrap_or_else(|error| panic!("paste command fixture: {:?}", error.message()));
            let state = Rc::new(mux.with_registry(|registry| {
                QueueState::new(live_snapshot(&current, registry), None, QueueStateFlags::NO_HOOKS)
            }));
            core.client_borrow()
                .admission()
                .append(None, cmdq_get_command(list, Some(state)));
            let ui = core.ui_borrow();
            let before = ui
                .message_log()
                .newest_first()
                .len();

            // When / Then
            assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
            let messages = ui
                .message_log()
                .newest_first();
            assert_eq!(
                messages.len(),
                before + 1,
                "messages: {:?}",
                messages
                    .iter()
                    .map(|entry| &entry.text)
                    .collect::<Vec<_>>()
            );
            assert_failure(
                core,
                &[b"paste-buffer", b"-b", b"missing-\xff"],
                Some(&current),
                b"no buffer missing-\xff",
                &mut driver.io_context(),
            );
            mux.with_registry_and_pane_process_mut(|registry, processes| {
                let process = processes
                    .processes_mut()
                    .get_mut(pane)
                    .unwrap();
                let owner = registry
                    .pane_mut(pane)
                    .unwrap();
                process.record_exit_status(0);
                owner.mark_exit_status_ready();
            });
            assert_failure(
                core,
                &[b"paste-buffer", b"-b", b"missing-\xff"],
                Some(&current),
                b"target pane has exited",
                &mut driver.io_context(),
            );
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }
}

mod handler_contracts {
    use std::rc::Rc;

    use bstr::BString;
    use soma_command::parser;
    use soma_command::queue::cmd_ctx::CmdCtx;
    use soma_command::queue::cmd_cx::CmdCx;
    use soma_command::queue::executor::{CmdAsync, CmdResult, CommandResult, Executor};
    use soma_command::queue::queues::cmdq_next;
    use soma_error::error::Message;
    use soma_id::queue_item::QueueFlow;
    use soma_language::command::Command;
    use soma_language::command_id::CommandId;
    use soma_queue::queue_item_batch::cmdq_get_command;
    use soma_queue::queue_state::{QueueState, QueueStateFlags};
    use soma_server::server_io::ServerIo;
    use soma_test_harness::local_runtime;

    use crate::display::message;
    use crate::test_fixtures::{CommandFixture, finish_loading, mock};

    /// The queue-state format the test table writes each handler's outcome to.
    const OUTCOME: &[u8] = b"handler-outcome";

    /// Runs the production handler, then records how it ended in the running item's queue state.
    fn command(id: CommandId, command: &Command, context: &mut CmdCtx<'_, '_>) -> CmdResult {
        let result = mock::handler(id, command, context);
        let outcome: &[u8] = match &result {
            Ok(QueueFlow::Normal) => b"normal",
            Ok(QueueFlow::Stop) => b"stop",
            Err(_) => b"error",
        };
        context
            .state()
            .add_format(OUTCOME, |value| value.bytes(outcome));
        result
    }
    /// Records the real async display handler's result before the queue applies failure rules.
    async fn display_message(cx: CmdCx) -> CommandResult {
        let result = message::DISPLAY_MESSAGE(cx.clone()).await;
        let outcome: &[u8] = if result.is_ok() { b"normal" } else { b"error" };

        cx.step(move |context| {
            context
                .state()
                .add_format(OUTCOME, |value| value.bytes(outcome))
        })
        .await;

        result
    }

    /// Only display-message moved from this fixture's synchronous result observer to an async one.
    fn async_command(id: CommandId) -> Option<CmdAsync> {
        match id {
            CommandId::DisplayMessage => Some(|cx| Box::pin(display_message(cx))),
            _ => None,
        }
    }

    static EXECUTOR: Executor =
        Executor::new(command, mock::continuation, mock::prompt_input).with_async(async_command);

    /// A root whose queue runs the production handlers and records each outcome.
    pub(super) fn handler_core() -> Rc<CommandFixture> {
        Rc::new(CommandFixture::with_executor(&EXECUTOR))
    }

    /// Queues one clientless command without hooks and runs it; `None` means its handler failed.
    pub(super) fn execute(core: &CommandFixture, source: &[u8], io: &mut ServerIo<'_>) -> Option<QueueFlow> {
        let command = core.command_borrow();
        let list = parser::entry::parse(command, source, None)
            .unwrap_or_else(|error| panic!("handler fixture: {:?}", error.message()));
        let state = Rc::new(QueueState::new(None, None, QueueStateFlags::NO_HOOKS));
        core.client_borrow()
            .admission()
            .append(None, cmdq_get_command(list, Some(Rc::clone(&state))));
        cmdq_next(command, None, io);
        let outcome = state
            .formats()
            .get(OUTCOME)
            .map(|value| value.to_vec())
            .unwrap_or_else(|| panic!("the handler of {source:?} did not run"));
        match outcome.as_slice() {
            b"normal" => Some(QueueFlow::Normal),
            b"stop" => Some(QueueFlow::Stop),
            _ => None,
        }
    }

    mod pane_orders {
        use soma_command::parser;
        use soma_id::model_key::PaneKey;
        use soma_id::pane_id::PaneId;
        use soma_id::queue_item::QueueFlow;
        use soma_server::session_links;
        use soma_test_harness::local_runtime;

        use super::{execute, handler_core};
        use crate::test_fixtures;
        use crate::test_fixtures::root::clients;
        use crate::test_fixtures::{CommandFixture, root};

        /// The pane's public `%N` identity, which the queue resolves as a target like any client would write it.
        fn pane_id(core: &CommandFixture, pane: PaneKey) -> PaneId {
            core.mux_borrow()
                .with_registry(|registry| {
                    registry
                        .pane(pane)
                        .unwrap()
                        .id()
                })
        }

        /// Real command handlers need the same inherited option defaults as server startup.
        fn initialize_options(core: &CommandFixture) {
            use soma_config::options::schema::OptionScope;
            use soma_config::options::table::OPTIONS_TABLE;
            let mux = core.mux_borrow();
            for definition in OPTIONS_TABLE {
                for (scope, options) in [
                    (
                        OptionScope::SERVER,
                        mux.globals()
                            .global_options(),
                    ),
                    (
                        OptionScope::SESSION,
                        mux.globals()
                            .global_session_options(),
                    ),
                    (
                        OptionScope::WINDOW,
                        mux.globals()
                            .global_window_options(),
                    ),
                ] {
                    if definition
                        .scope
                        .contains(scope)
                    {
                        let command = definition
                            .default_command()
                            .and_then(|bytes| parser::entry::parse(core.command_borrow(), bytes, None).ok());
                        options
                            .borrow_mut()
                            .set_default(definition, command);
                    }
                }
            }
        }

        /// Given different index and stacking orders, when moving before, then both precede the target.
        #[test]
        fn same_window_moves_insert_before_in_both_orders() {
            assert_move_orders(b"move-pane -b", true);
        }

        /// Given different index and stacking orders, when moving after, then both follow the target.
        #[test]
        fn same_window_moves_insert_after_in_both_orders() {
            assert_move_orders(b"move-pane", false);
        }

        /// Executes one real move in its own process-local driver.
        fn assert_move_orders(command: &[u8], before: bool) {
            local_runtime::run_local(|| async {
                // Given
                let owner = handler_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                initialize_options(core);
                let (window, source_pane, target_pane) = root::split_window(core, 81, 24);
                let session = clients::session(core, b"orders");
                let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                let mux = core.mux_borrow();
                mux.with_registry_mut(|registry| {
                    registry
                        .window_mut(window)
                        .unwrap()
                        .move_pane_in_z_order(target_pane, 0);
                });
                session_links::set_current(core.server_borrow(), session, Some(link));
                let source = pane_id(core, source_pane);
                let target = pane_id(core, target_pane);
                let mut driver = test_fixtures::IoFixture::start(owner).unwrap();

                // When
                let source_text = [command, format!(" -s {source} -t {target}").as_bytes()].concat();
                let result = execute(core, &source_text, &mut driver.io_context());

                // Then
                assert_eq!(result, Some(QueueFlow::Normal), "command {command:?}");
                let expected = if before {
                    [source_pane, target_pane]
                } else {
                    [target_pane, source_pane]
                };
                mux.with_registry(|registry| {
                    let window = registry
                        .window(window)
                        .unwrap();
                    assert_eq!(window.panes(), expected, "index order for {command:?}");
                    assert_eq!(window.z_order(), expected, "stacking order for {command:?}");
                });
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given two pane geometries, when rotated up, then only index order and positions exchange.
        #[test]
        fn rotation_up_exchanges_geometry_without_rotating_stacking_order() {
            assert_rotation(b"rotate-window");
        }

        /// Given two pane geometries, when rotated down, then only index order and positions exchange.
        #[test]
        fn rotation_down_exchanges_geometry_without_rotating_stacking_order() {
            assert_rotation(b"rotate-window -D");
        }

        /// Executes one real rotation in its own process-local driver.
        fn assert_rotation(command: &[u8]) {
            local_runtime::run_local(|| async {
                // Given
                let owner = handler_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                initialize_options(core);
                let (window, first, second) = root::split_window(core, 81, 24);
                let session = clients::session(core, b"rotation");
                let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                let mux = core.mux_borrow();
                let geometry = mux.with_registry(|registry| {
                    [first, second].map(|key| {
                        let pane = registry
                            .pane(key)
                            .unwrap();
                        (pane.position(), pane.size(), pane.layout_cell())
                    })
                });
                session_links::set_current(core.server_borrow(), session, Some(link));
                let target = pane_id(core, first);
                let mut driver = test_fixtures::IoFixture::start(owner).unwrap();

                // When
                let source_text = [command, format!(" -t {target}").as_bytes()].concat();
                let result = execute(core, &source_text, &mut driver.io_context());

                // Then
                assert_eq!(result, Some(QueueFlow::Normal), "command {command:?}");
                mux.with_registry(|registry| {
                    let window = registry
                        .window(window)
                        .unwrap();
                    assert_eq!(window.panes(), [second, first], "index order");
                    assert_eq!(window.z_order(), [first, second], "stacking order");
                    for (key, expected) in [(first, geometry[1]), (second, geometry[0])] {
                        let pane = registry
                            .pane(key)
                            .unwrap();
                        assert_eq!((pane.position(), pane.size(), pane.layout_cell()), expected, "pane {key:?}");
                    }
                });
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    /// Given invalid handler arguments, when dispatched, then their raw diagnostics and error results stay exact.
    #[test]
    fn handler_errors_keep_bytes_and_failure_results() {
        use soma_config::options;

        use crate::test_fixtures;

        local_runtime::run_local(|| async {
            // Given
            let owner = handler_core();
            let root = owner.shared_state();
            let core = root.as_ref();
            let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
            finish_loading(core.command_borrow(), &mut driver.io_context());
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(options::option_def::OptionDef::find(b"message-limit").unwrap(), None);
            let cases: &[(&[u8], &[u8])] = &[
                (b"bind-key NotAKey", b"unknown key: NotAKey"),
                (b"unbind-key", b"missing key"),
                (b"unbind-key -a x", b"key given with -a"),
                (b"list-commands not-a-command", b"unknown command: not-a-command"),
                (b"set-buffer", b"no data specified"),
                (b"delete-buffer -b missing-\xfe", b"unknown buffer: missing-\xfe"),
                (b"set-environment '' value", b"empty variable name"),
                (b"set-environment A=B value", b"variable name contains ="),
                (b"set-environment -u A value", b"can't specify a value with -u"),
                (b"set-environment -r A value", b"can't specify a value with -r"),
                (b"set-environment A", b"no value specified"),
                (b"show-environment", b"no current session"),
                (b"show-prompt-history -T invalid", b"invalid type: invalid"),
                (b"attach-session", b"no sessions"),
                (b"display-message -F '#{pane_id}' ignored", b"only one of -F or argument must be given"),
                (b"set-hook", b"missing argument"),
                (b"set-hook -B invalid", b"invalid subscription: invalid"),
                (b"server-access", b"missing user or group argument"),
            ];
            for &(source, diagnostic) in cases {
                // When
                let result = execute(core, source, &mut driver.io_context());
                let messages = core
                    .ui_borrow()
                    .message_log()
                    .newest_first();
                let expected = [b"message: ".as_slice(), diagnostic].concat();
                // Then
                assert!(result.is_none(), "source {:?}", source);
                assert_eq!(
                    messages[0]
                        .text
                        .as_slice(),
                    expected,
                    "source {:?}",
                    source
                );
            }
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    /// Given byte-valued environment and buffers, when handlers mutate them, then values and success stay exact.
    #[test]
    fn handler_mutations_keep_non_utf8_values() {
        use crate::test_fixtures;

        local_runtime::run_local(|| async {
            // Given
            let owner = handler_core();
            let root = owner.shared_state();
            let core = root.as_ref();
            let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
            // When / Then
            for source in [b"set-environment -g RAW value-\xfe".as_slice(), b"set-buffer -b raw value-\xfe"] {
                assert_eq!(
                    execute(core, source, &mut driver.io_context()),
                    Some(QueueFlow::Normal),
                    "{source:?}"
                );
            }
            {
                let globals = core
                    .mux_borrow()
                    .globals();
                let environment = globals
                    .global_environment()
                    .borrow();
                assert_eq!(
                    environment
                        .find(b"RAW")
                        .unwrap()
                        .value(),
                    Some(BString::from(b"value-\xfe"))
                );
            }
            let formats = core.format_borrow();
            {
                let buffer = formats
                    .buffers()
                    .get(b"raw")
                    .unwrap();
                assert_eq!(buffer.data(), b"value-\xfe");
            }
            assert_eq!(
                execute(core, b"delete-buffer -b raw", &mut driver.io_context()),
                Some(QueueFlow::Normal)
            );
            assert!(
                formats
                    .buffers()
                    .get(b"raw")
                    .is_none(),
                "buffer was not deleted"
            );
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    /// Given a named raw-byte buffer, when appended and renamed, then bytes and replacement order stay exact.
    #[test]
    fn buffer_append_and_rename_keep_raw_bytes() {
        use crate::test_fixtures;

        local_runtime::run_local(|| async {
            // Given
            let owner = handler_core();
            let root = owner.shared_state();
            let core = root.as_ref();
            let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
            assert_eq!(
                execute(core, b"set-buffer -b raw first-\xfe", &mut driver.io_context()),
                Some(QueueFlow::Normal)
            );

            // When
            assert_eq!(
                execute(core, b"set-buffer -a -b raw second-\xfd", &mut driver.io_context()),
                Some(QueueFlow::Normal)
            );
            assert_eq!(
                execute(core, b"set-buffer -b raw -n renamed", &mut driver.io_context()),
                Some(QueueFlow::Normal)
            );

            // Then
            let formats = core.format_borrow();
            assert!(
                formats
                    .buffers()
                    .get(b"raw")
                    .is_none(),
                "rename kept the old buffer"
            );
            let buffer = formats
                .buffers()
                .get(b"renamed")
                .unwrap();
            assert_eq!(buffer.data(), b"first-\xfesecond-\xfd", "buffer bytes changed");
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    mod command_rendering {
        use soma_id::queue_item::QueueFlow;
        use soma_test_harness::local_runtime;

        use super::{execute, handler_core};
        use crate::test_fixtures;

        /// Given aliases and an empty format, when listed, then both one entry and the full table succeed.
        #[test]
        fn empty_command_formats_suppress_output_without_losing_aliases() {
            local_runtime::run_local(|| async {
                // Given
                let owner = handler_core();
                let core = owner.shared_state();
                let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
                // When / Then
                for command in [b"list-commands -F '' capturep".as_slice(), b"list-commands -F ''"] {
                    assert_eq!(
                        execute(&core, command, &mut driver.io_context()),
                        Some(QueueFlow::Normal),
                        "{command:?}"
                    );
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given visible and hidden environment entries, when shown globally, then either filter succeeds.
        #[test]
        fn environment_filters_accept_visible_hidden_and_shell_forms() {
            local_runtime::run_local(|| async {
                // Given
                let owner = handler_core();
                let core = owner.shared_state();
                let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
                for command in
                    [b"set-environment -g RAW value-\xff".as_slice(), b"set-environment -gh SECRET value"]
                {
                    assert_eq!(execute(&core, command, &mut driver.io_context()), Some(QueueFlow::Normal));
                }
                // When / Then
                for command in
                    [b"show-environment -g".as_slice(), b"show-environment -gh", b"show-environment -gs RAW"]
                {
                    assert_eq!(
                        execute(&core, command, &mut driver.io_context()),
                        Some(QueueFlow::Normal),
                        "{command:?}"
                    );
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }
}

mod context_snapshots {
    use soma_id::queue_item::QueueFlow;
    use soma_test_harness::local_runtime;

    use super::handler_contracts;
    use super::handler_contracts::handler_core;
    use crate::test_fixtures::finish_loading;

    /// Given a clientless context, when it runs a literal display command, then it logs the unchanged bytes.
    #[test]
    fn clientless_display_keeps_literal_non_utf8_bytes() {
        use soma_config::options;

        use crate::test_fixtures;

        local_runtime::run_local(|| async {
            // Given
            let owner = handler_core();
            let root = owner.shared_state();
            let core = root.as_ref();
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(options::option_def::OptionDef::find(b"message-limit").unwrap(), None);
            let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
            finish_loading(core.command_borrow(), &mut driver.io_context());

            // When
            let result =
                handler_contracts::execute(core, b"display-message -l raw-\xfe", &mut driver.io_context());

            // Then
            assert_eq!(result, Some(QueueFlow::Normal), "clientless display failed");
            let messages = core
                .ui_borrow()
                .message_log()
                .newest_first();
            assert_eq!(
                messages[0]
                    .text
                    .as_slice(),
                b"message: raw-\xfe",
                "display bytes changed"
            );
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }
}
