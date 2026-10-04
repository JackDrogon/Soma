use crate::app::core::CoreState;
use crate::command::cmd_find::FindFlags;
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_queue::QueueItemBatch;
use crate::config::options::{OptionOwner, OptionView, string as option_string};
pub use crate::format::FormatTree;
use crate::format::draw::{format_draw, format_trim_left, format_width};
use crate::format::{FormatFlags, FormatTag, format_true};
use crate::geometry::Point;
use crate::mux::model::{ClientKey, PaneKey, SessionKey, WinLinkKey};
use crate::mux::resize::WindowResizes;
pub use crate::mux::session::Session;

pub use crate::mux::window::Pane;
use crate::mux::window::{ModeCtx, ModeInitArgs, ModeKeyArgs, ModeStateScreen, WindowModeDescriptor};
use crate::terminal::grid::{Cell, CellAttributes, GRID_DEFAULT_CELL};
pub use crate::terminal::screen::Screen;
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::style::Align;
pub use crate::ui::menu::BoxLines;
use crate::ui::prompt::PromptFlags;
pub use crate::ui::prompt::{PromptKeyResult, PromptKind, PromptResult};
pub use crate::ui::sort::{SortCriteria, SortOrder};
use crate::ui::sort::{
    sort_get_panes_window, sort_get_sessions, sort_get_winlinks_session, sort_would_window_tree_swap,
};
use bstr::{BStr, BString};
use std::{
    ffi::{CStr, CString},
    ptr,
};

use crate::platform::bytes::{build_c_string, c_string_bytes};
use crate::platform::osdep_linux::osdep_get_name;
use crate::ui::mode_tree::{
    ModePane, ModeTree, TreeDraw, TreeItem, TreeMode, TreeNodeId, TreePromptSpec, object_tag,
};

pub use crate::config::key_string::Key;

pub struct WindowTreeModeState {
    pane: ModePane,
    tree: ModeTree,
    format: BString,
    key_format: BString,
    command: BString,
    squash_groups: bool,
    hide_preview_this_pane: bool,
    preview_is_info: bool,
    prompt_flags: PromptFlags,
    fs: FindState,
    r#type: WindowTreeItemKind,
    offset: i32,
    left: Option<u32>,
    right: Option<u32>,
    start: u32,
    end: u32,
    each: u32,
}

impl WindowTreeModeState {
    fn callback_snapshot(&self) -> Self {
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

    fn copy_preview_from(&mut self, snapshot: &Self) {
        self.offset = snapshot.offset;
        self.left = snapshot.left;
        self.right = snapshot.right;
        self.start = snapshot.start;
        self.end = snapshot.end;
        self.each = snapshot.each;
    }
}

impl ModeStateScreen for WindowTreeModeState {
    fn read_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R {
        self.tree
            .with_screen(read)
    }

    fn with_screen_slot<R>(&mut self, access: impl FnOnce(&mut Option<Box<Screen>>) -> R) -> R {
        self.tree
            .with_screen_slot(access)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowTreeItemKind {
    None,
    Session,
    Window,
    Pane,
}
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct WindowTreeItem {
    pub r#type: WindowTreeItemKind,
    pub(crate) session: SessionKey,
    pub winlink: Option<i32>,
    pub(crate) pane: Option<PaneKey>,
}
pub const WINDOW_TREE_DEFAULT_COMMAND: &CStr = c"switch-client -Zt '%%'";
pub const WINDOW_TREE_DEFAULT_FORMAT: &CStr =
    c"#{?pane_format,#{?pane_marked,#[fg=thememagenta],}#{?pane_floating_flag,#[underscore],}#{pane_current_command}#[fg=themelightgrey]#{pane_flags}#{?#{&&:#{pane_title},#{!=:#{pane_title},#{host_short}}},: \"#{pane_title}\",},window_format,#{?window_marked_flag,#[fg=thememagenta],}#{window_name}#[fg=themelightgrey]#{window_flags}#{?#{&&:#{==:#{window_panes},1},#{&&:#{pane_title},#{!=:#{pane_title},#{host_short}}}},: \"#{pane_title}\",},#[fg=themelightgrey]#{session_windows} windows#{?session_grouped, (group #{session_group}: #{session_group_list}),}#{?session_attached, (attached),}}";
pub const WINDOW_TREE_DEFAULT_KEY_FORMAT: &CStr =
    c"#{?#{e|<:#{line},10},#{line},#{e|<:#{line},36},M-#{a:#{e|+:97,#{e|-:#{line},10}}}}";
const WINDOW_TREE_MENU_ITEMS: [(&[u8], Key); 12] = [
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
pub static WINDOW_TREE_MODE: WindowModeDescriptor = {
    let mut descriptor = WindowModeDescriptor::native(
        c"tree-mode",
        Some(WINDOW_TREE_DEFAULT_FORMAT),
        crate::ui::window_panes::WindowPanesFlags::empty(),
        window_tree_init,
        window_tree_mode_teardown,
    );
    descriptor.resize = Some(window_tree_mode_resize);
    descriptor.update = Some(window_tree_mode_update);
    descriptor.key = Some(window_tree_mode_key);
    descriptor
};
static WINDOW_TREE_ORDER_SEQUENCE: [SortOrder; 5] = [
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
impl WindowTreeItem {
    fn resolve(&self, core: &CoreState) -> Option<FindState> {
        core.with_registry(|registry| {
            let session = registry.session(self.session)?;
            if !registry
                .session_records()
                .is_alive(self.session)
            {
                return None;
            }
            // Window rows follow the index even if commands replaced its winlink.
            let link_key = match self.winlink {
                Some(index) => session.winlink_at_index(index)?,
                None => session.current_key()?,
            };
            let link = registry.winlink(link_key)?;
            let window = registry.window_storage(link.window_key()?)?;
            let pane_key = match self.pane {
                Some(key)
                    if window
                        .pane_keys()
                        .any(|candidate| candidate == key) =>
                {
                    Some(key)
                }
                Some(_) => return None,
                None => window.active_key(),
            };
            let mut target = FindState::default();
            target.set_session(Some(session));
            target.set_winlink(Some(link));
            target.set_window(Some(window));
            target.set_pane(pane_key.and_then(|key| registry.pane(key)));
            target.set_index(Some(link.index()));
            Some(target)
        })
    }
}

impl WindowTreeModeState {
    fn row_format<'core>(
        &self,
        core: &'core CoreState,
        item: &WindowTreeItem,
        target: &FindState,
    ) -> Box<FormatTree<'core>> {
        let tag = core.with_registry(|registry| {
            let Some(pane) = target.pane_in(registry) else {
                return FormatTag::None;
            };
            FormatTag::Pane(pane.id())
        });
        let mut formats = FormatTree::new(core, None, None, tag, FormatFlags::empty());
        let link = if item.r#type == WindowTreeItemKind::Session {
            None
        } else {
            target.winlink_key()
        };
        let pane = if item.r#type == WindowTreeItemKind::Pane {
            target.pane_key()
        } else {
            None
        };
        formats.defaults_by_key(None, target.session_key(), link, pane);
        formats
    }

