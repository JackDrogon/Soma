use crate::config::options::OptionOwner;
use crate::format::box_drawing::BoxDrawing;
use crate::format::{FormatDrawInputs, FormatTree};
use crate::format::{FormatFlags, FormatTag, format_true};
use crate::format::{
    draw::{format_trim_left, format_width},
    format_draw,
};
use crate::kernel::border::BoxLines;
use crate::kernel::geometry::{Point, Rect, Size};
use crate::mux::options::OptionView;
use crate::ui::UiBorrow;
use crate::ui::mode::panes::WindowPanesFlags;

use crate::emulator::screen::Screen;
use crate::emulator::screen_write::ScreenWriter;
use crate::format::style_options::apply_style;
use crate::kernel::attributes::CellAttributes;
use crate::kernel::cell::{Cell, GRID_DEFAULT_CELL};
use crate::kernel::model_key::{PaneKey, SessionKey, WinLinkKey, WindowKey};
use crate::kernel::sort::{SortCriteria, SortOrder};
use crate::kernel::style::Align;
use crate::kernel::target::ResolvedTarget;
use crate::mux::sort::sort_get_sessions;
use crate::mux::window::Pane;
use crate::ui::mode::{ModeCtx, ModeFreed, ModeKind, descriptor::WindowModeDescriptor, state::ModeStateScreen};
use crate::ui::prompt::PromptFlags;
use crate::ui::sort::{sort_get_panes_window, sort_get_winlinks_session};
use bstr::{BStr, BString};

use crate::ui::mode::list::{
    LinkSwap, ModePane, ModeTree, ModeTreeHelp, ObjectTag, TreeItem, TreeMode, TreeNodeId, tree_draw::TreeDraw,
};

use super::window_tree_item::{WindowTreeItem, WindowTreeItemKind};
use crate::kernel::key::Key;

/// Choose-tree state owning format/command bytes and the shared session/window/pane list.
/// Mirrors `struct window_tree_modedata`; registry identities are resolved on use and
/// callbacks operate on snapshots so no state borrow spans format expansion or drawing.
pub struct WindowTreeModeState {
    /// Hosting pane identity, set once by the command-side initializer.
    pane: ModePane,
    tree: ModeTree,
    /// Row format from `-F`, or the default.
    format: BString,
    /// Row shortcut format from `-K`, or the default.
    key_format: BString,
    command: BString,
    /// Whether grouped sessions collapse to one row (cleared by `-G`).
    squash_groups: bool,
    /// Whether previews omit the hosting pane (`-h`).
    hide_preview_this_pane: bool,
    preview_is_info: bool,
    prompt_flags: PromptFlags,
    fs: ResolvedTarget,
    /// Initial selection depth; reset to `None` after the first draw.
    r#type: WindowTreeItemKind,
    /// Signed displacement of the preview-box viewport from its selection-centered position.
    offset: i32,
    left: Option<u32>,
    right: Option<u32>,
    start: u32,
    end: u32,
    each: u32,
}

impl ModeStateScreen for WindowTreeModeState {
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
pub const WINDOW_TREE_DEFAULT_COMMAND: &str = "switch-client -Zt '%%'";
pub const WINDOW_TREE_DEFAULT_KEY_FORMAT: &str =
    "#{?#{e|<:#{line},10},#{line},#{e|<:#{line},36},M-#{a:#{e|+:97,#{e|-:#{line},10}}}}";
pub const WINDOW_TREE_MENU_ITEMS: [(&[u8], Key); 12] = [
    (b"Select", Key::from_char('\r')),
    (b"Expand", Key::RIGHT),
    (b"Mark", Key::from_char('m')),
    (b"", Key::NONE),
    (b"Tag", Key::from_char('t')),
    (b"Tag All", Key::from_char('\u{14}')),
    (b"Tag None", Key::from_char('T')),
    (b"", Key::NONE),
    (b"Kill", Key::from_char('x')),
    (b"Kill Tagged", Key::from_char('X')),
    (b"", Key::NONE),
    (b"Cancel", Key::from_char('q')),
];
pub static WINDOW_TREE_MODE: WindowModeDescriptor =
    WindowModeDescriptor::new(ModeKind::Tree, "tree-mode", WindowPanesFlags::empty());
pub(super) static WINDOW_TREE_ORDER_SEQUENCE: [SortOrder; 5] = [
    SortOrder::SORT_INDEX,
    SortOrder::SORT_NAME,
    SortOrder::SORT_ACTIVITY,
    SortOrder::SORT_Z,
    SortOrder::SORT_END,
];
const WINDOW_TREE_PANE_INFO_LINES: [&[u8]; 8] = [
    b"#[fg=themelightgrey]Pane          #[#{E:tree-mode-border-style},acs]x#[default] #{pane_index} #[fg=themelightgrey](#{pane_id})#[default]",
    b"#[fg=themelightgrey]Title         #[#{E:tree-mode-border-style},acs]x#[default] #{pane_title}",
    b"#[fg=themelightgrey]Command       #[#{E:tree-mode-border-style},acs]x#[default] #{pane_current_command} #[fg=themelightgrey](PID #{pane_pid})#[default]",
    b"#[fg=themelightgrey]Path          #[#{E:tree-mode-border-style},acs]x#[default] #{pane_current_path}",
    b"#[fg=themelightgrey]TTY           #[#{E:tree-mode-border-style},acs]x#[default] #{pane_tty}",
    b"#[fg=themelightgrey]Position      #[#{E:tree-mode-border-style},acs]x#[default] #{pane_x},#{pane_y} #{pane_width}x#{pane_height}",
    b"#[fg=themelightgrey]Mode          #[#{E:tree-mode-border-style},acs]x#[default] #{?pane_in_mode,#{pane_mode},none}",
    b"#[fg=themelightgrey]Flags         #[#{E:tree-mode-border-style},acs]x#[default] #{?pane_active,#[fg=themegreen],#[fg=themelightgrey]}active#[default] #{?window_zoomed_flag,#[fg=themegreen],#[fg=themelightgrey]}zoomed#[default] #{?pane_marked,#[fg=themegreen],#[fg=themelightgrey]}marked#[default] #{?pane_synchronized,#[fg=themegreen],#[fg=themelightgrey]}sync#[default] #{?pane_dead,#[fg=themegreen],#[fg=themelightgrey]}dead#[default] #{?pane_pipe,#[fg=themegreen],#[fg=themelightgrey]}piped#[default]",
];
const WINDOW_TREE_WINDOW_INFO_LINES: [&[u8]; 6] = [
    b"#[fg=themelightgrey]Window        #[#{E:tree-mode-border-style},acs]x#[default] #{window_index}: #{window_name} #[fg=themelightgrey](#{window_id})#[default]",
    b"#[fg=themelightgrey]Size          #[#{E:tree-mode-border-style},acs]x#[default] #{window_width}x#{window_height}",
    b"#[fg=themelightgrey]Panes         #[#{E:tree-mode-border-style},acs]x#[default] #{window_panes}",
    b"#[fg=themelightgrey]Activity Time #[#{E:tree-mode-border-style},acs]x#[default] #{t:window_activity} #[fg=themelightgrey](#{t/r:window_activity})#[default]",
    b"#[fg=themelightgrey]Sessions      #[#{E:tree-mode-border-style},acs]x#[default] #{s/,/ /:window_linked_sessions_list}",
    b"#[fg=themelightgrey]Flags         #[#{E:tree-mode-border-style},acs]x#[default] #{?window_active,#[fg=themegreen],#[fg=themelightgrey]}active#[default] #{?window_last_flag,#[fg=themegreen],#[fg=themelightgrey]}last#[default] #{?window_bell_flag,#[fg=themegreen],#[fg=themelightgrey]}bell#[default] #{?window_activity_flag,#[fg=themegreen],#[fg=themelightgrey]}activity#[default] #{?window_silence_flag,#[fg=themegreen],#[fg=themelightgrey]}silence#[default] #{?window_zoomed_flag,#[fg=themegreen],#[fg=themelightgrey]}zoomed#[default] #{?window_marked_flag,#[fg=themegreen],#[fg=themelightgrey]}marked#[default]",
];
const WINDOW_TREE_SESSION_INFO_LINES: [&[u8]; 9] = [
    b"#[fg=themelightgrey]Session       #[#{E:tree-mode-border-style},acs]x#[default] #{session_name} #[fg=themelightgrey](#{session_id})#[default]",
    b"#[fg=themelightgrey]Created Time  #[#{E:tree-mode-border-style},acs]x#[default] #{t:session_created} #[fg=themelightgrey](#{t/r:session_created})#[default]",
    b"#[fg=themelightgrey]Activity Time #[#{E:tree-mode-border-style},acs]x#[default] #{t:session_activity} #[fg=themelightgrey](#{t/r:session_activity})#[default]",
    b"#[fg=themelightgrey]Attached Time #[#{E:tree-mode-border-style},acs]x#[default] #{?#{t:session_last_attached},#{t:session_last_attached} #[fg=themelightgrey](#{t/r:session_last_attached})#[default],never}",
    b"#[fg=themelightgrey]Clients       #[#{E:tree-mode-border-style},acs]x#[default] #{s/,/ /:session_attached_list}",
    b"#[fg=themelightgrey]Windows       #[#{E:tree-mode-border-style},acs]x#[default] #{session_windows}",
    b"#[fg=themelightgrey]Path          #[#{E:tree-mode-border-style},acs]x#[default] #{session_path}",
    b"#[fg=themelightgrey]Group         #[#{E:tree-mode-border-style},acs]x#[default] #{?session_grouped,#{session_group} (#{session_group_size}),none}",
    b"#[fg=themelightgrey]Flags         #[#{E:tree-mode-border-style},acs]x#[default] #{?session_attached,#[fg=themegreen],#[fg=themelightgrey]}attached#[default] #{?session_grouped,#[fg=themegreen],#[fg=themelightgrey]}grouped#[default] #{?session_marked,#[fg=themegreen],#[fg=themelightgrey]}marked#[default] #{?session_bell_flag,#[fg=themegreen],#[fg=themelightgrey]}bell#[default] #{?session_activity_flag,#[fg=themegreen],#[fg=themelightgrey]}activity#[default] #{?session_silence_flag,#[fg=themegreen],#[fg=themelightgrey]}silence#[default]",
];
impl WindowTreeModeState {
    /// Starts choose-tree state for the supplied hierarchy and original target.
    pub fn new(tree: ModeTree, fs: ResolvedTarget) -> Self {
        Self {
            pane: tree.pane_handle(),
            tree,
            format: BString::default(),
            key_format: BString::default(),
            command: BString::default(),
            squash_groups: false,
            hide_preview_this_pane: false,
            preview_is_info: false,
            prompt_flags: PromptFlags::empty(),
            fs,
            r#type: WindowTreeItemKind::None,
            offset: 0,
            left: Some(0),
            right: Some(0),
            start: 0,
            end: 0,
            each: 0,
        }
    }

