use std::cell::RefCell;
use std::rc::{Rc, Weak};

use bstr::{BStr, BString, ByteSlice};
use soma_emulator::screen::screen::Screen;
use soma_format::format_tree::{FormatContext, FormatFlags, FormatTree};
use soma_format::jobs::cache_identity::FormatTag;
use soma_format::syntax::format_true;
use soma_kernel::key::key::Key;
use soma_kernel::sort::{SortCriteria, SortOrder};
use soma_kernel::target::ResolvedTarget;

use super::buffer_mode_item::BufferModeItem;
use crate::mode::descriptor::WindowModeDescriptor;
use crate::mode::kind::ModeKind;
use crate::mode::list::mode_tree::ModeTree;
use crate::mode::list::nodes::ObjectTag;
use crate::mode::list::tree_draw::TreeDraw;
use crate::mode::list::tree_item::TreeItem;
use crate::mode::list::tree_mode::{ModeTreeHelp, TreeMode};
use crate::mode::mode_ctx::ModeCtx;
use crate::mode::modes::ModeFreed;
use crate::mode::panes::flags::WindowPanesFlags;
use crate::mode::state::mode_state_screen::ModeStateScreen;
use crate::pane::editor_completion::{SpawnEditorState, spawn_cancel_editor};
use crate::sort::sort_get_buffers;

/// Choose-buffer state owning the list facade, command/format bytes and at most one editor.
/// Mirrors `struct window_buffer_modedata`; editor completions use a weak self-reference
/// so delayed output does not retain a closed mode.
pub struct BufferModeState {
    weak: Weak<RefCell<BufferModeState>>,
    /// Command target whose session/window/pane seed row formats while it stays live.
    fs: ResolvedTarget,
    tree: ModeTree,
    editor: Option<Box<SpawnEditorState>>,
    command: BString,
    /// Row format from `-F`, or the default.
    format: BString,
    /// Row shortcut format from `-K`, or the default.
    key_format: BString,
}

impl ModeStateScreen for BufferModeState {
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

/// Default choose-buffer action; `%%` is replaced with the selected buffer name.
pub const WINDOW_BUFFER_DEFAULT_COMMAND: &str = "paste-buffer -p -b '%%'";
/// Assigns row shortcuts 0 through 9, then Meta-a through Meta-z, for choose-buffer.
pub const WINDOW_BUFFER_DEFAULT_KEY_FORMAT: &str =
    "#{?#{e|<:#{line},10},#{line},#{e|<:#{line},36},M-#{a:#{e|+:97,#{e|-:#{line},10}}}}";
/// Choose-buffer menu labels and action keys; empty labels separate action groups.
pub const WINDOW_BUFFER_MENU_ITEMS: [(&[u8], Key); 11] = [
    (b"Paste", Key::from_char('p')),
    (b"Paste Tagged", Key::from_char('P')),
    (b"", Key::NONE),
    (b"Tag", Key::from_char('t')),
    (b"Tag All", Key::from_char('\u{14}')),
    (b"Tag None", Key::from_char('T')),
    (b"", Key::NONE),
    (b"Delete", Key::from_char('d')),
    (b"Delete Tagged", Key::from_char('D')),
    (b"", Key::NONE),
    (b"Cancel", Key::from_char('q')),
];
/// Identifies the choose-buffer mode and its pane flags for mode dispatch.
pub static WINDOW_BUFFER_MODE: WindowModeDescriptor =
    WindowModeDescriptor::new(ModeKind::Buffer, "buffer-mode", WindowPanesFlags::empty());
static WINDOW_BUFFER_ORDER_SEQUENCE: [SortOrder; 4] =
    [SortOrder::SORT_CREATION, SortOrder::SORT_NAME, SortOrder::SORT_SIZE, SortOrder::SORT_END];
impl BufferModeState {
    /// Creates choose-buffer state from its initial identity, tree, editor and format values.
    pub fn new(
        weak: Weak<RefCell<BufferModeState>>,
        fs: ResolvedTarget,
        tree: ModeTree,
        editor: Option<Box<SpawnEditorState>>,
        command: BString,
        format: BString,
        key_format: BString,
    ) -> Self {
        Self {
            weak,
            fs,
            tree,
            editor,
            command,
            format,
            key_format,
        }
    }

    /// Borrows the non-owning self-reference used by editor completions.
    pub fn weak(&self) -> &Weak<RefCell<BufferModeState>> {
        &self.weak
    }

    /// Links installed state to the weak identity used by editor completions.
    pub fn set_weak(&mut self, weak: Weak<RefCell<BufferModeState>>) {
        self.weak = weak;
    }

    /// Borrows the shared tree facade without retaining a mode-state borrow in its clone.
    pub fn tree(&self) -> &ModeTree {
        &self.tree
    }

    /// Borrows the current editor cancellation handle, if an editor is active.
    pub fn editor(&self) -> &Option<Box<SpawnEditorState>> {
        &self.editor
    }