    fn build_pane(&self, core: &CoreState, item: WindowTreeItem, tree: &ModeTree, parent: TreeNodeId) {
        let Some(target) = item.resolve(core) else { return };
        let window_key = target
            .window_key()
            .expect("pane row window");
        let base = core
            .options(OptionOwner::Window(window_key))
            .number(b"pane-base-index") as u32;
        let index = core.with_registry(|registry| {
            let window = target.window_in(registry)?;
            window.pane_index(item.pane?, base)
        });
        let Some(index) = index else { return };
        let mut formats = self.row_format(core, &item, &target);
        let text = formats.expand(&self.format);
        let name = index.to_string();
        let node = tree.add(
            Some(parent),
            TreeItem::Tree(item),
            core.with_registry(|registry| {
                let pane = target.pane_in(registry);
                pane.map_or(0, object_tag)
            }),
            name.as_bytes(),
            Some(&text),
            true,
        );
        tree.align(node, Align::Right);
    }

    fn build_window(
        &self,
        core: &CoreState,
        link: WinLinkKey,
        tree: &ModeTree,
        sort: &mut SortCriteria,
        parent: TreeNodeId,
        filter: Option<&BStr>,
    ) -> bool {
        let row = core.with_registry(|registry| {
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
        let Some(target) = item.resolve(core) else { return false };
        let mut formats = self.row_format(core, &item, &target);
        let text = formats.expand(&self.format);
        let name = index.to_string();
        let expanded = !matches!(self.r#type, WindowTreeItemKind::Session | WindowTreeItemKind::Window);
        let node = tree.add(
            Some(parent),
            TreeItem::Tree(item),
            core.with_registry(|registry| {
                let winlink = target.winlink_in(registry);
                winlink.map_or(0, object_tag)
            }),
            name.as_bytes(),
            Some(&text),
            expanded,
        );
        tree.align(node, Align::Right);
        let panes = sort_get_panes_window(
            core,
            target
                .window_key()
                .expect("resolved window"),
            sort,
        );
        let mut found = false;
        for key in panes {
            let pane_item = WindowTreeItem {
                r#type: WindowTreeItemKind::Pane,
                pane: Some(key),
                ..item
            };
            let Some(target) = pane_item.resolve(core) else {
                continue;
            };
            if let Some(filter) = filter {
                let mut formats = FormatTree::new(core, None, None, FormatTag::None, FormatFlags::empty());
                formats.defaults_by_key(None, target.session_key(), target.winlink_key(), target.pane_key());
                let expanded = formats.expand(filter);
                if !format_true(&expanded) {
                    continue;
                }
            }
            found = true;
            if !self.hide_preview_this_pane
                || target.pane_key()
                    != self
                        .pane
                        .key()
            {
                self.build_pane(core, pane_item, tree, node);
            }
        }
        if !found {
            tree.remove(node);
        }
        found
    }

    fn build_session(
        &self,
        core: &CoreState,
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
        let Some(target) = item.resolve(core) else { return };
        let name = core.with_registry(|registry| {
            BString::from(
                registry
                    .session(session)
                    .expect("row session")
                    .name(),
            )
        });
        let mut formats = self.row_format(core, &item, &target);
        let text = formats.expand(&self.format);
        let node = tree.add(
            None,
            TreeItem::Tree(item),
            core.with_registry(|registry| {
                let session = target.session_in(registry);
                session.map_or(0, object_tag)
            }),
            &name,
            Some(&text),
            self.r#type != WindowTreeItemKind::Session,
        );
        let links = sort_get_winlinks_session(core, session, sort);
        let mut found = false;
        for link in links {
            found |= self.build_window(core, link, tree, sort, node, filter);
        }
        if !found {
            tree.remove(node);
        }
    }

    fn build_rows(
        &self,
        core: &CoreState,
        tree: &ModeTree,
        sort: &mut SortCriteria,
        tag: &mut u64,
        filter: Option<&BStr>,
    ) {
        let sessions = sort_get_sessions(core, sort);
        if sessions.is_empty() {
            return;
        }
        let target_session = self
            .fs
            .session_key();
        let current_group = core.with_registry(|registry| {
            target_session.and_then(|key| {
                registry
                    .session_records()
                    .group_for(key)
            })
        });
        for key in sessions {
            let show = core.with_registry(|registry| {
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
                self.build_session(core, key, tree, sort, filter);
            }
        }
        let target = &self.fs;
        *tag = core.with_registry(|registry| {
            let mut tag_kind = self.r#type;
            // A sole pane is represented by its window row.
            if tag_kind == WindowTreeItemKind::Pane
                && let Some(window) = target.window_in(registry)
                && window
                    .pane_keys()
                    .count()
                    == 1
            {
                tag_kind = WindowTreeItemKind::Window;
            }
            match tag_kind {
                WindowTreeItemKind::Session => target
                    .session_in(registry)
                    .map_or(0, object_tag),
                WindowTreeItemKind::Window => target
                    .winlink_in(registry)
                    .map_or(0, object_tag),
                WindowTreeItemKind::Pane => target
                    .pane_in(registry)
                    .map_or(0, object_tag),
                WindowTreeItemKind::None => *tag,
            }
        });
    }
}
/// One row of choose-tree preview boxes after arrow gutters are applied.
struct PreviewColumns {
    left: bool,
    right: bool,
    each: u32,
    remaining: u32,
}

/// Visible slice of preview boxes, after the signed scroll offset is applied.
struct PreviewWindow {
    start: u32,
    end: u32,
    offset: i32,
}

/// How many boxes fit, and where the signed scroll lands.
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

fn window_tree_draw_label(
    ctx: &mut ScreenWriter<'_>,
    position: Point,
    sx: u32,
    sy: u32,
    border_gc: &Cell,
    label_gc: &Cell,
    label: &[u8],
) {
    let Point {
        x: px,
        y: py,
    } = position;
    let utf8 = ctx
        .core()
        .utf8();
    let mut width = format_width(utf8, label);
    if sx < 5 || sy < 3 {
        return;
    }
    let label_limit = sx - 4;
    let trimmed = (width > label_limit).then(|| format_trim_left(utf8, label, label_limit));
    let label = match &trimmed {
        Some(trimmed) => trimmed.as_slice(),
        None => label,
    };
    width = format_width(utf8, label);
    if width == 0 {
        return;
    }
    let ox = (sx - width).div_ceil(2);
    let oy = sy.div_ceil(2);
    ctx.cursor_move(Some(px + ox - 2), Some(py + oy - 1), false);
    ctx.draw_box(width + 4, 3, BoxLines::BOX_LINES_DEFAULT, Some(border_gc), None);
    ctx.cursor_move(Some(px + ox - 1), Some(py + oy), false);
    ctx.clear_character(width + 2, border_gc.background);
    ctx.cursor_move(Some(px + ox), Some(py + oy), false);
    format_draw(ctx, label_gc, width, label, None, false);
}
fn preview_border_cell(gc: &mut Cell, options: OptionView<'_>, tree: Option<&mut FormatTree>) {
    *gc = GRID_DEFAULT_CELL;
    gc.apply_style(options, b"tree-mode-border-style", tree);
}
impl WindowTreeModeState {
    fn draw_session(&mut self, core: &CoreState, target: &FindState, draw: &mut TreeDraw<'_>, sx: u32, sy: u32) {
        let session_key = target
            .session_key()
            .expect("session preview target");
        let cursor = draw.cursor();
        let (cx, cy) = (cursor.x, cursor.y);
        let mut gc: Cell = Cell::default();
        let (total, current) = core.with_registry(|registry| {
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
        let left = columns.left;
        let right = columns.right;
        let each = columns.each;
        let remaining = columns.remaining;
        let mode_window_key = core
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
        preview_border_cell(&mut gc, core.options(OptionOwner::Window(mode_window_key)), None);
        draw.write(core, |ctx| {
            if left {
                self.left = Some(cx + 2);
                ctx.cursor_move(Some(cx + 2), Some(cy), false);
                ctx.vline(sy, false, false, Some(&gc));
                ctx.cursor_move(Some(cx), Some(cy + sy / 2), false);
                ctx.puts(&gc, |out| out.bytes(b"<"));
            } else {
                self.left = None;
            }
            if right {
                // `right` is set only when `sx > 3`, so the gutter fits.
                self.right = Some(cx + (sx - 3));
                ctx.cursor_move(Some(cx + (sx - 3)), Some(cy), false);
                ctx.vline(sy, false, false, Some(&gc));
                ctx.cursor_move(Some(cx + (sx - 1)), Some(cy + sy / 2), false);
                ctx.puts(&gc, |out| out.bytes(b">"));
            } else {
                self.right = None;
            }
        });
        self.start = start;
        self.end = end;
        self.each = each;
        let mut r#loop = 0;
        let mut i = r#loop;
        let mut next = core.with_registry(|registry| {
            registry
                .session(session_key)
                .and_then(|session| {
                    session
                        .winlink_keys()
                        .next()
                })
        });
        while let Some(link_key) = next {
            let index = core.with_registry(|registry| {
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
                let preview_target = WindowTreeItem {
                    r#type: WindowTreeItemKind::Window,
                    session: session_key,
                    winlink: Some(index),
                    pane: None,
                }
                .resolve(core)
                .expect("preview window");
                let window_key = preview_target
                    .window_key()
                    .expect("preview window key");
                let window_id = core.with_registry(|registry| {
                    registry
                        .window(window_key)
                        .expect("preview window")
                        .id()
                });
                let mut ft =
                    FormatTree::new(core, None, None, FormatTag::Window(window_id), FormatFlags::empty());
                ft.defaults_by_key(None, Some(session_key), Some(link_key), None);
                let option_view = core.options(OptionOwner::Window(window_key));
                preview_border_cell(&mut gc, option_view, Some(&mut ft));
                let mut label_gc = GRID_DEFAULT_CELL;
                label_gc.apply_style(option_view, b"tree-mode-preview-style", Some(&mut ft));
                label_gc.background = gc.background;
                let offset = if left { 3 + i * each } else { i * each };
                // `each >= 1` and `end >= 1` after `preview_columns` returns.
                let width = if r#loop == end - 1 { each + remaining } else { each - 1 };
                draw.write(core, |ctx| ctx.cursor_move(Some(cx + offset), Some(cy), false));
                // This mode writer only copies offscreen grid cells; it cannot emit to a pane or TTY.
                core.with_registry(|registry| {
                    let pane = registry
                        .pane(
                            preview_target
                                .pane_key()
                                .expect("preview pane"),
                        )
                        .expect("preview pane");
                    draw.write(core, |ctx| ctx.preview_rows(pane.base(), width, Some(sy)));
                });
                let format = option_string(core, OptionOwner::Window(window_key), b"tree-mode-preview-format");
                if !format.is_empty() {
                    let label = ft.expand(&format);
                    if !label.is_empty() {
                        draw.write(core, |ctx| {
                            window_tree_draw_label(
                                ctx,
                                Point {
                                    x: cx + offset,
                                    y: cy,
                                },
                                width,
                                sy,
                                &gc,
                                &label_gc,
                                &label,
                            );
                        });
                    }
                }
                if r#loop != end - 1 {
                    draw.write(core, |ctx| {
                        ctx.cursor_move(Some(cx + offset + width), Some(cy), false);
                        ctx.vline(sy, false, false, Some(&gc));
                    });
                }
                r#loop += 1;
                i += 1;
            }
            next = core.with_registry(|registry| {
                registry
                    .session(session_key)
                    .and_then(|session| session.next_winlink_key(index))
            });
        }
    }
}
impl WindowTreeModeState {
    fn draw_window(&mut self, core: &CoreState, target: &FindState, draw: &mut TreeDraw<'_>, sx: u32, sy: u32) {
        let window_key = target
            .window_key()
            .expect("window preview target");
        let cursor = draw.cursor();
        let (cx, cy) = (cursor.x, cursor.y);
        let mut gc: Cell = Cell::default();
        let mut total = core.with_registry(|registry| {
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
        let mode_window_key = core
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
            return;
        }
        let current = core.with_registry(|registry| {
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
        let window = preview_window(sx, total, current, self.offset);
        self.offset = window.offset;
        let start = window.start;
        let end = window.end;
        let columns = preview_columns(sx, end - start, start != 0, end != total);
        let left = columns.left;
        let right = columns.right;
        let each = columns.each;
        let remaining = columns.remaining;
        preview_border_cell(&mut gc, core.options(OptionOwner::Window(mode_window_key)), None);
        draw.write(core, |ctx| {
            if left {
                self.left = Some(cx + 2);
                ctx.cursor_move(Some(cx + 2), Some(cy), false);
                ctx.vline(sy, false, false, Some(&gc));
                ctx.cursor_move(Some(cx), Some(cy + sy / 2), false);
                ctx.puts(&gc, |out| out.bytes(b"<"));
            } else {
                self.left = None;
            }
            if right {
                // `right` is set only when `sx > 3`, so the gutter fits.
                self.right = Some(cx + (sx - 3));
                ctx.cursor_move(Some(cx + (sx - 3)), Some(cy), false);
                ctx.vline(sy, false, false, Some(&gc));
                ctx.cursor_move(Some(cx + (sx - 1)), Some(cy + sy / 2), false);
                ctx.puts(&gc, |out| out.bytes(b">"));
            } else {
                self.right = None;
            }
        });
        self.start = start;
        self.end = end;
        self.each = each;
        let mut r#loop = 0;
        let mut i = r#loop;
        let mut next = core.with_registry(|registry| {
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
                    let pane_item = WindowTreeItem {
                        r#type: WindowTreeItemKind::Pane,
                        session: target
                            .session_key()
                            .expect("preview session"),
                        winlink: target.index(),
                        pane: Some(pane_key),
                    };
                    let Some(pane_target) = pane_item.resolve(core) else {
                        break;
                    };
                    let pane_id = core.with_registry(|registry| {
                        registry
                            .pane(pane_key)
                            .expect("preview pane")
                            .id()
                    });
                    let mut ft =
                        FormatTree::new(core, None, None, FormatTag::Pane(pane_id), FormatFlags::empty());
                    ft.defaults_by_key(None, target.session_key(), target.winlink_key(), Some(pane_key));
                    let option_view = core.options(OptionOwner::Pane(pane_key));
                    preview_border_cell(&mut gc, option_view, Some(&mut ft));
                    let mut label_gc = GRID_DEFAULT_CELL;
                    label_gc.apply_style(option_view, b"tree-mode-preview-style", Some(&mut ft));
                    label_gc.background = gc.background;
                    let offset = if left { 3 + i * each } else { i * each };
                    // `each >= 1` and `end >= 1` after `preview_columns` returns.
                    let width = if r#loop == end - 1 { each + remaining } else { each - 1 };
                    draw.write(core, |ctx| ctx.cursor_move(Some(cx + offset), Some(cy), false));
                    // Format expansion ended before this pure offscreen grid copy re-resolves the pane.
                    core.with_registry(|registry| {
                        if let Some(pane) = registry.pane(
                            pane_target
                                .pane_key()
                                .expect("preview pane"),
                        ) {
                            draw.write(core, |ctx| ctx.preview_rows(pane.base(), width, Some(sy)));
                        }
                    });
                    let format = option_string(core, OptionOwner::Pane(pane_key), b"tree-mode-preview-format");
                    if !format.is_empty() {
                        let label = ft.expand(&format);
                        if !label.is_empty() {
                            draw.write(core, |ctx| {
                                window_tree_draw_label(
                                    ctx,
                                    Point {
                                        x: cx + offset,
                                        y: cy,
                                    },
                                    width,
                                    sy,
                                    &gc,
                                    &label_gc,
                                    &label,
                                );
                            });
                        }
                    }
                    if r#loop != end - 1 {
                        draw.write(core, |ctx| {
                            ctx.cursor_move(Some(cx + offset + width), Some(cy), false);
                            ctx.vline(sy, false, false, Some(&gc));
                        });
                    }
                    r#loop += 1;
                    i += 1;
                }
            }
            next = core.with_registry(|registry| {
                let window = registry.window(window_key)?;
                window.ordered_pane_neighbor(window.panes(), pane_key, true)
            });
        }
    }
}
impl WindowTreeModeState {
    fn draw_info(&self, core: &CoreState, item: &WindowTreeItem, draw: &mut TreeDraw<'_>, sx: u32, sy: u32) {
        let Some(target) = item.resolve(core) else { return };
        if target
            .pane_key()
            .is_none()
        {
            return;
        }
        let cursor = draw.cursor();
        let (cx, cy) = (cursor.x, cursor.y);
        let mut gc = GRID_DEFAULT_CELL;
        let mut i = 0;
        let mut groups: smallvec::SmallVec<[&[&[u8]]; 3]> = smallvec::SmallVec::new();
        if item.r#type == WindowTreeItemKind::Pane {
            groups.push(&WINDOW_TREE_PANE_INFO_LINES);
        }
        if item.r#type == WindowTreeItemKind::Pane || item.r#type == WindowTreeItemKind::Window {
            groups.push(&WINDOW_TREE_WINDOW_INFO_LINES);
        }
        groups.push(&WINDOW_TREE_SESSION_INFO_LINES);
        let mode_window = core.with_registry(|registry| {
            registry
                .pane(
                    self.pane
                        .key()
                        .expect("tree pane"),
                )
                .and_then(Pane::window_key)
                .expect("tree window")
        });
        let options = core.options(OptionOwner::Window(mode_window));
        let mut ft = FormatTree::new(core, None, None, FormatTag::None, FormatFlags::empty());
        ft.defaults_by_key(None, target.session_key(), target.winlink_key(), target.pane_key());
        for (group_index, lines) in groups
            .iter()
            .enumerate()
        {
            if group_index != 0 {
                if i == sy {
                    break;
                }
                preview_border_cell(&mut gc, options, None);
                draw.write(core, |ctx| {
                    ctx.cursor_move(Some(cx), Some(cy + i), false);
                    ctx.hline(sx, false, false, BoxLines::BOX_LINES_DEFAULT, Some(&gc));
                    if sx > 14 {
                        gc.attributes
                            .insert(CellAttributes::CHARSET);
                        ctx.cursor_move(Some(cx + 14), Some(cy + i), false);
                        ctx.put_char(&gc, b'n');
                    }
                });
                i += 1;
            }
            for format in *lines {
                if i == sy {
                    break;
                }
                let expanded = ft.expand(format);
                draw.write(core, |ctx| {
                    ctx.cursor_move(Some(cx), Some(cy + i), false);
                    format_draw(ctx, &GRID_DEFAULT_CELL, sx, &expanded, None, false);
                });
                i += 1;
            }
            if i == sy {
                break;
            }
        }
        if sx > 14 && i < sy {
            preview_border_cell(&mut gc, options, None);
            draw.write(core, |ctx| {
                ctx.cursor_move(Some(cx + 14), Some(cy + i), false);
                ctx.vline(sy - i, false, false, Some(&gc));
            });
        }
    }
}
impl WindowTreeModeState {
    fn draw_item(&mut self, core: &CoreState, item: &WindowTreeItem, draw: &mut TreeDraw<'_>, sx: u32, sy: u32) {
        let target = item
            .resolve(core)
            .unwrap_or_default();
        let Some(pane_key) = target.pane_key() else { return };
        if self.preview_is_info {
            self.draw_info(core, item, draw, sx, sy);
            return;
        }
        match item.r#type {
            WindowTreeItemKind::Session => {
                self.draw_session(core, &target, draw, sx, sy);
            }
            WindowTreeItemKind::Window => {
                self.draw_window(core, &target, draw, sx, sy);
            }
            WindowTreeItemKind::Pane => {
                if !self.hide_preview_this_pane
                    || Some(pane_key)
                        != self
                            .pane
                            .key()
                {
                    core.with_registry(|registry| {
                        let pane = registry
                            .pane(pane_key)
                            .expect("preview pane");
                        draw.write(core, |ctx| ctx.preview_rows(pane.base(), sx, Some(sy)));
                    });
                }
            }
            WindowTreeItemKind::None => {}
        };
    }
}
impl WindowTreeItem {
    fn search(&self, core: &CoreState, pattern: &[u8], ignore_case: bool) -> bool {
        let Some(target) = self.resolve(core) else { return false };
        let pattern = c_string_bytes(pattern);
        let matches =
            |name: &[u8]| crate::ui::mode_tree::literal_matches(c_string_bytes(name), pattern, ignore_case);
        match self.r#type {
            WindowTreeItemKind::None => false,
            WindowTreeItemKind::Session => core.with_registry(|registry| {
                registry
                    .session(self.session)
                    .is_some_and(|session| matches(session.name()))
            }),
            WindowTreeItemKind::Window => core.with_registry(|registry| {
                target
                    .window_key()
                    .and_then(|key| registry.window(key))
                    .is_some_and(|window| matches(window.name()))
            }),
            WindowTreeItemKind::Pane => {
                let name = core.with_registry(|registry| {
                    let pane = registry.pane(target.pane_key()?)?;
                    // No callback runs during this OS query, so the borrowed PTY remains live.
                    osdep_get_name(pane.descriptor(), pane.tty())
                });
                let Some(name) = name else { return false };
                !name.is_empty() && matches(&name)
            }
        }
    }
}
impl WindowTreeModeState {
    fn key_for_item(&self, core: &CoreState, item: &WindowTreeItem, line: u32) -> Key {
        let target = item
            .resolve(core)
            .unwrap_or_default();
        let mut formats = FormatTree::new(core, None, None, FormatTag::None, FormatFlags::empty());
        let link = if item.r#type == WindowTreeItemKind::Session {
            None
        } else {
            target.winlink_key()
        };
        let pane = if item.r#type == WindowTreeItemKind::Pane {
            target.pane_key()
        } else {
            None
        };
        formats.defaults_by_key(None, target.session_key(), link, pane);
        formats.add(b"line", |message| write!(message, "{line}"));
        let expanded = formats.expand(&self.key_format);
        Key::from_name(core.utf8(), &expanded).unwrap_or(Key::UNKNOWN)
    }
}
impl WindowTreeItem {
    fn swap_with(&self, core: &CoreState, other: &Self, sort_crit: &mut SortCriteria) -> bool {
        if self.r#type != other.r#type || self.r#type != WindowTreeItemKind::Window {
            return false;
        }
        let current = self
            .resolve(core)
            .unwrap_or_default();
        let other_target = other
            .resolve(core)
            .unwrap_or_default();
        let (Some(session_key), Some(current_link), Some(other_session), Some(other_link)) = (
            current.session_key(),
            current.winlink_key(),
            other_target.session_key(),
            other_target.winlink_key(),
        ) else {
            return false;
        };
        if session_key != other_session {
            return false;
        }
        if sort_would_window_tree_swap(core, sort_crit, current_link, other_link) != 0 {
            return false;
        }
        core.with_registry_mut(|registry| {
            registry
                .winlinks_mut()
                .swap_link_windows(other_link, current_link);
        });
        let selected = core.with_registry(|registry| {
            registry
                .session(session_key)
                .and_then(Session::current_key)
        });
        if selected == Some(current_link) {
            core.sessions()
                .set_current(session_key, Some(other_link));
        } else if selected == Some(other_link) {
            core.sessions()
                .set_current(session_key, Some(current_link));
        }
        core.session_groups()
            .synchronize_from(session_key);
        crate::app::server_actions::ServerActions::new(core).redraw_session_group(session_key);
        WindowResizes::new(core).recalculate_all(false);
        true
    }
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
fn window_tree_init(context: &mut ModeCtx<'_>, init: ModeInitArgs<'_>) -> bool {
    let target = init
        .target
        .expect("tree mode requires a command target");
    let arguments = init
        .arguments
        .as_deref();
    let tree = ModeTree::for_mode::<WindowTreeModeState>(context, arguments, &WINDOW_TREE_MENU_ITEMS);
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
        fs: FindState::default(),
        r#type: WindowTreeItemKind::None,
        offset: 0,
        left: Some(0),
        right: Some(0),
        start: 0,
        end: 0,
        each: 0,
    };
    let data = &mut state;
    if arguments.is_some_and(|arguments| arguments.flag_count(b's') != 0) {
        data.r#type = WindowTreeItemKind::Session;
    } else if arguments.is_some_and(|arguments| arguments.flag_count(b'w') != 0) {
        data.r#type = WindowTreeItemKind::Window;
    } else {
        data.r#type = WindowTreeItemKind::Pane;
    }
    data.fs = *target;
    data.format = match arguments.and_then(|arguments| arguments.get(b'F')) {
        Some(format) => BString::from(format),
        None => BString::from(WINDOW_TREE_DEFAULT_FORMAT.to_bytes()),
    };
    data.key_format = match arguments.and_then(|arguments| arguments.get(b'K')) {
        Some(format) => BString::from(format),
        None => BString::from(WINDOW_TREE_DEFAULT_KEY_FORMAT.to_bytes()),
    };
    data.command = match arguments.and_then(|arguments| arguments.string(0)) {
        Some(command) => BString::from(command),
        None => BString::from(WINDOW_TREE_DEFAULT_COMMAND.to_bytes()),
    };
    data.squash_groups = !arguments.is_some_and(|arguments| arguments.flag_count(b'G') != 0);
    data.hide_preview_this_pane = arguments.is_some_and(|arguments| arguments.flag_count(b'h') != 0);
    if arguments.is_some_and(|arguments| arguments.flag_count(b'y') != 0) {
        data.prompt_flags = PromptFlags::ACCEPT;
    }
    let state = context.install_state(state, false);
    tree.zoom(context.core(), arguments);
    tree.set_view_name(b"preview");
    tree.rebuild(context.core());
    tree.draw(context.core());
    state
        .borrow_mut()
        .r#type = WindowTreeItemKind::None;
    true
}

impl TreeMode for WindowTreeModeState {
    fn has_preview() -> bool {
        true
    }

