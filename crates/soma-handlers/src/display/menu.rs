use bstr::BString;
use soma_cell::border::{BoxLines, PaneBorderLines};
use soma_cell::geometry::{Point, Rect, Size};
use soma_cell::style::RangeType;
use soma_client::client::Client;
use soma_client::client_flags::ClientFlags;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::cmd_cx::CmdCx;
use soma_command::queue::executor::{CmdAsync, CmdExec, CmdResult, CommandFailure, CommandResult};
use soma_command::target::find_state::FindState;
use soma_config::options::option_def::OptionDef;
use soma_config::options::option_owner::OptionOwner;
use soma_error::error::{CommandError, Error, MuxError, NumberArgument, Result, UiError};
use soma_events::payload::notification::Notification;
use soma_events::payload::notification_data::NotificationData;
use soma_format::expander::format_single_from_target;
use soma_format::format_tree::FormatTree;
use soma_id::model_key::{ClientKey, PaneKey, WindowKey};
use soma_id::queue_item::QueueFlow;
use soma_interaction::spawn::spawn_context::{SpawnContext, spawn_pane};
use soma_key::key::Key;
use soma_key::mouse::MouseEvent;
use soma_language::arg_value::ArgValue;
use soma_language::args::Args;
use soma_language::command::Command;
use soma_language::target::FindFlags;
use soma_log::log_bytes::LogBytes;
use soma_log::log_debug;
use soma_mux::layout::layout_tree::layout_floating_pane;
use soma_mux::spawn::flags::SpawnFlags;
use soma_mux::window::flags::PaneFlags;
use soma_mux::window::layout_types::LayoutGeometry;
use soma_server::server_actions::ServerActions;
use soma_server::window_menu::display_menu as menu_display;
use soma_server::{event_dispatch, window_zoom};
use soma_text::strtonum;
use soma_text::strtonum::StrtonumError;
use soma_text::utf8::bytes::is_c_space;
use soma_turn::completion::Completion;
use soma_ui::overlay::menu::{Menu, MenuDisplayOptions, MenuFlags, MenuItemSpec, MenuKeyInput};
use soma_ui::status::view::StatusView;

/// Clips a signed coordinate to the inclusive range where the rectangle fits.
fn popup_clamp_position(position: i64, size: u32, client_size: u32) -> u32 {
    let last = client_size.saturating_sub(size);
    position.clamp(0, i64::from(last)) as u32
}

/// Reads a decimal prefix like upstream `strtol`, ignoring suffixes and saturating overflow.
/// Missing digits yield zero; leading C whitespace and one sign are accepted.
fn position_number(text: &[u8]) -> i64 {
    let start = text
        .iter()
        .position(|byte| !is_c_space(*byte))
        .unwrap_or(text.len());
    let number = match &text[start..] {
        [b'-' | b'+', rest @ ..] => rest,
        rest => rest,
    };
    let digits = number
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    let end = text.len() - number.len() + digits;
    match strtonum::strtonum(&text[..end], i64::MIN, i64::MAX) {
        Ok(value) => value,
        Err(StrtonumError::TooSmall) => i64::MIN,
        Err(StrtonumError::TooLarge) => i64::MAX,
        Err(StrtonumError::Invalid) => 0,
    }
}

/// Adds already-computed coordinate variables without borrowing live geometry during expansion.
fn add_position_numbers(tree: &mut FormatTree<'_>, numbers: &[(&[u8], i64)]) {
    for &(name, number) in numbers {
        tree.add(name, |message| write!(message, "{number}"));
    }
}

/// Expands x before y, logs both, and converts bottom-relative y to a clipped top-left origin.
/// Both upstream positioning functions share these aliases and decimal-prefix rules; `bounds`
/// selects the client or window coordinate space. Format expansion may reenter the command.
fn expanded_position(
    tree: &mut FormatTree<'_>,
    arguments: &Args,
    size: Size,
    bounds: Size,
    log_name: &str,
) -> Point {
    let x_format: &[u8] = match arguments.get(b'x') {
        None => b"#{popup_centre_x}",
        Some(value) if value == b"C" => b"#{popup_centre_x}",
        Some(value) if value == b"R" => b"#{popup_pane_right}",
        Some(value) if value == b"P" => b"#{popup_pane_left}",
        Some(value) if value == b"M" => b"#{popup_mouse_centre_x}",
        Some(value) if value == b"L" => b"#{popup_last_x}",
        Some(value) if value == b"W" => b"#{popup_window_status_line_x}",
        Some(value) => value,
    };
    let expanded_x = tree.expand(x_format);
    let x = popup_clamp_position(position_number(&expanded_x), size.width, bounds.width);
    log_debug!(
        "{}: -x: {} = {} = {} (-w {})",
        log_name,
        LogBytes::new(x_format),
        LogBytes::new(&expanded_x),
        x,
        size.width
    );
    let y_format: &[u8] = match arguments.get(b'y') {
        None => b"#{popup_centre_y}",
        Some(value) if value == b"C" => b"#{popup_centre_y}",
        Some(value) if value == b"P" => b"#{popup_pane_bottom}",
        Some(value) if value == b"M" => b"#{popup_mouse_top}",
        Some(value) if value == b"L" => b"#{popup_last_y}",
        Some(value) if value == b"S" => b"#{popup_status_line_y}",
        Some(value) if value == b"W" => b"#{popup_window_status_line_y}",
        Some(value) => value,
    };
    let expanded_y = tree.expand(y_format);
    let number = position_number(&expanded_y);
    let number = if number < i64::from(size.height) {
        0
    } else {
        number - i64::from(size.height)
    };
    let y = popup_clamp_position(number, size.height, bounds.height);
    log_debug!(
        "{}: -y: {} = {} = {} (-h {})",
        log_name,
        LogBytes::new(y_format),
        LogBytes::new(&expanded_y),
        y,
        size.height
    );
    Point {
        x,
        y,
    }
}

