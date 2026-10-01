use crate::app::core::CoreState;
use crate::app::paste::{paste_free_bytes, paste_get, paste_is_empty, paste_replace_bytes};
pub use crate::command::cmd_find::FindState;
pub use crate::format::FormatTree;
use crate::format::{FormatContext, format_true};
pub use crate::mux::spawn::SpawnEditorState;
use crate::mux::spawn::{spawn_cancel_editor, spawn_editor, spawn_get_editor_pid};
use crate::mux::window::{
    ModeCtx, ModeInitArgs, ModeKeyArgs, ModeStateScreen, WindowModeDescriptor, window_pane_reset_mode,
};
use crate::terminal::grid::grid_default_cell;
pub use crate::terminal::screen::Screen;
use crate::terminal::utf8::strvis_bytes;
use crate::ui::mode_tree::{ModeTree, TreeDraw, TreeItem, TreeMode};
use crate::ui::sort::sort_get_buffers;
pub use crate::ui::sort::{SortCriteria, SortOrder};
use bstr::{BStr, BString, ByteSlice};
use std::{
    cell::RefCell,
    ffi::CStr,
    rc::{Rc, Weak},
};

pub use crate::config::key_string::Key;
use crate::platform::bytes::c_string_bytes;

pub struct BufferModeState {
    weak: Weak<RefCell<BufferModeState>>,
    pub fs: FindState,
    pub tree: ModeTree,
    pub editor: Option<Box<SpawnEditorState>>,
    pub command: BString,
    pub format: BString,
    pub key_format: BString,
}

impl ModeStateScreen for BufferModeState {
    fn lend_screen(&self, read: &mut dyn FnMut(&Screen)) {
        self.tree
            .with_screen(read);
    }

    fn lend_screen_mut(&mut self, write: &mut dyn FnMut(&mut Screen)) {
        self.tree
            .with_screen_mut(write);
    }
}

#[derive(Clone, Debug)]
pub struct BufferModeItem {
    pub name: BString,
    pub order: u32,
}
pub struct BufferEditState {
    mode: Weak<RefCell<BufferModeState>>,
    name: BString,
    order: u32,
}
pub use crate::platform::libc_bindings::{VIS_CSTYLE, VIS_OCTAL, VIS_TAB};
pub const FORMAT_NONE: i32 = 0 as i32;
pub const WINDOW_BUFFER_DEFAULT_COMMAND: &CStr = c"paste-buffer -p -b '%%'";
pub const WINDOW_BUFFER_DEFAULT_FORMAT: &CStr = c"#{t/p:buffer_created}: #{buffer_sample}";
pub const WINDOW_BUFFER_DEFAULT_KEY_FORMAT: &CStr =
    c"#{?#{e|<:#{line},10},#{line},#{e|<:#{line},36},M-#{a:#{e|+:97,#{e|-:#{line},10}}}}";