    fn has_swap() -> bool {
        true
    }

    fn build(
        context: &mut ModeCtx<'_>,
        tree: &ModeTree,
        sort: &mut SortCriteria,
        tag: &mut u64,
        filter: Option<&BStr>,
    ) {
        let state = context.state::<WindowTreeModeState>();
        let snapshot = state
            .borrow()
            .callback_snapshot();
        snapshot.build_rows(context.core(), tree, sort, tag, filter);
    }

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
        snapshot.draw_item(context.core(), &item, draw, width, height);
        state
            .borrow_mut()
            .copy_preview_from(&snapshot);
    }

    fn search(
        context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        item: TreeItem,
        text: &BStr,
        icase: i32,
    ) -> Option<i32> {
        let item = item.tree();
        Some(i32::from(item.search(context.core(), text, icase != 0)))
    }

    fn key(context: &mut ModeCtx<'_>, _tree: &ModeTree, item: TreeItem, line: u32) -> Option<Key> {
        let state = context.state::<WindowTreeModeState>();
        let snapshot = state
            .borrow()
            .callback_snapshot();
        let item = item.tree();
        Some(snapshot.key_for_item(context.core(), &item, line))
    }

    fn swap(
        context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        current: TreeItem,
        other: TreeItem,
        sort: &mut SortCriteria,
    ) -> Option<i32> {
        let current = current.tree();
        let other = other.tree();
        Some(i32::from(current.swap_with(context.core(), &other, sort)))
    }

