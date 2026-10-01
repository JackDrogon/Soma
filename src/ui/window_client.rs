use crate::app::core::{CoreState, DeferredFree};
use crate::app::server_client::{ClientFlags, server_client_how_many};
pub use crate::format::FormatTree;
use crate::format::draw::format_draw;
use crate::format::{FormatContext, format_true};
use crate::mux::model::ClientKey;
use crate::mux::window::{
    ModeCtx, ModeInitArgs, ModeKeyArgs, ModeStateScreen, WindowModeDescriptor, window_pane_reset_mode,
};
pub use crate::process::proc::MessageType;
use crate::terminal::grid::grid_default_cell;
pub use crate::terminal::screen::Screen;
use crate::terminal::screen_write::{screen_write_hline, screen_write_vline};
use crate::terminal::style::style_apply;
use crate::terminal::tty_term::TermFlags;
pub use crate::ui::menu::BoxLines;
use crate::ui::mode_tree::{ModeTree, TreeDraw, TreeItem, TreeMode};
use crate::ui::sort::sort_get_clients;
pub use crate::ui::sort::{SortCriteria, SortOrder};
use bstr::{BStr, BString, ByteSlice};
use std::{ffi::CStr, ptr, rc::Rc};

pub use crate::config::key_string::Key;

#[cfg(test)]
mod tests {
    use super::ClientModeItem;
    use crate::app::server_client::Client;
    use std::rc::Rc;

    mod ordering {
        use super::super::*;
        use crate::app::server_client::Client;

