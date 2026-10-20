use super::customize_mode_state::WINDOW_CUSTOMIZE_DEFAULT_FORMAT;
use bstr::{BStr, BString, ByteSlice};

/// Display format and visibility choices shared by the three customize row kinds.
/// Owns format bytes and is copied into callback snapshots; toggles take effect on the next tree rebuild.
#[derive(Clone)]
pub struct CustomizePresentation {
    format: BString,
    hide_global: bool,
    hide_default: bool,
}

impl CustomizePresentation {
    /// Copies a caller format or the upstream default, initially showing global and unchanged items.
    pub(super) fn new(format: Option<&BStr>) -> Self {
        let format = match format {
            Some(format) => BString::from(format),
            None => BString::from(WINDOW_CUSTOMIZE_DEFAULT_FORMAT.to_bytes()),
        };
        Self {
            format,
            hide_global: false,
            hide_default: false,
        }
    }

    /// Borrows the row format bytes for this presentation snapshot's lifetime.
    pub(super) fn format(&self) -> &BStr {
        self.format
            .as_bstr()
    }
    /// Whether the next rebuild excludes global-scope rows.
    pub(super) fn hides_global(&self) -> bool {
        self.hide_global
    }
    /// Whether the next rebuild excludes unchanged default-valued rows.
    pub(super) fn hides_defaults(&self) -> bool {
        self.hide_default
    }
    /// Flips default visibility without rebuilding the current tree.
    pub fn toggle_defaults(&mut self) {
        self.hide_default = !self.hide_default;
    }
    /// Flips global-scope visibility without rebuilding the current tree.
    pub fn toggle_global(&mut self) {
        self.hide_global = !self.hide_global;
    }
}