const WINDOW_BUFFER_MENU_ITEMS: [(&[u8], Key); 11] = [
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
pub static window_buffer_mode: WindowModeDescriptor = {
    let mut descriptor = WindowModeDescriptor::native(
        c"buffer-mode",
        Some(c"#{t/p:buffer_created}: #{buffer_sample}"),
        0,
        window_buffer_init,
        window_buffer_mode_teardown,
    );
    descriptor.resize = Some(window_buffer_mode_resize);
    descriptor.update = Some(window_buffer_mode_update);
    descriptor.key = Some(window_buffer_mode_key);
    descriptor
};
static WINDOW_BUFFER_ORDER_SEQUENCE: [SortOrder; 4] =
    [SortOrder::SORT_CREATION, SortOrder::SORT_NAME, SortOrder::SORT_SIZE, SortOrder::SORT_END];
impl BufferModeState {
    fn build_rows(context: &mut ModeCtx<'_>, tree: &ModeTree, sort: &mut SortCriteria, filter: Option<&BStr>) {
        let core = context.core();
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
        let target = if target.is_valid(core) {
            target
        } else {
            FindState::default()
        };
        let buffers = sort_get_buffers(core, sort);
        for buffer in buffers {
            let item = Rc::new(BufferModeItem {
                name: BString::from(buffer.name()),
                order: buffer.order(),
            });
            let Some(buffer) = paste_get(core, &item.name) else {
                continue;
            };
            let mut format_tree =
                FormatTree::new_for_keys(core, FormatContext::Jobs, None, None, FORMAT_NONE, 0);
            format_tree.defaults_by_key(None, target.session_key(), target.winlink_key(), target.pane_key());
            format_tree.defaults_paste_buffer(&buffer);
            if let Some(filter) = filter {
                let expanded_filter = format_tree.expand(filter);
                if !format_true(&expanded_filter) {
                    continue;
                }
            }
            let text = format_tree.expand(&format);
            tree.add(None, TreeItem::Buffer(Rc::clone(&item)), item.order as u64, &item.name, Some(&text), -1);
        }
    }
}
impl BufferModeItem {
    fn draw(&self, core: &CoreState, draw: &mut TreeDraw<'_>, width: u32, height: u32) {
        let Some(buffer) = paste_get(core, &self.name) else {
            return;
        };
        let cursor = draw.cursor();
        let lines = buffer
            .data()
            .split(|byte| *byte == b'\n');
        for (row, line) in lines
            .take(height as usize)
            .enumerate()
        {
            let escaped = strvis_bytes(line, VIS_OCTAL | VIS_CSTYLE | VIS_TAB);
            if escaped.is_empty() {
                continue;
            }
            draw.write(core, |writer| {
                writer.cursor_move(Some(cursor.x), Some(cursor.y + row as u32), false);
                writer.nputs(width as isize, &grid_default_cell, |out| out.bytes(&escaped));
            });
        }
    }
}
fn window_buffer_find(data: &[u8], find: &[u8], ignore_case: bool) -> bool {
    !find.is_empty() && crate::ui::mode_tree::literal_matches(data, find, ignore_case)
}
impl BufferModeItem {
    fn search(&self, core: &CoreState, search: &BStr, ignore_case: bool) -> bool {
        let Some(buffer) = paste_get(core, &self.name) else {
            return false;
        };
        crate::ui::mode_tree::literal_matches(c_string_bytes(&self.name), c_string_bytes(search), ignore_case)
            || window_buffer_find(buffer.data(), search, ignore_case)
    }
    fn key(&self, core: &CoreState, target: &FindState, key_format: &BStr, line: u32) -> Key {
        let target = if target.is_valid(core) {
            *target
        } else {
            FindState::default()
        };
        let Some(buffer) = paste_get(core, &self.name) else {
            return Key::NONE;
        };
        let mut formats = FormatTree::new_for_keys(core, FormatContext::Jobs, None, None, FORMAT_NONE, 0);
        formats.defaults_by_key(None, None, None, None);
        formats.defaults_by_key(None, target.session_key(), target.winlink_key(), target.pane_key());
        formats.defaults_paste_buffer(&buffer);
        formats.add(b"line", |message| write!(message, "{line}"));
        let expanded = formats.expand(key_format);
        Key::from_name(core.utf8(), &expanded).unwrap_or(Key::UNKNOWN)
    }
}
fn window_buffer_sort(sort: &mut SortCriteria) {
    sort.order_seq = &WINDOW_BUFFER_ORDER_SEQUENCE;
    if sort.order == SortOrder::SORT_END {
        sort.order = WINDOW_BUFFER_ORDER_SEQUENCE[0];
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
fn window_buffer_init(context: &mut ModeCtx<'_>, init: ModeInitArgs<'_>) -> bool {
    let target = init
        .target
        .expect("choose-buffer mode requires a command target");
    let arguments = init
        .arguments
        .as_deref();
    let tree = ModeTree::for_mode::<BufferModeState>(context, arguments, &WINDOW_BUFFER_MENU_ITEMS);
    let mut state = BufferModeState {
        weak: Weak::new(),
        fs: *target,
        tree: tree.clone(),
        editor: None,
        command: BString::default(),
        format: BString::default(),
        key_format: BString::default(),
    };
    state.format = match arguments {
        Some(arguments) if arguments.flag_count(b'F') != 0 => BString::new(
            arguments
                .get(b'F')
                .expect("-F has a value")
                .to_vec(),
        ),
        _ => BString::from(WINDOW_BUFFER_DEFAULT_FORMAT.to_bytes()),
    };
    state.key_format = match arguments {
        Some(arguments) if arguments.flag_count(b'K') != 0 => BString::new(
            arguments
                .get(b'K')
                .expect("-K has a value")
                .to_vec(),
        ),
        _ => BString::from(WINDOW_BUFFER_DEFAULT_KEY_FORMAT.to_bytes()),
    };
    state.command = match arguments {
        Some(arguments) if arguments.count() != 0 => BString::new(
            arguments
                .string(0)
                .expect("first argument exists")
                .to_vec(),
        ),
        _ => BString::from(WINDOW_BUFFER_DEFAULT_COMMAND.to_bytes()),
    };
    let state = context.install_state(state, false);
    state
        .borrow_mut()
        .weak = Rc::downgrade(&state);
    tree.zoom(context.core(), arguments);
    tree.rebuild(context.core());
    tree.draw(context.core());
    true
}

impl TreeMode for BufferModeState {
    fn has_preview() -> bool {
        true
    }

    fn build(
        context: &mut ModeCtx<'_>,
        tree: &ModeTree,
        sort: &mut SortCriteria,
        _tag: &mut u64,
        filter: Option<&BStr>,
    ) {
        Self::build_rows(context, tree, sort, filter);
    }

    fn draw(
        context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        item: TreeItem,
        draw: &mut TreeDraw<'_>,
        width: u32,
        height: u32,
    ) {
        item.buffer()
            .draw(context.core(), draw, width, height);
    }

    fn search(
        context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        item: TreeItem,
        text: &BStr,
        icase: i32,
    ) -> Option<i32> {
        Some(i32::from(
            item.buffer()
                .search(context.core(), text, icase != 0),
        ))
    }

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
                .key(context.core(), &target, key_format.as_bstr(), line),
        )
    }

    fn sort(_context: &mut ModeCtx<'_>, _tree: &ModeTree, sort: &mut SortCriteria) {
        window_buffer_sort(sort);
    }

    fn help(_context: &mut ModeCtx<'_>, _tree: &ModeTree) -> Option<crate::ui::mode_tree::ModeTreeHelp> {
        Some(crate::ui::mode_tree::ModeTreeHelp {
            width: 0,
            item: b"buffer",
            lines: &WINDOW_BUFFER_HELP_LINES,
        })
    }
}
fn window_buffer_mode_teardown(context: &mut ModeCtx<'_>, _args: ()) {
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
    tree.close(context.core());
    if let Some(editor) = editor.as_deref() {
        spawn_cancel_editor(Some(editor));
    }
}

fn window_buffer_mode_resize(context: &mut ModeCtx<'_>, (sx, sy): (u32, u32)) {
    let tree = context
        .state::<BufferModeState>()
        .borrow()
        .tree
        .clone();
    tree.resize(context.core(), sx, sy);
}

fn window_buffer_mode_update(context: &mut ModeCtx<'_>, _args: ()) {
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
                .map(|editor| spawn_get_editor_pid(Some(editor))),
        )
    };
    tree.rebuild(context.core());
    tree.draw(context.core());
    tree.draw_waiting(context.core(), editor_pid);
    tree.mark_redraw(context.core());
}