/// Owned window-relative geometry for menu and compatibility floating-pane positioning.
/// No registry borrow survives format expansion, including signed floating-pane offsets.
struct DisplayPosition {
    viewport: Rect,
    window: Size,
    pane: Rect<i32>,
    last: Point,
    status_at: Option<u32>,
    status_lines: u32,
    status_position: u32,
    window_status: Option<Point>,
}

impl DisplayPosition {
    /// Copies live target/client geometry and the first matching status range before expansion.
    /// The command must have a live pane, winlink, window, session and target client.
    /// Port of the snapshot phase in `cmd_display_menu_get_menu_pos()`; Rust ends borrows before expansion.
    /// # Panics
    /// The resolved models/client must exist, and the status-line count must fit its entry array.
    fn from_client(ctx: &CmdCtx<'_, '_>, client: ClientKey) -> Self {
        // Step 1: resolve status geometry before taking the joint model/client borrow.
        let command = ctx.command_borrow();
        let target = ctx.target();
        let window_key = target
            .window_key()
            .expect("display target window key");
        let status_at = StatusView::new(command.ui()).at_line(client);
        let status_lines = StatusView::new(command.ui()).line_size(client);
        // Step 2: copy pane, viewport and status-range coordinates without retaining live references.
        let (window, pane, viewport, window_status) = command
            .clients()
            .with_registry_and_clients(|models, clients| {
                let window = models
                    .window(window_key)
                    .expect("display window is live");
                let pane = models
                    .pane(
                        target
                            .pane_key()
                            .expect("display target pane key"),
                    )
                    .expect("display pane is live");
                let winlink = models
                    .winlink(
                        target
                            .winlink_key()
                            .expect("display target link key"),
                    )
                    .expect("display link is live");
                let client = clients
                    .client(client)
                    .expect("display client is live");
                let window_status = menu_window_status_position(client, status_lines, winlink.index());
                (
                    window.size(),
                    Rect {
                        origin: pane.position(),
                        size: pane.size(),
                    },
                    client
                        .tty()
                        .viewport()
                        .area,
                    window_status,
                )
            });
        // Step 3: read the last menu origin and session placement policy after releasing the joint borrow.
        let last = command
            .ui()
            .with_window_ui(window_key, |ui| ui.menu_last())
            .unwrap_or_default();
        let session = target
            .session_key()
            .expect("display target session key");
        Self {
            viewport,
            window,
            pane,
            last,
            status_at,
            status_lines,
            status_position: command
                .formats()
                .options(OptionOwner::Session(session))
                .number(b"status-position") as u32,
            window_status,
        }
    }

    /// Port of `cmd_display_menu_get_menu_pos()`: expands a window-relative menu origin.
    /// Menus larger than the window clip to zero rather than refusing display. Mouse coordinates
    /// remove status rows and include the viewport offset before format expansion and logging.
    fn menu(&self, ctx: &CmdCtx<'_, '_>, arguments: &Args, size: Size) -> Point {
        // Step 1: add status anchors to a fresh tree before pane and mouse aliases can be expanded.
        let command = ctx.command_borrow();
        let mut format_tree = FormatTree::from_target(command.formats(), ctx.item_id());
        let tree = &mut *format_tree;
        if self
            .status_at
            .is_some()
            && self.status_lines != 0
        {
            let row = if self.status_position == 0 {
                size.height
            } else {
                self.window
                    .height
            };
            if let Some(range) = self.window_status {
                add_position_numbers(
                    tree,
                    &[
                        (
                            b"popup_window_status_line_x",
                            i64::from(
                                range.x
                                    + self
                                        .viewport
                                        .origin
                                        .x,
                            ),
                        ),
                        (b"popup_window_status_line_y", i64::from(row)),
                    ],
                );
            }
            add_position_numbers(tree, &[(b"popup_status_line_y", i64::from(row))]);
        }

        // Step 2: install window/pane aliases before taking the command's mouse-event snapshot.
        self.add_geometry_numbers(tree, size);
        let mouse = ctx
            .key_event()
            .m;
        self.add_mouse_numbers(tree, &mouse, size);
        // Step 3: expand x then y, retaining the upstream log names and clipping rules.
        expanded_position(tree, arguments, size, self.window, "cmd_display_menu_get_menu_pos")
    }

    /// Adds window, last-menu and pane anchors from `cmd_display_menu_get_menu_pos()` without live reads.
    /// Floating offsets retain upstream unsigned wrapping; y values remain bottom-relative until expansion.
    fn add_geometry_numbers(&self, tree: &mut FormatTree<'_>, size: Size) {
        let Size {
            width,
            height,
        } = size;
        let window = self.window;
        let last = self.last;
        let max_y = if window.height > height {
            i64::from(window.height - height)
        } else {
            0
        };
        let centre_x = ((i64::from(window.width) - 1) / 2 - i64::from(width / 2)).max(0);
        let centre_y = (i64::from(window.height) - 1) / 2 + i64::from(height / 2);
        let centre_y = if centre_y >= i64::from(window.height) {
            max_y
        } else {
            centre_y
        };
        let origin = self
            .pane
            .origin;
        let pane_size = self
            .pane
            .size;
        // Wraps like C: floating pane offsets may be negative relative to the window.
        let pane_top = i64::from((origin.y as u32).wrapping_add(height));
        let pane_top = if pane_top >= i64::from(window.height) {
            max_y
        } else {
            pane_top
        };
        add_position_numbers(
            tree,
            &[
                (b"popup_last_x", i64::from(last.x)),
                (b"popup_last_y", i64::from(last.y + height)),
                (b"popup_width", i64::from(width)),
                (b"popup_height", i64::from(height)),
                (b"popup_centre_x", centre_x),
                (b"popup_centre_y", centre_y),
                (b"popup_pane_top", pane_top),
                (b"popup_pane_bottom", i64::from((origin.y as u32).wrapping_add(pane_size.height))),
                (b"popup_pane_left", i64::from(origin.x as u32)),
                (
                    b"popup_pane_right",
                    (i64::from(origin.x) + i64::from(pane_size.width) - i64::from(width)).max(0),
                ),
            ],
        );
    }

