//! Option schema types and the operations defined by that schema.

use bstr::BString;
use soma_kernel::cell::GRID_DEFAULT_CELL;
use soma_kernel::colour::colour::Colour;
use soma_kernel::error::bytes::build_bytes;
use soma_kernel::error::{ConfigError, KernelError, Result};
use soma_kernel::format_marker::has_format;
use soma_kernel::key::key::Key;
use soma_kernel::style::{Style, StyleLinks};
use soma_platform::fnmatch;
use soma_platform::shell::checkshell;
use soma_platform::text_diagnostics::LoggedCharacterTable;
use soma_text::c_string::c_string_bytes;

use super::option_effects::OptionEffects;
use super::schema::{OptionFlags, OptionKind, OptionScope};
use super::table::{OPTION_NAME_ALIASES, OPTIONS_TABLE};
use super::value::option_value::owned_text;

/// One option's schema entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OptionDef {
    /// Canonical name accepted by option commands and used in stored entries.
    pub name: &'static str,
    /// Mirrors the upstream schema; no current option sets it.
    pub alternative_name: Option<&'static str>,
    /// Scalar representation and parsing rules, also used for each array element.
    pub kind: OptionKind,
    /// Object scopes in which this option may be set.
    pub scope: OptionScope,
    /// Array, hook and string-validation rules supplementing the value kind.
    pub flags: OptionFlags,
    /// System aspects affected when this option's committed value changes.
    pub effects: OptionEffects,
    /// Inclusive range of a number option.
    pub minimum: u32,
    /// Inclusive upper bound accepted when parsing a numeric option.
    pub maximum: u32,
    /// Names of a choice option's values, indexed by the stored number.
    pub choices: &'static [&'static str],
    /// Default of a string or command option, or of an array option without `default_array`.
    pub default_string: Option<&'static str>,
    /// Default of a number, key, colour, flag or choice option.
    pub default_number: i64,
    /// Initial items of an array option whose default cannot be one separated string.
    pub default_array: &'static [&'static str],
    /// Item separator when a string is split into array items or appended to a string option;
    /// each of those callers has its own fallback when it is `None`.
    pub separator: Option<&'static str>,
    /// `fnmatch` pattern a string value must match.
    pub pattern: Option<&'static str>,
    /// Help text shown in customize mode.
    pub text: &'static str,
    /// Unit shown after the value in customize mode.
    pub unit: Option<&'static str>,
}

impl OptionDef {
    /// Fields an entry does not mention, as the C table's designated initialisers left them zero.
    pub const UNSPECIFIED: OptionDef = OptionDef {
        name: "",
        alternative_name: None,
        kind: OptionKind::String,
        scope: OptionScope::empty(),
        flags: OptionFlags::empty(),
        effects: OptionEffects::empty(),
        minimum: 0,
        maximum: 0,
        choices: &[],
        default_string: None,
        default_number: 0,
        default_array: &[],
        separator: None,
        pattern: None,
        text: "",
        unit: None,
    };

    /// A hook option: an initially empty array of commands (upstream `OPTIONS_TABLE_HOOK`).
    pub(super) const fn hook(name: &'static str, scope: OptionScope, text: &'static str) -> OptionDef {
        OptionDef {
            name,
            kind: OptionKind::Command,
            scope,
            flags: OptionFlags::ARRAY.union(OptionFlags::HOOK),
            default_string: Some(""),
            separator: Some(""),
            text,
            ..OptionDef::UNSPECIFIED
        }
    }

    /// The default text of a string or command option, or of an array option without
    /// `default_array`; the table tests check that every such option has one.
    pub fn default_text(&self) -> &'static str {
        self.default_string
            .expect("the option schema gives this option a default string")
    }

    /// Whether this definition stores an indexed array of values.
    pub const fn is_array(&self) -> bool {
        self.flags
            .contains(OptionFlags::ARRAY)
    }

    /// Returns the current name for an accepted old name, or `name` unchanged.
    pub fn canonical_name(name: &[u8]) -> &[u8] {
        for (old_name, current_name) in OPTION_NAME_ALIASES {
            if old_name.as_bytes() == name {
                return current_name.as_bytes();
            }
        }
        name
    }

    /// Renders a number-backed value according to this definition's kind.
    pub(crate) fn format_number(&self, characters: &LoggedCharacterTable, number: i64) -> BString {
        match self.kind {
            OptionKind::Number => owned_text(build_bytes(|message| write!(message, "{number}"))),
            OptionKind::Key => Key::from(number as u64).name(characters, false),
            OptionKind::Colour => match Colour::try_from(number as i32) {
                Ok(colour) => BString::from(colour.to_string()),
                Err(_) => BString::from("invalid"),
            },
            OptionKind::Flag => BString::from(if number != 0 { "on" } else { "off" }),
            OptionKind::Choice => BString::from(self.choices[number as usize]),
            OptionKind::String | OptionKind::Command => {
                unreachable!("{:?} is not a number option", self.name)
            }
        }
    }

    /// Applies this definition's shell, pattern, style and colour constraints.
    pub(crate) fn validate(&self, links: &impl StyleLinks, value: &[u8]) -> Result<()> {
        if self.name == "default-shell" && !checkshell(value) {
            return Err(ConfigError::OptionShellInvalid {
                value: value.into(),
            }
            .into());
        }
        if let Some(pattern) = self.pattern
            && !fnmatch::matches(pattern.as_bytes(), value, false)
        {
            return Err(ConfigError::OptionValueInvalid {
                value: value.into(),
            }
            .into());
        }

        let mut style = Style::default();
        if self
            .flags
            .contains(OptionFlags::STYLE)
            && !has_format(value)
            && style
                .parse(links, GRID_DEFAULT_CELL, value)
                .is_err()
        {
            return Err(KernelError::StyleInvalid {
                value: value.into(),
            }
            .into());
        }
        if self
            .flags
            .contains(OptionFlags::COLOUR)
            && !has_format(value)
            && style
                .parse_colour(GRID_DEFAULT_CELL, value)
                .is_err()
        {
            return Err(KernelError::ColourInvalid {
                value: value.into(),
            }
            .into());
        }
        Ok(())
    }

    /// Finds an exact option name in the static schema table.
    pub fn find(name: &[u8]) -> Option<&'static OptionDef> {
        let name = c_string_bytes(name);
        OPTIONS_TABLE
            .iter()
            .find(|definition| {
                definition
                    .name
                    .as_bytes()
                    == name
            })
    }

    /// The index of `value` in this choice option's schema entry.
    pub fn choice_index(&self, value: &[u8]) -> Result<usize> {
        // The last match wins, as C's loop kept overwriting its result.
        self.choices
            .iter()
            .rposition(|choice| choice.as_bytes() == value)
            .ok_or_else(|| {
                ConfigError::OptionChoiceUnknown {
                    value: value.into(),
                }
                .into()
            })
    }

    /// Renders this schema default as owned option text.
    pub fn default_to_string(&self, characters: &LoggedCharacterTable) -> BString {
        match self.kind {
            OptionKind::String | OptionKind::Command => BString::from(self.default_text()),
            _ => self.format_number(characters, self.default_number),
        }
    }

    /// Supplies scalar command default bytes for compilation before the destination store is borrowed.
    pub fn default_command(&self) -> Option<&[u8]> {
        if self.kind != OptionKind::Command
            || self
                .flags
                .contains(OptionFlags::ARRAY)
        {
            return None;
        }
        Some(
            self.default_text()
                .as_bytes(),
        )
    }
}