    /// Borrows the shared hierarchy used by input dispatch.
    pub fn tree(&self) -> &ModeTree {
        &self.tree
    }

    /// Replaces the row format selected by command arguments.
    pub fn set_format(&mut self, format: BString) {
        self.format = format;
    }

    /// Replaces the shortcut format selected by command arguments.
    pub fn set_key_format(&mut self, key_format: BString) {
        self.key_format = key_format;
    }

    /// Borrows the command template submitted for a selected row.
    pub fn command(&self) -> &BString {
        &self.command
    }

    /// Replaces the command template selected by command arguments.
    pub fn set_command(&mut self, command: BString) {
        self.command = command;
    }

    /// Sets whether grouped sessions collapse to one row.
    pub fn set_squash_groups(&mut self, squash_groups: bool) {
        self.squash_groups = squash_groups;
    }

    /// Sets whether previews omit the hosting pane.
    pub fn set_hide_preview_this_pane(&mut self, hide_preview_this_pane: bool) {
        self.hide_preview_this_pane = hide_preview_this_pane;
    }

    /// Returns whether the preview displays target information.
    pub fn preview_is_info(&self) -> bool {
        self.preview_is_info
    }

    /// Sets whether the preview displays target information.
    pub fn set_preview_is_info(&mut self, preview_is_info: bool) {
        self.preview_is_info = preview_is_info;
    }

    /// Returns the prompt policy selected for tree actions.
    pub fn prompt_flags(&self) -> PromptFlags {
        self.prompt_flags
    }

    /// Sets the prompt policy selected for tree actions.
    pub fn set_prompt_flags(&mut self, prompt_flags: PromptFlags) {
        self.prompt_flags = prompt_flags;
    }

    /// Returns the original target used by origin selection.
    pub fn fs(&self) -> ResolvedTarget {
        self.fs
    }

    /// Sets the initial selection depth, or clears it after the first draw.
    pub fn set_type(&mut self, r#type: WindowTreeItemKind) {
        self.r#type = r#type;
    }

    /// Returns the preview viewport's signed displacement.
    pub fn offset(&self) -> i32 {
        self.offset
    }

    /// Mutably borrows the preview displacement for relative scrolling.
    pub fn offset_mut(&mut self) -> &mut i32 {
        &mut self.offset
    }

    /// Sets the preview displacement after input routing.
    pub fn set_offset(&mut self, offset: i32) {
        self.offset = offset;
    }

    /// Returns the left preview-arrow hit boundary.
    pub fn left(&self) -> Option<u32> {
        self.left
    }

    /// Returns the right preview-arrow hit boundary.
    pub fn right(&self) -> Option<u32> {
        self.right
    }

    /// Returns the first previewed item's index.
    pub fn start(&self) -> u32 {
        self.start
    }

    /// Returns the exclusive end of the previewed item range.
    pub fn end(&self) -> u32 {
        self.end
    }

    /// Returns the preview column width used for hit testing.
    pub fn each(&self) -> u32 {
        self.each
    }

    /// Copies callback inputs and preview geometry while sharing only the tree facade.
    /// The snapshot can be used after releasing live state borrows; preview changes
    /// are explicitly copied back after drawing rather than retaining a mutable receiver.
    pub fn callback_snapshot(&self) -> Self {
        Self {
            pane: self.pane,
            tree: self
                .tree
                .clone(),
            format: self
                .format
                .clone(),
            key_format: self
                .key_format
                .clone(),
            command: self
                .command
                .clone(),
            squash_groups: self.squash_groups,
            hide_preview_this_pane: self.hide_preview_this_pane,
            preview_is_info: self.preview_is_info,
            prompt_flags: self.prompt_flags,
            fs: self.fs,
            r#type: self.r#type,
            offset: self.offset,
            left: self.left,
            right: self.right,
            start: self.start,
            end: self.end,
            each: self.each,
        }
    }

    /// Commits only preview scrolling/hit-test geometry produced by a completed draw snapshot.
    fn copy_preview_from(&mut self, snapshot: &Self) {
        self.offset = snapshot.offset;
        self.left = snapshot.left;
        self.right = snapshot.right;
        self.start = snapshot.start;
        self.end = snapshot.end;
        self.each = snapshot.each;
    }

