use super::ClientModeItem;
use crate::client::ClientPins;
use crate::emulator::screen::Screen;
use crate::format::FormatTree;
use crate::format::{FormatContext, FormatFlags, FormatTag, format_true};
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::model_key::ClientPin;
use crate::kernel::sort::{SortCriteria, SortOrder};
use crate::ui::mode::list::{ModeTree, ModeTreeHelp, ObjectTag, TreeDraw, TreeItem, TreeMode};
use crate::ui::mode::panes::WindowPanesFlags;
use crate::ui::mode::{ModeCtx, ModeFreed, ModeKind, descriptor::WindowModeDescriptor, state::ModeStateScreen};
use crate::ui::sort::sort_get_clients;
use bstr::{BStr, BString, ByteSlice};
use std::rc::Rc;

use crate::kernel::key::Key;

/// Choose-client state owning row/key/command formats and the shared list facade.
/// Mirrors `struct window_client_modedata`; preview flags choose pane/status or info
/// rendering. The state owns all candidate pins, including filtered-out clients.
pub struct ClientModeState {
    tree: ModeTree,
    rows: Vec<ClientPin>,
    /// Row format from `-F`, or the default.
    format: BString,
    /// Row shortcut format from `-K`, or the default.
    key_format: BString,
    command: BString,
    /// Whether previews omit the hosting pane (`-h`).
    hide_preview_this_pane: bool,
    preview_is_info: bool,
}

impl ModeStateScreen for ClientModeState {
    /// Lends the tree's present screen without transferring it; the reader must not re-enter.
    fn read_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R {
        self.tree
            .with_screen(read)
    }

    /// Exposes the tree's screen slot for writer transfer; `None` means the writer owns it.
    fn with_screen_slot<R>(&mut self, access: impl FnOnce(&mut Option<Box<Screen>>) -> R) -> R {
        self.tree
            .with_screen_slot(access)
    }
}

pub const WINDOW_CLIENT_DEFAULT_COMMAND: &str = "detach-client -t '%%'";
pub const WINDOW_CLIENT_DEFAULT_KEY_FORMAT: &str =
    "#{?#{e|<:#{line},10},#{line},#{e|<:#{line},36},M-#{a:#{e|+:97,#{e|-:#{line},10}}}}";
pub const WINDOW_CLIENT_MENU_ITEMS: [(&[u8], Key); 8] = [
    (b"Detach", Key::from_char('d')),
    (b"Detach Tagged", Key::from_char('D')),
    (b"", Key::NONE),
    (b"Tag", Key::from_char('t')),
    (b"Tag All", Key::from_char('\u{14}')),
    (b"Tag None", Key::from_char('T')),
    (b"", Key::NONE),
    (b"Cancel", Key::from_char('q')),
];
pub static WINDOW_CLIENT_MODE: WindowModeDescriptor =
    WindowModeDescriptor::new(ModeKind::Client, "client-mode", WindowPanesFlags::empty());
static WINDOW_CLIENT_ORDER_SEQUENCE: [SortOrder; 5] = [
    SortOrder::SORT_NAME,
    SortOrder::SORT_SIZE,
    SortOrder::SORT_CREATION,
    SortOrder::SORT_ACTIVITY,
    SortOrder::SORT_END,
];
impl ClientModeState {
    /// Creates choose-client state with its row pins, formats and preview choices.
    pub fn new(
        tree: ModeTree,
        rows: Vec<ClientPin>,
        format: BString,
        key_format: BString,
        command: BString,
        hide_preview_this_pane: bool,
        preview_is_info: bool,
    ) -> Self {
        Self {
            tree,
            rows,
            format,
            key_format,
            command,
            hide_preview_this_pane,
            preview_is_info,
        }
    }

    /// Borrows the shared tree facade for input and redraw operations.
    pub fn tree(&self) -> &ModeTree {
        &self.tree
    }

    /// Replaces the row format selected by the initializing command.
    pub fn set_format(&mut self, format: BString) {
        self.format = format;
    }

    /// Replaces the shortcut format selected by the initializing command.
    pub fn set_key_format(&mut self, key_format: BString) {
        self.key_format = key_format;
    }

    /// Borrows the command template used when a client row is selected.
    pub fn command(&self) -> &BString {
        &self.command
    }

    /// Replaces the command template selected by the initializing command.
    pub fn set_command(&mut self, command: BString) {
        self.command = command;
    }

    /// Sets whether previews omit the pane hosting this mode.
    pub fn set_hide_preview_this_pane(&mut self, hide_preview_this_pane: bool) {
        self.hide_preview_this_pane = hide_preview_this_pane;
    }

    /// Returns whether the current preview shows client information instead of pane contents.
    pub fn preview_is_info(&self) -> bool {
        self.preview_is_info
    }

    /// Selects client information or pane contents for the current preview.
    pub fn set_preview_is_info(&mut self, preview_is_info: bool) {
        self.preview_is_info = preview_is_info;
    }

