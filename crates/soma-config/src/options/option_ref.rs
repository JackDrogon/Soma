use soma_text::c_string::c_string_bytes;

use super::option_def::OptionDef;
use super::option_effects::OptionEffects;
use super::option_name::OptionName;

/// Schema identity of an already-committed option name, without prefix or alias expansion.
#[derive(Clone, Copy)]
pub enum OptionRef {
    /// An exact built-in option definition.
    Table(&'static OptionDef),
    /// An arbitrary byte name beginning with `@`.
    User,
    /// A name with no built-in definition or user-option semantics.
    Unknown,
}

impl OptionRef {
    /// Resolves the name up to its first NUL using the exact schema lookup.
    pub fn resolve(name: &[u8]) -> Self {
        let name = c_string_bytes(name);
        if OptionName::is_user(name) {
            return Self::User;
        }
        match OptionDef::find(name) {
            Some(definition) => Self::Table(definition),
            None => Self::Unknown,
        }
    }

    /// Affected system aspects; unknown names still permit unconditional server refreshes.
    pub fn effects(self) -> OptionEffects {
        match self {
            Self::Table(definition) => definition.effects,
            Self::User => OptionEffects::USER_STYLE,
            Self::Unknown => OptionEffects::empty(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Exact table lookup and effect selection both stop at the first NUL.
    #[test]
    fn table_names_resolve_before_nul() {
        let resolved = OptionRef::resolve(b"pane-scrollbars\0ignored");
        let OptionRef::Table(definition) = resolved else {
            panic!("table option was not resolved");
        };
        assert_eq!(definition.name, "pane-scrollbars");
        assert_eq!(
            resolved.effects(),
            OptionEffects::REDRAW_SCENES | OptionEffects::SCROLLBAR_LAYOUT | OptionEffects::SCROLLBAR_VISIBILITY
        );
    }

    /// User names need no UTF-8 or table entry, but a NUL before `@` excludes them.
    #[test]
    fn user_names_preserve_byte_and_nul_semantics() {
        for name in [b"@".as_slice(), b"@style-\xff", b"@\0ignored"] {
            let resolved = OptionRef::resolve(name);
            assert!(matches!(resolved, OptionRef::User), "{name:?}");
            assert_eq!(resolved.effects(), OptionEffects::USER_STYLE, "{name:?}");
        }
        assert!(matches!(OptionRef::resolve(b"\0@style"), OptionRef::Unknown));
    }

    /// Committed names are not re-parsed as prefixes, aliases, array selections or theme prefixes.
    #[test]
    fn unknown_names_have_no_conditional_effects() {
        for name in [
            b"".as_slice(),
            b"not-an-option",
            b"\xff",
            b"cursor-color",
            b"automatic-ren",
            b"pane-colours[0]",
            b"dark-theme-missing",
            b"light-theme-missing",
            b"utmp",
        ] {
            let resolved = OptionRef::resolve(name);
            assert!(matches!(resolved, OptionRef::Unknown), "{name:?}");
            assert_eq!(resolved.effects(), OptionEffects::empty(), "{name:?}");
        }
    }
}