    /// Creates row formats with pane-job identity but defaults scoped to the row category.
    /// Implements format setup in the `window_tree_build_*()` callbacks; the supplied
    /// target is already resolved, and session/window rows omit narrower defaults.
    fn row_format<'a>(
        &self,
        ui: UiBorrow<'a>,
        item: &WindowTreeItem,
        target: &ResolvedTarget,
    ) -> Box<FormatTree<'a>> {
        let tag = ui
            .mux()
            .with_registry(|registry| {
                let Some(pane) = target
                    .pane
                    .and_then(|key| registry.pane(key))
                else {
                    return FormatTag::None;
                };
                FormatTag::Pane(pane.id())
            });
        let mut formats = FormatTree::new(ui.formats(), None, None, tag, FormatFlags::empty());
        let link = if item.r#type == WindowTreeItemKind::Session {
            None
        } else {
            target.winlink
        };
        let pane = if item.r#type == WindowTreeItemKind::Pane {
            target.pane
        } else {
            None
        };
        formats.defaults_by_key(None, target.session, link, pane);
        formats
    }

    /// Adds a right-aligned pane-index row beneath an existing window node.
    /// Port of `window_tree_build_pane()`; missing targets or pane indices are skipped,
    /// and display text is expanded before insertion using the configured pane base index.
    fn build_pane(&self, ui: UiBorrow<'_>, item: WindowTreeItem, tree: &ModeTree, parent: TreeNodeId) {
        let Some(target) = ui.with_mode(|input| item.resolve(input)) else {
            return;
        };
        let window_key = target
            .window
            .expect("pane row window");
        let base = ui
            .formats()
            .options(OptionOwner::Window(window_key))
            .number(b"pane-base-index") as u32;
        let index = ui
            .mux()
            .with_registry(|registry| {
                let window = registry.window_storage(target.window?)?;
                window.pane_index(item.pane?, base)
            });
        let Some(index) = index else { return };
        let mut formats = self.row_format(ui, &item, &target);
        let text = formats.expand(&self.format);
        let name = index.to_string();
        let node = tree.add(
            Some(parent),
            TreeItem::Tree(item),
            ObjectTag::Pane(
                target
                    .pane
                    .expect("resolved pane row"),
            ),
            name.as_bytes(),
            Some(&text),
            true,
        );
        tree.align(node, Align::Right);
    }

    /// Adds a window row and sorted pane children, removing the row when no pane passes filtering.
    /// Port of `window_tree_build_window()` and `window_tree_filter_pane()`; returns
    /// false for missing targets or no matching panes. A matching hidden host pane
    /// counts toward retaining its window even when its own child row is omitted.
    fn build_window(
        &self,
        ui: UiBorrow<'_>,
        link: WinLinkKey,
        tree: &ModeTree,
        sort: &mut SortCriteria,
        parent: TreeNodeId,
        filter: Option<&BStr>,
    ) -> bool {
        // Step 1: format and insert the window parent before any pane-filter callbacks.
        let row = ui
            .mux()
            .with_registry(|registry| {
                let link = registry.winlink(link)?;
                Some((link.session_key()?, link.index()))
            });
        let Some((session, index)) = row else { return false };
        let item = WindowTreeItem {
            r#type: WindowTreeItemKind::Window,
            session,
            winlink: Some(index),
            pane: None,
        };
        let Some(target) = ui.with_mode(|input| item.resolve(input)) else {
            return false;
        };
        let mut formats = self.row_format(ui, &item, &target);
        let text = formats.expand(&self.format);
        let name = index.to_string();
        let expanded = !matches!(self.r#type, WindowTreeItemKind::Session | WindowTreeItemKind::Window);
        let node = tree.add(
            Some(parent),
            TreeItem::Tree(item),
            ObjectTag::WinLink(
                target
                    .winlink
                    .expect("resolved window row"),
            ),
            name.as_bytes(),
            Some(&text),
            expanded,
        );
        tree.align(node, Align::Right);
        // Step 2: count matching hidden host panes even when their own child rows are omitted.
        let window = target
            .window
            .expect("resolved window");
        let panes = ui.with_pane_uis(|uis| sort_get_panes_window(ui.mux(), uis, window, sort));
        let mut found = false;
        for key in panes {
            let pane_item = WindowTreeItem {
                r#type: WindowTreeItemKind::Pane,
                pane: Some(key),
                ..item
            };
            let Some(target) = ui.with_mode(|input| pane_item.resolve(input)) else {
                continue;
            };
            if !Self::pane_matches_filter(ui, &target, filter) {
                continue;
            }
            found = true;
            if !self.hide_preview_this_pane
                || target.pane
                    != self
                        .pane
                        .key()
            {
                self.build_pane(ui, pane_item, tree, node);
            }
        }
        // Step 3: remove the parent only when no pane matched, not merely when no child was drawn.
        if !found {
            tree.remove(node);
        }
        found
    }

    /// Applies `window_tree_filter_pane()` to a resolved target before deciding whether to display its child row.
    /// No filter avoids format allocation; expansion runs without a registry or mode-state borrow.
    fn pane_matches_filter(ui: UiBorrow<'_>, target: &ResolvedTarget, filter: Option<&BStr>) -> bool {
        let Some(filter) = filter else { return true };
        let mut formats = FormatTree::new(ui.formats(), None, None, FormatTag::None, FormatFlags::empty());
        formats.defaults_by_key(None, target.session, target.winlink, target.pane);
        let expanded = formats.expand(filter);
        format_true(&expanded)
    }

    /// Adds a session root and sorted window children, dropping the root if none survive filtering.
    /// Port of `window_tree_build_session()`; skips unresolved sessions and chooses
    /// initial expansion from the requested selection depth.
    fn build_session(
        &self,
        ui: UiBorrow<'_>,
        session: SessionKey,
        tree: &ModeTree,
        sort: &mut SortCriteria,
        filter: Option<&BStr>,
    ) {
        let item = WindowTreeItem {
            r#type: WindowTreeItemKind::Session,
            session,
            winlink: None,
            pane: None,
        };
        let Some(target) = ui.with_mode(|input| item.resolve(input)) else {
            return;
        };
        let name = ui
            .mux()
            .with_registry(|registry| {
                BString::from(
                    registry
                        .session(session)
                        .expect("row session")
                        .name(),
                )
            });
        let mut formats = self.row_format(ui, &item, &target);
        let text = formats.expand(&self.format);
        let node = tree.add(
            None,
            TreeItem::Tree(item),
            ObjectTag::Session(session),
            &name,
            Some(&text),
            self.r#type != WindowTreeItemKind::Session,
        );
        let links = sort_get_winlinks_session(
            ui.mux()
                .mux(),
            session,
            sort,
        );
        let mut found = false;
        for link in links {
            found |= self.build_window(ui, link, tree, sort, node, filter);
        }
        if !found {
            tree.remove(node);
        }
    }

    /// Builds the sorted hierarchy with optional group squashing and updates initial-target selection.
    /// Port of `window_tree_build()`; the target session represents its own group,
    /// other groups use their first member. A sole pane selects its window row;
    /// after initialization, `None` depth preserves the incoming selection tag.
    fn build_rows(
        &self,
        ui: UiBorrow<'_>,
        tree: &ModeTree,
        sort: &mut SortCriteria,
        tag: &mut ObjectTag,
        filter: Option<&BStr>,
    ) {
        let mux = ui.mux();
        let sessions = sort_get_sessions(mux.mux(), sort);
        if sessions.is_empty() {
            return;
        }
        let target = &self.fs;
        let target_session = target.session;
        let current_group = mux.with_registry(|registry| {
            target_session.and_then(|key| {
                registry
                    .session_records()
                    .group_for(key)
            })
        });
        for key in sessions {
            let show = mux.with_registry(|registry| {
                if !self.squash_groups {
                    return true;
                }
                let Some(group) = registry
                    .session_records()
                    .group_for(key)
                else {
                    return true;
                };
                if Some(group) == current_group {
                    return Some(key) == target_session;
                }
                registry
                    .group(group)
                    .expect("session group")
                    .session_keys()
                    .next()
                    == Some(key)
            });
            if show {
                self.build_session(ui, key, tree, sort, filter);
            }
        }
        *tag = mux.with_registry(|registry| {
            let mut tag_kind = self.r#type;
            // A sole pane is represented by its window row.
            if tag_kind == WindowTreeItemKind::Pane
                && let Some(window) = target
                    .window
                    .and_then(|key| registry.window_storage(key))
                && window
                    .pane_keys()
                    .count()
                    == 1
            {
                tag_kind = WindowTreeItemKind::Window;
            }
            match tag_kind {
                WindowTreeItemKind::Session => target
                    .session
                    .map_or(ObjectTag::None, ObjectTag::Session),
                WindowTreeItemKind::Window => target
                    .winlink
                    .map_or(ObjectTag::None, ObjectTag::WinLink),
                WindowTreeItemKind::Pane => target
                    .pane
                    .map_or(ObjectTag::None, ObjectTag::Pane),
                WindowTreeItemKind::None => *tag,
            }
        });
    }

    /// Draws a horizontally scrollable strip of the resolved session's window previews and labels.
    /// Port of `window_tree_draw_session()`; requires a nonempty session with a preview pane.
    /// Updates clamped offset and arrow/box hit-test geometry on this callback snapshot,
    /// resolving objects again after format callbacks before pure offscreen copying.
    fn draw_session(
        &mut self,
        ui: UiBorrow<'_>,
        target: &ResolvedTarget,
        draw: &mut TreeDraw<'_>,
        sx: u32,
        sy: u32,
    ) {
        // Step 1: center the session's visible window slice and resolve the host border style.
        let session_key = target
            .session
            .expect("session preview target");
        let cursor = draw.cursor();
        let mut gc: Cell = Cell::default();
        let (total, current) = ui
            .mux()
            .with_registry(|registry| {
                let session = registry
                    .session(session_key)
                    .expect("preview session");
                let selected = session.current_key();
                let total = session
                    .winlink_keys()
                    .count() as u32;
                let current = session
                    .winlink_keys()
                    .position(|key| Some(key) == selected)
                    .map_or(total, |index| index as u32);
                (total, current)
            });
        let window = preview_window(sx, total, current, self.offset);
        self.offset = window.offset;
        let start = window.start;
        let end = window.end;
        let columns = preview_columns(sx, end - start, start != 0, end != total);
        let mode_window_key = ui
            .mux()
            .with_registry(|registry| {
                registry
                    .pane(
                        self.pane
                            .key()
                            .expect("tree pane"),
                    )
                    .and_then(Pane::window_key)
            })
            .expect("tree window");
        preview_border_cell(
            &mut gc,
            ui.formats()
                .options(OptionOwner::Window(mode_window_key)),
            None,
            || FormatTree::new_no_jobs(ui.formats(), None, None, FormatTag::None, FormatFlags::NO_JOBS),
        );
        // Step 2: publish arrow hit areas before any box's format callbacks run.
        let area = Rect {
            origin: cursor,
            size: Size {
                width: sx,
                height: sy,
            },
        };
        self.draw_strip_arrows(ui, draw, area, &columns, &gc);
        self.start = start;
        self.end = end;
        self.each = columns.each;
        // Step 3: traverse live links in order, resolving the next index only after the current box's callbacks.
        Self::draw_session_boxes(ui, session_key, draw, area, &window, &columns, &mut gc);
    }

    /// Traverses `window_tree_draw_session()` links without snapshotting identities across format callbacks.
    /// The visible range and box widths are fixed for this frame; missing links end traversal.
    fn draw_session_boxes(
        ui: UiBorrow<'_>,
        session_key: SessionKey,
        draw: &mut TreeDraw<'_>,
        area: Rect,
        window: &PreviewWindow,
        columns: &PreviewColumns,
        gc: &mut Cell,
    ) {
        let (start, end) = (window.start, window.end);
        let mut r#loop = 0;
        let mut i = r#loop;
        let mut next = ui
            .mux()
            .with_registry(|registry| {
                registry
                    .session(session_key)
                    .and_then(|session| {
                        session
                            .winlink_keys()
                            .next()
                    })
            });
        while let Some(link_key) = next {
            let index = ui
                .mux()
                .with_registry(|registry| {
                    registry
                        .winlink(link_key)
                        .map(|link| link.index())
                });
            let Some(index) = index else { break };
            if r#loop == end {
                break;
            }
            if r#loop < start {
                r#loop += 1;
            } else {
                Self::draw_session_box(
                    ui,
                    (session_key, link_key, index),
                    draw,
                    Self::preview_box_area(area, columns, i, r#loop == end - 1),
                    gc,
                    r#loop != end - 1,
                );
                r#loop += 1;
                i += 1;
            }
            next = ui
                .mux()
                .with_registry(|registry| {
                    registry
                        .session(session_key)
                        .and_then(|session| session.next_winlink_key(index))
                });
        }
    }

    /// Draws one session-strip box with window-scoped formats, requiring its resolved preview pane to remain live.
    /// The border cell carries forward between boxes exactly as in `window_tree_draw_session()`.
    ///
    /// # Panics
    /// Panics if the selected window or its preview pane disappears before the offscreen copy.
    fn draw_session_box(
        ui: UiBorrow<'_>,
        (session_key, link_key, index): (SessionKey, WinLinkKey, i32),
        draw: &mut TreeDraw<'_>,
        area: Rect,
        gc: &mut Cell,
        separator: bool,
    ) {
        let preview_target = ui
            .with_mode(|input| {
                WindowTreeItem {
                    r#type: WindowTreeItemKind::Window,
                    session: session_key,
                    winlink: Some(index),
                    pane: None,
                }
                .resolve(input)
            })
            .expect("preview window");
        let window_key = preview_target
            .window
            .expect("preview window key");
        let window_id = ui
            .mux()
            .with_registry(|registry| {
                registry
                    .window(window_key)
                    .expect("preview window")
                    .id()
            });
        let mut ft =
            FormatTree::new(ui.formats(), None, None, FormatTag::Window(window_id), FormatFlags::empty());
        ft.defaults_by_key(None, Some(session_key), Some(link_key), None);
        let option_view = ui
            .formats()
            .options(OptionOwner::Window(window_key));
        let label_gc = Self::preview_box_style(ui, option_view, &mut ft, gc);
        let (x, y, width, sy) = (
            area.origin
                .x,
            area.origin
                .y,
            area.size
                .width,
            area.size
                .height,
        );
        ui.with_writer(|borrow| draw.write(borrow, |ctx| ctx.cursor_move(Some(x), Some(y), false)));
        // This mode writer only copies offscreen grid cells; it cannot emit to a pane or TTY.
        let screens = ui
            .mux()
            .screens();
        screens
            .with_pane(
                preview_target
                    .pane
                    .expect("preview pane"),
                |pane| {
                    ui.with_writer(|borrow| {
                        draw.write(borrow, |ctx| ctx.preview_rows(pane.base(), width, Some(sy)))
                    });
                },
            )
            .expect("preview pane screens are registered");
        Self::draw_box_label(ui, draw, &mut ft, option_view, area, (gc, &label_gc), separator);
    }

    /// Draws the resolved window's pane-preview strip, optionally excluding the mode's pane.
    /// Port of `window_tree_draw_window()`; no remaining panes draw nothing. Updates
    /// offset and hit-test geometry on the snapshot, with format callbacks outside registry borrows.
    fn draw_window(
        &mut self,
        ui: UiBorrow<'_>,
        target: &ResolvedTarget,
        draw: &mut TreeDraw<'_>,
        sx: u32,
        sy: u32,
    ) {
        // Step 1: resolve eligible pane count and active position before choosing the visible strip.
        let window_key = target
            .window
            .expect("window preview target");
        let cursor = draw.cursor();
        let mut gc: Cell = Cell::default();
        let Some((total, current, mode_window_key, mode_pane_key)) =
            self.window_preview_selection(ui, window_key)
        else {
            return;
        };
        let window = preview_window(sx, total, current, self.offset);
        self.offset = window.offset;
        let start = window.start;
        let end = window.end;
        let columns = preview_columns(sx, end - start, start != 0, end != total);
        preview_border_cell(
            &mut gc,
            ui.formats()
                .options(OptionOwner::Window(mode_window_key)),
            None,
            || FormatTree::new_no_jobs(ui.formats(), None, None, FormatTag::None, FormatFlags::NO_JOBS),
        );
        // Step 2: publish arrow hit areas before pane-specific format callbacks run.
        let area = Rect {
            origin: cursor,
            size: Size {
                width: sx,
                height: sy,
            },
        };
        self.draw_strip_arrows(ui, draw, area, &columns, &gc);
        self.start = start;
        self.end = end;
        self.each = columns.each;
        // Step 3: walk current pane order, requerying the successor after each preview callback.
        self.draw_window_boxes(ui, (target, mode_pane_key), draw, area, (&window, &columns), &mut gc);
    }

    /// Resolves `window_tree_draw_window()`'s eligible pane count and active position, excluding the host as configured.
    ///
    /// # Panics
    /// Panics if the source window or mode pane/window identity is unregistered.
    fn window_preview_selection(
        &self,
        ui: UiBorrow<'_>,
        window_key: WindowKey,
    ) -> Option<(u32, u32, WindowKey, PaneKey)> {
        let mut total = ui
            .mux()
            .with_registry(|registry| {
                registry
                    .window(window_key)
                    .expect("preview window")
                    .pane_keys()
                    .count() as u32
            });
        let mode_pane_key = self
            .pane
            .key()
            .expect("tree pane");
        let mode_window_key = ui
            .mux()
            .with_registry(|registry| {
                registry
                    .pane(mode_pane_key)
                    .and_then(Pane::window_key)
            })
            .expect("tree window");
        if self.hide_preview_this_pane && mode_window_key == window_key {
            total -= 1;
        }
        if total == 0 {
            return None;
        }
        let current = ui
            .mux()
            .with_registry(|registry| {
                let window = registry
                    .window(window_key)
                    .expect("preview window");
                let mut panes = window
                    .pane_keys()
                    .filter(|key| !self.hide_preview_this_pane || *key != mode_pane_key);
                panes
                    .position(|key| Some(key) == window.active_key())
                    .map_or(total, |index| index as u32)
            });
        Some((total, current, mode_window_key, mode_pane_key))
    }

    /// Traverses `window_tree_draw_window()` panes in live order, excluding the configured host pane.
    /// A failed row resolution ends traversal, while a pane disappearing during offscreen copy merely skips that copy.
    ///
    /// # Panics
    /// Panics if the resolved window target lacks its required window key.
    fn draw_window_boxes(
        &self,
        ui: UiBorrow<'_>,
        (target, mode_pane_key): (&ResolvedTarget, PaneKey),
        draw: &mut TreeDraw<'_>,
        area: Rect,
        (window, columns): (&PreviewWindow, &PreviewColumns),
        gc: &mut Cell,
    ) {
        let window_key = target
            .window
            .expect("window preview target");
        let (start, end) = (window.start, window.end);
        let mut r#loop = 0;
        let mut i = r#loop;
        let mut next = ui
            .mux()
            .with_registry(|registry| {
                registry
                    .window(window_key)
                    .and_then(|window| {
                        window
                            .pane_keys()
                            .next()
                    })
            });
        while let Some(pane_key) = next {
            if !(self.hide_preview_this_pane && pane_key == mode_pane_key) {
                if r#loop == end {
                    break;
                }
                if r#loop < start {
                    r#loop += 1;
                } else {
                    if !Self::draw_pane_box(
                        ui,
                        target,
                        pane_key,
                        draw,
                        Self::preview_box_area(area, columns, i, r#loop == end - 1),
                        gc,
                        r#loop != end - 1,
                    ) {
                        break;
                    }
                    r#loop += 1;
                    i += 1;
                }
            }
            next = ui
                .mux()
                .with_registry(|registry| {
                    let window = registry.window(window_key)?;
                    window.ordered_pane_neighbor(window.panes(), pane_key, true)
                });
        }
    }

    /// Places one preview box after the optional left gutter, leaving a separator except after the final box.
    /// Shared geometry of `window_tree_draw_session()` and `window_tree_draw_window()`; widths are in cells.
    fn preview_box_area(area: Rect, columns: &PreviewColumns, index: u32, last: bool) -> Rect {
        let offset = if columns.left {
            3 + index * columns.each
        } else {
            index * columns.each
        };
        let width = if last {
            columns.each + columns.remaining
        } else {
            columns.each - 1
        };
        let origin = area.origin;
        let size = area.size;
        Rect {
            origin: Point {
                x: origin.x + offset,
                y: origin.y,
            },
            size: Size {
                width,
                height: size.height,
            },
        }
    }

    /// Draws one pane-scoped box of `window_tree_draw_window()` after revalidating its target.
    /// Returns false only when row resolution fails before styling; a missing pane during copying keeps label rendering.
    ///
    /// # Panics
    /// Panics if the preview target lacks a session or its resolved pane disappears before ID lookup.
    fn draw_pane_box(
        ui: UiBorrow<'_>,
        target: &ResolvedTarget,
        pane_key: PaneKey,
        draw: &mut TreeDraw<'_>,
        area: Rect,
        gc: &mut Cell,
        separator: bool,
    ) -> bool {
        let pane_item = WindowTreeItem {
            r#type: WindowTreeItemKind::Pane,
            session: target
                .session
                .expect("preview session"),
            winlink: target.index,
            pane: Some(pane_key),
        };
        let Some(pane_target) = ui.with_mode(|input| pane_item.resolve(input)) else {
            return false;
        };
        let pane_id = ui
            .mux()
            .with_registry(|registry| {
                registry
                    .pane(pane_key)
                    .expect("preview pane")
                    .id()
            });
        let mut ft = FormatTree::new(ui.formats(), None, None, FormatTag::Pane(pane_id), FormatFlags::empty());
        ft.defaults_by_key(None, target.session, target.winlink, Some(pane_key));
        let option_view = ui
            .formats()
            .options(OptionOwner::Pane(pane_key));
        let label_gc = Self::preview_box_style(ui, option_view, &mut ft, gc);
        let (x, y, width, sy) = (
            area.origin
                .x,
            area.origin
                .y,
            area.size
                .width,
            area.size
                .height,
        );
        ui.with_writer(|borrow| draw.write(borrow, |ctx| ctx.cursor_move(Some(x), Some(y), false)));
        // Format expansion ended before this pure offscreen grid copy re-resolves the pane.
        ui.mux()
            .screens()
            .with_pane(
                pane_target
                    .pane
                    .expect("preview pane"),
                |pane| {
                    ui.with_writer(|borrow| {
                        draw.write(borrow, |ctx| ctx.preview_rows(pane.base(), width, Some(sy)))
                    });
                },
            );
        Self::draw_box_label(ui, draw, &mut ft, option_view, area, (gc, &label_gc), separator);
        true
    }

    /// Draws the shared three-column preview gutters and records their exact mouse hit boundaries.
    /// Port of arrow rendering in `window_tree_draw_session()` and `window_tree_draw_window()`.
    fn draw_strip_arrows(
        &mut self,
        ui: UiBorrow<'_>,
        draw: &mut TreeDraw<'_>,
        area: Rect,
        columns: &PreviewColumns,
        gc: &Cell,
    ) {
        let (cx, cy, sx, sy) = (
            area.origin
                .x,
            area.origin
                .y,
            area.size
                .width,
            area.size
                .height,
        );
        ui.with_writer(|borrow| {
            draw.write(borrow, |ctx| {
                if columns.left {
                    self.left = Some(cx + 2);
                    ctx.cursor_move(Some(cx + 2), Some(cy), false);
                    ctx.vline(sy, false, false, Some(gc));
                    ctx.cursor_move(Some(cx), Some(cy + sy / 2), false);
                    ctx.puts(gc, |out| out.bytes(b"<"));
                } else {
                    self.left = None;
                }
                if columns.right {
                    // Right gutters are retained only when the three columns fit.
                    self.right = Some(cx + (sx - 3));
                    ctx.cursor_move(Some(cx + (sx - 3)), Some(cy), false);
                    ctx.vline(sy, false, false, Some(gc));
                    ctx.cursor_move(Some(cx + (sx - 1)), Some(cy + sy / 2), false);
                    ctx.puts(gc, |out| out.bytes(b">"));
                } else {
                    self.right = None;
                }
            })
        });
    }

    /// Expands each preview box's border before label style, sharing the resulting background without a store borrow.
    /// Style phase of both `window_tree_draw_session()` and `window_tree_draw_window()`.
    fn preview_box_style(ui: UiBorrow<'_>, options: OptionView<'_>, ft: &mut FormatTree, gc: &mut Cell) -> Cell {
        preview_border_cell(gc, options, Some(ft), || {
            FormatTree::new_no_jobs(ui.formats(), None, None, FormatTag::None, FormatFlags::NO_JOBS)
        });
        let mut label_gc = GRID_DEFAULT_CELL;
        apply_style(&mut label_gc, options, b"tree-mode-preview-style", Some(ft), || {
            FormatTree::new_no_jobs(ui.formats(), None, None, FormatTag::None, FormatFlags::NO_JOBS)
        });
        label_gc.background = gc.background;
        label_gc
    }

    /// Expands the optional preview label after content copying, then writes the separator before the next box.
    /// Label phase of both `window_tree_draw_session()` and `window_tree_draw_window()`.
    fn draw_box_label(
        ui: UiBorrow<'_>,
        draw: &mut TreeDraw<'_>,
        ft: &mut FormatTree,
        options: OptionView<'_>,
        area: Rect,
        (gc, label_gc): (&Cell, &Cell),
        separator: bool,
    ) {
        let format = options.string(b"tree-mode-preview-format");
        if !format.is_empty() {
            let label = ft.expand(&format);
            if !label.is_empty() {
                let write_label = |ctx: &mut ScreenWriter<'_>| {
                    window_tree_draw_label(
                        &FormatDrawInputs {
                            style_links: ui
                                .formats()
                                .style_links(),
                            screen_resources: ui.screen_resources(),
                        },
                        ctx,
                        area.origin,
                        area.size,
                        gc,
                        label_gc,
                        &label,
                    );
                };
                ui.with_writer(|borrow| draw.write(borrow, write_label));
            }
        }
        if separator {
            ui.with_writer(|borrow| {
                draw.write(borrow, |ctx| {
                    ctx.cursor_move(
                        Some(
                            area.origin
                                .x
                                + area
                                    .size
                                    .width,
                        ),
                        Some(
                            area.origin
                                .y,
                        ),
                        false,
                    );
                    ctx.vline(
                        area.size
                            .height,
                        false,
                        false,
                        Some(gc),
                    );
                })
            });
        }
    }

    /// Draws clipped pane/window/session information groups appropriate to a resolved row.
    /// Port of `window_tree_draw_info()`; unresolved rows or targets without panes
    /// draw nothing. Expands each line before writing it and separates groups with borders.
    fn draw_info(&self, ui: UiBorrow<'_>, item: &WindowTreeItem, draw: &mut TreeDraw<'_>, sx: u32, sy: u32) {
        // Step 1: resolve the target and choose its pane/window/session information groups.
        let Some(target) = ui.with_mode(|input| item.resolve(input)) else {
            return;
        };
        if target
            .pane
            .is_none()
        {
            return;
        }
        let cursor = draw.cursor();
        let (cx, cy) = (cursor.x, cursor.y);
        let mut gc = GRID_DEFAULT_CELL;
        let mut groups: smallvec::SmallVec<[&[&[u8]]; 3]> = smallvec::SmallVec::new();
        if item.r#type == WindowTreeItemKind::Pane {
            groups.push(&WINDOW_TREE_PANE_INFO_LINES);
        }
        if item.r#type == WindowTreeItemKind::Pane || item.r#type == WindowTreeItemKind::Window {
            groups.push(&WINDOW_TREE_WINDOW_INFO_LINES);
        }
        groups.push(&WINDOW_TREE_SESSION_INFO_LINES);
        let mode_window = ui
            .mux()
            .with_registry(|registry| {
                registry
                    .pane(
                        self.pane
                            .key()
                            .expect("tree pane"),
                    )
                    .and_then(Pane::window_key)
                    .expect("tree window")
            });
        let options = ui
            .formats()
            .options(OptionOwner::Window(mode_window));
        let mut ft = FormatTree::new(ui.formats(), None, None, FormatTag::None, FormatFlags::empty());
        ft.defaults_by_key(None, target.session, target.winlink, target.pane);
        // Step 2: expand each visible line immediately before writing it, separating groups in order.
        let i = Self::draw_info_groups(
            ui,
            draw,
            options,
            &mut ft,
            &groups,
            Rect {
                origin: cursor,
                size: Size {
                    width: sx,
                    height: sy,
                },
            },
            &mut gc,
        );
        // Step 3: extend the label separator only through unused rows after the last information group.
        if sx > 14 && i < sy {
            preview_border_cell(&mut gc, options, None, || {
                FormatTree::new_no_jobs(ui.formats(), None, None, FormatTag::None, FormatFlags::NO_JOBS)
            });
            ui.with_writer(|borrow| {
                draw.write(borrow, |ctx| {
                    ctx.cursor_move(Some(cx + 14), Some(cy + i), false);
                    ctx.vline(sy - i, false, false, Some(&gc));
                })
            });
        }
    }

    /// Writes the grouped-line phase of `window_tree_draw_info()`, returning the first unused preview row.
    /// Border and line format expansion occurs outside each screen lease; clipping never advances past the height.
    fn draw_info_groups(
        ui: UiBorrow<'_>,
        draw: &mut TreeDraw<'_>,
        options: OptionView<'_>,
        ft: &mut FormatTree,
        groups: &[&[&[u8]]],
        area: Rect,
        gc: &mut Cell,
    ) -> u32 {
        let (cx, cy, sx, sy) = (
            area.origin
                .x,
            area.origin
                .y,
            area.size
                .width,
            area.size
                .height,
        );
        let mut i = 0;
        for (group_index, lines) in groups
            .iter()
            .enumerate()
        {
            if group_index != 0 {
                if i == sy {
                    break;
                }
                Self::draw_info_separator(
                    ui,
                    draw,
                    options,
                    Point {
                        x: cx,
                        y: cy + i,
                    },
                    sx,
                    gc,
                );
                i += 1;
            }
            for format in *lines {
                if i == sy {
                    break;
                }
                let expanded = ft.expand(format);
                let write_line = |ctx: &mut ScreenWriter<'_>| {
                    ctx.cursor_move(Some(cx), Some(cy + i), false);
                    format_draw(
                        &FormatDrawInputs {
                            style_links: ui
                                .formats()
                                .style_links(),
                            screen_resources: ui.screen_resources(),
                        },
                        ctx,
                        &GRID_DEFAULT_CELL,
                        sx,
                        &expanded,
                        None,
                        false,
                    );
                };
                ui.with_writer(|borrow| draw.write(borrow, write_line));
                i += 1;
            }
            if i == sy {
                break;
            }
        }
        i
    }

    /// Resolves the separator style before its screen lease, then joins the info-label gutter.
    fn draw_info_separator(
        ui: UiBorrow<'_>,
        draw: &mut TreeDraw<'_>,
        options: OptionView<'_>,
        origin: Point,
        width: u32,
        cell: &mut Cell,
    ) {
        preview_border_cell(cell, options, None, || {
            FormatTree::new_no_jobs(ui.formats(), None, None, FormatTag::None, FormatFlags::NO_JOBS)
        });
        ui.with_writer(|borrow| {
            draw.write(borrow, |writer| {
                writer.cursor_move(Some(origin.x), Some(origin.y), false);
                writer.hline(width, false, false, BoxLines::BOX_LINES_DEFAULT, Some(cell));
                if width > 14 {
                    cell.attributes
                        .insert(CellAttributes::CHARSET);
                    writer.cursor_move(Some(origin.x + 14), Some(origin.y), false);
                    writer.put_char(cell, b'n');
                }
            })
        });
    }

    /// Resolves a row and draws its info, session/window strip or direct pane preview.
    /// Port of `window_tree_draw()`; a target without a pane draws nothing, and the
    /// host-pane exclusion applies to direct pane previews as well as window strips.
    fn draw_item(&mut self, ui: UiBorrow<'_>, item: &WindowTreeItem, draw: &mut TreeDraw<'_>, sx: u32, sy: u32) {
        let target = ui
            .with_mode(|input| item.resolve(input))
            .unwrap_or(ResolvedTarget::ZEROED);
        let Some(pane_key) = target.pane else { return };
        if self.preview_is_info {
            self.draw_info(ui, item, draw, sx, sy);
            return;
        }
        match item.r#type {
            WindowTreeItemKind::Session => {
                self.draw_session(ui, &target, draw, sx, sy);
            }
            WindowTreeItemKind::Window => {
                self.draw_window(ui, &target, draw, sx, sy);
            }
            WindowTreeItemKind::Pane => {
                if self.hide_preview_this_pane
                    && Some(pane_key)
                        == self
                            .pane
                            .key()
                {
                    return;
                }
                let screens = ui
                    .mux()
                    .screens();
                screens
                    .with_pane(pane_key, |pane| {
                        ui.with_writer(|borrow| {
                            draw.write(borrow, |ctx| ctx.preview_rows(pane.base(), sx, Some(sy)))
                        });
                    })
                    .expect("preview pane screens are registered");
            }
            WindowTreeItemKind::None => {}
        };
    }

    /// Expands a category-scoped shortcut format with the zero-based visible line number.
    /// Port of `window_tree_get_key()`; unresolved rows use empty target defaults,
    /// and invalid expanded key names produce `Key::UNKNOWN`.
    fn key_for_item(&self, ui: UiBorrow<'_>, item: &WindowTreeItem, line: u32) -> Key {
        let target = ui
            .with_mode(|input| item.resolve(input))
            .unwrap_or(ResolvedTarget::ZEROED);
        let mut formats = FormatTree::new(ui.formats(), None, None, FormatTag::None, FormatFlags::empty());
        let link = if item.r#type == WindowTreeItemKind::Session {
            None
        } else {
            target.winlink
        };
        let pane = if item.r#type == WindowTreeItemKind::Pane {
            target.pane
        } else {
            None
        };
        formats.defaults_by_key(None, target.session, link, pane);
        formats.add(b"line", |message| write!(message, "{line}"));
        let expanded = formats.expand(&self.key_format);
        Key::from_name(
            ui.formats()
                .widths(),
            ui.formats()
                .characters(),
            &expanded,
        )
        .unwrap_or(Key::UNKNOWN)
    }
}

