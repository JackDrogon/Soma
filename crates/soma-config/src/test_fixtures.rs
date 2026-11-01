//! Private fixtures for option validation and key-binding tests.

use std::rc::Rc;

use soma_kernel::link::LinkId;
use soma_kernel::style::{StyleLinkSnapshot, StyleLinks};
use soma_language::cmd_list::CmdList;
use soma_language::list_group_issuer::ListGroupIssuer;
use soma_text::width::width_table::WidthTable;

use crate::options::option_def::OptionDef;
use crate::options::option_entry::OptionEntry;
use crate::options::option_store::OptionStore;

/// The role-local issuer and shared width table used by a binding's command lists.
#[derive(Default)]
pub(crate) struct CommandLists {
    groups: ListGroupIssuer,
    widths: Rc<WidthTable>,
}

impl CommandLists {
    /// Starts a list with the same issuer and width table as the fixture's other lists.
    pub(crate) fn empty(&self) -> CmdList {
        CmdList::new(&self.groups, &self.widths)
    }
}

/// No hyperlink snapshots exist in the literal-style validation scenarios.
pub(crate) enum NoStyleLink {}

impl StyleLinkSnapshot for NoStyleLink {
    fn uri(&self) -> &[u8] {
        match *self {}
    }
}

/// Injected link storage for tests whose style text contains no hyperlinks.
pub(crate) struct NoStyleLinks;

impl StyleLinks for NoStyleLinks {
    type Snapshot = NoStyleLink;

    fn put(&self, _uri: &[u8]) -> Option<LinkId> {
        None
    }

    fn resolve(&self, _id: LinkId) -> Option<Self::Snapshot> {
        None
    }

    fn trace_parse(&self, _text: &[u8]) {}
}

/// Creates an entry through the default path, then clears array defaults before assigning fixture items.
pub(crate) fn empty_option<'a>(
    options: &'a mut OptionStore,
    definition: &'static OptionDef,
) -> &'a mut OptionEntry {
    let entry = options.set_default(definition, None);
    entry.array_clear();
    entry
}
