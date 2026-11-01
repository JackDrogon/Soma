use std::{ptr, slice};

use bstr::BString;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_kernel::error::{Error, UiError};
use soma_kernel::queue_item::QueueFlow;
use soma_language::catalogue::prompt::CMD_CLEAR_PROMPT_HISTORY_ENTRY;
use soma_language::command::Command;
use soma_text::c_string::c_string_bytes;
use soma_ui::prompt::history_view::PromptHistoryView;
use soma_ui::prompt::prompt_kind::PromptKind;

pub(crate) const CMD_SHOW_PROMPT_HISTORY_EXEC: CmdExec = cmd_show_prompt_history_exec;
/// Executes `show-prompt-history` and `clear-prompt-history`, port of `cmd_show_prompt_history_exec()`
/// in `cmd-show-prompt-history.c`. Prints numbered entries or clears all history kinds or one `-T`
/// kind; unknown kind names are reported before history is changed.
/// # Errors
/// Reports and returns an invalid `-T` kind without printing or clearing any history.
fn cmd_show_prompt_history_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let requested_type = arguments.get(b'T');
    let clear = ptr::eq(command.entry(), &CMD_CLEAR_PROMPT_HISTORY_ENTRY);
    // Step 1: resolve the selected kinds before any output or mutation; all-kinds order is fixed.
    let selected;
    let kinds: &[PromptKind] = if let Some(type_name) = requested_type {
        selected = PromptKind::from_name(c_string_bytes(type_name));
        if selected == PromptKind::PROMPT_TYPE_INVALID {
            let error = Error::from(UiError::PromptHistoryTypeInvalid {
                name: BString::from(type_name),
            });
            ctx.report(&error);
            return Err(error);
        }
        slice::from_ref(&selected)
    } else {
        &PromptKind::HISTORY_KINDS
    };
    // Step 2: clear silently, or print each heading before sampling its entries and trailing blank line.
    let command_pack = ctx.command_borrow();
    for &history_type in kinds {
        if clear {
            PromptHistoryView::new(
                command_pack
                    .ui()
                    .history(),
            )
            .clear(history_type);
            continue;
        }
        print_history_heading(
            ctx,
            history_type
                .name()
                .as_bytes(),
        );
        let entries = PromptHistoryView::new(
            command_pack
                .ui()
                .history(),
        )
        .entries(history_type);
        for (index, value) in entries
            .iter()
            .enumerate()
        {
            print_history_entry(ctx, index + 1, value);
        }
        ctx.print_data(b"");
    }
    Ok(QueueFlow::Normal)
}

/// Prints a raw-byte history-kind heading with its embedded newline through queue output.
fn print_history_heading(ctx: &CmdCtx<'_, '_>, type_name: &[u8]) {
    ctx.print_fmt(|message| {
        message.bytes(b"History for ");
        message.bytes(type_name);
        message.bytes(b":\n");
    });
}

/// Prints one history entry with its one-based position using upstream's signed `%d` representation.
fn print_history_entry(ctx: &CmdCtx<'_, '_>, position: usize, value: &[u8]) {
    ctx.print_fmt(|message| {
        // The history position was printed with `%d`, so it keeps its signed
        // reading of the unsigned counter.
        write!(message, "{}: ", position as i32);
        message.bytes(value);
    });
}

#[cfg(test)]
mod tests {
    mod history_commands {
        use std::rc::Rc;

        use bstr::BString;
        use soma_client::exit_reply::ExitReply;
        use soma_command::parser;
        use soma_command::queue::queues::cmdq_next;
        use soma_kernel::client_flags::ClientFlags;
        use soma_kernel::key::key::Key;
        use soma_kernel::model_key::ClientKey;
        use soma_queue::queue_item_batch::cmdq_get_command;
        use soma_test_harness::local_runtime::run_local as run_role;
        use soma_ui::prompt::continuation::{CommandPromptState, PromptContinuation};
        use soma_ui::prompt::history_view::PromptHistoryView;
        use soma_ui::prompt::options::PromptOptions;
        use soma_ui::prompt::prompt::{Prompt, PromptResult};
        use soma_ui::prompt::prompt_flags::PromptFlags;
        use soma_ui::prompt::prompt_input::{PromptInput, PromptKeyAction};
        use soma_ui::prompt::prompt_kind::PromptKind;

