use crate::command::queue::CmdCtx;
use crate::command::table::{CmdExec, CmdResult};
use crate::kernel::error::{Error, UiError};
use crate::kernel::queue_item::QueueFlow;
use crate::language::Command;
use crate::language::catalogue::prompt::CMD_CLEAR_PROMPT_HISTORY_ENTRY;
use crate::text::c_string_bytes;
pub use crate::ui::prompt::PromptKind;
use crate::ui::prompt::history_view::PromptHistoryView;
use bstr::BString;
use std::ptr;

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
        std::slice::from_ref(&selected)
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
        use crate::client::ExitReply;
        use crate::command::queue::cmdq_next;
        use crate::command::test_support::CommandFixture;
        use crate::command::test_support::root::control::{queued_client, replies};
        use crate::command::test_support::{IoFixture, run_role};
        use crate::config::options::OptionOwner;
        use crate::kernel::client_flags::ClientFlags;
        use crate::kernel::model_key::ClientKey;
        use crate::queue::cmdq_get_command;
        use crate::ui::prompt::PromptKind;
        use crate::ui::prompt::history_view::PromptHistoryView;
        use crate::ui::test_support as U;

        /// A real command queue dispatch, retaining only its history payload rather than dynamic control guards.
        fn execute(
            core: &CommandFixture,
            driver: &mut IoFixture,
            client: ClientKey,
            command: &[u8],
        ) -> Vec<Vec<u8>> {
            let before = replies(core, client).len();
            let commands = crate::command::parser::parse(core.command_borrow(), command, None)
                .unwrap_or_else(|_| panic!("command {command:?}"));
            core.client_borrow()
                .admission()
                .append(Some(client), cmdq_get_command(commands, None));
            assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
            let lines = replies(core, client)
                .into_iter()
                .skip(before);
            lines
                .filter(|line| !line.starts_with(b"%"))
                .collect()
        }

        /// A control client that preserves the history's non-UTF-8 bytes.
        fn client(core: &CommandFixture) -> ClientKey {
            crate::command::test_support::initialize_options(core.mux_borrow());
            let client = queued_client(core);
            core.client_borrow()
                .with_clients_mut(|clients| {
                    let client = clients
                        .client_mut(client)
                        .unwrap();
                    client.apply_flags(ClientFlags::CONTROL | ClientFlags::UTF8, ClientFlags::empty());
                });
            U::history_view::add(
                &PromptHistoryView::new(
                    core.ui_borrow()
                        .history(),
                ),
                b"command-\xff",
                PromptKind::PROMPT_TYPE_COMMAND,
                core.options(OptionOwner::Global)
                    .number(b"prompt-history-limit") as usize,
            );
            U::history_view::add(
                &PromptHistoryView::new(
                    core.ui_borrow()
                        .history(),
                ),
                b"search-\xfe",
                PromptKind::PROMPT_TYPE_SEARCH,
                core.options(OptionOwner::Global)
                    .number(b"prompt-history-limit") as usize,
            );
            client
        }

        /// Given both histories, when shown with and without -T, then headings, order and bytes stay exact.
        #[test]
        fn show_type_selection_preserves_headings_order_and_bytes() {
            run_role(|| async {
                // Given
                let owner = crate::command::test_support::test_core();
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
                let owner = crate::command::test_support::test_core();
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
                    [bstr::BString::from(b"command-\xff")]
                );
                assert!(execute(core, &mut driver, client, b"clear-prompt-history -T command").is_empty());
                assert!(
                    PromptHistoryView::new(ui.history())
                        .entries(PromptKind::PROMPT_TYPE_COMMAND)
                        .is_empty()
                );
                U::history_view::add(
                    &PromptHistoryView::new(ui.history()),
                    b"again",
                    PromptKind::PROMPT_TYPE_COMMAND,
                    core.options(OptionOwner::Global)
                        .number(b"prompt-history-limit") as usize,
                );
                U::history_view::add(
                    &PromptHistoryView::new(ui.history()),
                    b"again",
                    PromptKind::PROMPT_TYPE_SEARCH,
                    core.options(OptionOwner::Global)
                        .number(b"prompt-history-limit") as usize,
                );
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
                let owner = crate::command::test_support::test_core();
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
                            [bstr::BString::from(b"command-\xff")]
                        );
                        assert_eq!(
                            PromptHistoryView::new(
                                core.ui_borrow()
                                    .history()
                            )
                            .entries(PromptKind::PROMPT_TYPE_SEARCH),
                            [bstr::BString::from(b"search-\xfe")]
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
