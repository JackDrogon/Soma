use soma_kernel::error::Result;

use crate::args::Args;
use crate::argument_parse_spec::ArgumentParseKind;

/// Accepts command blocks or strings at every position, as binding and command-template arguments do.
pub(crate) fn commands_or_string(_args: &Args, _index: usize, _cursor: &mut usize) -> Result<ArgumentParseKind> {
    Ok(ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING)
}

#[cfg(test)]
mod tests {
    use crate::args::Args;
    use crate::argument_parse_spec::ArgumentParseKind;
    use crate::catalogue::key::CMD_BIND_KEY_ENTRY;
    use crate::catalogue::mode::{
        CMD_CHOOSE_BUFFER_ENTRY, CMD_CHOOSE_CLIENT_ENTRY, CMD_CHOOSE_TREE_ENTRY, CMD_DISPLAY_PANES_ENTRY,
    };
    use crate::catalogue::prompt::{CMD_COMMAND_PROMPT_ENTRY, CMD_CONFIRM_BEFORE_ENTRY};

    /// All command-template specs accept blocks or strings without consuming the parser's cursor.
    #[test]
    fn template_specs_accept_commands_at_every_position() {
        let args = Args::default();
        for spec in [
            &CMD_BIND_KEY_ENTRY,
            &CMD_CHOOSE_BUFFER_ENTRY,
            &CMD_CHOOSE_CLIENT_ENTRY,
            &CMD_CHOOSE_TREE_ENTRY,
            &CMD_DISPLAY_PANES_ENTRY,
            &CMD_COMMAND_PROMPT_ENTRY,
            &CMD_CONFIRM_BEFORE_ENTRY,
        ] {
            let callback = spec
                .args
                .cb
                .unwrap();
            let mut cursor = 0;
            for index in 0..4 {
                assert!(
                    callback(&args, index, &mut cursor).unwrap()
                        == ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING
                );
                assert_eq!(cursor, 0);
            }
        }
    }
}