        use crate::test_fixtures::root::control::{queued_client, replies};
        use crate::test_fixtures::{CommandFixture, IoFixture};
        use crate::{table, test_fixtures};

        /// Accepts a real prompt edit so history is populated through its production insertion path.
        fn accept_history(core: &CommandFixture, line: &[u8], kind: PromptKind) {
            let ui = core.ui_borrow();
            let state = CommandPromptState::new(
                Box::default(),
                PromptFlags::empty(),
                kind,
                None,
                Vec::new(),
                0,
                Vec::new(),
            );
            let mut prompt = Prompt::new(
                ui.prompt(),
                PromptOptions {
                    input: BString::from(line),
                    kind,
                    flags: PromptFlags::NO_FORMAT,
                    continuation: Some(PromptContinuation::CommandPrompt(state)),
                    ..Default::default()
                },
            );
            let mut input = PromptInput::new(ui.prompt(), |edit: &mut dyn FnMut(&mut Prompt)| edit(&mut prompt));
            let PromptKeyAction::Callback(call, _) = input.handle_key(Key::from_char('\r'), &mut 0) else {
                panic!("accepted history must prepare a callback");
            };
            let (_, released) = input.finish_input(call, PromptResult::PROMPT_CLOSE);
            assert!(released.is_none());
            prompt
                .free()
                .release(
                    core.client_borrow()
                        .queue(),
                    core.client_borrow()
                        .pins(),
                    ui.prompt()
                        .panes(),
                );
        }

        /// A real command queue dispatch, retaining only its history payload rather than dynamic control guards.
        fn execute(
            core: &CommandFixture,
            driver: &mut IoFixture,
            client: ClientKey,
            command: &[u8],
        ) -> Vec<Vec<u8>> {
            let before = replies(core, client).len();
            let commands = parser::entry::parse(core.command_borrow(), command, None)
                .unwrap_or_else(|_| panic!("command {command:?}"));
            core.client_borrow()
                .admission()
                .append(Some(client), cmdq_get_command(commands, None));
            assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
            let mut lines = replies(core, client)
                .into_iter()
                .skip(before);
            let mut messages = Vec::new();
            while let Some(mut line) = lines.next() {
                if line.starts_with(b"%") {
                    continue;
                }
                // Control transport splits the heading's embedded newline from its message terminator.
                if line.starts_with(b"History for ") {
                    assert_eq!(lines.next(), Some(Vec::new()), "history heading must end in a newline");
                    line.push(b'\n');
                }
                messages.push(line);
            }
            messages
        }

        /// A control client that preserves the history's non-UTF-8 bytes.
        fn client(core: &CommandFixture) -> ClientKey {
            test_fixtures::initialize_options(core.mux_borrow());
            let client = queued_client(core);
            core.client_borrow()
                .with_clients_mut(|clients| {
                    let client = clients
                        .client_mut(client)
                        .unwrap();
                    client.apply_flags(ClientFlags::CONTROL | ClientFlags::UTF8, ClientFlags::empty());
                });
            accept_history(core, b"command-\xff", PromptKind::PROMPT_TYPE_COMMAND);
            accept_history(core, b"search-\xfe", PromptKind::PROMPT_TYPE_SEARCH);
            client
        }