/// One row of choose-tree preview boxes after arrow gutters are applied.
/// Computed value owned by a draw snapshot; widths and remainder are measured in screen columns.
struct PreviewColumns {
    left: bool,
    right: bool,
    each: u32,
    remaining: u32,
}

/// Visible slice of preview boxes, after the signed scroll offset is applied.
/// The half-open `start..end` range stays within the nonempty source list; offset is clamped to it.
struct PreviewWindow {
    start: u32,
    end: u32,
    offset: i32,
}

/// How many boxes fit, and where the signed scroll lands.
/// Implements viewport selection in `window_tree_draw_session()` and `window_tree_draw_window()`.
/// Requires nonzero `total`; favors 24-column previews and clamps the requested offset at list edges.
fn preview_window(sx: u32, total: u32, current: u32, offset: i32) -> PreviewWindow {
    let visible = if sx / total < 24 {
        let fit = sx / 24;
        fit.max(1)
    } else {
        total
    };
    let (start, end) = if current < visible {
        (0, visible)
    } else if current >= total - visible {
        (total - visible, total)
    } else {
        let start = current - (visible / 2);
        (start, start + visible)
    };
    let offset = offset.clamp(-(start as i32), (total - end) as i32);
    let start = (start as i32 + offset) as u32;
    let end = (end as i32 + offset) as u32;
    PreviewWindow {
        start,
        end,
        offset,
    }
}