    /// Replaces the current editor cancellation handle at admission or completion.
    pub fn set_editor(&mut self, editor: Option<Box<SpawnEditorState>>) {
        self.editor = editor;
    }

    /// Borrows the command template used when a buffer row is selected.
    pub fn command(&self) -> &BString {
        &self.command
    }

    /// Replaces the command template selected by the initializing command.
    pub fn set_command(&mut self, command: BString) {
        self.command = command;
    }

    /// Replaces the row format selected by the initializing command.
    pub fn set_format(&mut self, format: BString) {
        self.format = format;
    }

    /// Replaces the shortcut format selected by the initializing command.
    pub fn set_key_format(&mut self, key_format: BString) {
        self.key_format = key_format;
    }

    /// Adds sorted paste-buffer rows whose format filters evaluate true.
    /// Port of `window_buffer_build()`; snapshots target/format before expansion and
    /// substitutes an empty target if the original one is no longer valid.
    fn build_rows(context: &mut ModeCtx<'_>, tree: &ModeTree, sort: &mut SortCriteria, filter: Option<&BStr>) {
        let ui = context.ui();
        let state = context.state::<BufferModeState>();
        let (target, format) = {
            let state = state.borrow();
            (
                state.fs,
                state
                    .format
                    .clone(),
            )
        };
        let target = if ui
            .mux()
            .with_registry(|registry| registry.target_is_live(&target))
        {
            target
        } else {
            ResolvedTarget::ZEROED
        };
        let buffers = sort_get_buffers(
            ui.formats()
                .buffers(),
            sort,
        );
        for buffer in buffers {
            let item = Rc::new(BufferModeItem::new(BString::from(buffer.name()), buffer.order()));
            let Some(buffer) = ui
                .formats()
                .buffers()
                .get(item.name())
            else {
                continue;
            };
            let mut format_tree = FormatTree::new_for_keys(
                ui.formats(),
                FormatContext::Jobs,
                None,
                None,
                FormatTag::None,
                FormatFlags::empty(),
            );
            format_tree.defaults_by_key(None, target.session, target.winlink, target.pane);
            format_tree.defaults_paste_buffer(&buffer);
            if let Some(filter) = filter {
                let expanded_filter = format_tree.expand(filter);
                if !format_true(&expanded_filter) {
                    continue;
                }
            }
            let text = format_tree.expand(&format);
            tree.add(
                None,
                TreeItem::Buffer(Rc::clone(&item)),
                ObjectTag::Value(item.order() as u64),
                item.name(),
                Some(&text),
                true,
            );
        }
    }
}
const WINDOW_BUFFER_HELP_LINES: [&[u8]; 7] = [
    b"#[fg=themelightgrey]      Enter #[#{E:tree-mode-border-style},acs]x#[default] Paste selected %1",
    b"#[fg=themelightgrey]          p #[#{E:tree-mode-border-style},acs]x#[default] Paste selected %1",
    b"#[fg=themelightgrey]          P #[#{E:tree-mode-border-style},acs]x#[default] Paste tagged %1s",
    b"#[fg=themelightgrey]          d #[#{E:tree-mode-border-style},acs]x#[default] Delete selected %1",
    b"#[fg=themelightgrey]          D #[#{E:tree-mode-border-style},acs]x#[default] Delete tagged %1s",
    b"#[fg=themelightgrey]          e #[#{E:tree-mode-border-style},acs]x#[default] Open %1 in editor",
    b"#[fg=themelightgrey]          f #[#{E:tree-mode-border-style},acs]x#[default] Enter a filter",
];
impl TreeMode for BufferModeState {
    /// Enables buffer-content previews in the shared tree layout.
    fn has_preview() -> bool {
        true
    }

    /// Populates sorted/filterable buffer rows through `window_buffer_build()` semantics.
    fn build(
        context: &mut ModeCtx<'_>,
        tree: &ModeTree,
        sort: &mut SortCriteria,
        _tag: &mut ObjectTag,
        filter: Option<&BStr>,
    ) {
        Self::build_rows(context, tree, sort, filter);
    }

    /// Draws the buffer payload's escaped preview; the item must be a buffer row.
    /// Port of `window_buffer_draw()`.
    fn draw(
        context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        item: TreeItem,
        draw: &mut TreeDraw<'_>,
        width: u32,
        height: u32,
    ) {
        item.buffer()
            .draw(context.ui(), draw, width, height);
    }

    /// Supplies buffer name/content matching as a zero/nonzero callback result.
    /// Port of `window_buffer_search()`; never requests fallback name matching.
    fn search(
        context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        item: TreeItem,
        text: &BStr,
        icase: i32,
    ) -> Option<i32> {
        Some(i32::from(
            item.buffer()
                .search(context.ui(), text, icase != 0),
        ))
    }

