use soma_config::options::option_def::OptionDef;
use soma_emulator::emulator_settings::EmulatorSettings;
use soma_emulator::pane_settings::PaneSettings;
use soma_kernel::key::key::Key;
use soma_kernel::option_choices::{
    AllowPassthrough, CursorStyleChoice, ExtendedKeys, ExtendedKeysFormat, GetClipboard, SetClipboard,
};

use crate::options::option_view::OptionView;

/// Cold-side source for the single numeric-to-settings conversion, including empty-root bootstrap.
#[derive(Clone, Copy)]
enum SettingsSource<'a> {
    SchemaDefaults,
    Options(OptionView<'a>),
}

impl SettingsSource<'_> {
    /// Reads committed inheritance, or schema defaults before the root installs its option stores.
    ///
    /// # Panics
    /// Panics if a settings name has no schema definition; live missing values are config contract failures.
    fn number(self, name: &[u8]) -> i64 {
        match self {
            Self::SchemaDefaults => {
                OptionDef::find(name)
                    .expect("emulator setting has a schema")
                    .default_number
            }
            Self::Options(options) => options.number(name),
        }
    }

    /// Converts all global rules at the maintenance boundary, without retaining the source.
    ///
    /// # Panics
    /// Panics if a choice number violates the validated schema.
    fn global(self, window_defaults: PaneSettings) -> EmulatorSettings {
        EmulatorSettings {
            backspace: Key::from(self.number(b"backspace") as u64),
            extended_keys: ExtendedKeys::from(self.number(b"extended-keys")),
            extended_keys_format: ExtendedKeysFormat::from(self.number(b"extended-keys-format")),
            get_clipboard: GetClipboard::from(self.number(b"get-clipboard")),
            set_clipboard: SetClipboard::from(self.number(b"set-clipboard")),
            buffer_limit: self.number(b"buffer-limit") as u32,
            variation_selector_always_wide: self.number(b"variation-selector-always-wide") != 0,
            window_defaults,
        }
    }

    /// Converts pane rules after inheritance has been selected by the maintenance caller.
    ///
    /// # Panics
    /// Panics if a choice number violates the validated schema.
    fn pane(self) -> PaneSettings {
        PaneSettings {
            allow_set_title: self.number(b"allow-set-title") != 0,
            cursor_style: CursorStyleChoice::from(self.number(b"cursor-style")),
            allow_passthrough: AllowPassthrough::from(self.number(b"allow-passthrough")),
            allow_rename: self.number(b"allow-rename") != 0,
            scroll_on_clear: self.number(b"scroll-on-clear") != 0,
            alternate_screen: self.number(b"alternate-screen") != 0,
        }
    }
}

/// Supplies initial emulator data before the empty root installs configuration; defaults have one schema source.
///
/// # Panics
/// Panics if settings schema definitions or their choice values are invalid.
pub fn default_emulator_settings() -> EmulatorSettings {
    let defaults = SettingsSource::SchemaDefaults;
    defaults.global(defaults.pane())
}

/// Resolves committed global policies and paneless defaults without borrowing emulator state.
///
/// # Panics
/// Panics on invalid schema choices; all required options must already be installed.
pub fn resolve_emulator_settings(global: OptionView<'_>, window: OptionView<'_>) -> EmulatorSettings {
    SettingsSource::Options(global).global(resolve_pane_settings(window))
}

/// Resolves pane policies for creation or immediately after a parent change, before any external effects.
///
/// # Panics
/// Panics on invalid schema choices; all required inherited options must already be installed.
pub(crate) fn resolve_pane_settings(options: OptionView<'_>) -> PaneSettings {
    SettingsSource::Options(options).pane()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The emulator fixture starts from the same settings an empty role derives from the option schema.
    #[test]
    fn emulator_fixture_settings_are_the_schema_defaults() {
        assert_eq!(
            default_emulator_settings(),
            EmulatorSettings {
                backspace: Key::from(0x7f_u64),
                extended_keys: ExtendedKeys::Off,
                extended_keys_format: ExtendedKeysFormat::Xterm,
                get_clipboard: GetClipboard::Buffer,
                set_clipboard: SetClipboard::External,
                buffer_limit: 50,
                variation_selector_always_wide: true,
                window_defaults: PaneSettings {
                    allow_set_title: true,
                    cursor_style: CursorStyleChoice::Default,
                    allow_passthrough: AllowPassthrough::Off,
                    allow_rename: false,
                    scroll_on_clear: true,
                    alternate_screen: true,
                },
            }
        );
    }
}
