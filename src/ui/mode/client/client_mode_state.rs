use super::ClientModeItem;
use crate::client::ClientPins;
use crate::emulator::screen::Screen;
use crate::format::FormatTree;
use crate::format::{FormatContext, FormatFlags, FormatTag, format_true};
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::model_key::ClientPin;
use crate::kernel::sort::{SortCriteria, SortOrder};
use crate::ui::mode::list::object_tag;
use crate::ui::mode::list::{ModeTree, ModeTreeHelp, TreeDraw, TreeItem, TreeMode};
use crate::ui::mode::panes::WindowPanesFlags;
use crate::ui::mode::{ModeCtx, ModeFreed, ModeKind, descriptor::WindowModeDescriptor, state::ModeStateScreen};
use crate::ui::sort::sort_get_clients;
use bstr::{BStr, BString, ByteSlice};
use std::{ffi::CStr, rc::Rc};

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

pub const WINDOW_CLIENT_DEFAULT_COMMAND: &CStr = c"detach-client -t '%%'";
pub const WINDOW_CLIENT_DEFAULT_KEY_FORMAT: &CStr =
    c"#{?#{e|<:#{line},10},#{line},#{e|<:#{line},36},M-#{a:#{e|+:97,#{e|-:#{line},10}}}}";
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
    WindowModeDescriptor::new(ModeKind::Client, c"client-mode", WindowPanesFlags::empty());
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
            let tag = ui
                .clients()
                .with_clients(|clients| {
                    clients
                        .client(key)
                        .map_or(0, object_tag)
                });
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
        _tag: &mut u64,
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
pub(in crate::ui::mode) fn window_client_mode_teardown(context: &mut ModeCtx<'_>) -> ModeFreed {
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
pub(in crate::ui::mode) fn window_client_mode_resize(context: &mut ModeCtx<'_>, (sx, sy): (u32, u32)) {
    let tree = context
        .state::<ClientModeState>()
        .borrow()
        .tree
        .clone();
    tree.resize(context.ui(), sx, sy);
}

/// Rebuilds client rows, draws the current preview and schedules pane redraw.
/// Port of `window_client_update()`.
pub(in crate::ui::mode) fn window_client_mode_update(context: &mut ModeCtx<'_>) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::core::CoreState;
    use crate::app::driver::RoleDriver;
    use crate::client::ClientView;
    use crate::client::test_support::{register_test_client_with_flags_and_session, session};
    use crate::config::test_support::install_non_command_defaults;
    use crate::kernel::DeferredFree;
    use crate::kernel::geometry::Size;
    use crate::kernel::model_key::PaneKey;
    use crate::mux::session::Sessions;
    use crate::mux::window::test_support::pane;
    use crate::ui::mode::Modes;
    use crate::ui::mode::list::test_support;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::Arc;
    use std::task::{Context, Wake, Waker};

    /// Installs a real client mode with a retained window but no process or terminal requirements.
    fn client_mode(core: &CoreState) -> (PaneKey, ModeTree) {
        install_non_command_defaults(core);
        let pane = pane(
            core,
            Size {
                width: 80,
                height: 24,
            },
        );
        core.mux_borrow()
            .with_registry_and_screens_mut(|registry, screens| {
                let pane = registry
                    .pane_mut(pane)
                    .unwrap();
                screens
                    .get_mut(pane.model_key())
                    .unwrap()
                    .base_mut()
                    .init(
                        core.ui_borrow()
                            .with_mode(|input| input.screen_resources()),
                        80,
                        24,
                        0,
                    );
                let window = pane
                    .window_key()
                    .unwrap();
                // The fixture has no session link; retain its window across mode notifications.
                registry
                    .pin_window(window)
                    .unwrap();
            });
        assert!(crate::command::interaction::mode::entry::ModeEntry::new(core.command_borrow()).set_pane(
            pane,
            None,
            &WINDOW_CLIENT_MODE,
            None,
            None,
            None
        ));
        let tree = Modes::new(core.ui_borrow())
            .with_current(pane, |context| {
                let state = context.state::<ClientModeState>();
                state
                    .borrow()
                    .tree
                    .clone()
            })
            .unwrap();
        (pane, tree)
    }

    /// Filtering owns every attached candidate until the next build or teardown, not the last snapshot.
    #[test]
    fn filtered_rebuild_pins_all_attached_candidates_independently_of_snapshots() {
        let core = crate::app::core::test_support::test_core();
        let clients = core.client_borrow();
        let session = session(&core, b"row-filter");
        let keys = [b"first".as_slice(), b"second"].map(|name| {
            register_test_client_with_flags_and_session(&core, name, ClientFlags::ATTACHED, Some(session))
        });
        let unattached =
            register_test_client_with_flags_and_session(&core, b"unattached", ClientFlags::EXIT, Some(session));
        let sessionless =
            register_test_client_with_flags_and_session(&core, b"sessionless", ClientFlags::ATTACHED, None);
        let (pane, tree) = client_mode(&core);
        let snapshot = tree.current_item();
        let last_snapshot = snapshot.clone();
        let filtered = test_support::tree();
        Modes::new(core.ui_borrow())
            .with_current(pane, |context| {
                let mut sort = SortCriteria::new(SortOrder::SORT_NAME, 0, &[]);
                ClientModeState::build_rows(context, &filtered, &mut sort, Some(BStr::new(b"0")));
                assert_eq!(
                    context
                        .state::<ClientModeState>()
                        .borrow()
                        .rows
                        .len(),
                    keys.len()
                );
            })
            .unwrap();
        assert!(test_support::row_names(&filtered).is_empty());
        for key in keys {
            assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(2));
        }
        for key in [unattached, sessionless] {
            assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(1));
        }

        crate::server::pane_mode::reset_pane(core.server_borrow(), pane);
        assert!(
            test_support::lifetime(&tree)
                .get()
                .is_none()
        );
        for key in keys {
            assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(1));
        }
        drop(tree);
        drop(snapshot);
        drop(last_snapshot);
        for key in keys {
            assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(1));
        }
        assert_eq!(core.deferred_free_turn_cutoff(10), 0);
    }

    /// Stops exactly at the deferred-free wake, before the caller can perform its next stage.
    struct HaltOnWake;

    impl Wake for HaltOnWake {
        fn wake(self: Arc<Self>) {
            panic!("observed deferred-free wake");
        }
    }

    /// A final-pin wake interrupts the old round before any candidate in the new round is retained.
    #[test]
    fn previous_round_is_released_before_new_candidates_are_retained() {
        let core = crate::app::core::test_support::test_core();
        let clients = core.client_borrow();
        let session = session(&core, b"replace-rows");
        let old =
            register_test_client_with_flags_and_session(&core, b"old", ClientFlags::ATTACHED, Some(session));
        let (pane, tree) = client_mode(&core);
        let new =
            register_test_client_with_flags_and_session(&core, b"new", ClientFlags::ATTACHED, Some(session));
        assert!(clients.with_clients_mut(|clients| clients.detach_client(old)));
        ClientView::new(clients, old).release();
        let deferred = clients
            .mux()
            .deferred_frees();
        let waker = Waker::from(Arc::new(HaltOnWake));
        clients
            .mux()
            .pending_work()
            .register(&Context::from_waker(&waker));
        Modes::new(core.ui_borrow())
            .with_current(pane, |context| {
                let mut interrupted = ModeCtx::new(core.ui_borrow(), context.input(), context.id());
                let mut sort = SortCriteria::new(SortOrder::SORT_NAME, 0, &[]);
                let result = catch_unwind(AssertUnwindSafe(|| {
                    ClientModeState::build_rows(&mut interrupted, &tree, &mut sort, None);
                }));
                assert!(result.is_err());
                assert!(
                    context
                        .state::<ClientModeState>()
                        .borrow()
                        .rows
                        .is_empty()
                );
            })
            .unwrap();
        assert_eq!(clients.with_clients(|clients| clients.client_pins(old)), Some(0));
        assert_eq!(clients.with_clients(|clients| clients.client_pins(new)), Some(1));
        let mut remaining = deferred.turn_cutoff(10);
        assert_eq!(deferred.pop(&mut remaining), Some(DeferredFree::Client(old)));
        assert_eq!(deferred.pop(&mut remaining), None);
        crate::server::pane_mode::reset_pane(core.server_borrow(), pane);
    }

    /// The final-pin wake cannot occur until routing, tree rows and screen storage have closed.
    #[test]
    fn teardown_closes_tree_before_releasing_pins_exactly_once() {
        let core = crate::app::core::test_support::test_core();
        let clients = core.client_borrow();
        let session = session(&core, b"close-rows");
        let key = register_test_client_with_flags_and_session(
            &core,
            b"last-row",
            ClientFlags::ATTACHED,
            Some(session),
        );
        let (pane, tree) = client_mode(&core);
        let snapshot = tree
            .current_item()
            .client();
        assert!(clients.with_clients_mut(|clients| clients.detach_client(key)));
        ClientView::new(clients, key).release();
        let deferred = clients
            .mux()
            .deferred_frees();
        let waker = Waker::from(Arc::new(HaltOnWake));
        clients
            .mux()
            .pending_work()
            .register(&Context::from_waker(&waker));
        Modes::new(core.ui_borrow())
            .with_current(pane, |context| {
                let mut interrupted = ModeCtx::new(core.ui_borrow(), context.input(), context.id());
                let result = catch_unwind(AssertUnwindSafe(|| window_client_mode_teardown(&mut interrupted)));
                assert!(result.is_err());
                assert!(
                    context
                        .state::<ClientModeState>()
                        .borrow()
                        .rows
                        .is_empty()
                );
            })
            .unwrap();
        assert!(
            test_support::lifetime(&tree)
                .get()
                .is_none()
        );
        assert_eq!(Rc::strong_count(&snapshot), 1, "tree rows were not closed before unpin");
        assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(0));
        drop(snapshot);
        let mut remaining = deferred.turn_cutoff(10);
        assert_eq!(deferred.pop(&mut remaining), Some(DeferredFree::Client(key)));
        assert_eq!(deferred.pop(&mut remaining), None);
        crate::server::pane_mode::reset_pane(core.server_borrow(), pane);
        assert_eq!(core.deferred_free_turn_cutoff(10), 0);
    }

    /// Losing a row-only client queues it once on rebuild and reclaims only at the driver boundary.
    #[test]
    fn lost_client_row_pin_is_reclaimed_at_driver_boundary_without_leaks() {
        use crate::app::test_support::connect_client;
        use crate::test_support::started_process;
        use std::os::unix::net::UnixStream;

        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = crate::app::core::test_support::test_core();
        let core = owner.shared_state();
        let session = session(&core, b"lost-rows");
        let (pane, tree) = client_mode(&core);
        let window = core
            .mux_borrow()
            .with_registry(|models| {
                models
                    .pane(pane)
                    .unwrap()
                    .window_key()
                    .unwrap()
            });
        let link = Sessions::new(core.mux_borrow())
            .link_window(session, window, 0)
            .unwrap();
        Sessions::new(core.mux_borrow()).commit_current(session, Some(link));
        let mut driver = RoleDriver::start(owner).unwrap();
        driver.install_process(
            started_process(b"row-client-loss", nix::sys::signal::SigSet::empty()),
            |_, _, _| {},
        );
        let clients = core.client_borrow();
        let baseline_clients = clients.with_clients(|clients| {
            clients
                .clients()
                .count()
        });
        for with_rows in [false, true] {
            let (socket, _remote) = UnixStream::pair().unwrap();
            let key = connect_client(&core, &mut driver, socket.into());
            clients.with_registry_and_clients_mut(|models, clients| {
                let client = clients
                    .client_mut(key)
                    .unwrap();
                client.set_session(models.session(session));
                client.apply_flags(ClientFlags::ATTACHED, ClientFlags::empty());
            });
            let snapshot = if with_rows {
                tree.rebuild(core.ui_borrow());
                Some(tree.current_item())
            } else {
                None
            };
            crate::server::client_loss::server_client_lost(core.server_borrow(), key);
            crate::server::client_loss::server_client_lost(core.server_borrow(), key);
            assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(usize::from(with_rows)));
            if with_rows {
                assert_eq!(core.deferred_free_turn_cutoff(10), 0);
                tree.rebuild(core.ui_borrow());
            }
            driver.retire_peers();
            assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(0));
            assert_eq!(core.deferred_free_turn_cutoff(10), 1);
            driver.dispatch_deferred_frees();
            assert!(clients.with_clients(|clients| {
                clients
                    .client(key)
                    .is_none()
            }));
            assert_eq!(
                clients.with_clients(|clients| clients
                    .clients()
                    .count()),
                baseline_clients
            );
            drop(snapshot);
            assert_eq!(driver.dispatch_deferred_free_turn(|_, _| panic!("client reclaimed twice")), 0);
        }
        crate::server::pane_mode::reset_pane(core.server_borrow(), pane);
    }

    /// Detach and suspend keys resolve row clients synchronously, including tagged snapshots.
    #[test]
    fn detach_and_suspend_keys_read_clients_within_the_same_call() {
        use crate::client::{DetachMode, ExitReply};
        use crate::command::interaction::mode::client::window_client_mode_key;
        use crate::kernel::key::KeyModifiers;
        use crate::ui::mode::descriptor::ModeKeyArgs;

        for key in ['d', 'D', 'x', 'X', 'z', 'Z'] {
            let core = crate::app::core::test_support::test_core();
            let session = session(&core, b"key-rows");
            let keys = [b"first".as_slice(), b"second"].map(|name| {
                register_test_client_with_flags_and_session(&core, name, ClientFlags::ATTACHED, Some(session))
            });
            let (pane, tree) = client_mode(&core);
            let selected = tree
                .current_item()
                .client()
                .client_key();
            Modes::new(core.ui_borrow())
                .with_current(pane, |context| {
                    if key.is_ascii_uppercase() {
                        window_client_mode_key(
                            core.command_borrow(),
                            context,
                            ModeKeyArgs {
                                client: None,
                                key: Key::from_char('t') | KeyModifiers::CTRL,
                                mouse: None,
                            },
                        );
                        assert_eq!(tree.tagged_count(), keys.len() as u32);
                    }
                    window_client_mode_key(
                        core.command_borrow(),
                        context,
                        ModeKeyArgs {
                            client: None,
                            key: Key::from_char(key),
                            mouse: None,
                        },
                    );
                    for client_key in keys {
                        let targeted = key.is_ascii_uppercase() || client_key == selected;
                        core.client_borrow()
                            .with_clients(|clients| {
                                let client = clients
                                    .client(client_key)
                                    .expect("same-call row client");
                                if targeted && !matches!(key, 'z' | 'Z') {
                                    let mode = if matches!(key, 'd' | 'D') {
                                        DetachMode::Detach
                                    } else {
                                        DetachMode::KillParent
                                    };
                                    assert!(
                                        client
                                            .flags()
                                            .contains(ClientFlags::EXIT)
                                    );
                                    assert_eq!(
                                        client.exit_reply(),
                                        &ExitReply::Detach {
                                            mode,
                                            session: BString::from(b"key-rows")
                                        }
                                    );
                                } else {
                                    assert!(
                                        !client
                                            .flags()
                                            .contains(ClientFlags::EXIT)
                                    );
                                }
                            });
                    }
                })
                .unwrap();
            crate::server::pane_mode::reset_pane(core.server_borrow(), pane);
            for client_key in keys {
                assert_eq!(
                    core.client_borrow()
                        .with_clients(|clients| clients.client_pins(client_key)),
                    Some(1)
                );
            }
        }
    }

    mod ordering {
        use super::super::*;
        use crate::client::test_support::register_test_client_with_flags;

        /// Given attached clients and an unattached one, when listed, then only attached names are sorted.
        #[test]
        fn attached_names_sort_in_both_directions() {
            // Given
            let core = crate::app::core::test_support::test_core();
            for (name, attached) in [(b"z".as_slice(), true), (b"a", true), (b"hidden", false)] {
                let flags = if attached {
                    ClientFlags::ATTACHED
                } else {
                    ClientFlags::empty()
                };
                register_test_client_with_flags(&core, name, flags);
            }
            let mut criteria = SortCriteria::new(SortOrder::SORT_NAME, 0, &[]);
            for (reversed, expected) in [(0, [b"a", b"z"]), (1, [b"z", b"a"])] {
                criteria.set_reversed(reversed);
                // When
                let keys = sort_get_clients(
                    core.client_borrow()
                        .clients(),
                    &criteria,
                );
                let names: Vec<_> = core
                    .client_borrow()
                    .with_clients(|clients| {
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