    /// Adds mouse anchors from `cmd_display_menu_get_menu_pos()` only for a valid report.
    /// Status rows are removed in viewport coordinates; top/bottom aliases keep their asymmetric clamps.
    fn add_mouse_numbers(&self, tree: &mut FormatTree<'_>, mouse: &MouseEvent, size: Size) {
        if !mouse.valid {
            return;
        }
        let Size {
            width,
            height,
        } = size;
        let window = self.window;
        let max_y = if window.height > height {
            i64::from(window.height - height)
        } else {
            0
        };
        let offset = self
            .viewport
            .origin;
        let visible_height = self
            .viewport
            .size
            .height;
        // Mouse input plus the viewport remains unsigned; status rows are removed before placing a menu.
        let mouse_x = i64::from(
            mouse
                .x
                .wrapping_add(offset.x),
        );
        let mouse_y = if mouse.status_at == Some(0) {
            if mouse.y >= mouse.status_lines {
                i64::from(mouse.y) - i64::from(mouse.status_lines) + i64::from(offset.y)
            } else {
                i64::from(offset.y)
            }
        } else if mouse
            .bottom_status_row()
            .is_some_and(|row| mouse.y >= row)
        {
            i64::from(
                offset
                    .y
                    .wrapping_add(visible_height)
                    .wrapping_sub(1),
            )
        } else {
            i64::from(
                mouse
                    .y
                    .wrapping_add(offset.y),
            )
        };
        let centre_y = mouse_y - i64::from(height / 2);
        let centre_y = if centre_y + i64::from(height) >= i64::from(window.height) {
            max_y
        } else {
            centre_y
        };
        let mouse_top = mouse_y + i64::from(height);
        let mouse_top = if mouse_top >= i64::from(window.height) {
            i64::from(window.height - 1)
        } else {
            mouse_top
        };
        add_position_numbers(
            tree,
            &[
                (b"popup_mouse_x", mouse_x),
                (b"popup_mouse_y", mouse_y),
                (b"popup_mouse_centre_x", (mouse_x - i64::from(width / 2)).max(0)),
                (b"popup_mouse_centre_y", centre_y),
                (b"popup_mouse_top", mouse_top),
                (b"popup_mouse_bottom", (mouse_y - i64::from(height)).max(0)),
            ],
        );
    }
}

/// Finds the first status range for a winlink, preserving row/range order from `cmd_display_menu_get_menu_pos()`.
/// Called inside the existing client borrow; it neither expands formats nor borrows other stores.
/// # Panics
/// `status_lines` must not exceed the client's fixed status-entry array.
fn menu_window_status_position(client: &Client, status_lines: u32, index: i32) -> Option<Point> {
    client.status_entries()[..status_lines as usize]
        .iter()
        .enumerate()
        .find_map(|(row, entry)| {
            let range = entry
                .ranges()
                .iter()
                .find(|range| range.range_type == RangeType::Window && range.range_argument == index as u32)?;
            Some(Point {
                x: range.start,
                y: row as u32,
            })
        })
}

pub(crate) const CMD_DISPLAY_MENU_EXEC: CmdExec = cmd_display_menu_exec;
/// Builds display-popup's command-owned pane-exit wait.
pub(crate) const DISPLAY_POPUP: CmdAsync = |cx| Box::pin(display_popup(cx));
/// Port of `cmd_display_menu_exec()`: builds menu entries in argument order, then positions/displays them.
/// Requires a resolved pane and target client. Reports choice, arity and border errors in upstream
/// order; empty menus and display refusals finish normally without waiting on an overlay.
/// # Panics
/// The resolved target/client and argument string slots must remain valid during dispatch.
/// # Errors
/// Reports invalid starting choices, incomplete item triples or unknown menu borders.
fn cmd_display_menu_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    // Step 1: validate the starting choice before title expansion or allocating menu items.
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let target = ctx.target();
    let event = ctx.key_event();
    let client = ctx
        .target_client_key()
        .expect("menu client key");
    let starting_choice = menu_starting_choice(ctx, arguments)?;
    let title = match arguments.get(b'T') {
        Some(format) => format_single_from_target(command_pack.formats(), ctx.item_id(), format),
        None => BString::default(),
    };
    let mux = command_pack.mux();
    let mut menu = Menu::new(mux.widths(), &title);
    // Step 2: populate items before validating borders, so empty menus never expand their position.
    add_menu_items(ctx, arguments, client, target, &mut menu)?;
    if menu.count() == 0 {
        return Ok(QueueFlow::Normal);
    }
    let lines = menu_border_lines(ctx, arguments, target)?;
    let inputs = DisplayPosition::from_client(ctx, client);
    let position = inputs.menu(ctx, arguments, menu.size(lines));
    // Step 3: transfer the menu to display with the original event snapshot and flag precedence.
    let mut flags = MenuFlags::empty();
    if arguments.flag_count(b'O') != 0 {
        flags |= MenuFlags::STAY_OPEN;
    }
    if !event
        .m
        .valid
        && arguments.flag_count(b'M') == 0
    {
        flags |= MenuFlags::NO_MOUSE;
    }
    let _ = menu_display(
        command_pack.server(),
        menu,
        client,
        MenuDisplayOptions {
            flags,
            starting_choice,
            event: Some(MenuKeyInput {
                key: event.key,
                mouse: &event.m,
            }),
            position,
            lines,
            styles: [
                arguments
                    .get(b's')
                    .map(AsRef::as_ref),
                arguments
                    .get(b'H')
                    .map(AsRef::as_ref),
                arguments
                    .get(b'S')
                    .map(AsRef::as_ref),
            ],
            target: Some(&target.snapshot()),
            callback: None,
        },
    );
    Ok(QueueFlow::Normal)
}