/// Column width after dropping arrows whose gutters do not fit.
/// Implements preview sizing in `window_tree_draw_session()` and `window_tree_draw_window()`.
/// Requires nonzero `visible`; reserves three columns per retained arrow and keeps the width remainder.
fn preview_columns(sx: u32, visible: u32, mut left: bool, mut right: bool) -> PreviewColumns {
    if (left && right && sx <= 6) || ((left || right) && sx <= 3) {
        left = false;
        right = false;
    }
    let gutter = if left && right {
        6
    } else if left || right {
        3
    } else {
        0
    };
    let usable = sx - gutter;
    let each = usable / visible;
    let remaining = usable - visible * each;
    PreviewColumns {
        left,
        right,
        each,
        remaining,
    }
}

/// Draws a centered bordered label over a preview, trimming its left side to fit.
/// Port of `window_tree_draw_label()`; too-small boxes or zero-width labels draw nothing.
/// Mutates only the supplied writer's screen and cursor.
fn window_tree_draw_label(
    inputs: &FormatDrawInputs<'_>,
    ctx: &mut ScreenWriter<'_>,
    position: Point,
    size: Size,
    border_gc: &Cell,
    label_gc: &Cell,
    label: &[u8],
) {
    let (sx, sy) = (size.width, size.height);
    let Point {
        x: px,
        y: py,
    } = position;
    let widths = ctx
        .screen()
        .grid()
        .widths();
    let mut width = format_width(widths, label);
    if sx < 5 || sy < 3 {
        return;
    }
    let label_limit = sx - 4;
    let trimmed = (width > label_limit).then(|| format_trim_left(widths, label, label_limit));
    let label = match &trimmed {
        Some(trimmed) => trimmed.as_slice(),
        None => label,
    };
    width = format_width(widths, label);
    if width == 0 {
        return;
    }
    let ox = (sx - width).div_ceil(2);
    let oy = sy.div_ceil(2);
    ctx.cursor_move(Some(px + ox - 2), Some(py + oy - 1), false);
    BoxDrawing::draw_box(inputs, ctx, width + 4, 3, BoxLines::BOX_LINES_DEFAULT, Some(border_gc), None);
    ctx.cursor_move(Some(px + ox - 1), Some(py + oy), false);
    ctx.clear_character(width + 2, border_gc.background);
    ctx.cursor_move(Some(px + ox), Some(py + oy), false);
    format_draw(inputs, ctx, label_gc, width, label, None, false);
}
/// Resets a cell to defaults and applies the preview border style, optionally expanding its format.
/// Port of `window_tree_border_cell()`.
fn preview_border_cell<'options, 'tree, 'core>(
    gc: &mut Cell,
    options: OptionView<'options>,
    tree: Option<&'tree mut FormatTree<'core>>,
    fallback: impl FnOnce() -> Box<FormatTree<'options>>,
) {
    *gc = GRID_DEFAULT_CELL;
    apply_style(gc, options, b"tree-mode-border-style", tree, fallback);
}
const WINDOW_TREE_HELP_LINES: [&[u8]; 13] = [
    b"#[fg=themelightgrey]      Enter #[#{E:tree-mode-border-style},acs]x#[default] Choose selected item",
    b"#[fg=themelightgrey]       S-Up #[#{E:tree-mode-border-style},acs]x#[default] Swap current and previous window",
    b"#[fg=themelightgrey]     S-Down #[#{E:tree-mode-border-style},acs]x#[default] Swap current and next window",
    b"#[fg=themelightgrey]          x #[#{E:tree-mode-border-style},acs]x#[default] Kill selected item",
    b"#[fg=themelightgrey]          X #[#{E:tree-mode-border-style},acs]x#[default] Kill tagged items",
    b"#[fg=themelightgrey]          < #[#{E:tree-mode-border-style},acs]x#[default] Scroll previews left",
    b"#[fg=themelightgrey]          > #[#{E:tree-mode-border-style},acs]x#[default] Scroll previews right",
    b"#[fg=themelightgrey]          m #[#{E:tree-mode-border-style},acs]x#[default] Set the marked pane",
    b"#[fg=themelightgrey]          M #[#{E:tree-mode-border-style},acs]x#[default] Clear the marked pane",
    b"#[fg=themelightgrey]          i #[#{E:tree-mode-border-style},acs]x#[default] Toggle session, window and pane information",
    b"#[fg=themelightgrey]          : #[#{E:tree-mode-border-style},acs]x#[default] Run a command for each tagged item",
    b"#[fg=themelightgrey]          f #[#{E:tree-mode-border-style},acs]x#[default] Enter a format",
    b"#[fg=themelightgrey]          H #[#{E:tree-mode-border-style},acs]x#[default] Jump to the starting pane",
];
impl TreeMode for WindowTreeModeState {
    /// Enables hierarchy previews in the shared tree layout.
    fn has_preview() -> bool {
        true
    }

