use crate::command::CommandBorrow;
use crate::command::parser::CommandParseInput;
use crate::command::queue::QueueItemHandle;
use crate::command::queue::queues::CommandQueues;
use crate::command::target::FindState;
use crate::kernel::error::Result;
use crate::kernel::queue_item::QueueItemId;
use crate::language::ArgValue;
use crate::language::{CmdList, Command};
use crate::platform::command_words::template_replace;
use crate::platform::log::{LogBytes, log_argv_bytes};
use crate::queue::PreparedCommand;
use crate::text::c_string_bytes;
use bstr::{BStr, BString};
use std::rc::Rc;

/// Reads an argument or its default for deferred instantiation, preserving the block early return.
/// Text expansion precedes client retention; `wait` ties later parsing to the current queue item.
fn prepare(
    command: &Command,
    queued: QueueItemHandle<'_>,
    index: usize,
    default_command: Option<&[u8]>,
    wait: bool,
    expand: bool,
) -> Box<PreparedCommand> {
    // Step 1: blocks share their parsed list without expanding text or retaining a client.
    let command_pack = queued.command_borrow();
    let item = queued.item_id();
    let mut state = Box::<PreparedCommand>::default();
    let text = match command
        .args()
        .value(index)
    {
        Some(ArgValue::Commands(list)) => {
            state.set_commands(Some(Rc::clone(list)));
            return state;
        }
        Some(value) => value.text(),
        None => match default_command {
            Some(default) => BStr::new(default),
            None => crate::fatalx!("argument out of range"),
        },
    };
    // Step 2: expand now, then retain the saved target client for later parsing.
    state.set_command(if expand {
        let expanded = crate::format::format_single_from_target(command_pack.formats(), item, text);
        BString::from(c_string_bytes(&expanded))
    } else {
        BString::from(text)
    });
    crate::log_debug!("args_make_commands_prepare: {}", LogBytes::new(state.command()));
    state
        .origin_mut()
        .item = wait.then_some(item);
    state
        .origin_mut()
        .file = command
        .file()
        .map(BString::from);
    state
        .origin_mut()
        .line = command.line();
    let (target_client, target) = queued.target_keys();
    state
        .origin_mut()
        .client = target_client;
    state.set_retained_client(target_client.map(|client| {
        command_pack
            .clients()
            .pins()
            .retain(client)
    }));
    // cmd_find_copy_state copies identities, not the source lookup policy.
    state
        .origin_mut()
        .target = target.snapshot();
    state
}

/// Releases the prepared owner at `args_make_commands_free()`'s original boundary.
pub(crate) fn release_prepared(command: CommandBorrow<'_>, mut prepared: Box<PreparedCommand>) {
    if let Some(pin) = prepared.take_pin() {
        command
            .clients()
            .pins()
            .release(pin);
    }
}

/// The first block command or text before the first space/comma, cut at its first NUL.
/// Port of `args_make_commands_get_command()` for prompt labels.
pub(crate) fn command_name(prepared: &PreparedCommand) -> &[u8] {
    let name = match prepared.commands() {
        Some(list) => match list
            .commands()
            .first()
        {
            Some(command) => command
                .entry()
                .name
                .as_bytes(),
            None => b"",
        },
        None => {
            let text = prepared
                .command()
                .as_slice();
            let end = text
                .iter()
                .position(|byte| b" ,".contains(byte))
                .unwrap_or(text.len());
            &text[..end]
        }
    };
    c_string_bytes(name)
}