#[cfg(test)]
mod tests {
    use soma_kernel::error::Message;
    use soma_kernel::key::key::Key;

    use super::*;

    fn table_entry(name: &'static str, kind: OptionKind) -> OptionDef {
        OptionDef {
            name,
            kind,
            ..OptionDef::UNSPECIFIED
        }
    }

    #[test]
    fn defaults_render_every_type() {
        let utf8 = LoggedCharacterTable::default();
        let mut string = table_entry("d-string", OptionKind::String);
        string.default_string = Some("a default");
        assert_eq!(
            string
                .default_to_string(&utf8)
                .as_slice(),
            b"a default"
        );

        // A command default is its configured text, not a parsed list.
        let mut command = table_entry("d-command", OptionKind::Command);
        command.default_string = Some("display-message hi");
        assert_eq!(
            command
                .default_to_string(&utf8)
                .as_slice(),
            b"display-message hi"
        );

        let mut number = table_entry("d-number", OptionKind::Number);
        number.default_number = i64::MIN;
        assert_eq!(
            number
                .default_to_string(&utf8)
                .as_slice(),
            i64::MIN
                .to_string()
                .as_bytes()
        );

        let mut flag = table_entry("d-flag", OptionKind::Flag);
        flag.default_number = 1;
        assert_eq!(
            flag.default_to_string(&utf8)
                .as_slice(),
            b"on"
        );
        flag.default_number = 0;
        assert_eq!(
            flag.default_to_string(&utf8)
                .as_slice(),
            b"off"
        );

        let mut colour = table_entry("d-colour", OptionKind::Colour);
        colour.default_number = 1;
        assert_eq!(
            colour
                .default_to_string(&utf8)
                .as_slice(),
            b"red"
        );

        let mut choice = table_entry("d-choice", OptionKind::Choice);
        choice.choices = &["first", "second"];
        choice.default_number = 0;
        assert_eq!(
            choice
                .default_to_string(&utf8)
                .as_slice(),
            b"first"
        );

        let mut key = table_entry("d-key", OptionKind::Key);
        key.default_number = 'a' as i64;
        assert_eq!(
            key.default_to_string(&utf8)
                .as_slice(),
            &Key::from_char('a').name(&utf8, false)[..]
        );
    }

    #[test]
    fn choices_are_found_by_exact_name() {
        let definition = OptionDef {
            name: "test-choice",
            kind: OptionKind::Choice,
            choices: &["off", "on"],
            ..OptionDef::UNSPECIFIED
        };
        assert_eq!(
            definition
                .choice_index(b"on")
                .unwrap(),
            1
        );
        assert_eq!(
            definition
                .choice_index(b"off")
                .unwrap(),
            0
        );
        assert_eq!(
            definition
                .choice_index(b"ON")
                .map_err(|error| BString::from(error.message())),
            Err(BString::from("unknown value: ON"))
        );
    }

    mod validation {
        use super::*;

        /// Given style text or a deferred format, when validated, then only malformed literal styles fail.
        #[test]
        fn formats_bypass_literal_style_validation_and_errors_keep_the_value() {
            use crate::test_fixtures::NoStyleLinks;
            // Given
            let links = NoStyleLinks;
            let definition = OptionDef::find(b"status-style").expect("status-style schema");
            for (value, expected) in [
                (b"fg=red".as_slice(), None),
                (b"#{missing}".as_slice(), None),
                (b"fg=not-a-colour".as_slice(), Some(b"invalid style: fg=not-a-colour".as_slice())),
            ] {
                // When
                let result = definition.validate(&links, value);

                // Then
                let error = result
                    .err()
                    .map(|error| error.message());
                assert_eq!(error.as_deref(), expected, "style {value:?}");
            }
        }
    }
}