/// Parses the initial selection from `cmd_display_menu_exec()` before any title expansion.
/// `-` means no selected item; the accepted unsigned value retains C's signed assignment.
/// # Errors
/// Reports and returns a starting-choice numeric refusal.
fn menu_starting_choice(ctx: &CmdCtx<'_, '_>, arguments: &Args) -> Result<i32> {
    Ok(match arguments.get(b'C') {
        None => 0,
        Some(choice) if choice == b"-" => -1,
        Some(_) => arguments
            .number(b'C', 0, i64::from(u32::MAX))
            .map_err(|refusal| {
                let error = Error::from(CommandError::ArgumentsNumber {
                    argument: NumberArgument::StartingChoice,
                    refusal,
                });
                ctx.report(&error);
                error
            })? as i32,
    })
}

/// Appends separators and item triples in the argument order of `cmd_display_menu_exec()`.
/// Borrows the caller-owned menu so its title and event retain their original release order on failure.
/// # Panics
/// Parsed name/key/command slots must be strings; the resolved target/client must be live for expansion.
/// # Errors
/// Reports incomplete triples before border validation, retaining already-added items until caller cleanup.
fn add_menu_items(
    ctx: &CmdCtx<'_, '_>,
    arguments: &Args,
    client: ClientKey,
    target: &FindState,
    menu: &mut Menu,
) -> Result<()> {
    let command = ctx.command_borrow();
    let mux = command.mux();
    let clients = command.clients();
    let count = arguments.count();
    let mut index = 0;
    while index != count {
        let name = arguments
            .string(index)
            .expect("menu name index is in range");
        index += 1;
        let spec = if name.is_empty() {
            MenuItemSpec {
                name: b"",
                key: Key::NONE,
                command: None,
            }
        } else {
            if count - index < 2 {
                let error = Error::from(CommandError::ArgumentsNotEnough);
                ctx.report(&error);
                return Err(error);
            }
            let key_name = arguments
                .string(index)
                .expect("menu key index is in range");
            let key = Key::from_name(mux.widths(), clients.characters(), key_name).unwrap_or(Key::UNKNOWN);
            let command = arguments
                .string(index + 1)
                .expect("menu command index is in range");
            index += 2;
            MenuItemSpec {
                name,
                key,
                command: Some(command),
            }
        };
        menu.add_item(command.ui(), spec, Some(ctx.item_id()), client, Some(&target.snapshot()));
    }
    Ok(())
}

/// Resolves the border phase of `cmd_display_menu_exec()` only after nonempty menu construction.
/// An explicit choice uses the fixed schema; absent `-b` reads the target window's inherited option.
/// # Panics
/// The fixed menu-border schema and the resolved target window must exist.
/// # Errors
/// Reports and returns an unknown explicit menu-border choice before positioning.
fn menu_border_lines(ctx: &CmdCtx<'_, '_>, arguments: &Args, target: &FindState) -> Result<BoxLines> {
    Ok(if let Some(value) = arguments.get(b'b') {
        // The choice schema is fixed; no live window option borrow is needed to validate it.
        let definition = OptionDef::find(b"menu-border-lines").expect("menu-border-lines schema");
        let choice = match definition.choice_index(value) {
            Ok(choice) => choice,
            Err(_) => {
                let error = Error::from(UiError::MenuBorderLinesUnknown {
                    value: BString::from(value),
                });
                ctx.report(&error);
                return Err(error);
            }
        };
        BoxLines::from_option(choice as i64)
    } else {
        let command = ctx.command_borrow();
        let owner = OptionOwner::Window(
            target
                .window_key()
                .expect("menu window key"),
        );
        BoxLines::from_option(
            command
                .formats()
                .options(owner)
                .number(b"menu-border-lines"),
        )
    })
}
/// Compatibility command creating a modal floating pane without firing the split-window hook.
/// Border, height and width validation precede placement; the queue waits for the pane's lifetime.
/// Port of `cmd_display_popup_exec()`; the spawn context remains caller-owned through final redraw.
/// # Panics
/// The resolved models/client and the newly spawned pane/process records must remain registered.
/// # Errors
/// Reports border/dimension refusals or pane creation failure, popping temporary zoom before the latter.
async fn display_popup(cx: CmdCx) -> CommandResult {
    let wait = cx
        .step(|ctx| cmd_display_popup_exec(ctx.command(), ctx))
        .await
        .map_err(CommandFailure::Reported)?;

    if let Some(receiver) = wait {
        let _ = cx
            .wait(receiver)
            .await;
    }

    Ok(())
}

/// Runs popup admission and publication atomically before awaiting the pane's exit source.
fn cmd_display_popup_exec(command: &Command, ctx: &CmdCtx<'_, '_>) -> Result<Option<Completion<()>>> {
    // Step 1: handle close/control/modal guards before validating any geometry or expanding placement.
    let arguments = command.args();
    let target = ctx.target();
    let command_pack = ctx.command_borrow();
    let mux = command_pack.mux();
    let client = ctx
        .target_client_key()
        .expect("floating pane client key");
    let window = target
        .window_key()
        .expect("floating pane window key");
    let session = target
        .session_key()
        .expect("floating pane session key");
    let (modal, size) = mux.with_registry(|models| {
        let window = models
            .window(window)
            .expect("floating pane window is live");
        (window.modal_key(), window.size())
    });
    if arguments.flag_count(b'C') != 0 {
        if let Some(pane) = modal {
            ServerActions::new(command_pack.server()).kill_pane(pane);
        }
        return Ok(None);
    }
    let control = command_pack
        .clients()
        .with_clients(|clients| {
            clients
                .client(client)
                .expect("floating pane client is live")
                .flags()
                .contains(ClientFlags::CONTROL)
        });
    if control || modal.is_some() {
        return Ok(None);
    }
    let Some((lines, geometry)) = popup_geometry(ctx, arguments, client, size)? else {
        return Ok(None);
    };
    // Step 2: create and spawn under temporary zoom, restoring it before reporting creation failure.
    window_zoom::push_zoom(command_pack.server(), window, false, true);
    let mut spawn = mux.with_registry_mut(|models| {
        let anchor = target
            .pane_in(models)
            .expect("floating pane target is live")
            .layout_cell();
        let cell = layout_floating_pane(
            models
                .window_mut(window)
                .expect("floating pane window is live"),
            anchor,
            geometry,
        );
        let mut spawn = SpawnContext::new(target.session_in(models));
        spawn.set_winlink(target.winlink_in(models));
        spawn.set_pane(target.pane_in(models));
        spawn.set_layout_cell(Some(cell));
        spawn
    });
    prepare_popup_command(&mut spawn, arguments);
    let result = spawn_pane(command_pack, &mut spawn, Some(ctx.item_id()), Some(client));
    window_zoom::pop_zoom(command_pack.server(), window);
    let pane = result.map_err(|cause| {
        let error = Error::from(MuxError::PaneCreate {
            cause: Box::new(cause),
        });
        ctx.report(&error);
        error
    })?;

    // Step 3: commit appearance and its title event before tying queue completion to the pane lifetime.
    configure_popup(ctx, arguments, pane, window, lines);
    let waits = command_pack
        .server()
        .state()
        .pane_waits();
    let receiver = waits.set(pane, Some(ctx.item_id()));
    ServerActions::new(command_pack.server()).redraw_session(session);
    Ok(receiver)
}