    /// Enables neighboring-row swap dispatch; the item callback still validates actual window rows.
    fn has_swap() -> bool {
        true
    }

    /// Builds hierarchy rows from a borrow-free mode snapshot.
    /// Port of `window_tree_build()`; may change the initial selection tag.
    fn build(
        context: &mut ModeCtx<'_>,
        tree: &ModeTree,
        sort: &mut SortCriteria,
        tag: &mut ObjectTag,
        filter: Option<&BStr>,
    ) {
        let state = context.state::<WindowTreeModeState>();
        let snapshot = state
            .borrow()
            .callback_snapshot();
        snapshot.build_rows(context.ui(), tree, sort, tag, filter);
    }

    /// Draws a window-tree payload from a snapshot, then commits its preview geometry.
    /// Port of `window_tree_draw()`; no state borrow crosses drawing or format callbacks.
    fn draw(
        context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        item: TreeItem,
        draw: &mut TreeDraw<'_>,
        width: u32,
        height: u32,
    ) {
        let state = context.state::<WindowTreeModeState>();
        let mut snapshot = state
            .borrow()
            .callback_snapshot();
        let item = item.tree();
        snapshot.draw_item(context.ui(), &item, draw, width, height);
        state
            .borrow_mut()
            .copy_preview_from(&snapshot);
    }

