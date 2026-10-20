use crate::emulator::hyperlinks::HyperlinkStore;
use crate::kernel::option_choices::ExtendedKeys;
use crate::platform::text_diagnostics::LoggedCharacterTable;
use crate::text::width::WidthTable;
use std::cell::RefCell;
use std::rc::Rc;

/// Role-local resources and the current key policy for one screen initialization.
/// Shares the role resources and copies its maintained emulator key policy.
#[derive(Clone)]
pub struct ScreenResources {
    pub widths: Rc<WidthTable>,
    pub characters: Rc<LoggedCharacterTable>,
    pub hyperlink_store: Rc<RefCell<HyperlinkStore>>,
    pub extended_keys: ExtendedKeys,
}