        /// Given attached clients and an unattached one, when listed, then only attached names are sorted.
        #[test]
        fn attached_names_sort_in_both_directions() {
            // Given
            let core = crate::app::core::test_core();
            for (name, attached) in [(b"z".as_slice(), true), (b"a", true), (b"hidden", false)] {
                let mut client = Box::new(Client::empty());
                client.name = Some(BString::from(name));
                client
                    .flags
                    .set(ClientFlags::ATTACHED, attached);
                core.with_registry_mut(|registry| registry.try_insert_client(client))
                    .unwrap_or_else(|_| panic!("test client registry is full"));
            }
            let mut criteria = SortCriteria {
                order: SortOrder::SORT_NAME,
                reversed: 0,
                order_seq: &[],
            };
            for (reversed, expected) in [(0, [b"a", b"z"]), (1, [b"z", b"a"])] {
                criteria.reversed = reversed;
                // When
                let clients = sort_get_clients(&core, &criteria);
                let names: Vec<_> = core.with_registry(|registry| {
                    clients
                        .iter()
                        .map(|key| {
                            registry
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

    /// Given cloned tree rows, when each is released, then only the last clone returns the shared pin.
    #[test]
    fn tree_item_clones_share_one_client_pin() {
        let core = crate::app::core::test_core();
        let key = core.with_registry_mut(|registry| {
            registry
                .try_insert_client(Box::new(Client::empty()))
                .unwrap_or_else(|_| panic!("test client"))
        });
        let initial = core.with_registry(|registry| {
            registry
                .client_pins(key)
                .unwrap()
        });
        let item = Rc::new(ClientModeItem::new(&core, key));
        let snapshot = Rc::clone(&item);
        assert_eq!(core.with_registry(|registry| registry.client_pins(key)), Some(initial + 1));
        drop(item);
        assert_eq!(core.with_registry(|registry| registry.client_pins(key)), Some(initial + 1));
        drop(snapshot);
        assert_eq!(core.with_registry(|registry| registry.client_pins(key)), Some(initial));
    }

    mod cleanup {
        use super::*;

        /// Given a row retained beyond its root, when dropped, then cleanup never accesses the released registry.
        #[test]
        fn a_late_row_does_not_keep_its_root_alive() {
            // Given
            let core = crate::app::core::test_core();
            let key = core.with_registry_mut(|registry| {
                registry
                    .try_insert_client(Box::new(Client::empty()))
                    .unwrap_or_else(|_| panic!("test client"))
            });
            let item = ClientModeItem::new(&core, key);
            let cleanup = item
                .cleanup
                .clone();
            // When
            drop(core);
            drop(item);
            // Then
            assert!(
                cleanup
                    .upgrade()
                    .is_none(),
                "a client row retained its root"
            );
        }
    }
}

pub struct ClientModeState {
    pub tree: ModeTree,
    pub format: BString,
    pub key_format: BString,
    pub command: BString,
    pub hide_preview_this_pane: bool,
    pub preview_is_info: bool,
}

impl ModeStateScreen for ClientModeState {
    fn lend_screen(&self, read: &mut dyn FnMut(&Screen)) {
        self.tree
            .with_screen(read);
    }

    fn lend_screen_mut(&mut self, write: &mut dyn FnMut(&mut Screen)) {
        self.tree
            .with_screen_mut(write);
    }
}

pub struct ClientModeItem {
    cleanup: std::sync::Weak<CoreState>,
    key: ClientKey,
}

impl ClientModeItem {
    fn new(core: &CoreState, key: ClientKey) -> Self {
        core.with_registry_mut(|registry| registry.pin_client(key))
            .unwrap_or_else(|_| crate::fatalx!("failed to pin client"));
        Self {
            cleanup: core.cleanup_token(),
            key,
        }
    }
}

impl Drop for ClientModeItem {
    fn drop(&mut self) {
        // Normal teardown releases pins while the root is owned; final root destruction cannot re-enter it.
        if let Some(core) = self
            .cleanup
            .upgrade()
        {
            let (address, references) = core.with_registry(|registry| {
                let client = registry
                    .client(self.key)
                    .expect("pinned client");
                (
                    ptr::from_ref(client).expose_provenance(),
                    registry
                        .client_pins(self.key)
                        .expect("client pins"),
                )
            });
            crate::log_debug!("unref client {address:#x} ({references} references)");
            let remaining = core
                .with_registry_mut(|registry| registry.unpin_client(self.key))
                .unwrap_or_else(|_| crate::fatalx!("failed to unpin client"));
            if remaining == 0 {
                core.try_defer_free(DeferredFree::Client(self.key))
                    .unwrap_or_else(|_| crate::fatalx!("client deferred free queue is full"));
            }
        }
    }
}

pub const FORMAT_NONE: i32 = 0 as i32;
pub const WINDOW_CLIENT_DEFAULT_COMMAND: &CStr = c"detach-client -t '%%'";
pub const WINDOW_CLIENT_DEFAULT_FORMAT: &CStr =
    c"#[fg=themelightgrey]#{t/p:client_activity}: session #[default]#{session_name}";
pub const WINDOW_CLIENT_DEFAULT_KEY_FORMAT: &CStr =
    c"#{?#{e|<:#{line},10},#{line},#{e|<:#{line},36},M-#{a:#{e|+:97,#{e|-:#{line},10}}}}";
const WINDOW_CLIENT_INFO_LINES: [&[u8]; 23] = [
    b"#[fg=themelightgrey]Client Name   #[#{E:tree-mode-border-style},acs]x#[default] #{client_name} #[fg=themelightgrey]#[fg=themelightgrey](PID #{client_pid})#[default]\0"
        .as_slice(),
    b"#[fg=themelightgrey]Session       #[#{E:tree-mode-border-style},acs]x#[default] #{session_name}\0"
        .as_slice(),
    b"#[fg=themelightgrey]Attach Time   #[#{E:tree-mode-border-style},acs]x#[default] #{t:client_created} #[fg=themelightgrey](#{t/r:client_created})#[default]\0"
        .as_slice(),
    b"#[fg=themelightgrey]Activity Time #[#{E:tree-mode-border-style},acs]x#[default] #{t:client_activity} #[fg=themelightgrey](#{t/r:client_activity})#[default]\0"
        .as_slice(),
    b"#[fg=themelightgrey]Terminal Type #[#{E:tree-mode-border-style},acs]x#[default] #{?client_termtype,#{client_termtype},Unknown}\0"
        .as_slice(),
    b"#[fg=themelightgrey]TERM          #[#{E:tree-mode-border-style},acs]x#[default] #{client_termname}\0"
        .as_slice(),
    b"#[fg=themelightgrey]Size          #[#{E:tree-mode-border-style},acs]x#[default] #{client_width}x#{client_height} #[fg=themelightgrey](cell #{client_cell_width}x#{client_cell_height})#[default]\0"
        .as_slice(),
    b"#[fg=themelightgrey]Bytes Written #[#{E:tree-mode-border-style},acs]x#[default] #{client_written} #[fg=themelightgrey](#{client_discarded} discarded)#[default]\0"
        .as_slice(),
    b"#[fg=themelightgrey]Features      #[#{E:tree-mode-border-style},acs]x#[default] #{?#{I/f:256},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:256}}#[default] #{?#{I/f:RGB},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:RGB}}#[default] #{?#{I/f:bpaste},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:bpaste}}#[default] #{?#{I/f:ccolour},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:ccolour}}#[default]\0"
        .as_slice(),
    b"              #[#{E:tree-mode-border-style},acs]x#[default] #{?#{I/f:clipboard},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:clipboard}}#[default] #{?#{I/f:cstyle},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:cstyle}}#[default] #{?#{I/f:extkeys},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:extkeys}}#[default] #{?#{I/f:focus},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:focus}}#[default]\0"
        .as_slice(),
    b"              #[#{E:tree-mode-border-style},acs]x#[default] #{?#{I/f:hyperlinks},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:hyperlinks}}#[default] #{?#{I/f:ignorefkeys},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:ignorefkeys}}#[default] #{?#{I/f:margins},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:margins}}#[default] #{?#{I/f:mouse},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:mouse}}#[default]\0"
        .as_slice(),
    b"              #[#{E:tree-mode-border-style},acs]x#[default] #{?#{I/f:osc7},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:osc7}}#[default] #{?#{I/f:overline},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:overline}}#[default] #{?#{I/f:progressbar},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:progressbar}}#[default] #{?#{I/f:rectfill},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:rectfill}}#[default]\0"
        .as_slice(),
    b"              #[#{E:tree-mode-border-style},acs]x#[default] #{?#{I/f:sixel},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:sixel}}#[default] #{?#{I/f:strikethrough},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:strikethrough}}#[default] #{?#{I/f:sync},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:sync}}#[default] #{?#{I/f:title},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:title}}#[default]\0"
        .as_slice(),
    b"              #[#{E:tree-mode-border-style},acs]x#[default] #{?#{I/f:usstyle},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:usstyle}}#[default] #{?#{I/f:utf8},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:utf8}}#[default]\0"
        .as_slice(),
    b"#[#{E:tree-mode-border-style},acs]qqqqqqqqqqqqqqn#{R:q,#{window_width}}#[default]\0"
        .as_slice(),
    b"#[fg=themelightgrey]prefix        #[#{E:tree-mode-border-style},acs]x#[default] #{prefix}\0"
        .as_slice(),
    b"#[fg=themelightgrey]mouse         #[#{E:tree-mode-border-style},acs]x#[default] #{?mouse,#{?#{I/c:kmous},,#[fg=themered]}on,#[fg=themelightgrey]off} #{?#{I/c:kmous},,#[align=right]unavailable: [kmous] missing}\0"
        .as_slice(),
    b"#[fg=themelightgrey]set-clipboard #[#{E:tree-mode-border-style},acs]x#[default] #{?#{!=:#{set-clipboard},off},#{?#{I/c:Ms},,#[fg=themered]}#{set-clipboard},#[fg=themelightgrey]off} #{?#{I/c:Ms},,#[align=right]unavailable: [Ms] #{?clipboard_invalid,invalid,missing}}\0"
        .as_slice(),
    b"#[fg=themelightgrey]get-clipboard #[#{E:tree-mode-border-style},acs]x#[default] #{?#{!=:#{get-clipboard},off},#{?#{I/c:Ms},,#[fg=themered]}#{get-clipboard},#[fg=themelightgrey]off} #{?#{I/c:Ms},,#[align=right]unavailable: [Ms] #{?clipboard_invalid,invalid,missing}}\0"
        .as_slice(),
    b"#[fg=themelightgrey]focus-events  #[#{E:tree-mode-border-style},acs]x#[default] #{?focus-events,#{?#{I/f:focus},,#[fg=themered]}on,#[fg=themelightgrey]off} #{?#{I/f:focus},,#[align=right]unavailable: [Enfcs] or [Dcfcs] missing}\0"
        .as_slice(),
    b"#[fg=themelightgrey]extended-keys #[#{E:tree-mode-border-style},acs]x#[default] #{?#{!=:#{extended-keys},off},#{?#{I/f:extkeys},,#[fg=themered]}#{extended-keys},#[fg=themelightgrey]off} #{?#{I/f:extkeys},,#[align=right]unavailable: [Eneks] or [Dseks] missing}\0"
        .as_slice(),
    b"#[fg=themelightgrey]set-titles    #[#{E:tree-mode-border-style},acs]x#[default] #{?set-titles,on,#[fg=themelightgrey]off}\0"
        .as_slice(),
    b"#[fg=themelightgrey]escape-time   #[#{E:tree-mode-border-style},acs]x#[default] #{escape-time} ms\0"
        .as_slice(),
];
const WINDOW_CLIENT_MENU_ITEMS: [(&[u8], Key); 8] = [
    (b"Detach", Key::from_char('d')),
    (b"Detach Tagged", Key::from_char('D')),
    (b"", Key::NONE),
    (b"Tag", Key::from_char('t')),
    (b"Tag All", Key::from_char('\u{14}')),
    (b"Tag None", Key::from_char('T')),
    (b"", Key::NONE),
    (b"Cancel", Key::from_char('q')),
];
pub static window_client_mode: WindowModeDescriptor = {
    let mut descriptor = WindowModeDescriptor::native(
        c"client-mode",
        Some(c"#[fg=themelightgrey]#{t/p:client_activity}: session #[default]#{session_name}"),
        0,
        window_client_init,
        window_client_mode_teardown,
    );
    descriptor.resize = Some(window_client_mode_resize);
    descriptor.update = Some(window_client_mode_update);
    descriptor.key = Some(window_client_mode_key);
    descriptor
};
static WINDOW_CLIENT_ORDER_SEQUENCE: [SortOrder; 5] = [
    SortOrder::SORT_NAME,
    SortOrder::SORT_SIZE,
    SortOrder::SORT_CREATION,
    SortOrder::SORT_ACTIVITY,
    SortOrder::SORT_END,
];
impl ClientModeState {
    fn build_rows(context: &mut ModeCtx<'_>, tree: &ModeTree, sort: &mut SortCriteria, filter: Option<&BStr>) {
        let state = context.state::<ClientModeState>();
        let format = state
            .borrow()
            .format
            .clone();
        let keys = sort_get_clients(context.core(), sort);
        let core = context.core();
        for key in keys {
            let name = core.with_registry(|registry| {
                let client = registry.client(key)?;
                if client
                    .flags
                    .intersects(ClientFlags::UNATTACHED)
                    || registry
                        .client_session(key)
                        .is_none()
                {
                    return None;
                }
                Some(BString::from(client.name()))
            });
            let Some(name) = name else { continue };
            let item = Rc::new(ClientModeItem::new(core, key));
            if let Some(filter) = filter {
                let mut formats =
                    FormatTree::new_for_keys(core, crate::format::FormatContext::Jobs, None, None, 0, 0);
                formats.defaults_by_key(Some(key), None, None, None);
                let expanded = formats.expand(filter);
                if !format_true(&expanded) {
                    continue;
                }
            }
            let client = context.client_pointer(Some(key));
            let mut formats =
                FormatTree::new_for_keys(core, crate::format::FormatContext::Jobs, None, None, 0, 0);
            formats.defaults_by_key(Some(key), None, None, None);
            let text = formats.expand(&format);
            tree.add(None, TreeItem::Client(item), client.expose_provenance() as u64, &name, Some(&text), -1);
        }
    }
}
impl ClientModeItem {
    fn draw_info(&self, core: &CoreState, draw: &mut TreeDraw<'_>, width: u32, height: u32) {
        let (option_owner, clipboard_invalid) = core.with_registry(|registry| {
            let client = registry
                .client(self.key)
                .expect("pinned client");
            let window = registry
                .client_current_window(self.key)
                .expect("attached client window");
            (
                window.option_owner(),
                client
                    .tty
                    .term()
                    .flags
                    .contains(TermFlags::INVALID_MS),
            )
        });
        let cursor = draw.cursor();
        let mut ft = FormatTree::new_with_defaults(core, None, Some(self.key), None, None, None);
        if clipboard_invalid {
            ft.add(b"clipboard_invalid", |message| message.bytes(b"1"));
        } else {
            ft.add(b"clipboard_invalid", |message| message.bytes(b"0"));
        }
        draw.write(core, |writer| writer.cursor_move(Some(cursor.x), Some(cursor.y), false));
        let mut rows = 0;
        for line in WINDOW_CLIENT_INFO_LINES
            .iter()
            .take(height as usize)
        {
            let format = crate::platform::bytes::c_string_bytes(line);
            let expanded = ft.expand(format);
            draw.write(core, |writer| {
                writer.cursor_move(Some(cursor.x), Some(cursor.y + rows), false);
                format_draw(writer, &grid_default_cell, width, &expanded, None, false);
            });
            rows += 1;
        }
        if width > 14 && rows < height {
            let mut gc = grid_default_cell;
            style_apply(&mut gc, core.options(option_owner), b"tree-mode-border-style", None);
            draw.write(core, |writer| {
                writer.cursor_move(Some(cursor.x + 14), Some(cursor.y + rows), false);
                screen_write_vline(writer, height - rows, 0, 0, Some(&gc));
            });
        }
    }
}
impl ClientModeItem {
    fn draw(
        &self,
        context: &mut ModeCtx<'_>,
        hide_preview_this_pane: bool,
        preview_is_info: bool,
        draw: &mut TreeDraw<'_>,
        width: u32,
        height: u32,
    ) {
        let core = context.core();
        let selected = core.with_registry(|registry| {
            let client = registry.client(self.key)?;
            if client
                .flags
                .intersects(ClientFlags::UNATTACHED)
            {
                return None;
            }
            let window = registry.client_current_window(self.key)?;
            let mut pane = window.active_key();
            if hide_preview_this_pane && pane == Some(context.pane_key()) {
                pane = window
                    .history_keys()
                    .next();
            }
            Some((window.option_owner(), pane))
        });
        let Some((option_owner, pane_key)) = selected else {
            return;
        };
        let cursor = draw.cursor();
        let (x, y) = (cursor.x, cursor.y);
        if preview_is_info {
            self.draw_info(core, draw, width, height);
            return;
        }
        let status = core.status_line();
        let mut lines = status.line_size(self.key);
        if lines >= height {
            lines = 0;
        }
        let at = if status.at_line(self.key) == 0 { lines } else { 0 };
        draw.write(core, |writer| writer.cursor_move(Some(x), Some(y + at), false));
        if let Some(pane_key) = pane_key {
            let preview_rows = height.checked_sub(2 + lines);
            // Tree preview writers have no pane target or callbacks; copying cannot re-enter the registry.
            core.with_registry(|registry| {
                let pane = registry
                    .pane(pane_key)
                    .expect("preview pane is registered");
                draw.write(core, |writer| writer.preview_rows(pane.base(), width, preview_rows));
            });
        }
        draw.write(core, |writer| {
            let border_y = if at != 0 { y + 2 } else { y + height - 1 - lines };
            writer.cursor_move(Some(x), Some(border_y), false);
        });
        let mut gc = grid_default_cell;
        style_apply(&mut gc, core.options(option_owner), b"tree-mode-border-style", None);
        draw.write(core, |writer| {
            screen_write_hline(writer, width, 0, 0, BoxLines::BOX_LINES_DEFAULT, Some(&gc));
            let status_y = if at != 0 { y } else { y + height - lines };
            writer.cursor_move(Some(x), Some(status_y), false);
        });
        core.with_registry(|registry| {
            let client = registry
                .client(self.key)
                .expect("preview client is pinned");
            let status = &client.status;
            draw.write(core, |writer| writer.fast_copy(&status.screen, 0, 0, width, lines));
        });
    }
}
impl ClientModeItem {
    fn key(&self, context: &mut ModeCtx<'_>, key_format: &BStr, line: u32) -> Key {
        let mut formats =
            FormatTree::new_for_keys(context.core(), FormatContext::Jobs, None, None, FORMAT_NONE, 0);
        formats.defaults_by_key(Some(self.key), None, None, None);
        formats.add(b"line", |message| write!(message, "{line}"));
        let expanded = formats.expand(key_format);
        Key::from_name(
            context
                .core()
                .utf8(),
            &expanded,
        )
        .unwrap_or(Key::UNKNOWN)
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
fn window_client_init(context: &mut ModeCtx<'_>, init: ModeInitArgs<'_>) -> bool {
    let arguments = init
        .arguments
        .as_deref();
    let tree = ModeTree::for_mode::<ClientModeState>(context, arguments, &WINDOW_CLIENT_MENU_ITEMS);
    let mut state = ClientModeState {
        tree: tree.clone(),
        format: BString::default(),
        key_format: BString::default(),
        command: BString::default(),
        hide_preview_this_pane: false,
        preview_is_info: false,
    };
    state.hide_preview_this_pane = arguments.is_some_and(|arguments| arguments.flag_count(b'h') != 0);
    state.preview_is_info = arguments.is_some_and(|arguments| arguments.flag_count(b'i') != 0);
    state.format = match arguments {
        Some(arguments) if arguments.flag_count(b'F') != 0 => BString::new(
            arguments
                .get(b'F')
                .expect("-F has a value")
                .to_vec(),
        ),
        _ => BString::from(WINDOW_CLIENT_DEFAULT_FORMAT.to_bytes()),
    };
    state.key_format = match arguments {
        Some(arguments) if arguments.flag_count(b'K') != 0 => BString::new(
            arguments
                .get(b'K')
                .expect("-K has a value")
                .to_vec(),
        ),
        _ => BString::from(WINDOW_CLIENT_DEFAULT_KEY_FORMAT.to_bytes()),
    };
    state.command = match arguments {
        Some(arguments) if arguments.count() != 0 => BString::new(
            arguments
                .string(0)
                .expect("first argument exists")
                .to_vec(),
        ),
        _ => BString::from(WINDOW_CLIENT_DEFAULT_COMMAND.to_bytes()),
    };
    let preview_is_info = state.preview_is_info;
    context.install_state(state, false);
    tree.zoom(context.core(), arguments);
    if preview_is_info {
        tree.set_view_name(b"info");
    } else {
        tree.set_view_name(b"preview");
    }
    tree.rebuild(context.core());
    tree.draw(context.core());
    true
}

impl TreeMode for ClientModeState {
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
        let state = context.state::<ClientModeState>();
        let (hide_preview, preview_is_info) = {
            let state = state.borrow();
            (state.hide_preview_this_pane, state.preview_is_info)
        };
        item.client()
            .draw(context, hide_preview, preview_is_info, draw, width, height);
    }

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

    fn sort(_context: &mut ModeCtx<'_>, _tree: &ModeTree, sort: &mut SortCriteria) {
        sort.order_seq = &WINDOW_CLIENT_ORDER_SEQUENCE;
        if sort.order == SortOrder::SORT_END {
            sort.order = WINDOW_CLIENT_ORDER_SEQUENCE[0];
        }
    }

    fn help(_context: &mut ModeCtx<'_>, _tree: &ModeTree) -> Option<crate::ui::mode_tree::ModeTreeHelp> {
        Some(crate::ui::mode_tree::ModeTreeHelp {
            width: 0,
            item: b"client",
            lines: &WINDOW_CLIENT_HELP_LINES,
        })
    }
}
fn window_client_mode_teardown(context: &mut ModeCtx<'_>, _args: ()) {
    let tree = context
        .state::<ClientModeState>()
        .borrow()
        .tree
        .clone();
    tree.close(context.core());
}

fn window_client_mode_resize(context: &mut ModeCtx<'_>, (sx, sy): (u32, u32)) {
    let tree = context
        .state::<ClientModeState>()
        .borrow()
        .tree
        .clone();
    tree.resize(context.core(), sx, sy);
}

fn window_client_mode_update(context: &mut ModeCtx<'_>, _args: ()) {
    let state = context.state::<ClientModeState>();
    let tree = {
        let state = state.borrow();
        state
            .tree
            .clone()
    };
    tree.rebuild(context.core());
    tree.draw(context.core());
    tree.mark_redraw(context.core());
}

fn window_client_mode_key(context: &mut ModeCtx<'_>, arguments: ModeKeyArgs<'_>) {
    let core = context.core();
    let mut key = arguments.key;
    let state = context.state::<ClientModeState>();
    let (tree, command) = {
        let state = state.borrow();
        (
            state
                .tree
                .clone(),
            state
                .command
                .clone(),
        )
    };
    let detach = |item: &Rc<ClientModeItem>, key: Key| {
        if Rc::ptr_eq(
            item,
            &tree
                .current_item()
                .client(),
        ) {
            tree.down(false);
        }
        if key == Key::from_char('d') || key == Key::from_char('D') {
            crate::app::server_actions::ServerActions::new(context.core())
                .detach_client(item.key, MessageType::MSG_DETACH);
        } else if key == Key::from_char('x') || key == Key::from_char('X') {
            crate::app::server_actions::ServerActions::new(context.core())
                .detach_client(item.key, MessageType::MSG_DETACHKILL);
        } else if key == Key::from_char('z') || key == Key::from_char('Z') {
            crate::app::server_actions::ServerActions::new(context.core()).suspend_client(item.key);
        }
    };
    let mut finished = tree.handle_key(context.core(), arguments.client, &mut key, arguments.mouse, None, None);
    match u64::from(key) {
        100 | 120 | 122 => {
            let item = tree
                .current_item()
                .client();
            detach(&item, key);
            tree.rebuild(core);
        }
        68 | 88 | 90 => {
            tree.each_tagged(|item| detach(&item.client(), key), false);
            tree.rebuild(core);
        }
        105 => {
            let preview_is_info = {
                let mut state = state.borrow_mut();
                state.preview_is_info = !state.preview_is_info;
                state.preview_is_info
            };
            if preview_is_info {
                tree.set_view_name(b"info");
            } else {
                tree.set_view_name(b"preview");
            }
            tree.rebuild(core);
        }
        13 => {
            let item = tree
                .current_item()
                .client();
            let name = context
                .core()
                .with_registry(|registry| {
                    BString::from(
                        registry
                            .client(item.key)
                            .expect("pinned client")
                            .tty_name(),
                    )
                });
            ModeTree::run_command(context.core(), arguments.client, None, &command, &name);
            finished = true;
        }
        _ => {}
    }
    if finished || server_client_how_many(context.core()) == 0 {
        window_pane_reset_mode(context.core(), context.pane_key());
    } else {
        tree.draw(core);
        tree.mark_redraw(core);
    }
}