    /// Adds sorted, attached client rows whose format filters evaluate true.
    /// Port of `window_client_build()`; snapshots format bytes before expansion and
    /// replaces the previous round's pins before retaining every attached candidate, even if filtered out.
    fn build_rows(context: &mut ModeCtx<'_>, tree: &ModeTree, sort: &mut SortCriteria, filter: Option<&BStr>) {
        // Step 1: release the entire previous round before acquiring any new candidate pins.
        let state = context.state::<ClientModeState>();
        let pins = context
            .input()
            .client_pins();
        state
            .borrow_mut()
            .release_rows(pins);
        let format = state
            .borrow()
            .format
            .clone();
        let keys = sort_get_clients(
            context
                .ui()
                .clients()
                .clients(),
            sort,
        );
        let ui = context.ui();
        // Step 2: retain attached candidates before filtering; the state owns their pins until rebuild or close.
        for key in keys {
            let name = ui
                .clients()
                .with_registry_and_clients(|models, clients| {
                    let client = clients.client(key)?;
                    if client
                        .flags()
                        .intersects(ClientFlags::UNATTACHED)
                        || clients
                            .client_session(models, key)
                            .is_none()
                    {
                        return None;
                    }
                    Some(BString::from(client.name()))
                });
            let Some(name) = name else { continue };
            state
                .borrow_mut()
                .rows
                .push(pins.retain(key));
            if let Some(filter) = filter {
                let mut formats = FormatTree::new_for_keys(
                    ui.formats(),
                    FormatContext::Jobs,
                    None,
                    None,
                    FormatTag::None,
                    FormatFlags::empty(),
                );
                formats.defaults_by_key(Some(key), None, None, None);
                let expanded = formats.expand(filter);
                if !format_true(&expanded) {
                    continue;
                }
            }
            let tag = ObjectTag::Client(key);
            let mut formats = FormatTree::new_for_keys(
                ui.formats(),
                FormatContext::Jobs,
                None,
                None,
                FormatTag::None,
                FormatFlags::empty(),
            );
            formats.defaults_by_key(Some(key), None, None, None);
            let text = formats.expand(&format);
            let item = Rc::new(ClientModeItem::new(key));
            tree.add(None, TreeItem::Client(item), tag, &name, Some(&text), true);
        }
    }

    /// Returns every candidate pin exactly once, independently of outstanding row snapshots.
    fn release_rows(&mut self, pins: ClientPins<'_>) {
        for pin in std::mem::take(&mut self.rows) {
            pins.release(pin);
        }
    }
}
const WINDOW_CLIENT_HELP_LINES: [&[u8]; 9] = [
    b"#[fg=themelightgrey]          i #[#{E:tree-mode-border-style},acs]x#[default] Toggle info view",
    b"#[fg=themelightgrey]      Enter #[#{E:tree-mode-border-style},acs]x#[default] Choose selected %1",
    b"#[fg=themelightgrey]          d #[#{E:tree-mode-border-style},acs]x#[default] Detach selected %1",
    b"#[fg=themelightgrey]          D #[#{E:tree-mode-border-style},acs]x#[default] Detach tagged %1s",
    b"#[fg=themelightgrey]          x #[#{E:tree-mode-border-style},acs]x#[default] Detach selected %1",
    b"#[fg=themelightgrey]          X #[#{E:tree-mode-border-style},acs]x#[default] Detach tagged %1s",
    b"#[fg=themelightgrey]          z #[#{E:tree-mode-border-style},acs]x#[default] Suspend selected %1",
    b"#[fg=themelightgrey]          Z #[#{E:tree-mode-border-style},acs]x#[default] Suspend tagged %1s",
    b"#[fg=themelightgrey]          f #[#{E:tree-mode-border-style},acs]x#[default] Enter a filter",
];
impl TreeMode for ClientModeState {
    /// Enables pane/status and client-information previews in the shared tree layout.
    fn has_preview() -> bool {
        true
    }

    /// Adds attached, sorted and filtered client rows using `window_client_build()` semantics.
    fn build(
        context: &mut ModeCtx<'_>,
        tree: &ModeTree,
        sort: &mut SortCriteria,
        _tag: &mut ObjectTag,
        filter: Option<&BStr>,
    ) {
        Self::build_rows(context, tree, sort, filter);
    }

    /// Snapshots preview choices before drawing the pinned client row.
    /// Port of `window_client_draw()`; the payload must belong to client mode.
    fn draw(
        context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        item: TreeItem,
        draw: &mut TreeDraw<'_>,
        width: u32,
        height: u32,
    ) {
        let state = context.state::<ClientModeState>();
        let (hide_preview, preview_is_info) = {
            let state = state.borrow();
            (state.hide_preview_this_pane, state.preview_is_info)
        };
        item.client()
            .draw(context, hide_preview, preview_is_info, draw, width, height);
    }