    fn sort(_context: &mut ModeCtx<'_>, _tree: &ModeTree, sort: &mut SortCriteria) {
        sort.set_order_sequence(&WINDOW_TREE_ORDER_SEQUENCE);
    }

    fn help(_context: &mut ModeCtx<'_>, _tree: &ModeTree) -> Option<crate::ui::mode_tree::ModeTreeHelp> {
        Some(crate::ui::mode_tree::ModeTreeHelp {
            width: 51,
            item: b"item",
            lines: &WINDOW_TREE_HELP_LINES,
        })
    }
}
fn window_tree_mode_teardown(context: &mut ModeCtx<'_>, _args: ()) {
    let tree = context
        .state::<WindowTreeModeState>()
        .borrow()
        .tree
        .clone();
    tree.close(context.core());
}

fn window_tree_mode_resize(context: &mut ModeCtx<'_>, (sx, sy): (u32, u32)) {
    let tree = context
        .state::<WindowTreeModeState>()
        .borrow()
        .tree
        .clone();
    tree.resize(context.core(), sx, sy);
}

fn window_tree_mode_update(context: &mut ModeCtx<'_>, _args: ()) {
    let state = context.state::<WindowTreeModeState>();
    let tree = state
        .borrow()
        .tree
        .clone();
    tree.rebuild(context.core());
    tree.draw(context.core());
    tree.mark_redraw(context.core());
}

