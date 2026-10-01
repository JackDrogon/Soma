use crate::app::core::CoreState;
use crate::command::arguments::Args;
use crate::command::arguments::args_make_commands_prepare;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::{QueueItemId, cmdq_get_command};
use crate::command::command_queues::CommandQueues;
use crate::mux::window::{PanePromptSpec, PanePrompts};
use crate::ui::prompt::PromptInputCallback;
pub use crate::ui::prompt::{PromptKeyResult, PromptKind, PromptResult};
use bstr::BString;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Weak;

pub use crate::command::arguments::PreparedCommandState;

pub use crate::command::arguments::{ArgumentParseKind, ArgumentParseSpec};
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::CommandTargetSpec;

use crate::command::cmd_queue::cmdq_get_error;
use crate::mux::window::window_pane_has_prompt;
use crate::platform::bytes::{build_c_string_or_fatal, c_string_bytes};
use crate::ui::status_prompt_spec::StatusPromptSpec;
pub struct CommandPromptState {
    item: Rc<Cell<Option<QueueItemId>>>,
    state: Box<PreparedCommandState>,
    flags: i32,
    prompt_type: PromptKind,
    pane: Option<crate::mux::model::PaneKey>,
    prompts: Vec<CommandPromptEntry>,
    current: usize,
    argv: Vec<BString>,
}

impl CommandPromptState {
    fn close(&self, core: &CoreState) -> PromptResult {
        if let Some(item) = self
            .item
            .take()
        {
            CommandQueues::new(core).continue_item(item);
        }
        PromptResult::PROMPT_CLOSE
    }
}

/// Prompt teardown must continue the queue even while an input callback still owns its command state.
struct PromptRelease {
    cleanup: Weak<CoreState>,
    item: Rc<Cell<Option<QueueItemId>>>,
}

impl Drop for PromptRelease {
    fn drop(&mut self) {
        if let Some(item) = self
            .item
            .take()
            && let Some(core) = self
                .cleanup
                .upgrade()
        {
            CommandQueues::new(&core).continue_item(item);
        }
    }
}
struct CommandPromptEntry {
    input: Option<BString>,
    prompt: BString,
}

/// Splitting must preserve empty comma-separated fields and the literal prompt's missing input.
fn prompt_entries(
    prompts: &[u8],
    inputs: Option<&[u8]>,
    literal: bool,
    add_space: bool,
) -> Vec<CommandPromptEntry> {
    let prompts = c_string_bytes(prompts);
    let inputs = inputs.map(c_string_bytes);
    if literal {
        return vec![CommandPromptEntry {
            input: inputs.map(BString::from),
            prompt: BString::from(prompts),
        }];
    }
    let mut inputs = inputs
        .unwrap_or(b"")
        .split(|byte| *byte == b',');
    prompts
        .split(|byte| *byte == b',')
        .map(|prompt| {
            let mut prompt = BString::from(prompt);
            if add_space {
                prompt.push(b' ');
            }
            CommandPromptEntry {
                input: Some(BString::from(
                    inputs
                        .next()
                        .unwrap_or(b""),
                )),
                prompt,
            }
        })
        .collect()
}
use crate::command::cmd::CmdEntryFlags;
pub const PROMPT_SINGLE: i32 = 0x1 as i32;
pub const PROMPT_NUMERIC: i32 = 0x2 as i32;
pub const PROMPT_INCREMENTAL: i32 = 0x4 as i32;
pub const PROMPT_KEY: i32 = 0x10 as i32;
pub const PROMPT_BSPACE_EXIT: i32 = 0x80 as i32;
pub const PROMPT_NOFREEZE: i32 = 0x100 as i32;
pub const PROMPT_ISPANE: i32 = 0x400 as i32;
pub static cmd_command_prompt_entry: CommandEntry = CommandEntry {
    name: c"command-prompt",
    alias: None,
    args: ArgumentParseSpec {
        template: c"1CbeFiklI:NPp:t:T:",
        lower: 0,
        upper: 1,
        cb: Some(cmd_command_prompt_args_parse),
    },
    usage: c"[-1CbeFiklNP] [-I inputs] [-p prompts] [-t target-client] [-T prompt-type] [template]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::CLIENT_T_FLAG,
    exec: cmd_command_prompt_exec,
};