/// Instantiates `%1`, `%2`… substitutions from a shared block or saved text and parse provenance.
/// Port of `args_make_commands()`; parser flags and line progress survive success and failure.
pub(crate) fn commands(
    command: CommandBorrow<'_>,
    prepared: &mut PreparedCommand,
    words: &[BString],
) -> Result<Rc<CmdList>> {
    // Step 1: blocks need no parser; only substitutions require a copied list.
    if let Some(list) = prepared.commands() {
        if words.is_empty() {
            return Ok(Rc::clone(list));
        }
        return Ok(Rc::new(
            list.copy_with_template(
                command
                    .clients()
                    .queue()
                    .list_groups(),
                command
                    .mux()
                    .widths(),
                words,
            ),
        ));
    }
    // Step 2: substitute the template before reconstructing command-layer parser input.
    crate::log_debug!("args_make_commands: {}", LogBytes::new(prepared.command()));
    log_argv_bytes(
        words
            .iter()
            .map(|word| word.as_slice()),
        "args_make_commands",
    );
    let mut text = prepared
        .command()
        .to_vec();
    for (index, word) in (1..).zip(words) {
        // Text without a `%` would only be copied again.
        if text.contains(&b'%') {
            text = template_replace(&text, word, index);
        }
        crate::log_debug!("args_make_commands: %{} {}: {}", index, LogBytes::new(word), LogBytes::new(&text));
    }
    crate::log_debug!("args_make_commands: {}", LogBytes::new(&text));
    // Step 3: persist parser progress even on failure, as the original retained input did.
    let origin = prepared.origin_mut();
    let mut input = CommandParseInput {
        flags: origin.flags,
        file: origin
            .file
            .clone(),
        line: origin.line,
        item: origin.item,
        client: origin.client,
        target: FindState::from_target(origin.target, origin.find_flags),
    };
    let result = crate::command::parser::parse(command, &text, Some(&mut input));
    origin.flags = input.flags;
    origin.line = input.line;
    result
}

