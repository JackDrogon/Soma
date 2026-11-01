/// Prompt purpose and history discriminator, mirroring tmux's `enum prompt_type`.
/// Only command and search kinds address history; invalid kinds never index its storage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PromptKind(u32);
impl PromptKind {
    /// Command input with command-name completion and command-history storage.
    pub const PROMPT_TYPE_COMMAND: Self = Self(0);
    /// Search input using a history separate from commands and without command-name completion.
    pub const PROMPT_TYPE_SEARCH: Self = Self(1);
    /// Unrecognized prompt purpose, which never indexes history storage.
    pub const PROMPT_TYPE_INVALID: Self = Self(255);

    /// Stored history kinds in command-then-search order, excluding the invalid sentinel.
    pub const HISTORY_KINDS: [Self; 2] = [Self::PROMPT_TYPE_COMMAND, Self::PROMPT_TYPE_SEARCH];

    /// Only stored history kinds have a slot; INVALID never addresses history or navigation state.
    pub(crate) fn history_index(self) -> Option<usize> {
        match self {
            Self::PROMPT_TYPE_COMMAND | Self::PROMPT_TYPE_SEARCH => Some(self.0 as usize),
            _ => None,
        }
    }

    /// Maps known kinds to upstream format/history names, using `unknown` for other encoded values.
    /// Port of `prompt_type_string()`.
    pub fn name(self) -> &'static str {
        match self {
            Self::PROMPT_TYPE_COMMAND => "command",
            Self::PROMPT_TYPE_SEARCH => "search",
            Self::PROMPT_TYPE_INVALID => "invalid",
            _ => "unknown",
        }
    }

    /// Parses the exact command/search byte names; all other spellings yield the invalid kind.
    /// Port of `prompt_type()`.
    pub fn from_name(name: &[u8]) -> Self {
        match name {
            b"command" => Self::PROMPT_TYPE_COMMAND,
            b"search" => Self::PROMPT_TYPE_SEARCH,
            _ => Self::PROMPT_TYPE_INVALID,
        }
    }
}

#[cfg(test)]
mod tests {
    mod kinds {
        use super::super::PromptKind;

        /// Given the stored history kinds, when indexed, then they keep command/search order and exclude INVALID.
        #[test]
        fn history_indices_follow_the_stored_kind_order() {
            // Given
            assert_eq!(
                PromptKind::HISTORY_KINDS,
                [PromptKind::PROMPT_TYPE_COMMAND, PromptKind::PROMPT_TYPE_SEARCH]
            );
            for (index, kind) in PromptKind::HISTORY_KINDS
                .into_iter()
                .enumerate()
            {
                // When / Then
                assert_eq!(kind.history_index(), Some(index));
            }
            assert_eq!(PromptKind::PROMPT_TYPE_INVALID.history_index(), None);
        }

        /// Given history type names, when decoded, then only the exact command and search names are accepted.
        #[test]
        fn names_keep_their_exact_byte_boundary() {
            // Given
            for (name, expected) in [
                (b"command".as_slice(), PromptKind::PROMPT_TYPE_COMMAND),
                (b"search".as_slice(), PromptKind::PROMPT_TYPE_SEARCH),
                (b"".as_slice(), PromptKind::PROMPT_TYPE_INVALID),
                (b"Search".as_slice(), PromptKind::PROMPT_TYPE_INVALID),
                (b"invalid".as_slice(), PromptKind::PROMPT_TYPE_INVALID),
                (b"search\xff".as_slice(), PromptKind::PROMPT_TYPE_INVALID),
            ] {
                // When / Then
                assert_eq!(PromptKind::from_name(name), expected, "name {name:?}");
            }
            assert_eq!(PromptKind::default(), PromptKind::PROMPT_TYPE_COMMAND);
            assert_eq!(
                PromptKind::PROMPT_TYPE_COMMAND
                    .name()
                    .as_bytes(),
                b"command"
            );
            assert_eq!(
                PromptKind::PROMPT_TYPE_SEARCH
                    .name()
                    .as_bytes(),
                b"search"
            );
            assert_eq!(
                PromptKind::PROMPT_TYPE_INVALID
                    .name()
                    .as_bytes(),
                b"invalid"
            );
        }
    }
}