    /// Snapshots target/key format before expansion and supplies the buffer shortcut.
    /// Port of `window_buffer_get_key()`; always returns a mode-specific key result.
    fn key(context: &mut ModeCtx<'_>, _tree: &ModeTree, item: TreeItem, line: u32) -> Option<Key> {
        let state = context.state::<BufferModeState>();
        let (target, key_format) = {
            let state = state.borrow();
            (
                state.fs,
                state
                    .key_format
                    .clone(),
            )
        };
        Some(
            item.buffer()
                .key(context.ui(), &target, key_format.as_bstr(), line),
        )
    }

    /// Installs creation/name/size sorting and defaults an unspecified order to creation.
    /// Port of `window_buffer_sort()`.
    fn sort(_context: &mut ModeCtx<'_>, _tree: &ModeTree, sort: &mut SortCriteria) {
        sort.set_order_sequence(&WINDOW_BUFFER_ORDER_SEQUENCE);
    }

    /// Supplies paste/delete/editor help using the shared help box's minimum width.
    /// Port of `window_buffer_help()`.
    fn help(_context: &mut ModeCtx<'_>, _tree: &ModeTree) -> Option<ModeTreeHelp> {
        Some(ModeTreeHelp {
            width: 0,
            item: b"buffer",
            lines: &WINDOW_BUFFER_HELP_LINES,
        })
    }
}
/// Closes the tree before cancelling any active editor, without retaining the state borrow.
/// Port of `window_buffer_free()`; editor completion must not route to the closed tree.
/// Returns the zoom the tree applied, for the caller to undo.
pub(crate) fn window_buffer_mode_teardown(context: &mut ModeCtx<'_>) -> ModeFreed {
    let state = context.state::<BufferModeState>();
    let (tree, editor) = {
        let mut state = state.borrow_mut();
        (
            state
                .tree
                .clone(),
            state
                .editor
                .take(),
        )
    };
    let freed = tree.close(context.ui());
    if let Some(editor) = editor.as_deref() {
        spawn_cancel_editor(Some(editor));
    }
    freed
}

/// Resizes, rebuilds and redraws the buffer tree using a facade clone outside the state borrow.
/// Port of `window_buffer_resize()`.
pub(crate) fn window_buffer_mode_resize(context: &mut ModeCtx<'_>, (sx, sy): (u32, u32)) {
    let tree = context
        .state::<BufferModeState>()
        .borrow()
        .tree
        .clone();
    tree.resize(context.ui(), sx, sy);
}

/// Rebuilds/draws rows, overlays an active editor's waiting box, then marks pane redraw.
/// Port of `window_buffer_update()`.
pub(crate) fn window_buffer_mode_update(context: &mut ModeCtx<'_>) {
    let state = context.state::<BufferModeState>();
    let (tree, editor_pid) = {
        let state = state.borrow();
        (
            state
                .tree
                .clone(),
            state
                .editor
                .as_deref()
                .map(SpawnEditorState::pid),
        )
    };
    tree.rebuild(context.ui());
    tree.draw(context.ui());
    tree.draw_waiting(context.ui(), editor_pid);
    tree.mark_redraw(context.ui());
}

#[cfg(test)]
mod tests {
    use crate::ui_borrow::UiBorrow;

    fn set_buffer(ui: UiBorrow<'_>, data: Vec<u8>, name: &[u8]) {
        let buffers = ui
            .formats()
            .buffers();
        let mutation = buffers
            .prepare_set(
                0,
                ui.mux()
                    .widths(),
                data,
                Some(name),
            )
            .unwrap();
        for (name, order) in mutation.deletions() {
            let (deletion, _) = buffers
                .prepare_free(name, *order)
                .unwrap();
            buffers.commit_free(deletion);
        }
        let _ = buffers
            .commit(mutation)
            .unwrap();
    }

    mod ordering {
        use super::super::*;
        use super::set_buffer;

        /// Given differently sized buffers, when sorted, then ties use names and reversing reverses the list.
        #[test]
        fn size_ties_follow_names_in_both_directions() {
            use crate::test_fixtures;
            // Given
            let fixture = test_fixtures::UiFixture::new();
            for (name, bytes) in [(b"z".as_slice(), b"x".as_slice()), (b"a", b"y"), (b"m", b"zz")] {
                set_buffer(fixture.borrow(), bytes.to_vec(), name);
            }
            let mut criteria = SortCriteria::new(SortOrder::SORT_SIZE, 0, &[]);
            for (reversed, expected) in [(0, [b"a", b"z", b"m"]), (1, [b"m", b"z", b"a"])] {
                criteria.set_reversed(reversed);
                // When
                let buffers = sort_get_buffers(
                    fixture
                        .borrow()
                        .formats()
                        .buffers(),
                    &criteria,
                );
                let names: Vec<_> = buffers
                    .iter()
                    .map(|buffer| {
                        buffer
                            .name()
                            .to_vec()
                    })
                    .collect();
                // Then
                assert_eq!(names, expected, "reversed {reversed}");
            }
        }
    }
}