impl BufferModeItem {
    fn delete(self: &Rc<Self>, core: &CoreState, tree: &ModeTree) {
        if Rc::ptr_eq(
            self,
            &tree
                .current_item()
                .buffer(),
        ) && !tree.down(false)
        {
            tree.up(false);
        }
        if let Some(buffer) = paste_get(core, &self.name) {
            paste_free_bytes(core, buffer.name(), buffer.order());
        }
    }
    fn paste(&self, core: &CoreState, command: &[u8], client: Option<crate::mux::model::ClientKey>) {
        if paste_get(core, &self.name).is_some() {
            ModeTree::run_command(core, client, None, command, &self.name);
        }
    }
}
fn window_buffer_edit_close_cb(core: &CoreState, mut replacement: Vec<u8>, edit: BufferEditState) {
    let mode = edit
        .mode
        .upgrade()
        .filter(|state| {
            state
                .borrow()
                .tree
                .is_live(core)
        });
    if let Some(state) = &mode {
        state
            .borrow_mut()
            .editor = None;
    }
    if replacement.is_empty() {
        return;
    }
    let Some(buffer) = paste_get(core, &edit.name) else {
        return;
    };
    if buffer.order() != edit.order {
        return;
    }
    let old_data = buffer.data();
    if !old_data.is_empty() && old_data[old_data.len() - 1] != b'\n' && replacement.last() == Some(&b'\n') {
        replacement.pop();
    }
    if !replacement.is_empty() {
        paste_replace_bytes(core, &edit.name, edit.order, replacement);
    }
    if let Some(state) = mode {
        let (tree, editor_pid) = {
            let state = state.borrow();
            (
                state
                    .tree
                    .clone(),
                state
                    .editor
                    .as_deref()
                    .map(|editor| spawn_get_editor_pid(Some(editor))),
            )
        };
        tree.rebuild(core);
        tree.draw(core);
        tree.draw_waiting(core, editor_pid);
        tree.mark_redraw(core);
    }
}
fn window_buffer_start_edit(
    context: &mut ModeCtx<'_>,
    item: &BufferModeItem,
    client: Option<crate::mux::model::ClientKey>,
) {
    let state = context.state::<BufferModeState>();
    if state
        .borrow()
        .editor
        .is_some()
    {
        return;
    }
    let Some(buffer) = paste_get(context.core(), &item.name) else {
        return;
    };
    let mode = state
        .borrow()
        .weak
        .clone();
    let edit = BufferEditState {
        mode,
        name: BString::from(buffer.name()),
        order: buffer.order(),
    };
    let Some(client) = client else { return };
    let editor = spawn_editor(
        context.core(),
        client,
        buffer.data(),
        Box::new(move |core, replacement| {
            window_buffer_edit_close_cb(core, replacement, edit);
        }),
    );
    state
        .borrow_mut()
        .editor = editor;
}
fn window_buffer_mode_key(context: &mut ModeCtx<'_>, arguments: ModeKeyArgs<'_>) {
    let core = context.core();
    let mut key = arguments.key;
    let state = context.state::<BufferModeState>();
    let (tree, editor_active, command) = {
        let state = state.borrow();
        (
            state
                .tree
                .clone(),
            state
                .editor
                .is_some(),
            state
                .command
                .clone(),
        )
    };
    let mut finished = false;
    if paste_is_empty(core) {
        finished = true;
    } else if editor_active {
        if key == Key::from_char('q') || key == Key::from_char('\u{1b}') || key == Key::from_char('\u{3}') {
            finished = true;
        }
    } else {
        finished = tree.handle_key(core, arguments.client, &mut key, arguments.mouse, None, None);
        match u64::from(key) {
            101 => {
                let item = tree
                    .current_item()
                    .buffer();
                window_buffer_start_edit(context, &item, arguments.client);
            }
            100 => {
                let item = tree
                    .current_item()
                    .buffer();
                item.delete(core, &tree);
                tree.rebuild(core);
            }
            68 => {
                tree.each_tagged(
                    |item| {
                        item.buffer()
                            .delete(core, &tree)
                    },
                    false,
                );
                tree.rebuild(core);
            }
            80 => {
                tree.each_tagged(
                    |item| {
                        item.buffer()
                            .paste(core, &command, arguments.client)
                    },
                    false,
                );
                finished = true;
            }
            112 | 13 => {
                let item = tree
                    .current_item()
                    .buffer();
                item.paste(core, &command, arguments.client);
                finished = true;
            }
            _ => {}
        }
    }
    if finished || paste_is_empty(core) {
        window_pane_reset_mode(core, context.pane_key());
    } else {
        tree.draw(core);
        let editor_pid = {
            let state = state.borrow();
            state
                .editor
                .as_deref()
                .map(|editor| spawn_get_editor_pid(Some(editor)))
        };
        tree.draw_waiting(core, editor_pid);
        tree.mark_redraw(core);
    };
}

