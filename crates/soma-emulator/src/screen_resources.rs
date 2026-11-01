use std::cell::RefCell;
use std::rc::Rc;

use soma_kernel::option_choices::ExtendedKeys;
use soma_platform::text_diagnostics::LoggedCharacterTable;
use soma_text::width::width_table::WidthTable;

use crate::hyperlinks::HyperlinkStore;

/// Role-local resources and the current key policy for one screen initialization.
/// Shares the role resources and copies its maintained emulator key policy.
#[derive(Clone)]
pub struct ScreenResources {
    /// Role-shared character-width policy retained by the screen's grids.
    pub widths: Rc<WidthTable>,
    /// Role-shared character table preserving packed-cell identities across screens.
    pub characters: Rc<LoggedCharacterTable>,
    /// Role-wide hyperlink storage shared so eviction limits span all screen registries.
    pub hyperlink_store: Rc<RefCell<HyperlinkStore>>,
    /// Current global policy used to initialize the screen's extended-key modes.
    pub extended_keys: ExtendedKeys,
}