impl WindowTreeItem {
    fn target(&self, core: &CoreState, target_state: &mut FindState) -> Option<CString> {
        target_state.clear(FindFlags::empty());
        let target = self.resolve(core)?;
        let (name, id) = core.with_registry(|registry| {
            let session = registry.session(self.session)?;
            let id = target
                .pane_key()
                .and_then(|key| registry.pane(key))
                .map(|pane| {
                    pane.id()
                        .get()
                });
            Some((BString::from(session.name()), id))
        })?;
        let index = target
            .index()
            .expect("resolved rows carry their link index");
        let value = match self.r#type {
            WindowTreeItemKind::Session => build_c_string(|value| {
                value.bytes(b"=");
                value.bytes(&name);
                value.bytes(b":");
            }),
            WindowTreeItemKind::Window => build_c_string(|value| {
                value.bytes(b"=");
                value.bytes(&name);
                write!(value, ":{index}.");
            }),
            WindowTreeItemKind::Pane => {
                let id = id?;
                build_c_string(|value| {
                    value.bytes(b"=");
                    value.bytes(&name);
                    write!(value, ":{index}.%{id}");
                })
            }
            WindowTreeItemKind::None => return None,
        };
        *target_state = target;
        Some(value)
    }
}
fn window_tree_append_refresh(context: &mut ModeCtx<'_>, tree: &ModeTree, client: Option<ClientKey>) {
    let core = context.core();
    let tree = tree.clone();
    let callback = QueueItemBatch::callback(b"window_tree_command_done", move |_item, io| {
        tree.refresh_if_live(io.core());
        Ok(crate::command::cmd::CmdFlow::Normal)
    });
    core.command_queues()
        .append(client, callback);
}

