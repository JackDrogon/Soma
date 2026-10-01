use super::*;

/// Display format and visibility choices shared by the three customize row kinds.
#[derive(Clone)]
pub(super) struct CustomizePresentation {
    format: BString,
    hide_global: bool,
    hide_default: bool,
}

impl CustomizePresentation {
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

    pub(super) fn format(&self) -> &BStr {
        self.format
            .as_bstr()
    }
    pub(super) fn hides_global(&self) -> bool {
        self.hide_global
    }
    pub(super) fn hides_defaults(&self) -> bool {
        self.hide_default
    }
    pub(super) fn toggle_defaults(&mut self) {
        self.hide_default = !self.hide_default;
    }
    pub(super) fn toggle_global(&mut self) {
        self.hide_global = !self.hide_global;
    }
}
