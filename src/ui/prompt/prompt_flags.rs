use std::ffi::CString;

bitflags::bitflags! {
    /// Creation and mutable editing policies corresponding to tmux's `PROMPT_*` flags.
    /// Quote-next and vi command mode change during input; owner flags identify pane or mode prompts.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct PromptFlags: u16 {
        const SINGLE = 0x1;
        const NUMERIC = 0x2;
        const INCREMENTAL = 0x4;
        const NO_FORMAT = 0x8;
        const KEY = 0x10;
        const ACCEPT = 0x20;
        const QUOTE_NEXT = 0x40;
        const BACKSPACE_EXIT = 0x80;
        const NO_FREEZE = 0x100;
        const COMMAND_MODE = 0x200;
        const IS_PANE = 0x400;
        const IS_MODE = 0x800;
        const EDIT_ARROWS = 0x1000;
    }
}

impl PromptFlags {
    // Format consumers match the upstream names, independently of Rust identifiers.
    /// Builds the comma-separated upstream names for set flags in their fixed format-visible order.
    /// Port of `prompt_flags_to_string()`; unset flags contribute nothing.
    pub(super) fn format_names(self) -> CString {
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
        CString::new(names.join(",")).expect("prompt flag names contain no NUL")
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
                    .as_bytes(),
                b""
            );
            assert_eq!(
                (PromptFlags::SINGLE | PromptFlags::COMMAND_MODE)
                    .format_names()
                    .as_bytes(),
                b"SINGLE,COMMANDMODE"
            );
            assert_eq!(PromptFlags::all().format_names().as_bytes(),
                b"SINGLE,NUMERIC,INCREMENTAL,NOFORMAT,KEY,ACCEPT,QUOTENEXT,BSPACE_EXIT,NOFREEZE,COMMANDMODE,ISPANE,ISMODE,EDITARROWS");
            for (flags, expected) in
                [(PromptFlags::IS_PANE, b"ISPANE".as_slice()), (PromptFlags::IS_MODE, b"ISMODE")]
            {
                assert_eq!(
                    flags
                        .format_names()
                        .as_bytes(),
                    expected
                );
            }
        }
    }
}