fn window_tree_command_callback(
    context: &mut ModeCtx<'_>,
    tree: &ModeTree,
    client: Option<ClientKey>,
    input: &[u8],
    _key: PromptKeyResult,
) -> PromptResult {
    if input.is_empty() {
        return PromptResult::PROMPT_CLOSE;
    }
    let template = input;
    let core = context.core();
    tree.each_tagged(
        |item| {
            let item = item.tree();
            let mut target = FindState::default();
            let name = item.target(core, &mut target);
            if let Some(name) = name.as_ref() {
                ModeTree::run_command(core, client, Some(&target), template, name.as_bytes());
            }
        },
        true,
    );
    window_tree_append_refresh(context, tree, client);
    PromptResult::PROMPT_CLOSE
}
impl WindowTreeItem {
    /// Kills the currently resolved row target, so stale indices never affect another window.
    fn kill(&self, core: &CoreState) {
        let Some(target) = self.resolve(core) else { return };
        let actions = crate::app::server_actions::ServerActions::new(core);
        match self.r#type {
            WindowTreeItemKind::Session => {
                if let Some(key) = target.session_key() {
                    actions.move_session_clients(key);
                    core.sessions()
                        .destroy(key, true, "window_tree_kill_each");
                }
            }
            WindowTreeItemKind::Window => {
                if let Some(key) = target.window_key() {
                    actions.kill_window(key, false);
                }
            }
            WindowTreeItemKind::Pane => {
                if let Some(key) = target.pane_key() {
                    actions.kill_pane(key);
                }
            }
            WindowTreeItemKind::None => {}
        }
    }
}
fn window_tree_kill_current_callback(
    context: &mut ModeCtx<'_>,
    tree: &ModeTree,
    client: Option<ClientKey>,
    input: &[u8],
    _key: PromptKeyResult,
) -> PromptResult {
    if !input.eq_ignore_ascii_case(b"y") {
        return PromptResult::PROMPT_CLOSE;
    }
    let item = tree
        .current_item()
        .tree();
    item.kill(context.core());
    crate::app::server_actions::ServerActions::new(context.core()).renumber_all();
    window_tree_append_refresh(context, tree, client);
    PromptResult::PROMPT_CLOSE
}
fn window_tree_kill_tagged_callback(
    context: &mut ModeCtx<'_>,
    tree: &ModeTree,
    client: Option<ClientKey>,
    input: &[u8],
    _key: PromptKeyResult,
) -> PromptResult {
    if !input.eq_ignore_ascii_case(b"y") {
        return PromptResult::PROMPT_CLOSE;
    }
    let core = context.core();
    tree.each_tagged(
        |item| {
            let item = item.tree();
            item.kill(core)
        },
        true,
    );
    crate::app::server_actions::ServerActions::new(core).renumber_all();
    window_tree_append_refresh(context, tree, client);
    PromptResult::PROMPT_CLOSE
}

#[derive(Clone, Copy)]
enum WindowTreePromptAction {
    Command,
    KillCurrent,
    KillTagged,
}

fn window_tree_prompt_callback(
    action: WindowTreePromptAction,
    context: &mut ModeCtx<'_>,
    tree: &ModeTree,
    client: Option<ClientKey>,
    input: Option<&[u8]>,
    key: PromptKeyResult,
) -> PromptResult {
    let input = input.unwrap_or(b"");
    match action {
        WindowTreePromptAction::Command => window_tree_command_callback(context, tree, client, input, key),
        WindowTreePromptAction::KillCurrent => {
            window_tree_kill_current_callback(context, tree, client, input, key)
        }
        WindowTreePromptAction::KillTagged => {
            window_tree_kill_tagged_callback(context, tree, client, input, key)
        }
    }
}

