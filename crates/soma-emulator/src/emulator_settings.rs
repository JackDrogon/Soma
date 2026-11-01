use soma_kernel::key::key::Key;
use soma_kernel::option_choices::{ExtendedKeys, ExtendedKeysFormat, GetClipboard, SetClipboard};

use super::pane_settings::PaneSettings;

/// Emulator-owned global policies, maintained synchronously by the configuration/lifecycle callers.
/// `window_defaults` is the same resolved value type used by panes; paneless parsers read it directly.
/// No option owners or configuration access are retained.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EmulatorSettings {
    /// Replacement key, including its modifier bits, for application Backspace input.
    pub backspace: Key,
    /// Application extended-key admission and reset policy.
    pub extended_keys: ExtendedKeys,
    /// Wire encoding for modified extended keys.
    pub extended_keys_format: ExtendedKeysFormat,
    /// Clipboard reply source and optional paste-buffer capture.
    pub get_clipboard: GetClipboard,
    /// Whether application OSC 52 may set the outer clipboard and paste buffers.
    pub set_clipboard: SetClipboard,
    /// Maximum number of automatic paste buffers, applied synchronously to OSC 52 sets.
    pub buffer_limit: u32,
    /// Whether an emoji variation selector must widen a preceding single-column cell.
    pub variation_selector_always_wide: bool,
    /// Global-window rules used by parsers that have no pane owner.
    pub window_defaults: PaneSettings,
}