/// The commands argument `index` of `command` makes, parsed at once; a
/// parse error is reported on `item` and returned to the caller.
/// Port of `args_make_commands_now()`; the prepared state releases its retained resources before returning.
pub(crate) fn args_make_commands_now(
    command_pack: CommandBorrow<'_>,
    command: &Command,
    item: QueueItemId,
    index: usize,
    expand: bool,
) -> Result<Rc<CmdList>> {
    let queued = CommandQueues::new(command_pack).item(item);
    let mut state = prepare(command, queued, index, None, false, expand);
    let result = commands(command_pack, &mut state, &[]);
    if let Err(error) = &result {
        CommandQueues::new(command_pack)
            .item(item)
            .report(error);
    }
    release_prepared(command_pack, state);
    result
}
/// Prepares an owned command argument using the queue's borrowed command inputs.
/// Port of `args_make_commands_prepare()`; text retains the target client, and `wait` ties parsing to `item`.
pub(crate) fn args_make_commands_prepare(
    command_pack: CommandBorrow<'_>,
    command: &Command,
    item: QueueItemId,
    index: usize,
    default_command: Option<&[u8]>,
    wait: bool,
    expand: bool,
) -> Box<PreparedCommand> {
    let queued = CommandQueues::new(command_pack).item(item);
    prepare(command, queued, index, default_command, wait, expand)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{BString, PreparedCommand, command_name, commands, prepare, release_prepared};

    pub(crate) mod preparation {
        use super::*;
        use crate::command::queue::queues::CommandQueues;
        use crate::command::queue::{CmdCtx, cmdq_next};
        use crate::command::table::{CmdExec, CmdResult};
        use crate::command::test_support::root::clients::{register_test_client_with_session, session};
        use crate::command::test_support::{IoFixture, run_role};
        use crate::kernel::queue_item::QueueFlow;
        use crate::language::test_support::command_from_spec;
        use crate::language::{ArgString, ArgValue, ArgumentParseKind, ArgumentParseSpec};
        use crate::language::{CmdEntryFlags, CmdList, Command, CommandId, CommandSpec, CommandTargetSpec};
        use crate::queue::cmdq_get_command;

        static PREPARE_TRACE_ENTRY: CommandSpec = CommandSpec {
            id: CommandId::AttachSession,
            name: "prepare-trace",
            description: "",
            alias: None,
            args: ArgumentParseSpec {
                template: "",
                lower: 0,
                upper: 3,
                cb: None,
            },
            usage: "",
            source: CommandTargetSpec::NONE,
            target: CommandTargetSpec::NONE,
            flags: CmdEntryFlags::empty(),
        };
        pub(crate) static HANDLERS: &[(&CommandSpec, CmdExec)] = &[(&PREPARE_TRACE_ENTRY, preparation_trace)];

        /// Runs against a dispatched item's real target client, without modifying queue internals.
        fn preparation_trace(command: &Command, context: &mut CmdCtx<'_, '_>) -> CmdResult {
            let command_pack = context.command_borrow();
            let client = context
                .target_client_key()
                .expect("dispatched target client");
            let item = context.item_id();
            let queued = CommandQueues::new(command_pack).item(item);
            let pins = || {
                command_pack
                    .clients()
                    .with_clients(|clients| {
                        clients
                            .client_pins(client)
                            .unwrap()
                    })
            };
            let mut trace = vec![("queued", pins())];
            let Some(ArgValue::Commands(list)) = command
                .args()
                .value(0)
            else {
                panic!("block fixture");
            };
            let shares = std::rc::Rc::strong_count(list);

            let mut block = prepare(command, queued, 0, None, true, true);
            assert!(std::rc::Rc::ptr_eq(
                block
                    .commands()
                    .as_ref()
                    .unwrap(),
                list
            ));
            assert_eq!(std::rc::Rc::strong_count(list), shares + 1);
            assert!(
                block
                    .command()
                    .is_empty()
            );
            assert!(
                block
                    .take_pin()
                    .is_none()
            );
            assert!(
                block
                    .origin_mut()
                    .item
                    .is_none()
            );
            assert!(
                block
                    .origin_mut()
                    .client
                    .is_none()
            );
            assert!(
                block
                    .origin_mut()
                    .file
                    .is_none()
            );
            assert_eq!(
                block
                    .origin_mut()
                    .line,
                0
            );
            trace.push(("block bypassed expansion and pin", pins()));
            release_prepared(command_pack, block);
            assert_eq!(std::rc::Rc::strong_count(list), shares);

            let mut text = prepare(command, queued, 1, None, true, true);
            assert_eq!(text.command(), b"display-message prepare-trace".as_slice());
            assert_eq!(
                text.origin_mut()
                    .item,
                Some(item)
            );
            assert_eq!(
                text.origin_mut()
                    .client,
                Some(client)
            );
            assert_eq!(
                text.origin_mut()
                    .file
                    .as_ref()
                    .map(|file| file.as_slice()),
                Some(b"prepare-source".as_slice())
            );
            assert_eq!(
                text.origin_mut()
                    .line,
                17
            );
            assert_eq!(
                text.origin_mut()
                    .target,
                queued
                    .target()
                    .snapshot()
            );
            assert!(
                text.origin_mut()
                    .find_flags
                    .is_empty(),
                "copying a target does not copy lookup flags"
            );
            trace.push(("expanded text pinned", pins()));
            assert!(commands(command_pack, &mut text, &[]).is_ok());
            trace.push(("instantiated text still pinned", pins()));
            release_prepared(command_pack, text);
            trace.push(("text released", pins()));

            let mut literal = prepare(command, queued, 1, None, false, false);
            assert_eq!(literal.command(), b"display-message #{command}".as_slice());
            assert!(
                literal
                    .origin_mut()
                    .item
                    .is_none()
            );
            trace.push(("literal text pinned", pins()));
            release_prepared(command_pack, literal);

            let mut invalid = prepare(command, queued, 2, None, false, false);
            assert!(commands(command_pack, &mut invalid, &[BString::from("%7")]).is_err());
            trace.push(("failed instantiation still pinned", pins()));
            release_prepared(command_pack, invalid);
            trace.push(("failed text released", pins()));
            assert_eq!(
                trace,
                [
                    ("queued", 2),
                    ("block bypassed expansion and pin", 2),
                    ("expanded text pinned", 3),
                    ("instantiated text still pinned", 3),
                    ("text released", 2),
                    ("literal text pinned", 3),
                    ("failed instantiation still pinned", 3),
                    ("failed text released", 2),
                ]
            );
            Ok(QueueFlow::Wait)
        }

        #[test]
        fn block_early_return_and_text_pin_lifetimes_follow_the_preparation_trace() {
            run_role(|| async {
                let owner = crate::command::test_support::test_core();
                let core = owner.shared_state();
                let clients = core.client_borrow();
                crate::command::test_support::initialize_options(core.mux_borrow());
                let session = session(&core, b"prepared-session");
                crate::command::test_support::link_window(core.server_borrow(), session, 0, b"prepared-window");
                let client = register_test_client_with_session(&core, b"prepared-trace", session);
                let block = crate::command::parser::parse(core.command_borrow(), b"display-message block", None)
                    .unwrap();
                let args = ArgumentParseSpec {
                    cb: Some(|_, _, _| Ok(ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING)),
                    ..PREPARE_TRACE_ENTRY.args
                }
                .parse(
                    &mut [
                        ArgValue::from(PREPARE_TRACE_ENTRY.name),
                        ArgValue::Commands(block),
                        ArgValue::String(ArgString::from(b"display-message #{command}")),
                        ArgValue::String(ArgString::from(b"no-such-prepared-command %1")),
                    ],
                    b"prepare-trace",
                    b"",
                )
                .unwrap();
                let mut list = CmdList::new(
                    clients
                        .queue()
                        .list_groups(),
                    core.mux_borrow()
                        .widths(),
                );
                list.append(command_from_spec(
                    &PREPARE_TRACE_ENTRY,
                    args,
                    Some(std::rc::Rc::from(b"prepare-source".as_slice())),
                    17,
                    Default::default(),
                ));
                let item = clients
                    .admission()
                    .append(Some(client), cmdq_get_command(std::rc::Rc::new(list), None));
                let mut driver = IoFixture::start(owner).unwrap();
                assert_eq!(
                    cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()),
                    0,
                    "trace handler must wait"
                );
                assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(2));
                clients
                    .queue()
                    .continue_item(item);
                assert_eq!(
                    cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()),
                    0,
                    "continued work is not counted twice"
                );
                assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    /// Repeated parsing retains flags, raw source bytes and line progress, including after errors.
    #[test]
    fn repeated_instantiation_preserves_parser_progress_on_success_and_failure() {
        use crate::command::parser::{CommandParseInput, parse};
        use crate::kernel::error::Message;
        use crate::language::{CmdListPrint, CmdParseFlags};

        let core = crate::command::test_support::test_core();
        let mut prepared = PreparedCommand::default();
        prepared
            .origin_mut()
            .file = Some(BString::from(b"source-\xff"));
        prepared
            .origin_mut()
            .line = 17;
        prepared
            .origin_mut()
            .flags = CmdParseFlags::NO_ALIAS;
        let mut input = CommandParseInput {
            file: prepared
                .origin_mut()
                .file
                .clone(),
            line: 17,
            flags: CmdParseFlags::NO_ALIAS,
            ..Default::default()
        };
        for text in [
            b"display-message first\ndisplay-message second".as_slice(),
            b"display-message first\nno-such-prepared-command",
            b"display-message final",
        ] {
            prepared.set_command(BString::from(text));
            let expected = parse(core.command_borrow(), text, Some(&mut input))
                .map(|list| list.print(CmdListPrint::empty()))
                .map_err(|error| error.message());
            let actual = commands(core.command_borrow(), &mut prepared, &[])
                .map(|list| list.print(CmdListPrint::empty()))
                .map_err(|error| error.message());
            assert_eq!(actual, expected);
            assert_eq!(
                prepared
                    .origin_mut()
                    .flags,
                input.flags
            );
            assert_eq!(
                prepared
                    .origin_mut()
                    .line,
                input.line
            );
            assert_eq!(
                prepared
                    .origin_mut()
                    .file,
                input.file
            );
        }
    }

    mod prepared_names {
        use super::*;

        /// Given raw command text, when its prompt name is read, then the first space, comma or NUL ends it.
        #[test]
        fn names_preserve_bytes_and_legacy_delimiters() {
            // Given
            for (text, expected) in [
                (b"".as_slice(), b"".as_slice()),
                (b"display-message value", b"display-message"),
                (b"one,two", b"one"),
                (b"\xff\0hidden", b"\xff"),
            ] {
                let mut prepared = PreparedCommand::default();
                prepared.set_command(BString::from(text));

                // When / Then
                assert_eq!(command_name(&prepared), expected, "command {text:?}");
            }
        }
    }
}