fn cmd_command_prompt_args_parse(
    _args: &Args,
    _index: usize,
) -> Result<ArgumentParseKind, crate::command::arguments::ArgsError> {
    Ok(ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING)
}
fn cmd_command_prompt_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let core = ctx.core();
    let client = ctx.target_client_key();
    let target = ctx.target();
    let pane = if arguments.flag_count(b'P') != 0 {
        target.pane_key()
    } else {
        None
    };
    let pane_prompt = arguments.flag_count(b'P') != 0;
    let already_open = core.with_registry(|registry| {
        if pane_prompt {
            pane.and_then(|pane| registry.pane(pane))
                .is_none_or(window_pane_has_prompt)
        } else {
            registry
                .client(client.expect("target prompt client key"))
                .expect("prompt client is live")
                .prompt
                .is_some()
        }
    });
    if already_open {
        return Ok(CmdFlow::Normal);
    }

    let wait = arguments.flag_count(b'b') == 0 && arguments.flag_count(b'i') == 0;
    let item = Rc::new(Cell::new(wait.then_some(ctx.item_id())));
    let release = PromptRelease {
        cleanup: core.cleanup_token(),
        item: Rc::clone(&item),
    };
    let mut data = CommandPromptState {
        item,
        state: args_make_commands_prepare(
            core,
            command,
            ctx.item_id(),
            0,
            Some(b"%1"),
            wait,
            arguments.flag_count(b'F') != 0,
        ),
        flags: 0,
        prompt_type: PromptKind::PROMPT_TYPE_COMMAND,
        pane,
        prompts: Vec::new(),
        current: 0,
        argv: Vec::new(),
    };
    let (prompts, add_space) = if let Some(prompt) = arguments.get(b'p') {
        (BString::from(prompt), true)
    } else if arguments.count() != 0 {
        let formatted = build_c_string_or_fatal(|message| {
            message.bytes(b"(");
            message.bytes(
                data.state
                    .command_name(),
            );
            message.bytes(b")");
        });
        (BString::from(formatted.as_bytes()), true)
    } else {
        (BString::from(b":"), false)
    };
    data.prompts = prompt_entries(
        &prompts,
        arguments
            .get(b'I')
            .map(AsRef::as_ref),
        arguments.flag_count(b'l') != 0,
        add_space,
    );
    if let Some(name) = arguments.get(b'T') {
        data.prompt_type = PromptKind::from_name(c_string_bytes(name));
        if data.prompt_type == PromptKind::PROMPT_TYPE_INVALID {
            ctx.error_fmt(|message| {
                message.bytes(b"unknown type: ");
                message.bytes(name);
            });
            drop(release);
            return Err(CmdError);
        }
    }
    data.flags = if arguments.flag_count(b'1') != 0 {
        PROMPT_SINGLE
    } else if arguments.flag_count(b'N') != 0 {
        PROMPT_NUMERIC
    } else if arguments.flag_count(b'i') != 0 {
        PROMPT_INCREMENTAL
    } else if arguments.flag_count(b'k') != 0 {
        PROMPT_KEY
    } else if arguments.flag_count(b'e') != 0 {
        PROMPT_BSPACE_EXIT
    } else {
        0
    };
    if arguments.flag_count(b'C') != 0 {
        data.flags |= PROMPT_NOFREEZE;
    }
    if pane_prompt {
        data.flags |= PROMPT_ISPANE;
    }

    let prompt = &data.prompts[0];
    let message = build_c_string_or_fatal(|output| output.bytes(&prompt.prompt));
    let input = prompt
        .input
        .as_ref()
        .map(|input| build_c_string_or_fatal(|output| output.bytes(input)));
    let flags = data.flags;
    let kind = data.prompt_type;
    let on_free: Option<Box<dyn FnOnce()>> = Some(Box::new(move || drop(release)));
    let callback: PromptInputCallback = Box::new(move |core, client, input, key| {
        data.handle_input(core, client, input.map(c_string_bytes), key)
    });
    if let Some(pane) = pane {
        let spec = PanePromptSpec {
            target: Some(*target),
            message: message.to_bytes(),
            input: input
                .as_ref()
                .map_or(b"".as_slice(), |input| input.to_bytes()),
            flags,
            kind,
        };
        PanePrompts::new(core).set(pane, client, spec, callback, on_free);
    } else {
        let spec = StatusPromptSpec {
            target: Some(target),
            message: Some(&message),
            input: input.as_deref(),
            flags,
            kind,
        };
        core.status_line()
            .set_prompt(client.expect("target prompt client key"), spec, callback, on_free);
    }
    Ok(if wait { CmdFlow::Wait } else { CmdFlow::Normal })
}
impl CommandPromptState {
    fn handle_input(
        &mut self,
        core: &CoreState,
        client: Option<crate::mux::model::ClientKey>,
        input: Option<&[u8]>,
        key: PromptKeyResult,
    ) -> PromptResult {
        let item = self
            .item
            .get();
        let Some(input) = input else { return self.close(core) };
        if key == PromptKeyResult::PROMPT_KEY_MOVE {
            return self.close(core);
        }
        if key == PromptKeyResult::PROMPT_KEY_CLOSE {
            if self.flags & PROMPT_INCREMENTAL != 0 {
                return self.close(core);
            }
            self.argv
                .push(BString::from(input));
            self.current += 1;
            if self.current
                != self
                    .prompts
                    .len()
            {
                let prompt = &self.prompts[self.current];
                let message = build_c_string_or_fatal(|output| output.bytes(&prompt.prompt));
                let input = prompt
                    .input
                    .as_ref()
                    .map(|input| build_c_string_or_fatal(|output| output.bytes(input)));
                if let Some(pane) = self.pane {
                    PanePrompts::new(core).update(
                        pane,
                        message.to_bytes(),
                        input
                            .as_ref()
                            .map_or(b"".as_slice(), |input| input.to_bytes()),
                    );
                } else {
                    core.status_line()
                        .update_prompt(
                            client.expect("command prompt client key"),
                            Some(&message),
                            input.as_deref(),
                        );
                }
                return PromptResult::PROMPT_CONTINUE;
            }
        }

        let mut words = self
            .argv
            .clone();
        if key != PromptKeyResult::PROMPT_KEY_CLOSE {
            words.push(BString::from(input));
        }
        match self
            .state
            .commands(core, &words)
        {
            Err(error) => {
                CommandQueues::new(core).append(
                    client,
                    cmdq_get_error(
                        error
                            .message()
                            .to_bytes(),
                    ),
                );
            }
            Ok(list) if item.is_none() => {
                CommandQueues::new(core).append(client, cmdq_get_command(list, None));
            }
            Ok(list) => {
                let item = item.expect("waiting command prompt has an item");
                let state = CommandQueues::new(core)
                    .item(item)
                    .state();
                let commands = cmdq_get_command(list, Some(state));
                CommandQueues::new(core).insert_after(item, commands);
            }
        }
        if self.flags & PROMPT_INCREMENTAL != 0 {
            return PromptResult::PROMPT_CONTINUE;
        }
        self.close(core)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod completion {
        use super::*;

        /// A waiting prompt with one pending command and no pane or client.
        fn waiting_prompt(core: &crate::app::core::CoreState, flags: i32) -> Box<CommandPromptState> {
            let item = CommandQueues::new(core).append(
                None,
                crate::command::cmd_queue::QueueItemBatch::callback(b"prompt", |_, _| Ok(CmdFlow::Normal)),
            );
            Box::new(CommandPromptState {
                item: Rc::new(Cell::new(Some(item))),
                state: Box::default(),
                flags,
                prompt_type: PromptKind::PROMPT_TYPE_COMMAND,
                pane: None,
                prompts: prompt_entries(b"one,two", None, false, false),
                current: 0,
                argv: Vec::new(),
            })
        }

        /// Given a waiting prompt, when cancelled, then it clears its item without accepting any input.
        #[test]
        fn cancellation_clears_the_waiting_item_once() {
            // Given
            let core = crate::app::core::test_core();
            let mut prompt = waiting_prompt(&core, 0);
            let release = PromptRelease {
                cleanup: core.cleanup_token(),
                item: Rc::clone(&prompt.item),
            };
            // When / Then
            assert!(
                prompt.handle_input(&core, None, None, PromptKeyResult::PROMPT_KEY_CLOSE)
                    == PromptResult::PROMPT_CLOSE,
                "cancelled prompt stayed open"
            );
            assert!(
                prompt
                    .item
                    .get()
                    .is_none(),
                "cancelled prompt retained its queue item"
            );
            assert!(
                prompt
                    .argv
                    .is_empty(),
                "cancelled input became a command argument"
            );
            core.command_state()
                .discard_global_queue();
            drop(release);
        }

        /// Given an incremental prompt, when close arrives with text, then the close does not accept the text.
        #[test]
        fn incremental_close_does_not_advance_or_accept_text() {
            // Given
            let core = crate::app::core::test_core();
            let mut prompt = waiting_prompt(&core, PROMPT_INCREMENTAL);
            let release = PromptRelease {
                cleanup: core.cleanup_token(),
                item: Rc::clone(&prompt.item),
            };
            // When / Then
            assert!(
                prompt.handle_input(&core, None, Some(b"ignored"), PromptKeyResult::PROMPT_KEY_CLOSE)
                    == PromptResult::PROMPT_CLOSE,
                "incremental close stayed open"
            );
            assert_eq!(prompt.current, 0, "incremental close advanced the prompt");
            assert!(
                prompt
                    .argv
                    .is_empty(),
                "incremental close accepted text"
            );
            assert!(
                prompt
                    .item
                    .get()
                    .is_none(),
                "incremental close retained its queue item"
            );
            core.command_state()
                .discard_global_queue();
            drop(release);
        }
    }

    mod entries {
        use super::*;

        /// Given empty comma-separated fields, when prompts are split, then none vanish and missing inputs are empty.
        #[test]
        fn empty_fields_and_exhausted_inputs_are_preserved() {
            // Given / When
            let entries = prompt_entries(b"first,,last,", Some(b"one,,three"), false, true);
            let prompts: Vec<_> = entries
                .iter()
                .map(|entry| {
                    entry
                        .prompt
                        .as_slice()
                })
                .collect();
            let inputs: Vec<_> = entries
                .iter()
                .map(|entry| {
                    entry
                        .input
                        .as_ref()
                        .map(|input| input.as_slice())
                })
                .collect();
            // Then
            assert_eq!(prompts, [b"first ".as_slice(), b" ", b"last ", b" "], "{prompts:?}");
            assert_eq!(inputs, [Some(b"one".as_slice()), Some(b""), Some(b"three"), Some(b"")], "{inputs:?}");
        }

        /// Given literal prompt bytes and no input, when prepared, then commas and the missing input stay literal.
        #[test]
        fn literal_prompts_do_not_split_or_add_a_space() {
            // Given / When
            let entries = prompt_entries(b"a,\xff", None, true, true);
            // Then
            assert_eq!(entries.len(), 1, "literal prompt became {} entries", entries.len());
            assert_eq!(
                entries[0]
                    .prompt
                    .as_slice(),
                b"a,\xff"
            );
            assert_eq!(entries[0].input, None);
        }

        /// Given raw bytes containing a NUL, when split, then only the legacy C-string prefix is visible.
        #[test]
        fn raw_bytes_keep_the_legacy_nul_cut() {
            // Given / When
            let entries = prompt_entries(b"\xff,\0hidden", Some(b"\xfe\0,hidden"), false, false);
            // Then
            assert_eq!(entries.len(), 2, "NUL suffix created extra prompts");
            assert_eq!(
                entries[0]
                    .prompt
                    .as_slice(),
                b"\xff"
            );
            assert_eq!(
                entries[0]
                    .input
                    .as_ref()
                    .map(|input| input.as_slice()),
                Some(b"\xfe".as_slice())
            );
            assert!(
                entries[1]
                    .prompt
                    .is_empty(),
                "{:?}",
                entries[1].prompt
            );
            assert_eq!(
                entries[1]
                    .input
                    .as_ref()
                    .map(|input| input.as_slice()),
                Some(b"".as_slice())
            );
        }
    }
}
