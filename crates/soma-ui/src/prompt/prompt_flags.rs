use bstr::BString;

bitflags::bitflags! {
    /// Creation and mutable editing policies corresponding to tmux's `PROMPT_*` flags.
    /// Quote-next and vi command mode change during input; owner flags identify pane or mode prompts.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct PromptFlags: u16 {
        /// Completes input after one character instead of waiting for Enter.
        const SINGLE = 0x1;
        /// Accumulates digits and completes on the first non-digit without consuming that key.
        const NUMERIC = 0x2;
        /// Delivers prefixed input changes and navigation to the input policy before acceptance.
        const INCREMENTAL = 0x4;
        /// Uses initial and replacement input literally, without format expansion.
        const NO_FORMAT = 0x8;
        /// Delivers the next key's name rather than editing text.
        const KEY = 0x10;
        /// Requests automatic confirmation when combined with single-character input.
        const ACCEPT = 0x20;
        /// Inserts the next key literally; cleared after that key is processed.
        const QUOTE_NEXT = 0x40;
        /// Treats backspace at empty input as cancellation.
        const BACKSPACE_EXIT = 0x80;
        /// Keeps terminal output unfrozen while a status prompt is open.
        const NO_FREEZE = 0x100;
        /// Marks the mutable vi command-mode state, selecting command keys and appearance.
        const COMMAND_MODE = 0x200;
        /// Identifies a prompt installed on a pane rather than the client status line.
        const IS_PANE = 0x400;
        /// Identifies a prompt owned by a window mode.
        const IS_MODE = 0x800;
        /// Keeps left and right arrows as editing keys during incremental search.
        const EDIT_ARROWS = 0x1000;
    }
}

impl PromptFlags {
    // Format consumers match the upstream names, independently of Rust identifiers.
    /// Builds the comma-separated upstream names for set flags in their fixed format-visible order.
    /// Port of `prompt_flags_to_string()`; unset flags contribute nothing.
    pub(super) fn format_names(self) -> BString {
        let mut names = Vec::new();
        for (flag, name) in [
            (Self::SINGLE, "SINGLE"),
            (Self::NUMERIC, "NUMERIC"),
            (Self::INCREMENTAL, "INCREMENTAL"),
            (Self::NO_FORMAT, "NOFORMAT"),
            (Self::KEY, "KEY"),
            (Self::ACCEPT, "ACCEPT"),
            (Self::QUOTE_NEXT, "QUOTENEXT"),
            (Self::BACKSPACE_EXIT, "BSPACE_EXIT"),
            (Self::NO_FREEZE, "NOFREEZE"),
            (Self::COMMAND_MODE, "COMMANDMODE"),
            (Self::IS_PANE, "ISPANE"),
            (Self::IS_MODE, "ISMODE"),
            (Self::EDIT_ARROWS, "EDITARROWS"),
        ] {
            if self.contains(flag) {
                names.push(name);
            }
        }
        BString::from(names.join(","))
    }
}

#[cfg(test)]
mod tests {
    mod flag_text {
        use super::super::PromptFlags;

        /// Given prompt flags, when exposed to formats, then spelling and order match tmux.
        #[test]
        fn flags_keep_the_upstream_order_without_a_trailing_comma() {
            // Given / When / Then
            assert_eq!(
                PromptFlags::empty()
                    .format_names()
                    .as_slice(),
                b""
            );
            assert_eq!(
                (PromptFlags::SINGLE | PromptFlags::COMMAND_MODE)
                    .format_names()
                    .as_slice(),
                b"SINGLE,COMMANDMODE"
            );
            assert_eq!(PromptFlags::all().format_names().as_slice(),
                b"SINGLE,NUMERIC,INCREMENTAL,NOFORMAT,KEY,ACCEPT,QUOTENEXT,BSPACE_EXIT,NOFREEZE,COMMANDMODE,ISPANE,ISMODE,EDITARROWS");
            for (flags, expected) in
                [(PromptFlags::IS_PANE, b"ISPANE".as_slice()), (PromptFlags::IS_MODE, b"ISMODE")]
            {
                assert_eq!(
                    flags
                        .format_names()
                        .as_slice(),
                    expected
                );
            }
        }
    }
}