        /// Given both histories, when shown with and without -T, then headings, order and bytes stay exact.
        #[test]
        fn show_type_selection_preserves_headings_order_and_bytes() {
            run_role(|| async {
                // Given
                let owner = Rc::new(CommandFixture::with_executor(&table::EXECUTOR));
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = IoFixture::start(owner).unwrap();
                let client = client(core);
                // When / Then
                for (command, expected) in [
                    (
                        b"show-prompt-history -T command".as_slice(),
                        vec![b"History for command:\n".to_vec(), b"1: command-\xff".to_vec(), vec![]],
                    ),
                    (
                        b"show-prompt-history -T search".as_slice(),
                        vec![b"History for search:\n".to_vec(), b"1: search-\xfe".to_vec(), vec![]],
                    ),
                    (
                        b"show-prompt-history".as_slice(),
                        vec![
                            b"History for command:\n".to_vec(),
                            b"1: command-\xff".to_vec(),
                            vec![],
                            b"History for search:\n".to_vec(),
                            b"1: search-\xfe".to_vec(),
                            vec![],
                        ],
                    ),
                ] {
                    assert_eq!(execute(core, &mut driver, client, command), expected, "command {command:?}");
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given both histories, when cleared with -T or without it, then only the selected kinds disappear.
        #[test]
        fn clear_selects_one_kind_or_all_kinds() {
            run_role(|| async {
                // Given
                let owner = Rc::new(CommandFixture::with_executor(&table::EXECUTOR));
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = IoFixture::start(owner).unwrap();
                let client = client(core);
                let ui = core.ui_borrow();
                // When / Then
                assert!(execute(core, &mut driver, client, b"clear-prompt-history -T search").is_empty());
                assert_eq!(
                    execute(core, &mut driver, client, b"show-prompt-history -T search"),
                    [b"History for search:\n".to_vec(), vec![]]
                );
                assert_eq!(
                    PromptHistoryView::new(ui.history()).entries(PromptKind::PROMPT_TYPE_COMMAND),
                    [BString::from(b"command-\xff")]
                );
                assert!(execute(core, &mut driver, client, b"clear-prompt-history -T command").is_empty());
                assert!(
                    PromptHistoryView::new(ui.history())
                        .entries(PromptKind::PROMPT_TYPE_COMMAND)
                        .is_empty()
                );
                accept_history(core, b"again", PromptKind::PROMPT_TYPE_COMMAND);
                accept_history(core, b"again", PromptKind::PROMPT_TYPE_SEARCH);
                assert!(execute(core, &mut driver, client, b"clear-prompt-history").is_empty());
                assert_eq!(
                    execute(core, &mut driver, client, b"show-prompt-history"),
                    [b"History for command:\n".to_vec(), vec![], b"History for search:\n".to_vec(), vec![]]
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given invalid -T names, when either command runs, then the error bytes and histories are preserved.
        #[test]
        fn invalid_types_report_exact_errors_without_clearing_history() {
            run_role(|| async {
                // Given
                let owner = Rc::new(CommandFixture::with_executor(&table::EXECUTOR));
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = IoFixture::start(owner).unwrap();
                let client = client(core);
                for command_name in [b"show-prompt-history".as_slice(), b"clear-prompt-history"] {
                    for name in [b"unknown".as_slice(), b"", b"Search", b"\xff"] {
                        let mut command = command_name.to_vec();
                        command.extend_from_slice(b" -T \"");
                        command.extend_from_slice(if name == b"\xff" { b"\\377" } else { name });
                        command.push(b'"');
                        let mut expected = b"invalid type: ".to_vec();
                        expected.extend_from_slice(name);
                        // When / Then
                        assert_eq!(execute(core, &mut driver, client, &command), [expected]);
                        assert_eq!(
                            PromptHistoryView::new(
                                core.ui_borrow()
                                    .history()
                            )
                            .entries(PromptKind::PROMPT_TYPE_COMMAND),
                            [BString::from(b"command-\xff")]
                        );
                        assert_eq!(
                            PromptHistoryView::new(
                                core.ui_borrow()
                                    .history()
                            )
                            .entries(PromptKind::PROMPT_TYPE_SEARCH),
                            [BString::from(b"search-\xfe")]
                        );
                        core.client_borrow()
                            .with_clients(|clients| {
                                let client = clients
                                    .client(client)
                                    .unwrap();
                                assert!(matches!(
                                    client.exit_reply(),
                                    ExitReply::Exit {
                                        status: 1,
                                        ..
                                    }
                                ));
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
    }
}