impl WindowTreeModeState {
    fn mouse(&self, core: &CoreState, tree: &ModeTree, key: Key, mut x: u32, item: &WindowTreeItem) -> Key {
        if key != Key::MOUSEDOWN1_PANE {
            return Key::NONE;
        }
        if self
            .left
            .is_some_and(|left| x <= left)
        {
            return Key::from_char('<');
        }
        if self
            .right
            .is_some_and(|right| x >= right)
        {
            return Key::from_char('>');
        }
        if let Some(left) = self.left {
            // The arrow check already returned, so x is past the gutter.
            x -= left;
        } else {
            x = x.saturating_sub(1);
        }
        if x == 0 || self.end == 0 {
            x = 0;
        } else {
            x /= self.each;
            if self.start + x >= self.end {
                x = self.end - 1;
            }
        }
        let target = item
            .resolve(core)
            .unwrap_or_default();
        if item.r#type == WindowTreeItemKind::Session {
            let Some(session_key) = target.session_key() else {
                return Key::NONE;
            };
            tree.expand_current(core);
            let tag = core.with_registry(|registry| {
                let session = registry.session(session_key)?;
                let key = session
                    .winlink_keys()
                    .nth((self.start + x) as usize)?;
                let link = registry.winlink(key)?;
                Some(ptr::from_ref(link).addr() as u64)
            });
            if let Some(tag) = tag {
                tree.set_current(tag);
            }
            return Key::from_char('\r');
        }
        if item.r#type == WindowTreeItemKind::Window {
            let Some(window_key) = target.window_key() else {
                return Key::NONE;
            };
            tree.expand_current(core);
            let tag = core.with_registry(|registry| {
                let window = registry.window_storage(window_key)?;
                let key = window
                    .pane_keys()
                    .nth((self.start + x) as usize)?;
                let pane = registry.pane(key)?;
                Some(ptr::from_ref(pane).addr() as u64)
            });
            if let Some(tag) = tag {
                tree.set_current(tag);
            }
            return Key::from_char('\r');
        }
        Key::NONE
    }
}
fn window_tree_mode_key(context: &mut ModeCtx<'_>, arguments: ModeKeyArgs<'_>) {
    let core = context.core();
    let mut key = arguments.key;
    let has_mouse = arguments
        .mouse
        .is_some();
    let state = context.state::<WindowTreeModeState>();
    let tree = state
        .borrow()
        .tree
        .clone();
    let mut snapshot = state
        .borrow()
        .callback_snapshot();
    let data = &mut snapshot;
    let mut target_state = FindState::default();
    let mut finished;
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut item = tree
        .current_item()
        .tree();
    finished =
        tree.handle_key(context.core(), arguments.client, &mut key, arguments.mouse, Some(&mut x), Some(&mut y));
    loop {
        let new_item = tree
            .current_item()
            .tree();
        if item != new_item {
            item = new_item;
            data.offset = 0;
            state
                .borrow_mut()
                .offset = 0;
        }
        if !(key.is_mouse() && has_mouse) {
            break;
        }
        key = data.mouse(context.core(), &tree, key, x, &item);
    }
    match u64::from(key) {
        60 => {
            data.offset -= 1;
            state
                .borrow_mut()
                .offset = data.offset;
        }
        62 => {
            data.offset += 1;
            state
                .borrow_mut()
                .offset = data.offset;
        }
        72 => {
            let mode_target = &data.fs;
            let (session_tag, winlink_tag, pane_tag) = core.with_registry(|registry| {
                let session = mode_target
                    .session_key()
                    .and_then(|key| registry.session(key));
                let winlink = mode_target
                    .winlink_key()
                    .and_then(|key| registry.winlink(key));
                let pane = registry
                    .pane(context.pane_key())
                    .expect("tree mode pane");
                (
                    session.map_or(0, |session| ptr::from_ref(session).addr() as u64),
                    winlink.map_or(0, |winlink| ptr::from_ref(winlink).addr() as u64),
                    ptr::from_ref(pane).addr() as u64,
                )
            });
            tree.expand(core, session_tag);
            tree.expand(core, winlink_tag);
            if !tree.set_current(pane_tag) {
                tree.set_current(winlink_tag);
            }
        }
        109 => {
            let target = item
                .resolve(context.core())
                .unwrap_or_default();
            crate::app::server_actions::ServerActions::new(context.core()).set_marked(
                target.session_key(),
                target.winlink_key(),
                target.pane_key(),
            );
            tree.rebuild(context.core());
        }
        77 => {
            context
                .core()
                .server_state()
                .clear_marked();
            tree.rebuild(context.core());
        }
        105 => {
            data.preview_is_info = !data.preview_is_info;
            state
                .borrow_mut()
                .preview_is_info = data.preview_is_info;
            if data.preview_is_info {
                tree.set_view_name(b"info");
            } else {
                tree.set_view_name(b"preview");
            }
        }
        120 => {
            let target = item
                .resolve(context.core())
                .unwrap_or_default();
            let prompt = match item.r#type {
                WindowTreeItemKind::Session => core.with_registry(|registry| {
                    let session = registry.session(target.session_key()?)?;
                    Some(build_c_string(|value| {
                        value.bytes(b"Kill session ");
                        value.bytes(session.name());
                        value.bytes(b"? ");
                    }))
                }),
                WindowTreeItemKind::Window => core.with_registry(|registry| {
                    let idx = registry
                        .winlink(target.winlink_key()?)?
                        .index();
                    Some(build_c_string(|value| write!(value, "Kill window {idx}? ")))
                }),
                WindowTreeItemKind::Pane
                    if target
                        .pane_key()
                        .is_some() =>
                {
                    let core = context.core();
                    let window_key = target
                        .window_key()
                        .expect("selected pane window");
                    let base = core
                        .options(OptionOwner::Window(window_key))
                        .number(b"pane-base-index") as u32;
                    let index = core.with_registry(|registry| {
                        registry
                            .window(window_key)
                            .and_then(|window| {
                                window.pane_index(
                                    target
                                        .pane_key()
                                        .unwrap(),
                                    base,
                                )
                            })
                    });
                    index.map(|index| build_c_string(|value| write!(value, "Kill pane {index}? ")))
                }
                _ => None,
            };
            if let Some(prompt) = prompt.as_ref() {
                tree.set_prompt(
                    context.core(),
                    arguments.client,
                    TreePromptSpec {
                        message: prompt.as_bytes(),
                        input: b"",
                        kind: PromptKind::PROMPT_TYPE_COMMAND,
                        flags: PromptFlags::SINGLE | PromptFlags::NO_FORMAT | data.prompt_flags,
                    },
                    Box::new(|context, tree, client, input, key| {
                        window_tree_prompt_callback(
                            WindowTreePromptAction::KillCurrent,
                            context,
                            tree,
                            client,
                            input,
                            key,
                        )
                    }),
                );
            }
        }
        88 => {
            let tagged = tree.tagged_count();
            if tagged != 0 {
                let prompt = format!("Kill {tagged} tagged? ");
                tree.set_prompt(
                    context.core(),
                    arguments.client,
                    TreePromptSpec {
                        message: prompt.as_bytes(),
                        input: b"",
                        kind: PromptKind::PROMPT_TYPE_COMMAND,
                        flags: PromptFlags::SINGLE | PromptFlags::NO_FORMAT | data.prompt_flags,
                    },
                    Box::new(|context, tree, client, input, key| {
                        window_tree_prompt_callback(
                            WindowTreePromptAction::KillTagged,
                            context,
                            tree,
                            client,
                            input,
                            key,
                        )
                    }),
                );
            }
        }
        58 => {
            let tagged = tree.tagged_count();
            let owned;
            let prompt: &[u8] = if tagged != 0 {
                owned = format!("({tagged} tagged) ");
                owned.as_bytes()
            } else {
                b"(current) "
            };
            tree.set_prompt(
                context.core(),
                arguments.client,
                TreePromptSpec {
                    message: prompt,
                    input: b"",
                    kind: PromptKind::PROMPT_TYPE_COMMAND,
                    flags: PromptFlags::NO_FORMAT,
                },
                Box::new(|context, tree, client, input, key| {
                    window_tree_prompt_callback(
                        WindowTreePromptAction::Command,
                        context,
                        tree,
                        client,
                        input,
                        key,
                    )
                }),
            );
        }
        13 => {
            if let Some(name) = item.target(context.core(), &mut target_state) {
                ModeTree::run_command(context.core(), arguments.client, None, &data.command, name.as_bytes());
            }
            finished = true;
        }
        _ => {}
    }
    if finished {
        context
            .core()
            .modes()
            .reset_pane(context.pane_key());
    } else {
        tree.draw(context.core());
        tree.mark_redraw(context.core());
    };
}

#[cfg(test)]
mod tests {
    use super::{preview_columns, preview_window};
    use crate::app::core::CoreState;
    use crate::config::options::{OptionScope, OptionStore};
    use crate::geometry::Size;
    use crate::mux::model::WindowKey;
    use crate::mux::window::Window;

    mod sorting {
        use super::super::*;

        /// Given a chosen or unspecified order, when preparing tree sorting, then only the unspecified order defaults.
        #[test]
        fn installing_the_tree_cycle_preserves_an_explicit_order() {
            for order in [SortOrder::SORT_END, SortOrder::SORT_NAME] {
                // Given
                let mut criteria = SortCriteria {
                    order,
                    reversed: 1,
                    order_seq: &[],
                };
                // When
                criteria.set_order_sequence(&WINDOW_TREE_ORDER_SEQUENCE);
                // Then
                let expected = if order == SortOrder::SORT_END {
                    WINDOW_TREE_ORDER_SEQUENCE[0]
                } else {
                    order
                };
                assert_eq!(criteria.order, expected);
                assert_eq!(criteria.reversed, 1);
                assert!(std::ptr::eq(criteria.order_seq, &WINDOW_TREE_ORDER_SEQUENCE[..]));
            }
        }
    }

    /// An empty registered window with a real owner, created without UI or layout callbacks.
    fn registered_window(core: &CoreState) -> WindowKey {
        let orders = std::array::from_fn::<_, 3, _>(|_| core.new_deadline_order());
        let window = Window::create(
            Size::default(),
            Size::default(),
            (orders[0], orders[1], orders[2]),
            Box::new(OptionStore::new(Some(OptionScope::WINDOW))),
            Default::default(),
        );
        core.with_registry_mut(|registry| {
            registry
                .window_registry_mut()
                .create_window(Box::new(window))
        })
    }

    /// A named session using the real safe creation API, with status and locking disabled.
    fn registered_session(core: &crate::app::core::CoreState, name: &[u8]) -> crate::mux::model::SessionKey {
        let mut options = Box::new(crate::config::options::OptionStore::new(Some(
            crate::config::options::OptionScope::SESSION,
        )));
        options.set_number(b"status", 0);
        options.set_number(b"lock-after-time", 0);
        core.sessions()
            .create(crate::mux::session::SessionInit {
                prefix: None,
                name: Some(name),
                cwd: None,
                environment: Box::default(),
                options,
                termios: None,
            })
    }

