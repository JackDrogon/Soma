use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::rc::Rc;
use std::sync::Mutex;

use bstr::BString;

use crate::kernel::error::{CommandError, Result};
use crate::language::{ArgValue, CmdList, CmdParseFlags, CommandSpec, FlagRules};

use crate::language::catalogue::buffer::{
    CMD_DELETE_BUFFER_ENTRY, CMD_LIST_BUFFERS_ENTRY, CMD_LOAD_BUFFER_ENTRY, CMD_PASTE_BUFFER_ENTRY,
    CMD_SAVE_BUFFER_ENTRY, CMD_SET_BUFFER_ENTRY, CMD_SHOW_BUFFER_ENTRY,
};
use crate::language::catalogue::client::{
    CMD_DETACH_CLIENT_ENTRY, CMD_LIST_CLIENTS_ENTRY, CMD_LOCK_CLIENT_ENTRY, CMD_LOCK_SERVER_ENTRY,
    CMD_LOCK_SESSION_ENTRY, CMD_REFRESH_CLIENT_ENTRY, CMD_SUSPEND_CLIENT_ENTRY, CMD_SWITCH_CLIENT_ENTRY,
};
use crate::language::catalogue::display::{
    CMD_DISPLAY_MENU_ENTRY, CMD_DISPLAY_MESSAGE_ENTRY, CMD_DISPLAY_POPUP_ENTRY,
};
use crate::language::catalogue::environment::{CMD_SET_ENVIRONMENT_ENTRY, CMD_SHOW_ENVIRONMENT_ENTRY};
use crate::language::catalogue::flow::{
    CMD_IF_SHELL_ENTRY, CMD_RUN_SHELL_ENTRY, CMD_SOURCE_FILE_ENTRY, CMD_WAIT_FOR_ENTRY,
};
use crate::language::catalogue::key::{CMD_BIND_KEY_ENTRY, CMD_LIST_KEYS_ENTRY, CMD_UNBIND_KEY_ENTRY};
use crate::language::catalogue::mode::{
    CMD_CHOOSE_BUFFER_ENTRY, CMD_CHOOSE_CLIENT_ENTRY, CMD_CHOOSE_TREE_ENTRY, CMD_CLOCK_MODE_ENTRY,
    CMD_COPY_MODE_ENTRY, CMD_CUSTOMIZE_MODE_ENTRY, CMD_DISPLAY_PANES_ENTRY, CMD_SWITCH_MODE_ENTRY,
};
use crate::language::catalogue::option::{
    CMD_SET_HOOK_ENTRY, CMD_SET_OPTION_ENTRY, CMD_SET_WINDOW_OPTION_ENTRY, CMD_SHOW_HOOKS_ENTRY,
    CMD_SHOW_OPTIONS_ENTRY, CMD_SHOW_WINDOW_OPTIONS_ENTRY,
};
use crate::language::catalogue::pane::{
    CMD_BREAK_PANE_ENTRY, CMD_CAPTURE_PANE_ENTRY, CMD_CLEAR_HISTORY_ENTRY, CMD_JOIN_PANE_ENTRY,
    CMD_KILL_PANE_ENTRY, CMD_LAST_PANE_ENTRY, CMD_LIST_PANES_ENTRY, CMD_MOVE_PANE_ENTRY, CMD_NEW_PANE_ENTRY,
    CMD_PIPE_PANE_ENTRY, CMD_RESIZE_PANE_ENTRY, CMD_RESPAWN_PANE_ENTRY, CMD_SELECT_PANE_ENTRY,
    CMD_SEND_KEYS_ENTRY, CMD_SEND_PREFIX_ENTRY, CMD_SPLIT_WINDOW_ENTRY, CMD_SWAP_PANE_ENTRY,
};
use crate::language::catalogue::prompt::{
    CMD_CLEAR_PROMPT_HISTORY_ENTRY, CMD_COMMAND_PROMPT_ENTRY, CMD_CONFIRM_BEFORE_ENTRY,
    CMD_SHOW_PROMPT_HISTORY_ENTRY,
};
use crate::language::catalogue::server::{
    CMD_KILL_SERVER_ENTRY, CMD_LIST_COMMANDS_ENTRY, CMD_SERVER_ACCESS_ENTRY, CMD_SHOW_MESSAGES_ENTRY,
    CMD_START_SERVER_ENTRY,
};
use crate::language::catalogue::session::{
    CMD_ATTACH_SESSION_ENTRY, CMD_HAS_SESSION_ENTRY, CMD_KILL_SESSION_ENTRY, CMD_LIST_SESSIONS_ENTRY,
    CMD_NEW_SESSION_ENTRY, CMD_RENAME_SESSION_ENTRY,
};
use crate::language::catalogue::window::{
    CMD_FIND_WINDOW_ENTRY, CMD_KILL_WINDOW_ENTRY, CMD_LAST_WINDOW_ENTRY, CMD_LINK_WINDOW_ENTRY,
    CMD_LIST_WINDOWS_ENTRY, CMD_MOVE_WINDOW_ENTRY, CMD_NEW_WINDOW_ENTRY, CMD_NEXT_LAYOUT_ENTRY,
    CMD_NEXT_WINDOW_ENTRY, CMD_PREVIOUS_LAYOUT_ENTRY, CMD_PREVIOUS_WINDOW_ENTRY, CMD_RENAME_WINDOW_ENTRY,
    CMD_RESIZE_WINDOW_ENTRY, CMD_RESPAWN_WINDOW_ENTRY, CMD_ROTATE_WINDOW_ENTRY, CMD_SELECT_LAYOUT_ENTRY,
    CMD_SELECT_WINDOW_ENTRY, CMD_SWAP_WINDOW_ENTRY, CMD_UNLINK_WINDOW_ENTRY,
};