#[cfg(test)]
mod tests {
    use super::window_buffer_find;

    mod editor_completion {
        use super::super::*;

        /// Given a buffer without a final newline, when the editor adds one, then only that final byte is removed.
        #[test]
        fn preserves_binary_bytes_and_original_newline_policy() {
            // Given
            let core = crate::app::core::test_core();
            for (old, expected) in [(b"old".as_slice(), b"new\0\xff".as_slice()), (b"old\n", b"new\0\xff\n")] {
                crate::app::paste::paste_set_bytes(&core, old.to_vec(), Some(b"edit")).unwrap();
                let order = paste_get(&core, b"edit")
                    .unwrap()
                    .order();
                let edit = BufferEditState {
                    mode: Weak::new(),
                    name: BString::from("edit"),
                    order,
                };
                // When
                window_buffer_edit_close_cb(&core, b"new\0\xff\n".to_vec(), edit);
                // Then
                assert_eq!(
                    paste_get(&core, b"edit")
                        .unwrap()
                        .data(),
                    expected,
                    "old {old:?}"
                );
            }
        }

        /// Given an editor for a removed buffer, when a replacement has the same name, then completion leaves it alone.
        #[test]
        fn stale_order_cannot_overwrite_a_recreated_buffer() {
            // Given
            let core = crate::app::core::test_core();
            crate::app::paste::paste_set_bytes(&core, b"old".to_vec(), Some(b"edit")).unwrap();
            let order = paste_get(&core, b"edit")
                .unwrap()
                .order();
            paste_free_bytes(&core, b"edit", order);
            crate::app::paste::paste_set_bytes(&core, b"replacement".to_vec(), Some(b"edit")).unwrap();
            let edit = BufferEditState {
                mode: Weak::new(),
                name: BString::from("edit"),
                order,
            };
            // When
            window_buffer_edit_close_cb(&core, b"late".to_vec(), edit);
            // Then
            assert_eq!(
                paste_get(&core, b"edit")
                    .unwrap()
                    .data(),
                b"replacement",
                "late editor output"
            );
        }