/// Resolves border, height, width and placement in the order of `cmd_display_popup_exec()`.
/// Must run after its close/control/modal guards; a too-small rectangle is a silent display refusal.
/// # Panics
/// The fixed border schema and resolved display models/client must exist during placement expansion.
/// # Errors
/// Reports the first border or dimension refusal without changing zoom or creating a layout cell.
fn popup_geometry(
    ctx: &CmdCtx<'_, '_>,
    arguments: &Args,
    client: ClientKey,
    size: Size,
) -> Result<Option<(PaneBorderLines, LayoutGeometry)>> {
    let lines = if arguments.flag_count(b'B') != 0 {
        PaneBorderLines::PANE_LINES_NONE
    } else {
        popup_border_lines(
            arguments
                .get(b'b')
                .map(AsRef::as_ref),
        )
        .inspect_err(|error| ctx.report(error))?
    };
    let dimension = |flag, limit: u32, argument| -> Result<u32> {
        if arguments.flag_count(flag) == 0 {
            return Ok(limit / 2);
        }
        arguments
            .percentage(flag, 1, i64::from(limit), i64::from(limit))
            .map(|value| (value as u32).min(limit))
            .map_err(|refusal| {
                let error = Error::from(CommandError::ArgumentsNumber {
                    argument,
                    refusal,
                });
                ctx.report(&error);
                error
            })
    };
    let height = dimension(b'h', size.height, NumberArgument::Height)?;
    let width = dimension(b'w', size.width, NumberArgument::Width)?;
    let border = u32::from(lines != PaneBorderLines::PANE_LINES_NONE);
    if width < 1 + 2 * border || height < 1 + 2 * border {
        return Ok(None);
    }
    let origin = DisplayPosition::from_client(ctx, client).menu(
        ctx,
        arguments,
        Size {
            width,
            height,
        },
    );
    let geometry = LayoutGeometry {
        sx: width - 2 * border,
        sy: height - 2 * border,
        xoff: (origin.x + border) as i32,
        yoff: (origin.y + border) as i32,
    };
    Ok(Some((lines, geometry)))
}

/// Fills the argv/environment/cwd phase of `cmd_display_popup_exec()` on its existing spawn request.
/// A lone empty command preserves the default-shell rule; raw words and environment order are unchanged.
/// # Panics
/// Environment flag values must be parsed string arguments.
fn prepare_popup_command(spawn: &mut SpawnContext, arguments: &Args) {
    if arguments.count() != 1
        || arguments
            .string(0)
            .is_some_and(|value| !value.is_empty())
    {
        spawn.set_arguments(
            arguments.count(),
            arguments
                .values()
                .iter()
                .enumerate()
                .filter_map(|(index, value)| {
                    if matches!(value, ArgValue::None) {
                        return None;
                    }
                    arguments
                        .string(index)
                        .map(AsRef::as_ref)
                }),
        );
    }
    spawn.add_environment(
        arguments
            .flag_values(b'e')
            .iter()
            .map(|value| {
                value
                    .string()
                    .expect("environment flag values are strings")
                    .as_ref()
            }),
    );
    spawn.set_cwd(
        arguments
            .get(b'd')
            .map(BString::from),
    );
    spawn.set_flags(SpawnFlags::FLOATING | SpawnFlags::MODAL | SpawnFlags::FLOATOVERZOOM);
}

/// Applies the post-spawn options, styles and title event from `cmd_display_popup_exec()`.
/// Runs after temporary zoom is restored and before installing the queue wait item; expansion may reenter.
/// # Panics
/// The newly spawned pane, window and base screen must remain registered during configuration.
fn configure_popup(
    ctx: &CmdCtx<'_, '_>,
    arguments: &Args,
    pane: PaneKey,
    window: WindowKey,
    lines: PaneBorderLines,
) {
    let command = ctx.command_borrow();
    let mux = command.mux();
    // Step 1: establish key capture and exit policy before any appearance options are applied.
    let exit_count = arguments.flag_count(b'E');
    let close_on_key = arguments.flag_count(b'k') != 0;
    let remain = match (exit_count, close_on_key) {
        (0, false) => 1,
        (0, true) => 3,
        (1, _) => 0,
        (_, false) => 2,
        (_, true) => 4,
    };
    mux.with_registry_mut(|models| {
        let pane = models
            .pane_mut(pane)
            .expect("new floating pane is live");
        pane.insert_flags(PaneFlags::CAPTUREALLKEYS);
        if exit_count == 0 {
            pane.insert_flags(PaneFlags::CLOSEONCANCEL);
        }
        let options = pane.options_mut();
        options.set_number(b"pane-border-lines", lines.choice());
        options.set_number(b"remain-on-exit", remain);
        options.set_string(b"remain-on-exit-format", b"", false);
    });

    // Step 2: store raw styles in window/border order; drawing handles invalid style text like C.
    for (flag, names, border_style) in [
        (b's', [b"window-style".as_slice(), b"window-active-style".as_slice()], false),
        (b'S', [b"pane-border-style".as_slice(), b"pane-active-border-style".as_slice()], true),
    ] {
        let Some(value) = arguments.get(flag) else { continue };
        mux.with_registry_mut(|models| {
            let pane = models
                .pane_mut(pane)
                .expect("new floating pane is live");
            for name in names {
                pane.options_mut()
                    .set_string(name, value, false);
            }
            if !border_style {
                mux.screens()
                    .mark_style_changed(pane.model_key(), true);
                mux.screens()
                    .mark_redraw(pane.model_key());
            }
        });
    }
    // Step 3: expand and commit the title before publishing its notification outside registry borrows.
    if let Some(format) = arguments.get(b'T') {
        let title = format_single_from_target(command.formats(), ctx.item_id(), format);
        commit_popup_title(ctx, pane, &title);
        let mut state = FindState::default();
        mux.with_registry(|registry| state.fill_from_pane(registry, pane, FindFlags::empty()));
        let mut event = NotificationData::new();
        event.set_target_keys(command.mux(), state.snapshot());
        event.set_pane_key(command.mux(), b"pane", pane);
        event.set_window_key(command.mux(), b"window", window);
        event.set(b"new_title", &title);
        event_dispatch::fire(command.server(), Notification::PaneTitleChanged(event));
    }
}