/// The registry's derived parse rules stay beside the entry, not in each parsed command.
#[derive(Clone, Copy)]
pub(crate) struct RegisteredCommand {
    entry: &'static CommandSpec,
    flag_rules: FlagRules,
}

impl RegisteredCommand {
    /// Derives flag rules once from the static entry's template, keeping the entry as their source of truth.
    const fn new(entry: &'static CommandSpec) -> Self {
        Self {
            entry,
            flag_rules: FlagRules::new(
                entry
                    .args
                    .template,
            ),
        }
    }
}

/// FxHash-style word-at-a-time hashing for command spellings. Its keys are fixed, so an
/// untrusted name can only probe them, and SipHash's flooding resistance would only cost time.
#[derive(Default)]
struct SpellingHasher(u64);

impl SpellingHasher {
    /// Folds a little-endian word into the wrapping FxHash-style state for fixed command spellings.
    fn mix_word(&mut self, word: u64) {
        self.0 = (self
            .0
            .rotate_left(5)
            ^ word)
            .wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl Hasher for SpellingHasher {
    /// Hashes full little-endian words and a zero-padded nonempty tail without allocating temporary keys.
    fn write(&mut self, bytes: &[u8]) {
        let (words, tail) = bytes.as_chunks::<8>();
        for &word in words {
            self.mix_word(u64::from_le_bytes(word));
        }
        if !tail.is_empty() {
            let mut word = 0;
            for (index, byte) in tail
                .iter()
                .enumerate()
            {
                word |= u64::from(*byte) << (index * 8);
            }
            self.mix_word(word);
        }
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

/// Every spec in the original `list-commands` and name-lookup order.
pub static CMD_TABLE: [&CommandSpec; 92] = [
    &CMD_ATTACH_SESSION_ENTRY,
    &CMD_BIND_KEY_ENTRY,
    &CMD_BREAK_PANE_ENTRY,
    &CMD_CAPTURE_PANE_ENTRY,
    &CMD_CHOOSE_BUFFER_ENTRY,
    &CMD_CHOOSE_CLIENT_ENTRY,
    &CMD_CHOOSE_TREE_ENTRY,
    &CMD_CLEAR_HISTORY_ENTRY,
    &CMD_CLEAR_PROMPT_HISTORY_ENTRY,
    &CMD_CLOCK_MODE_ENTRY,
    &CMD_COMMAND_PROMPT_ENTRY,
    &CMD_CONFIRM_BEFORE_ENTRY,
    &CMD_COPY_MODE_ENTRY,
    &CMD_CUSTOMIZE_MODE_ENTRY,
    &CMD_DELETE_BUFFER_ENTRY,
    &CMD_DETACH_CLIENT_ENTRY,
    &CMD_DISPLAY_MENU_ENTRY,
    &CMD_DISPLAY_MESSAGE_ENTRY,
    &CMD_DISPLAY_POPUP_ENTRY,
    &CMD_DISPLAY_PANES_ENTRY,
    &CMD_FIND_WINDOW_ENTRY,
    &CMD_HAS_SESSION_ENTRY,
    &CMD_IF_SHELL_ENTRY,
    &CMD_JOIN_PANE_ENTRY,
    &CMD_KILL_PANE_ENTRY,
    &CMD_KILL_SERVER_ENTRY,
    &CMD_KILL_SESSION_ENTRY,
    &CMD_KILL_WINDOW_ENTRY,
    &CMD_LAST_PANE_ENTRY,
    &CMD_LAST_WINDOW_ENTRY,
    &CMD_LINK_WINDOW_ENTRY,
    &CMD_LIST_BUFFERS_ENTRY,
    &CMD_LIST_CLIENTS_ENTRY,
    &CMD_LIST_COMMANDS_ENTRY,
    &CMD_LIST_KEYS_ENTRY,
    &CMD_LIST_PANES_ENTRY,
    &CMD_LIST_SESSIONS_ENTRY,
    &CMD_LIST_WINDOWS_ENTRY,
    &CMD_LOAD_BUFFER_ENTRY,
    &CMD_LOCK_CLIENT_ENTRY,
    &CMD_LOCK_SERVER_ENTRY,
    &CMD_LOCK_SESSION_ENTRY,
    &CMD_MOVE_PANE_ENTRY,
    &CMD_MOVE_WINDOW_ENTRY,
    &CMD_NEW_PANE_ENTRY,
    &CMD_NEW_SESSION_ENTRY,
    &CMD_NEW_WINDOW_ENTRY,
    &CMD_NEXT_LAYOUT_ENTRY,
    &CMD_NEXT_WINDOW_ENTRY,
    &CMD_PASTE_BUFFER_ENTRY,
    &CMD_PIPE_PANE_ENTRY,
    &CMD_PREVIOUS_LAYOUT_ENTRY,
    &CMD_PREVIOUS_WINDOW_ENTRY,
    &CMD_REFRESH_CLIENT_ENTRY,
    &CMD_RENAME_SESSION_ENTRY,
    &CMD_RENAME_WINDOW_ENTRY,
    &CMD_RESIZE_PANE_ENTRY,
    &CMD_RESIZE_WINDOW_ENTRY,
    &CMD_RESPAWN_PANE_ENTRY,
    &CMD_RESPAWN_WINDOW_ENTRY,
    &CMD_ROTATE_WINDOW_ENTRY,
    &CMD_RUN_SHELL_ENTRY,
    &CMD_SAVE_BUFFER_ENTRY,
    &CMD_SELECT_LAYOUT_ENTRY,
    &CMD_SELECT_PANE_ENTRY,
    &CMD_SELECT_WINDOW_ENTRY,
    &CMD_SEND_KEYS_ENTRY,
    &CMD_SEND_PREFIX_ENTRY,
    &CMD_SERVER_ACCESS_ENTRY,
    &CMD_SET_BUFFER_ENTRY,
    &CMD_SET_ENVIRONMENT_ENTRY,
    &CMD_SET_HOOK_ENTRY,
    &CMD_SET_OPTION_ENTRY,
    &CMD_SET_WINDOW_OPTION_ENTRY,
    &CMD_SHOW_BUFFER_ENTRY,
    &CMD_SHOW_ENVIRONMENT_ENTRY,
    &CMD_SHOW_HOOKS_ENTRY,
    &CMD_SHOW_MESSAGES_ENTRY,
    &CMD_SHOW_OPTIONS_ENTRY,
    &CMD_SHOW_PROMPT_HISTORY_ENTRY,
    &CMD_SHOW_WINDOW_OPTIONS_ENTRY,
    &CMD_SOURCE_FILE_ENTRY,
    &CMD_SPLIT_WINDOW_ENTRY,
    &CMD_START_SERVER_ENTRY,
    &CMD_SUSPEND_CLIENT_ENTRY,
    &CMD_SWAP_PANE_ENTRY,
    &CMD_SWAP_WINDOW_ENTRY,
    &CMD_SWITCH_CLIENT_ENTRY,
    &CMD_SWITCH_MODE_ENTRY,
    &CMD_UNBIND_KEY_ENTRY,
    &CMD_UNLINK_WINDOW_ENTRY,
    &CMD_WAIT_FOR_ENTRY,
];

/// Resolves the command name before publishing its validated arguments into the list.
/// Refusals preserve existing commands, groups and printed text.
// Keep resolution and the command transaction out of the tree walk's hot loop.
#[inline(never)]
pub fn append_parsed(
    list: &mut CmdList,
    values: &mut [ArgValue],
    file: Option<Rc<[u8]>>,
    line: u32,
    parse_flags: CmdParseFlags,
) -> Result<()> {
    let (entry, rules) = parse_entry(values)?;
    list.append_parsed(entry, rules, values, file, line, parse_flags)
}

/// Visits full command names in registration order, without exposing handler metadata.
pub fn visit_command_names(mut visit: impl FnMut(&[u8])) {
    for command in CMD_TABLE {
        visit(
            command
                .name
                .as_bytes(),
        );
    }
}

// Const construction keeps every command literal and its template as the only source of rules.
static REGISTERED_COMMANDS: [RegisteredCommand; CMD_TABLE.len()] = {
    let mut commands = [RegisteredCommand::new(CMD_TABLE[0]); CMD_TABLE.len()];
    let mut index = 1;
    while index < commands.len() {
        commands[index] = RegisteredCommand::new(CMD_TABLE[index]);
        index += 1;
    }
    commands
};

/// Full names and aliases already looked up, with the entry [`scan_table`] found for each.
///
/// Configurations spell commands out or use an alias, so after its first use nearly every lookup
/// is one probe here; only abbreviations and refusals walk the table. Filling on demand instead of
/// scanning for every spelling up front keeps that cost off short-lived clients, which resolve
/// only the couple of commands in option defaults.
static SPELLINGS: Mutex<HashMap<&'static [u8], &'static RegisteredCommand, BuildHasherDefault<SpellingHasher>>> =
    Mutex::new(HashMap::with_hasher(BuildHasherDefault::new()));

/// The registry entry `name` names: an alias, an exact name, or a prefix of
/// only one name. Refusals retain the raw name and ordered candidates.
pub fn cmd_find(name: &[u8]) -> Result<&'static CommandSpec> {
    registered_command(name).map(|registered| registered.entry)
}

/// Resolves cached exact spellings first, then tmux's ordered alias/name/prefix table scan.
/// Unknown or ambiguous names preserve the supplied bytes and ordered candidates in their errors.
fn registered_command(name: &[u8]) -> Result<&'static RegisteredCommand> {
    let mut spellings = SPELLINGS
        .lock()
        .expect("spelling cache is never left mid-update");
    if let Some(&found) = spellings.get(name) {
        return Ok(found);
    }
    let found = scan_table(name)?;

    // A name that resolves is a registry spelling exactly when it equals the found entry's name or
    // alias; only those are kept, so the cache holds what scanning every spelling would have built.
    let entry = found.entry;
    let spelling = [Some(entry.name), entry.alias]
        .into_iter()
        .flatten()
        .find(|spelling| spelling.as_bytes() == name);
    if let Some(spelling) = spelling {
        spellings.insert(spelling.as_bytes(), found);
    }
    Ok(found)
}

/// Resolves a command-name word before the language layer validates its arguments.
/// Missing/non-string names, unknown commands and ambiguous abbreviations retain their original errors.
pub(crate) fn parse_entry(values: &[ArgValue]) -> Result<(&'static CommandSpec, &'static FlagRules)> {
    let Some(ArgValue::String(name)) = values.first() else {
        return Err(CommandError::SyntaxCommandMissing.into());
    };
    registered_command(name.as_slice()).map(|registered| (registered.entry, &registered.flag_rules))
}

/// [`cmd_find`] as C wrote it: one walk of the table in listing order.
pub(crate) fn scan_table(name: &[u8]) -> Result<&'static RegisteredCommand> {
    let is_prefix = |entry: &CommandSpec| {
        entry
            .name
            .as_bytes()
            .starts_with(name)
    };

    // Step 1: an alias wins outright; an exact name ends the search; any
    // other prefix match after the first makes the name ambiguous.
    let mut found = None;
    let mut ambiguous = false;
    for registered in &REGISTERED_COMMANDS {
        let entry = registered.entry;
        if entry
            .alias
            .is_some_and(|alias| alias.as_bytes() == name)
        {
            ambiguous = false;
            found = Some(registered);
            break;
        }
        if is_prefix(entry) {
            ambiguous |= found.is_some();
            found = Some(registered);
            if entry
                .name
                .as_bytes()
                == name
            {
                break;
            }
        }
    }

    // Step 2: the refusal. C listed the candidates in an 8192-byte buffer,
    // which every name in the table together does not come near filling.
    if ambiguous {
        let matching_entries = CMD_TABLE
            .iter()
            .filter(|entry| is_prefix(entry));
        let candidates: Vec<&[u8]> = matching_entries
            .map(|entry| {
                entry
                    .name
                    .as_bytes()
            })
            .collect();
        let candidates = BString::from(candidates.join(&[0][..]));
        return Err(CommandError::SyntaxCommandAmbiguous {
            name: BString::from(name),
            candidates,
        }
        .into());
    }
    found.ok_or_else(|| {
        CommandError::SyntaxCommandUnknown {
            name: BString::from(name),
        }
        .into()
    })
}

#[cfg(test)]
mod tests {
    /// Given registry spellings and byte variants, when looking them up twice (filling the cache, then
    /// hitting it), then both answers match the table-order scan exactly.
    #[test]
    fn lookup_matches_scan() {
        use super::{CMD_TABLE, cmd_find, scan_table};
        use crate::kernel::error::Message;

        let mut inputs = vec![b"zzz".to_vec(), b"-".to_vec(), b"\xff".to_vec()];
        for entry in CMD_TABLE {
            for spelling in [Some(entry.name), entry.alias]
                .into_iter()
                .flatten()
            {
                let spelling = spelling.as_bytes();
                for length in 0..=spelling.len() {
                    let prefix = &spelling[..length];
                    inputs.push(prefix.to_vec());
                    let mut extended = prefix.to_vec();
                    extended.push(b'x');
                    inputs.push(extended);
                    let mut replaced = prefix.to_vec();
                    if let Some(last) = replaced.last_mut() {
                        *last = 0xff;
                        inputs.push(replaced);
                    }
                }
            }
        }

        for name in inputs
            .iter()
            .chain(&inputs)
        {
            match (cmd_find(name), scan_table(name)) {
                (Ok(actual), Ok(expected)) => {
                    assert!(std::ptr::eq(actual, expected.entry), "entry differs for {}", name.escape_ascii());
                }
                (Err(actual), Err(expected)) => {
                    assert_eq!(
                        actual.message(),
                        expected.message(),
                        "error differs for {}",
                        name.escape_ascii()
                    );
                }
                _ => panic!("result differs for {}", name.escape_ascii()),
            }
        }
    }