        /// Given a nonempty buffer, when editing is cancelled, then its bytes are unchanged.
        #[test]
        fn empty_completion_does_not_replace_the_buffer() {
            // Given
            let core = crate::app::core::test_core();
            crate::app::paste::paste_set_bytes(&core, b"old".to_vec(), Some(b"edit")).unwrap();
            let order = paste_get(&core, b"edit")
                .unwrap()
                .order();
            let edit = BufferEditState {
                mode: Weak::new(),
                name: BString::from("edit"),
                order,
            };
            // When
            window_buffer_edit_close_cb(&core, Vec::new(), edit);
            // Then
            assert_eq!(
                paste_get(&core, b"edit")
                    .unwrap()
                    .data(),
                b"old",
                "cancelled editor"
            );
        }
    }

    mod search {
        use super::super::*;

        /// Given a named buffer, when matching names or binary contents, then C-string names and byte data stay distinct.
        #[test]
        fn name_search_keeps_empty_and_nul_terminated_patterns() {
            // Given
            let core = crate::app::core::test_core();
            crate::app::paste::paste_set_bytes(&core, b"x\0Y\xff".to_vec(), Some(b"BUFFER")).unwrap();
            let item = BufferModeItem {
                name: BString::from("BUFFER"),
                order: 0,
            };
            for (pattern, ignore_case, expected) in [
                (b"".as_slice(), false, true),
                (b"buf\0unused", true, true),
                (b"buf", false, false),
                (b"\0Y\xff", false, true),
            ] {
                // When
                let found = item.search(&core, pattern.as_bstr(), ignore_case);
                // Then
                assert_eq!(found, expected, "pattern {pattern:?}, ignore_case {ignore_case}");
            }
        }
    }

    mod ordering {
        use super::super::*;

        /// Given differently sized buffers, when sorted, then ties use names and reversing reverses the list.
        #[test]
        fn size_ties_follow_names_in_both_directions() {
            // Given
            let core = crate::app::core::test_core();
            for (name, bytes) in [(b"z".as_slice(), b"x".as_slice()), (b"a", b"y"), (b"m", b"zz")] {
                crate::app::paste::paste_set_bytes(&core, bytes.to_vec(), Some(name)).unwrap();
            }
            let mut criteria = SortCriteria {
                order: SortOrder::SORT_SIZE,
                reversed: 0,
                order_seq: &[],
            };
            for (reversed, expected) in [(0, [b"a", b"z", b"m"]), (1, [b"m", b"z", b"a"])] {
                criteria.reversed = reversed;
                // When
                let buffers = sort_get_buffers(&core, &criteria);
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

    #[test]
    fn searches_binary_data_through_nul_bytes() {
        assert!(window_buffer_find(b"a\0Bc\xff", b"\0Bc", false));
        assert!(window_buffer_find(b"a\0Bc\xff", b"c\xff", false));
    }

    #[test]
    fn case_folding_only_changes_ascii_letters() {
        assert!(window_buffer_find(b"BUFFER\xff", b"buffer\xff", true));
        assert!(!window_buffer_find(b"BUFFER\xff", b"buffer\xff", false));
        assert!(!window_buffer_find(b"BUFFER\xff", b"buffer\xfe", true));
    }

    #[test]
    fn empty_or_longer_needles_do_not_match_buffer_data() {
        assert!(!window_buffer_find(b"buffer", b"", false));
        assert!(!window_buffer_find(b"b", b"buffer", true));
    }
}