/// Maps compatibility popup border spellings to pane-border choices before geometry validation.
/// Port of `cmd_display_popup_get_lines()`; absent/rounded means single, padded means spaces.
/// # Panics
/// The fixed `pane-border-lines` option schema must be registered.
/// # Errors
/// Returns an unknown-choice error using the mapped spelling; reporting belongs to the caller.
fn popup_border_lines(value: Option<&[u8]>) -> Result<PaneBorderLines> {
    let value = match value {
        None | Some(b"rounded") => b"single".as_slice(),
        Some(b"padded") => b"spaces",
        Some(value) => value,
    };
    let definition = OptionDef::find(b"pane-border-lines").expect("pane-border-lines has a schema");
    let choice = definition
        .choice_index(value)
        .map_err(|_| UiError::PaneBorderLinesUnknown {
            value: value.into(),
        })?;
    Ok(PaneBorderLines::from_option(choice as i64))
}

/// Commits popup border options and its base title before the title notification is constructed.
/// This joint model/screen boundary performs no option expansion or callbacks.
///
/// # Panics
/// The newly created floating pane and its screen record must remain registered.
fn commit_popup_title(ctx: &CmdCtx<'_, '_>, key: PaneKey, title: &[u8]) {
    let command = ctx.command_borrow();
    command
        .mux()
        .with_registry_and_screens_mut(|models, screens| {
            let pane = models
                .pane_mut(key)
                .expect("new floating pane is live");
            pane.options_mut()
                .set_number(b"pane-border-status", 1);
            pane.options_mut()
                .set_string(b"pane-border-format", b"#{pane_title}", false);
            let screens = screens
                .get_mut(key)
                .expect("floating pane screens are live");
            screens
                .base_mut()
                .set_title(title, false);
        });
}

#[cfg(test)]
mod tests {
    use soma_error::error::Message;

    use super::*;

    mod display_position {
        use super::super::{popup_clamp_position, position_number};

        mod positioning {
            use super::{popup_clamp_position, position_number};

            /// Given a popup filling the client, when an extreme position is requested, then it stays at the origin.
            #[test]
            fn full_client_popups_clamp_both_signed_extremes() {
                // When / Then
                for position in [i64::MIN, -1, 0, 1, i64::MAX] {
                    assert_eq!(popup_clamp_position(position, 80, 80), 0, "position {position}");
                }
            }

            /// Given a smaller popup, when positioned at its last fitting cell, then the boundary is inclusive.
            #[test]
            fn last_fitting_cell_is_inclusive() {
                // When / Then
                for (position, expected) in [(-1, 0), (0, 0), (69, 69), (70, 70), (71, 70)] {
                    assert_eq!(popup_clamp_position(position, 10, 80), expected, "position {position}");
                }
            }

            /// Given an expanded position, when read as a number, then decimal prefixes and overflow match strtol.
            #[test]
            fn decimal_prefixes_keep_whitespace_sign_suffix_and_overflow() {
                // When / Then
                for (text, expected) in [
                    (b" \t\x0b+17tail".as_slice(), 17),
                    (b"-8\xff", -8),
                    (b"42\0ignored", 42),
                    (b"+", 0),
                    (b"words", 0),
                    (b"9223372036854775808", i64::MAX),
                    (b"-9223372036854775809", i64::MIN),
                ] {
                    assert_eq!(position_number(text), expected, "text {text:?}");
                }
            }
        }

        #[test]
        fn popup_pane_right_on_narrow_client_clips_to_last_fitting_column() {
            // -x R may expand from a window wider than the client.
            assert_eq!(popup_clamp_position(118, 3, 20), 17);
            assert_eq!(popup_clamp_position(-4, 3, 20), 0);
            assert_eq!(popup_clamp_position(2, 20, 20), 0);
        }
    }

    mod popup_arguments {
        #[test]
        fn legacy_borders_map_to_pane_choices_and_removed_flag_is_rejected() {
            use soma_language::catalogue::display::CMD_DISPLAY_POPUP_ENTRY;

            use super::{PaneBorderLines, popup_border_lines};
            for (value, expected) in [
                (None, PaneBorderLines::PANE_LINES_SINGLE),
                (Some(b"rounded".as_slice()), PaneBorderLines::PANE_LINES_SINGLE),
                (Some(b"padded".as_slice()), PaneBorderLines::PANE_LINES_SPACES),
                (Some(b"none".as_slice()), PaneBorderLines::PANE_LINES_NONE),
                (Some(b"double".as_slice()), PaneBorderLines::PANE_LINES_DOUBLE),
            ] {
                assert_eq!(popup_border_lines(value).unwrap(), expected);
            }
            assert!(
                !CMD_DISPLAY_POPUP_ENTRY
                    .args
                    .template
                    .as_bytes()
                    .contains(&b'N')
            );
        }
        use std::rc::Rc;