    /// Catalogue position, spec identity and name lookup remain one-to-one in the original order.
    #[test]
    fn catalogue_identities_match_specs_and_lookup() {
        use super::{CMD_TABLE, cmd_find};

        assert_eq!(CMD_TABLE.len(), 92);
        for (index, spec) in CMD_TABLE
            .iter()
            .enumerate()
        {
            assert_eq!(spec.id as usize, index, "{}", spec.name);
            assert!(std::ptr::eq(
                cmd_find(
                    spec.name
                        .as_bytes()
                )
                .unwrap(),
                *spec
            ));
            if let Some(alias) = spec.alias {
                assert!(std::ptr::eq(cmd_find(alias.as_bytes()).unwrap(), *spec));
            }
        }
    }

    mod spelling_hasher {
        /// Given raw keys across word boundaries and prior state, when hashed, then the zero-padded values match.
        #[test]
        fn spelling_hash() {
            use std::hash::Hasher;

            use super::super::SpellingHasher;

            let bytes = b"\0\xff\x80abcdefghijklmnopqrstuv";
            for length in 0..=bytes.len() {
                for seed in [0, u64::MAX] {
                    let key = &bytes[..length];
                    let mut expected = seed;
                    for chunk in key.chunks(8) {
                        let mut word = [0; 8];
                        word[..chunk.len()].copy_from_slice(chunk);
                        expected = (expected.rotate_left(5) ^ u64::from_le_bytes(word))
                            .wrapping_mul(0x517c_c1b7_2722_0a95);
                    }
                    let mut hasher = SpellingHasher(seed);
                    hasher.write(key);
                    assert_eq!(hasher.finish(), expected, "length {length}, seed {seed}");
                }
            }
        }
    }
}