    /// Supplies category-specific literal matching as a zero/nonzero result without fallback.
    /// Port of `window_tree_search()`; the payload must be a window-tree row.
    fn search(
        context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        item: TreeItem,
        text: &BStr,
        icase: i32,
    ) -> Option<i32> {
        let item = item.tree();
        Some(i32::from(item.search(context.ui(), text, icase != 0)))
    }

    /// Supplies the row shortcut from a snapshot so format expansion can re-enter state.
    /// Port of `window_tree_get_key()`; always provides a mode-specific key result.
    fn key(context: &mut ModeCtx<'_>, _tree: &ModeTree, item: TreeItem, line: u32) -> Option<Key> {
        let state = context.state::<WindowTreeModeState>();
        let snapshot = state
            .borrow()
            .callback_snapshot();
        let item = item.tree();
        Some(snapshot.key_for_item(context.ui(), &item, line))
    }

    /// Offers two tree payloads to the window-only swap validation and returns the approved links.
    /// Validation half of `window_tree_swap()`; incompatible or unresolvable targets are refused.
    fn swap(
        context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        current: TreeItem,
        other: TreeItem,
        sort: &mut SortCriteria,
    ) -> Option<LinkSwap> {
        let current = current.tree();
        let other = other.tree();
        current.swap_links(context.ui(), &other, sort)
    }

    /// Installs index/name/activity/z-order sorting, defaulting an unspecified order to index.
    /// Port of `window_tree_sort()`.
    fn sort(_context: &mut ModeCtx<'_>, _tree: &ModeTree, sort: &mut SortCriteria) {
        sort.set_order_sequence(&WINDOW_TREE_ORDER_SEQUENCE);
    }

    /// Supplies hierarchy selection, swapping, killing, marking and preview help.
    /// Port of `window_tree_help()`; requests a 51-column help content area.
    fn help(_context: &mut ModeCtx<'_>, _tree: &ModeTree) -> Option<ModeTreeHelp> {
        Some(ModeTreeHelp {
            width: 51,
            item: b"item",
            lines: &WINDOW_TREE_HELP_LINES,
        })
    }
}
/// Closes tree routing and releases its prompt, rows and screen outside the mode-state borrow.
/// Port of `window_tree_free()`; delayed refreshes can no longer route to this mode.
/// Returns the zoom the tree applied, for the caller to undo.
pub(crate) fn window_tree_mode_teardown(context: &mut ModeCtx<'_>) -> ModeFreed {
    let tree = context
        .state::<WindowTreeModeState>()
        .borrow()
        .tree
        .clone();
    tree.close(context.ui())
}

/// Resizes, rebuilds and redraws the hierarchy using a facade clone outside the state borrow.
/// Port of `window_tree_resize()`.
pub(crate) fn window_tree_mode_resize(context: &mut ModeCtx<'_>, (sx, sy): (u32, u32)) {
    let tree = context
        .state::<WindowTreeModeState>()
        .borrow()
        .tree
        .clone();
    tree.resize(context.ui(), sx, sy);
}

/// Rebuilds the hierarchy, draws the current preview and schedules pane redraw.
/// Port of `window_tree_update()`.
pub(crate) fn window_tree_mode_update(context: &mut ModeCtx<'_>) {
    let state = context.state::<WindowTreeModeState>();
    let tree = state
        .borrow()
        .tree
        .clone();
    tree.rebuild(context.ui());
    tree.draw(context.ui());
    tree.mark_redraw(context.ui());
}

#[cfg(test)]
mod tests {
    use super::super::test_support::registered_session;
    use super::{preview_columns, preview_window};

    mod sorting {
        use super::super::*;

        /// Given a chosen or unspecified order, when preparing tree sorting, then only the unspecified order defaults.
        #[test]
        fn installing_the_tree_cycle_preserves_an_explicit_order() {
            for order in [SortOrder::SORT_END, SortOrder::SORT_NAME] {
                // Given
                let mut criteria = SortCriteria::new(order, 1, &[]);
                // When
                criteria.set_order_sequence(&WINDOW_TREE_ORDER_SEQUENCE);
                // Then
                let expected = if order == SortOrder::SORT_END {
                    WINDOW_TREE_ORDER_SEQUENCE[0]
                } else {
                    order
                };
                assert_eq!(criteria.order(), expected);
                assert_eq!(criteria.reversed(), 1);
                assert!(std::ptr::eq(criteria.order_seq(), &WINDOW_TREE_ORDER_SEQUENCE[..]));
            }
        }
    }

    mod selection {
        use super::super::*;
        use crate::emulator::test_support::input::PaneFixture;
        use crate::ui::mode::Modes;
        use crate::ui::mode::list::test_support;

