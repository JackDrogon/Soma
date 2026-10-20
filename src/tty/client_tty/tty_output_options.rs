/// Options resolved once at an output boundary, without retaining an option-store borrow.
#[derive(Clone, Copy, Debug)]
pub struct TtyOutputOptions {
    pub default_terminal_is_screen: bool,
}

impl TtyOutputOptions {
    /// Captures the caller's `screen` workaround decision without retaining an option borrow.
    pub fn resolve(default_terminal_is_screen: bool) -> Self {
        Self {
            default_terminal_is_screen,
        }
    }
}