        use soma_cell::geometry::Size;
        use soma_client::client_flags::ClientFlags;
        use soma_command::queue::queues::cmdq_next;
        use soma_command::target::find_state::FindState;
        use soma_language::target::FindFlags;
        use soma_queue::queue_item_batch::cmdq_get_command;
        use soma_queue::queue_state::{QueueState, QueueStateFlags};
        use soma_test_harness::local_runtime::run_local as run_role;

        use crate::test_fixtures::root::clients as client_support;
        use crate::test_fixtures::{IoFixture, finish_loading, link_window, test_core};

        /// Given competing invalid options, creation reports border, then height, then width;
        /// control and close guards suppress all three, and a tiny display refusal is normal.
        #[test]
        fn create_validation_and_early_guards_keep_error_priority() {
            use soma_command::parser;

            use crate::test_fixtures::live_snapshot;
            run_role(|| async {
                let owner = test_core();
                let core = owner.shared_state();
                let mux = core.mux_borrow();
                let clients = core.client_borrow();
                let session = client_support::session(&core, b"popup-errors");
                let link = link_window(core.server_borrow(), session, 0, b"popup");
                let mut driver = IoFixture::start(owner).unwrap();
                finish_loading(core.command_borrow(), &mut driver.io_context());
                // A detached invoker records raw errors without needing an attached status deadline.
                let invoking = client_support::register_test_client(&core, b"popup-invoker");
                let client = client_support::register_test_client_with_session(&core, b"popup-client", session);
                clients.with_clients_mut(|clients| {
                    clients
                        .client_mut(client)
                        .unwrap()
                        .tty_mut()
                        .set_size(
                            Size {
                                width: 80,
                                height: 24,
                            },
                            Size::default(),
                        );
                });
                let mut target = FindState::default();
                mux.with_registry(|registry| target.fill_from_winlink(registry, link, FindFlags::empty()));
                for (control, text, error) in [
                    (
                        false,
                        b"display-popup -c popup-client -h bad -w bad -b bad".as_slice(),
                        Some(b"pane-border-lines unknown value: bad".as_slice()),
                    ),
                    (false, b"display-popup -c popup-client -h bad -w bad", Some(b"height invalid".as_slice())),
                    (false, b"display-popup -c popup-client -w bad", Some(b"width invalid".as_slice())),
                    (
                        false,
                        b"display-popup -c popup-client -b bad",
                        Some(b"pane-border-lines unknown value: bad".as_slice()),
                    ),
                    (true, b"display-popup -c popup-client -h bad -w bad -b bad", None),
                    (false, b"display-popup -c popup-client -C -h bad -w bad -b bad", None),
                    (false, b"display-popup -c popup-client -h 1 -w 1", None),
                ] {
                    clients.with_clients_mut(|clients| {
                        clients
                            .client_mut(client)
                            .unwrap()
                            .apply_flags(
                                if control {
                                    ClientFlags::CONTROL
                                } else {
                                    ClientFlags::empty()
                                },
                                if control {
                                    ClientFlags::empty()
                                } else {
                                    ClientFlags::CONTROL
                                },
                            );
                    });
                    let list = parser::entry::parse(core.command_borrow(), text, None).unwrap();
                    let state = Rc::new(mux.with_registry(|registry| {
                        QueueState::new(live_snapshot(&target, registry), None, QueueStateFlags::NO_HOOKS)
                    }));
                    clients
                        .admission()
                        .append(Some(invoking), cmdq_get_command(list, Some(state)));
                    let ui = core.ui_borrow();
                    let before = ui
                        .message_log()
                        .newest_first()
                        .len();

                    assert_eq!(cmdq_next(core.command_borrow(), Some(invoking), &mut driver.io_context()), 1);

                    let messages = ui
                        .message_log()
                        .newest_first();
                    assert_eq!(messages.len(), before + 1 + usize::from(error.is_some()), "{text:?}");
                    if let Some(error) = error {
                        assert_eq!(
                            messages[0]
                                .text
                                .as_slice(),
                            [b"popup-invoker message: ".as_slice(), error].concat(),
                            "{text:?}"
                        );
                    }
                    assert!(mux.with_registry(|models| {
                        target
                            .window_in(models)
                            .unwrap()
                            .modal_key()
                            .is_none()
                    }));
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod menu_arguments {
        use std::rc::Rc;

        use soma_command::queue::queues::cmdq_next;
        use soma_queue::queue_item_batch::cmdq_get_command;
        use soma_queue::queue_state::{QueueState, QueueStateFlags};
        use soma_server::window_menu::close_menu as menu_close;
        use soma_test_harness::local_runtime::run_local as run_role;

        use super::{FindFlags, FindState, Point, Rect, Size};
        use crate::test_fixtures::root::clients as test_fixtures;
        use crate::test_fixtures::{IoFixture, link_window};

        #[test]
        fn border_choice_precedes_position_and_uses_the_target_window_option() {
            use soma_command::parser;

            use crate::test_fixtures as command_test_support;
            use crate::test_fixtures::live_snapshot;
            run_role(|| async {
                let owner = command_test_support::test_core();
                let core = owner.shared_state();
                let mux = core.mux_borrow();
                let session = test_fixtures::session(&core, b"menu-target");
                link_window(core.server_borrow(), session, 0, b"current");
                let link = link_window(core.server_borrow(), session, 1, b"target");
                let client = test_fixtures::register_test_client_with_session(&core, b"menu-client", session);
                core.client_borrow().with_clients_mut(|clients| {
                    clients.client_mut(client).unwrap().tty_mut().set_size(Size { width: 80, height: 24 }, Size::default());
                });
                let mut target = FindState::default();
            mux.with_registry(|registry| target.fill_from_winlink(registry, link, FindFlags::empty()));
                let window = target.window_key().unwrap();
                mux.with_registry_mut(|models| {
                    models.window_mut(window).unwrap().options_mut().set_number(b"menu-border-lines", 6);
                });
                let mut driver = IoFixture::start(owner).unwrap();
                for (flag, expected) in [
                    ("", Rect { origin: Point { x: 36, y: 10 }, size: Size { width: 6, height: 1 } }),
                    ("-b none", Rect { origin: Point { x: 36, y: 10 }, size: Size { width: 6, height: 1 } }),
                    ("-b single", Rect { origin: Point { x: 21, y: 9 }, size: Size { width: 37, height: 3 } }),
                ] {
                    let text = format!("display-menu -c menu-client -t :1 {flag} -x C -y C -T 'This title must not reserve width' item '' ''");
        let list = parser::entry::parse(core.command_borrow(), text.as_bytes(), None).unwrap();
                    let state = Rc::new(mux.with_registry(|registry| {
                        QueueState::new(live_snapshot(&target, registry), None, QueueStateFlags::NO_HOOKS)
                    }));
                    core.client_borrow().admission().append(Some(client), cmdq_get_command(list, Some(state)));
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
                    assert_eq!(core.ui_borrow().with_window_ui(window, |ui| ui.menu_area().unwrap()).unwrap(), expected, "{flag}");
                }
menu_close(core.server_borrow(), window);
                driver.shutdown().await.unwrap();
            }).unwrap();
        }
    }

    mod status_position {
        use std::rc::Rc;

        use soma_client::client_flags::ClientFlags;
        use soma_command::queue::queues::cmdq_next;
        use soma_command::target::find_state::FindState;
        use soma_config::options::schema::OptionScope;
        use soma_config::options::table::OPTIONS_TABLE;
        use soma_queue::queue_item_batch::cmdq_get_command;
        use soma_queue::queue_state::{QueueState, QueueStateFlags};
        use soma_server::window_menu::close_menu as menu_close;
        use soma_test_harness::local_runtime::run_local as run_role;

        use super::*;
        use crate::test_fixtures::IoFixture;
        use crate::test_fixtures::root::clients as test_fixtures;

        /// Given absent, top and bottom status lines, when a menu expands their row, then the position keeps tmux's values.
        #[test]
        fn status_row_alias_distinguishes_absent_top_and_bottom() {
            use soma_command::parser;
            use soma_server::{layout_fix, pane_create, session_links, window_lifecycle};

            use crate::test_fixtures as command_test_support;
            use crate::test_fixtures::live_snapshot;
            run_role(|| async {
                // Given
                let owner = command_test_support::test_core();
                let core = owner.shared_state();
                let mux = core.mux_borrow();
                let globals = mux.globals();
                let mut driver = IoFixture::start(owner).unwrap();
                for definition in OPTIONS_TABLE {
                    if definition
                        .kind
                        .is_command()
                    {
                        continue;
                    }
                    let store = if definition
                        .scope
                        .contains(OptionScope::SERVER)
                    {
                        globals.global_options()
                    } else if definition
                        .scope
                        .contains(OptionScope::SESSION)
                    {
                        globals.global_session_options()
                    } else {
                        globals.global_window_options()
                    };
                    store
                        .borrow_mut()
                        .set_default(definition, None);
                }
                let session = test_fixtures::session(&core, b"display-status");
                let window = window_lifecycle::create_window(core.server_borrow(), 20, 5, 0, 0);
                let pane = pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default());
                layout_fix::init(core.server_borrow(), window, pane);
                let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                let client = test_fixtures::register_test_client_with_session(&core, b"display-client", session);
                let clients = core.client_borrow();
                clients.with_registry_and_clients_mut(|models, clients| {
                    models
                        .session_mut(session)
                        .unwrap()
                        .set_current_key(Some(link));
                    models
                        .window_mut(window)
                        .unwrap()
                        .set_active(Some(pane));
                    clients
                        .client_mut(client)
                        .unwrap()
                        .tty_mut()
                        .set_size(
                            Size {
                                width: 20,
                                height: 6,
                            },
                            Size::default(),
                        );
                });
                let mut target = FindState::default();
                mux.with_registry(|registry| target.fill_from_winlink(registry, link, FindFlags::empty()));
                for (hidden, position, lines, height, expected) in [
                    (true, 0, 1, 6, 0),
                    (false, 0, 1, 6, 3),
                    (false, 1, 1, 6, 5),
                    (false, 1, 2, 0, 5),
                    (false, 1, 1, 0, 0),
                ] {
                    clients.with_registry_and_clients_mut(|models, clients| {
                        let session = models
                            .session_mut(session)
                            .unwrap();
                        session.set_status_geometry(lines, position);
                        session
                            .options_mut()
                            .set_number(b"status-position", i64::from(position));
                        let client = clients
                            .client_mut(client)
                            .unwrap();
                        client
                            .tty_mut()
                            .set_size(
                                Size {
                                    width: 20,
                                    height,
                                },
                                Size::default(),
                            );
                        client.apply_flags(
                            if hidden {
                                ClientFlags::STATUS_OFF
                            } else {
                                ClientFlags::empty()
                            },
                            if hidden {
                                ClientFlags::empty()
                            } else {
                                ClientFlags::STATUS_OFF
                            },
                        );
                    });
                    // When
                    let list = parser::entry::parse(
                        core.command_borrow(),
                        b"display-menu -M -x '#{popup_status_line_y}' -y 0 item a ''",
                        None,
                    )
                    .unwrap_or_else(|error| panic!("{}", String::from_utf8_lossy(&error.message())));
                    let state = Rc::new(mux.with_registry(|registry| {
                        QueueState::new(live_snapshot(&target, registry), None, QueueStateFlags::NO_HOOKS)
                    }));
                    clients
                        .admission()
                        .append(Some(client), cmdq_get_command(list, Some(state)));
                    assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
                    // Then
                    let ui = core.ui_borrow();
                    let area = ui
                        .with_window_ui(window, |ui| ui.menu_area())
                        .flatten()
                        .unwrap();
                    assert_eq!(
                        area.origin
                            .x,
                        expected,
                        "hidden {hidden}, status position {position}, lines {lines}, height {height}"
                    );
                }
                menu_close(core.server_borrow(), window);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }
}