    /// Snapshots the key format before expansion and supplies the client row's shortcut.
    /// Port of `window_client_get_key()`; always supplies a mode-specific result.
    fn key(context: &mut ModeCtx<'_>, _tree: &ModeTree, item: TreeItem, line: u32) -> Option<Key> {
        let state = context.state::<ClientModeState>();
        let key_format = state
            .borrow()
            .key_format
            .clone();
        Some(
            item.client()
                .key(context, key_format.as_bstr(), line),
        )
    }

    /// Installs name/size/creation/activity sorting and defaults an unspecified order to name.
    /// Port of `window_client_sort()`.
    fn sort(_context: &mut ModeCtx<'_>, _tree: &ModeTree, sort: &mut SortCriteria) {
        sort.set_order_seq(&WINDOW_CLIENT_ORDER_SEQUENCE);
        if sort.order() == SortOrder::SORT_END {
            sort.set_order(WINDOW_CLIENT_ORDER_SEQUENCE[0]);
        }
    }

    /// Supplies choose/detach/suspend and preview help using the shared minimum box width.
    /// Port of `window_client_help()`.
    fn help(_context: &mut ModeCtx<'_>, _tree: &ModeTree) -> Option<ModeTreeHelp> {
        Some(ModeTreeHelp {
            width: 0,
            item: b"client",
            lines: &WINDOW_CLIENT_HELP_LINES,
        })
    }
}
/// Closes tree routing before returning all candidate pins, as in `window_client_free()`.
/// Returns the zoom the tree applied, for the caller to undo.
pub(crate) fn window_client_mode_teardown(context: &mut ModeCtx<'_>) -> ModeFreed {
    // Step 1: close routing and synchronously discard tree rows before releasing their clients.
    let state = context.state::<ClientModeState>();
    let tree = state
        .borrow()
        .tree
        .clone();
    let freed = tree.close(context.ui());
    // Step 2: snapshots only carry keys and cannot postpone or repeat this release.
    state
        .borrow_mut()
        .release_rows(
            context
                .input()
                .client_pins(),
        );
    freed
}

/// Resizes, rebuilds and redraws the client tree outside the mode-state borrow.
/// Port of `window_client_resize()`.
pub(crate) fn window_client_mode_resize(context: &mut ModeCtx<'_>, (sx, sy): (u32, u32)) {
    let tree = context
        .state::<ClientModeState>()
        .borrow()
        .tree
        .clone();
    tree.resize(context.ui(), sx, sy);
}

/// Rebuilds client rows, draws the current preview and schedules pane redraw.
/// Port of `window_client_update()`.
pub(crate) fn window_client_mode_update(context: &mut ModeCtx<'_>) {
    let state = context.state::<ClientModeState>();
    let tree = {
        let state = state.borrow();
        state
            .tree
            .clone()
    };
    tree.rebuild(context.ui());
    tree.draw(context.ui());
    tree.mark_redraw(context.ui());
}

/// Test hooks other crates' tests use as well: building rows and the row pins are private.
#[cfg(any(test, feature = "test-support"))]
pub(super) mod test_hooks {
    use super::*;

    /// `window_client_build()`: releases the previous round's pins, then retains and adds every attached candidate.
    pub fn build_rows(
        context: &mut ModeCtx<'_>,
        tree: &ModeTree,
        sort: &mut SortCriteria,
        filter: Option<&BStr>,
    ) {
        ClientModeState::build_rows(context, tree, sort, filter);
    }

    /// The pins the current round holds, one per attached candidate.
    pub fn rows(state: &ClientModeState) -> &[ClientPin] {
        &state.rows
    }

    /// `window_client_free()`: the mode's teardown, run by the mode stack in production.
    pub fn teardown(context: &mut ModeCtx<'_>) -> ModeFreed {
        window_client_mode_teardown(context)
    }
}

#[cfg(test)]
mod tests {
    mod ordering {
        use super::super::*;
        use crate::ui::test_support::UiFixture;

        /// Given attached clients and an unattached one, when listed, then only attached names are sorted.
        #[test]
        fn attached_names_sort_in_both_directions() {
            // Given
            let fixture = UiFixture::new();
            let clients = fixture
                .borrow()
                .clients();
            for (name, attached) in [(b"z".as_slice(), true), (b"a", true), (b"hidden", false)] {
                let flags = if attached {
                    ClientFlags::ATTACHED
                } else {
                    ClientFlags::empty()
                };
                fixture.client_with(name, flags, None);
            }
            let mut criteria = SortCriteria::new(SortOrder::SORT_NAME, 0, &[]);
            for (reversed, expected) in [(0, [b"a", b"z"]), (1, [b"z", b"a"])] {
                criteria.set_reversed(reversed);
                // When
                let keys = sort_get_clients(clients.clients(), &criteria);
                let names: Vec<_> = clients.with_clients(|clients| {
                    keys.iter()
                        .map(|key| {
                            clients
                                .client(*key)
                                .unwrap()
                                .name()
                                .to_vec()
                        })
                        .collect()
                });
                // Then
                assert_eq!(names, expected, "reversed {reversed}");
            }
        }
    }
}