    mod selection {
        use super::super::*;

        /// Given two window rows and their pane children, when swapping up and down, then only sibling windows move.
        #[test]
        fn swap_keys_skip_children_and_stop_at_session_boundaries() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = crate::terminal::input::test_support::PaneFixture::new(0);
            let core = fixture.core();
            let session = super::registered_session(core, b"swap-keys");
            let panes = [0, 1].map(|_| {
                let window = core
                    .windows()
                    .create_window(40, 12, 0, 0);
                let pane = core
                    .panes()
                    .add(window, None, 0, Default::default());
                crate::mux::layout::layout_init(core, window, pane);
                pane
            });
            let windows = panes.map(|pane| {
                core.with_registry(|registry| {
                    registry
                        .pane(pane)
                        .unwrap()
                        .window_key()
                        .unwrap()
                })
            });
            let links = [0, 1].map(|index| {
                core.sessions()
                    .attach(session, windows[index], index as i32)
                    .unwrap()
            });
            let mut target = FindState::default();
            core.with_registry_mut(|registry| {
                registry
                    .session_mut(session)
                    .unwrap()
                    .set_current_key(Some(links[0]));
                target.set_session(registry.session(session));
                target.set_winlink(registry.winlink(links[0]));
                target.set_window(registry.window(windows[0]));
                target.set_pane(registry.pane(panes[0]));
            });
            assert!(
                core.modes()
                    .set_pane(panes[0], None, &WINDOW_TREE_MODE, None, Some(&target), None)
            );
            let mode = core.with_registry(|registry| {
                registry
                    .pane(panes[0])
                    .unwrap()
                    .current_mode_id()
                    .unwrap()
            });
            let tree = core
                .modes()
                .with_mode(mode, |context| {
                    context
                        .state::<WindowTreeModeState>()
                        .borrow()
                        .tree
                        .clone()
                })
                .unwrap();
            let tag = core.with_registry(|registry| {
                object_tag(
                    registry
                        .winlink(links[0])
                        .unwrap(),
                )
            });
            assert!(tree.set_current(tag));
            // When / Then
            for (key, expected) in [('K', windows[0]), ('J', windows[1]), ('J', windows[1]), ('K', windows[0])] {
                let mut key = Key::from_char(key);
                tree.handle_key(core, None, &mut key, None, None, None);
                let first_window = core.with_registry(|registry| {
                    registry
                        .winlink(links[0])
                        .unwrap()
                        .window_key()
                });
                assert_eq!(first_window, Some(expected), "swap key={key:?}");
            }
        }

        /// Given non-window or missing rows, when swapping, then no swap is reported.
        #[test]
        fn unavailable_rows_do_not_swap() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = super::registered_session(&core, b"tree-swap");
            let mut sort = SortCriteria {
                order: SortOrder::SORT_INDEX,
                reversed: 0,
                order_seq: &WINDOW_TREE_ORDER_SEQUENCE,
            };
            let row = WindowTreeItem {
                r#type: WindowTreeItemKind::Session,
                session,
                winlink: None,
                pane: None,
            };
            // When / Then
            assert!(!row.swap_with(&core, &row, &mut sort));
            let missing = WindowTreeItem {
                r#type: WindowTreeItemKind::Window,
                winlink: Some(99),
                ..row
            };
            assert!(!row.swap_with(&core, &missing, &mut sort));
            assert!(!missing.swap_with(&core, &missing, &mut sort));
        }

        /// Given preview arrows at zero or later columns, when clicked, then only present arrows scroll.
        #[test]
        fn preview_arrow_boundaries_preserve_mouse_actions() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = super::registered_session(&core, b"tree-arrows");
            let tree = crate::ui::mode_tree::test_support::tree();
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
                fs: FindState::default(),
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
                assert_eq!(state.mouse(&core, &tree, Key::MOUSEDOWN1_PANE, x, &row), expected, "column {x}");
            }
            state.left = None;
            state.right = None;
            assert_eq!(state.mouse(&core, &tree, Key::MOUSEDOWN1_PANE, 0, &row), Key::NONE);
        }

        /// Given a window row whose index vanished, when killed, then the remaining window is untouched.
        #[test]
        fn missing_window_indices_do_not_kill_another_window() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = super::registered_session(&core, b"tree-kill");
            let window = super::registered_window(&core);
            core.sessions()
                .attach(session, window, 3)
                .unwrap();
            let row = WindowTreeItem {
                r#type: WindowTreeItemKind::Window,
                session,
                winlink: Some(8),
                pane: None,
            };
            // When
            row.kill(&core);
            // Then
            assert!(core.with_registry(|registry| {
                registry
                    .window(window)
                    .is_some()
            }));
            assert!(
                row.resolve(&core)
                    .is_none()
            );
        }

        /// Given a window row, when its index is reused for another window, then selection follows the index.
        #[test]
        fn window_rows_resolve_the_window_currently_at_the_saved_index() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session_key = super::registered_session(&core, b"tree");
            let windows = [0, 1].map(|_| super::registered_window(&core));
            let links = [3, 8].map(|index| {
                core.sessions()
                    .attach(session_key, windows[usize::from(index == 8)], index)
                    .unwrap()
            });
            let row = WindowTreeItem {
                r#type: WindowTreeItemKind::Window,
                session: session_key,
                winlink: Some(3),
                pane: None,
            };
            assert_eq!(
                row.resolve(&core)
                    .unwrap()
                    .window_key(),
                Some(windows[0]),
                "initial window"
            );

            // When
            core.with_registry_mut(|registry| {
                registry
                    .winlinks_mut()
                    .swap_link_windows(links[0], links[1])
            });

            // Then
            let selected = row
                .resolve(&core)
                .unwrap();
            assert_eq!(selected.window_key(), Some(windows[1]), "saved index must not pin the former window");
            assert_eq!(selected.index(), Some(3), "row index must stay fixed");
        }
    }

    mod searching {
        use super::super::*;
        use bstr::ByteSlice;

        /// Given a session name containing non-UTF-8 bytes, when searched, then ASCII case folding is optional.
        #[test]
        fn session_search_preserves_bytes_and_case_choice() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session_key = super::registered_session(&core, b"Tree\xff");
            let window_key = super::registered_window(&core);
            let link = core
                .sessions()
                .attach(session_key, window_key, 0)
                .unwrap();
            core.with_registry_mut(|registry| {
                registry
                    .session_mut(session_key)
                    .unwrap()
                    .set_current_key(Some(link))
            });
            let row = WindowTreeItem {
                r#type: WindowTreeItemKind::Session,
                session: session_key,
                winlink: None,
                pane: None,
            };
            // When / Then
            for (pattern, icase, expected) in [
                (b"tree\xff".as_slice(), 0, 0),
                (b"tree\xff".as_slice(), 1, 1),
                (b"".as_slice(), 0, 1),
                (b"Tree\xff".as_slice(), 0, 1),
                (b"Tree\xff\0ignored".as_slice(), 0, 1),
                (b"missing".as_slice(), 1, 0),
            ] {
                let found = i32::from(row.search(&core, pattern.as_bstr(), icase != 0));
                assert_eq!(found, expected, "pattern: {pattern:?}, ignore case {icase}");
            }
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