        /// Creates a complete hierarchy using the same process-free fixture as the selection tests.
        fn hierarchy(core: &crate::app::core::CoreState, name: &[u8]) -> ResolvedTarget {
            let server = core.server_borrow();
            let session = super::registered_session(core, name);
            let window = crate::server::window_lifecycle::create_window(server, 40, 12, 0, 0);
            let pane = crate::server::pane_create::add_pane(server, window, None, 0, Default::default());
            crate::server::layout_fix::init(server, window, pane);
            let link = crate::server::session_links::attach(server, session, window, 0).unwrap();
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    registry
                        .session_mut(session)
                        .unwrap()
                        .set_current_key(Some(link));
                });
            ResolvedTarget {
                session: Some(session),
                winlink: Some(link),
                window: Some(window),
                pane: Some(pane),
                ..ResolvedTarget::ZEROED
            }
        }

        /// Session, link and pane rows retain their state even when all three owner tables grow.
        #[test]
        fn expanded_and_tagged_rows_survive_owner_table_growth() {
            use crate::ui::mode::list::mode_tree::TreeKeys;

            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            for kind in [WindowTreeItemKind::Session, WindowTreeItemKind::Window, WindowTreeItemKind::Pane] {
                let fixture = PaneFixture::new(0);
                let core = fixture.core();
                let target = hierarchy(core, b"stable-row");
                let pane = target
                    .pane
                    .unwrap();
                assert!(
                    crate::command::interaction::mode::entry::ModeEntry::new(core.command_borrow()).set_pane(
                        fixture.pane(),
                        None,
                        &WINDOW_TREE_MODE,
                        None,
                        Some(&target),
                        None
                    )
                );
                let (state, tree) = Modes::new(core.ui_borrow())
                    .with_current(fixture.pane(), |context| {
                        let state = context.state::<WindowTreeModeState>();
                        let tree = state
                            .borrow()
                            .tree
                            .clone();
                        (state, tree)
                    })
                    .unwrap();
                let row = WindowTreeItem {
                    r#type: kind,
                    session: target
                        .session
                        .unwrap(),
                    winlink: (kind != WindowTreeItemKind::Session).then_some(0),
                    pane: (kind == WindowTreeItemKind::Pane).then_some(pane),
                };
                let node = {
                    let model = tree
                        .model()
                        .borrow();
                    model
                        .items()
                        .snapshot_nodes()
                        .into_iter()
                        .find(|id| {
                            model
                                .item(*id)
                                .itemdata()
                                .tree()
                                == row
                        })
                        .unwrap()
                };
                TreeKeys::new(&tree).toggle_tag(node, false);
                // The next build defaults session/window rows to collapsed, so saved expansion is observable.
                state
                    .borrow_mut()
                    .set_type(WindowTreeItemKind::Session);
                for index in 0..64 {
                    hierarchy(core, format!("growth-{index}").as_bytes());
                }
                tree.rebuild(core.ui_borrow());
                let model = tree
                    .model()
                    .borrow();
                let node = model
                    .items()
                    .snapshot_nodes()
                    .into_iter()
                    .find(|id| {
                        model
                            .item(*id)
                            .itemdata()
                            .tree()
                            == row
                    })
                    .unwrap();
                let item = model.item(node);
                assert!(item.expanded(), "{kind:?} lost its expansion");
                assert!(item.tagged(), "{kind:?} lost its tag");
                drop(model);
                crate::server::pane_mode::reset_pane(core.server_borrow(), fixture.pane());
            }
        }

        /// Given two window rows and their pane children, when swapping up and down, then only sibling windows move.
        #[test]
        fn swap_keys_skip_children_and_stop_at_session_boundaries() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let mux = core.mux_borrow();
            let session = super::registered_session(core, b"swap-keys");
            let panes = [0, 1].map(|_| {
                let window = crate::server::window_lifecycle::create_window(core.server_borrow(), 40, 12, 0, 0);
                let pane = crate::server::pane_create::add_pane(
                    core.server_borrow(),
                    window,
                    None,
                    0,
                    Default::default(),
                );
                crate::server::layout_fix::init(core.server_borrow(), window, pane);
                pane
            });
            let windows = panes.map(|pane| {
                mux.with_registry(|registry| {
                    registry
                        .pane(pane)
                        .unwrap()
                        .window_key()
                        .unwrap()
                })
            });
            let links = [0, 1].map(|index| {
                crate::server::session_links::attach(core.server_borrow(), session, windows[index], index as i32)
                    .unwrap()
            });
            let target = mux.with_registry_mut(|registry| {
                registry
                    .session_mut(session)
                    .unwrap()
                    .set_current_key(Some(links[0]));
                ResolvedTarget {
                    session: Some(session),
                    winlink: Some(links[0]),
                    window: Some(windows[0]),
                    pane: Some(panes[0]),
                    ..ResolvedTarget::ZEROED
                }
            });
            assert!(crate::command::interaction::mode::entry::ModeEntry::new(core.command_borrow()).set_pane(
                panes[0],
                None,
                &WINDOW_TREE_MODE,
                None,
                Some(&target),
                None
            ));
            let mode = core
                .ui_borrow()
                .with_pane_ui(panes[0], |ui| {
                    ui.current_mode_id()
                        .unwrap()
                })
                .unwrap();
            let tree = Modes::new(core.ui_borrow())
                .with_mode(mode, |context| {
                    context
                        .state::<WindowTreeModeState>()
                        .borrow()
                        .tree
                        .clone()
                })
                .unwrap();
            let tag = ObjectTag::WinLink(links[0]);
            assert!(tree.set_current(tag));
            // When / Then
            for (key, expected) in [('K', windows[0]), ('J', windows[1]), ('J', windows[1]), ('K', windows[0])] {
                let mut key = Key::from_char(key);
                crate::command::interaction::mode::list::TreeInput::new(&tree).handle_key(
                    core.command_borrow(),
                    None,
                    &mut key,
                    None,
                    None,
                    None,
                );
                let first_window = mux.with_registry(|registry| {
                    registry
                        .winlink(links[0])
                        .unwrap()
                        .window_key()
                });
                assert_eq!(first_window, Some(expected), "swap key={key:?}");
            }
        }

        /// Given preview arrows at zero or later columns, when clicked, then only present arrows scroll.
        #[test]
        fn preview_arrow_boundaries_preserve_mouse_actions() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = super::registered_session(&core, b"tree-arrows");
            let tree = test_support::tree();
            let mut state = WindowTreeModeState {
                pane: tree.pane_handle(),
                tree: tree.clone(),
                format: BString::default(),
                key_format: BString::default(),
                command: BString::default(),
                squash_groups: false,
                hide_preview_this_pane: false,
                preview_is_info: false,
                prompt_flags: PromptFlags::empty(),
                fs: ResolvedTarget::ZEROED,
                r#type: WindowTreeItemKind::Pane,
                offset: 0,
                left: Some(0),
                right: Some(10),
                start: 0,
                end: 0,
                each: 1,
            };
            let row = WindowTreeItem {
                r#type: WindowTreeItemKind::Pane,
                session,
                winlink: None,
                pane: None,
            };
            // When / Then
            for (x, expected) in [(0, Key::from_char('<')), (1, Key::NONE), (10, Key::from_char('>'))] {
                assert_eq!(
                    crate::command::interaction::mode::tree::window_tree_mouse(
                        &state,
                        core.command_borrow(),
                        &tree,
                        Key::MOUSEDOWN1_PANE,
                        x,
                        &row
                    ),
                    expected,
                    "column {x}"
                );
            }
            state.left = None;
            state.right = None;
            assert_eq!(
                crate::command::interaction::mode::tree::window_tree_mouse(
                    &state,
                    core.command_borrow(),
                    &tree,
                    Key::MOUSEDOWN1_PANE,
                    0,
                    &row
                ),
                Key::NONE
            );
        }
    }

    #[test]
    fn tiny_screen_drops_arrows() {
        let columns = preview_columns(1, 1, true, true);
        assert!(!columns.left);
        assert!(!columns.right);
        assert_eq!(columns.each, 1);
    }

    #[test]
    fn arrows_are_dropped_before_the_gutter_is_subtracted() {
        // sx == 5 with both arrows: C clears the arrows (sx <= 6) and divides 5, not 5 - 6.
        let columns = preview_columns(5, 1, true, true);
        assert!(!columns.left);
        assert!(!columns.right);
        assert_eq!(columns.each, 5);
        assert_eq!(columns.remaining, 0);
    }

    #[test]
    fn both_arrows_keep_a_six_column_gutter_when_it_fits() {
        let columns = preview_columns(60, 2, true, true);
        assert!(columns.left);
        assert!(columns.right);
        assert_eq!(columns.each, 27);
        assert_eq!(columns.remaining, 0);
    }

    #[test]
    fn negative_scroll_is_applied_without_wrapping() {
        // total 20, sx 200 -> visible 8. current 10 is in the middle, start 6.
        // offset -2 stays in range. C's `start += (u32)offset` wraps to the same 4.
        let window = preview_window(200, 20, 10, -2);
        assert_eq!(window.offset, -2);
        assert_eq!(window.start, 4);
        assert_eq!(window.end, 12);
    }
}
