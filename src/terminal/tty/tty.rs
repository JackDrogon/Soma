use super::*;
use crate::geometry::{Point, Rect, Size};

#[path = "native.rs"]
mod native;
pub(crate) use native::TtyClientHandle;
pub(crate) use native::{TtyDriveOutcome, TtyDriver, TtyNative, TtyNativeLifecycle};
#[path = "context.rs"]
mod context;
#[path = "deadlines.rs"]
mod deadlines;
pub use context::*;
#[path = "code.rs"]
mod code;
pub use code::*;
#[path = "lifecycle.rs"]
mod lifecycle;
pub(crate) use lifecycle::TtyClient;
pub use lifecycle::tty_create_log;
#[path = "output.rs"]
mod output;
#[path = "requests.rs"]
mod requests;
use output::is_printable;
#[path = "cursor.rs"]
mod cursor;
pub(crate) use cursor::*;
#[path = "viewport.rs"]
mod viewport;
pub(crate) use viewport::*;
#[path = "clip.rs"]
mod clip;
pub(crate) use clip::TtyClip;
use clip::tty_check_overlay_range;
#[path = "commands.rs"]
mod commands;
pub use commands::*;
#[path = "colours.rs"]
mod colours;
#[path = "defaults.rs"]
mod defaults;
pub(crate) use defaults::TtyPaneStyle;
#[path = "attributes.rs"]
mod attributes;

/// Handles mouse motion or release while a drag started by a command or mode is in progress.
pub type MouseDragFn = fn(&crate::app::core::CoreState, ClientKey, &MouseEvent);

#[repr(C)]
pub struct Tty {
    model: Option<CoreHandle>,
    client_key: Option<ClientKey>,
    pub last_requests: i64,
    /// The outer terminal's size in cells.
    pub width: u32,
    pub height: u32,
    pub xpixel: u32,
    pub ypixel: u32,
    /// Where the outer terminal's cursor is known to be; `None` when unknown.
    pub cursor_x: Option<u32>,
    cursor: cursor::TtyCursor,
    /// The window is bigger than the terminal, so only the offset area below is drawn.
    pub window_bigger: bool,
    pub offset_x: u32,
    pub offset_y: u32,
    pub offset_width: u32,
    pub offset_height: u32,
    /// The modes the outer terminal was last put in.
    pub mode: ScreenMode,
    /// The outer terminal's own foreground and background, once it reports them.
    pub fg: Option<Colour>,
    pub bg: Option<Colour>,
    output: output::TtyOutput,
    deadlines: deadlines::TtyDeadlines,
    // Native fields stay behind OpaqueBox: `tty` is embedded in `client`, which
    // generated extern declarations still reference by pointer.
    pub tio: OpaqueBox<Option<Termios>>,
    pub r: VisibleRanges,
    attributes: attributes::TtyAttributes,
    pub flags: TtyFlags,
    /// Present while the tty is open; dropping it also removes its registry entry.
    pub term: Option<Box<TermCaps>>,
    pub mouse_last_x: u32,
    pub mouse_last_y: u32,
    pub mouse_last_b: u32,
    pub mouse_drag_flag: i32,
    pub mouse_drag_x: u32,
    pub mouse_drag_y: u32,
    /// A drag started on a pane scrollbar slider and is scrolling the pane.
    pub mouse_scrolling: bool,
    pub mouse_slider_mpos: i32,
    pub mouse_last_pane: i32,
    pub mouse_drag_update: Option<MouseDragFn>,
    pub mouse_drag_release: Option<MouseDragFn>,
    /// Built by `tty_keys_build` when the tty opens; emptied when it closes.
    pub key_trie: OpaqueBox<KeyTrie>,
    pub input: OpaqueBox<Vec<u8>>,
    pub native: OpaqueBox<TtyNative>,
}

impl Tty {
    pub(crate) fn execute_output(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        command: TtyOutputCommand<'_>,
    ) -> i32 {
        match command {
            TtyOutputCommand::Bytes(bytes) => self.put_bytes(out, bytes),
            TtyOutputCommand::Code(code) => self.put_code(out, code),
            TtyOutputCommand::CodeStrings(code, a, b) => self.put_code_ss(out, code, a, b),
            TtyOutputCommand::Status(code, bytes) => self.put_status_string(out, code, bytes),
            TtyOutputCommand::Progress(progress) => {
                if self
                    .term()
                    .has(TtyCode::TTYC_SPB)
                {
                    self.put_code_ii(
                        out,
                        TtyCode::TTYC_SPB,
                        progress
                            .state
                            .0 as i32,
                        progress.progress,
                    );
                }
            }
            TtyOutputCommand::Block => return output::block_maybe(self, out),
            TtyOutputCommand::BlockExpired => output::block_timer_expired(self, out),
            TtyOutputCommand::Mode(mode, screen) => cursor::tty_update_mode_output(self, out, mode, screen),
            TtyOutputCommand::Reset => cursor::tty_reset_output(self, out),
            TtyOutputCommand::Invalidate => cursor::tty_invalidate_output(self, out),
            TtyOutputCommand::RegionOff => cursor::tty_region_off_output(self, out),
            TtyOutputCommand::MarginOff => cursor::tty_margin_off_output(self, out),
            TtyOutputCommand::Cursor(x, y) => cursor::tty_cursor_output(self, out, x, y),
            TtyOutputCommand::Attributes(cell, style) => {
                attributes::tty_attributes_output(self, out, cell, style)
            }
            TtyOutputCommand::Cell(cell, style) => attributes::tty_cell_output(self, out, cell, style),
            TtyOutputCommand::Command(command, context) => {
                command.execute(self, out, context);
            }
            TtyOutputCommand::SyncStart => {
                commands::tty_sync_start(self, out);
            }
            TtyOutputCommand::SyncEnd => {
                commands::tty_sync_end(self, out);
            }
            TtyOutputCommand::Selection(clip, data) => {
                commands::tty_set_selection(self, out, clip, data);
            }
            TtyOutputCommand::DrawLine {
                screen,
                source,
                count,
                destination,
                style,
            } => {
                crate::terminal::tty_draw::tty_draw_line(self, out, screen, source, count, destination, style);
            }
            TtyOutputCommand::SendRequests(now) => self.send_requests(out, now),
            TtyOutputCommand::RepeatRequests(now, force) => {
                return i32::from(self.repeat_requests(out, now, force));
            }
            TtyOutputCommand::ClipboardQuery => return i32::from(self.clipboard_query(out)),
            TtyOutputCommand::Start(clear_on_attach) => self.start_output(out, clear_on_attach),
            TtyOutputCommand::Features {
                extended_keys,
                focus_events,
            } => self.feature_output(out, extended_keys, focus_events),
            TtyOutputCommand::Resize {
                size,
                cell_pixels,
                queryable,
            } => self.resize_output(out, size, cell_pixels, queryable),
        }
        0
    }

    pub(crate) fn apply_output_effects(&mut self, core: &crate::app::core::CoreState, effects: TtyEffects) {
        if let Some(deadline) = effects.block_deadline {
            let owner = deadlines::TtyDeadlines::owner(&self.native);
            let order = self
                .deadlines
                .order(core, DeadlineKind::TtyBlock);
            core.try_arm(owner, DeadlineKind::TtyBlock, order, deadline)
                .unwrap_or_else(|_| crate::fatalx!("TTY deadline registration failed"));
        }
    }

    pub(crate) fn default_attributes(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        background: Colour,
        style: TtyCellStyle<'_>,
    ) {
        let cell = Cell {
            background,
            ..grid_default_cell
        };
        attributes::tty_attributes_output(self, out, &cell, style);
    }

    pub(crate) fn put_bytes(&mut self, out: &mut TtyOutputContext<'_>, bytes: &[u8]) {
        if !bytes.is_empty() {
            output::tty_add(self, out, bytes);
        }
    }

    pub(crate) fn put_code(&mut self, out: &mut TtyOutputContext<'_>, code: TtyCode) {
        let bytes = self
            .term
            .as_deref()
            .expect("opened tty has no terminal description")
            .string(code)
            .to_bytes();
        if !bytes.is_empty() {
            out.add(
                &mut self.output,
                self.flags
                    .contains(TtyFlags::BLOCK),
                bytes,
            );
        }
    }

    pub(crate) fn put_code_i(&mut self, out: &mut TtyOutputContext<'_>, code: TtyCode, a: i32) {
        if a >= 0 {
            self.put_bytes(out, &tty_term_string_i(self.term(), code, a));
        }
    }

    pub(crate) fn put_code_ii(&mut self, out: &mut TtyOutputContext<'_>, code: TtyCode, a: i32, b: i32) {
        if a >= 0 && b >= 0 {
            self.put_bytes(out, &tty_term_string_ii(self.term(), code, a, b));
        }
    }

    pub(crate) fn put_code_iii(
        &mut self,
        out: &mut TtyOutputContext<'_>,
        code: TtyCode,
        a: i32,
        b: i32,
        c: i32,
    ) {
        if a >= 0 && b >= 0 && c >= 0 {
            self.put_bytes(out, &tty_term_string_iii(self.term(), code, a, b, c));
        }
    }

    pub(crate) fn put_code_s(&mut self, out: &mut TtyOutputContext<'_>, code: TtyCode, bytes: &[u8]) {
        self.put_bytes(out, &tty_term_string_s(self.term(), code, bytes));
    }

    pub(crate) fn put_code_ss(&mut self, out: &mut TtyOutputContext<'_>, code: TtyCode, a: &[u8], b: &[u8]) {
        self.put_bytes(out, &tty_term_string_ss(self.term(), code, a, b));
    }

    fn put_status_string(&mut self, out: &mut TtyOutputContext<'_>, start: TtyCode, bytes: &[u8]) {
        if self
            .term()
            .has(start)
            && self
                .term()
                .has(TtyCode::TTYC_FSL)
        {
            self.put_code(out, start);
            self.put_bytes(out, bytes);
            self.put_code(out, TtyCode::TTYC_FSL);
        }
    }

    pub(crate) fn repeat_space(&mut self, out: &mut TtyOutputContext<'_>, count: u32) {
        const SPACES: [u8; 500] = [b' '; 500];
        let mut remaining = count as usize;
        while remaining > SPACES.len() {
            self.put_text(out, &SPACES, SPACES.len() as u32);
            remaining -= SPACES.len();
        }
        if remaining != 0 {
            self.put_text(out, &SPACES[..remaining], remaining as u32);
        }
    }

    pub(crate) fn put_byte(&mut self, out: &mut TtyOutputContext<'_>, byte: u8) {
        let no_am = self
            .term()
            .flags
            .contains(TermFlags::NO_AM);
        if no_am && is_printable(byte) && self.cursor.row().is_some()
            && self.cursor.row() == self.last_row()
            // A CSI size reply may put the cursor at u32::MAX.
            && self.cursor_x.is_some_and(|x| x.wrapping_add(1) >= self.width)
        {
            return;
        }
        let drawing = if self
            .attributes
            .current()
            .attributes
            .contains(CellAttributes::CHARSET)
        {
            crate::terminal::tty_acs::tty_acs_get_for(self, out.flags(), byte)
        } else {
            None
        };
        match drawing {
            Some(drawing) => output::tty_add(self, out, drawing.as_ref()),
            None => output::tty_add(self, out, &[byte]),
        }
        if !is_printable(byte) {
            return;
        }
        if self
            .cursor_x
            .is_none_or(|x| x >= self.width)
        {
            self.cursor_x = Some(1);
            if self
                .cursor
                .row()
                != Some(
                    self.cursor
                        .region()
                        .lower,
                )
            {
                // The outer terminal may report u32::MAX rows.
                self.cursor
                    .set_row(Some(
                        self.cursor
                            .row()
                            .map_or(0, |row| row.wrapping_add(1)),
                    ));
            }
            if no_am {
                self.put_code_ii(
                    out,
                    TtyCode::TTYC_CUP,
                    self.cursor
                        .row()
                        .unwrap_or(0) as i32,
                    1,
                );
            }
        } else {
            self.cursor_x = self
                .cursor_x
                .map(|x| x + 1);
        }
    }

    pub(crate) fn put_text(&mut self, out: &mut TtyOutputContext<'_>, bytes: &[u8], width: u32) {
        let mut length = bytes.len();
        if self
            .term()
            .flags
            .contains(TermFlags::NO_AM)
            && self
                .cursor
                .row()
                .is_some()
            && self
                .cursor
                .row()
                == self.last_row()
            && self
                .cursor_x
                .is_some_and(|x| (x as u64) + length as u64 >= u64::from(self.width))
        {
            length = self
                .width
                .saturating_sub(
                    self.cursor_x
                        .unwrap_or(0),
                )
                .saturating_sub(1) as usize;
        }
        output::tty_add(self, out, &bytes[..length]);
        self.advance_cursor(width);
    }

    pub(crate) fn new() -> Self {
        Self {
            model: None,
            client_key: None,
            last_requests: 0,
            width: 80,
            height: 24,
            xpixel: 0,
            ypixel: 0,
            cursor_x: None,
            cursor: cursor::TtyCursor::new(),
            window_bigger: false,
            offset_x: 0,
            offset_y: 0,
            offset_width: 0,
            offset_height: 0,
            mode: ScreenMode::empty(),
            fg: None,
            bg: None,
            output: output::TtyOutput::default(),
            deadlines: deadlines::TtyDeadlines::default(),
            tio: OpaqueBox::new(None),
            r: VisibleRanges::default(),
            attributes: attributes::TtyAttributes::new(),
            flags: TtyFlags::empty(),
            term: None,
            mouse_last_x: 0,
            mouse_last_y: 0,
            mouse_last_b: 0,
            mouse_drag_flag: 0,
            mouse_drag_x: 0,
            mouse_drag_y: 0,
            mouse_scrolling: false,
            mouse_slider_mpos: 0,
            mouse_last_pane: -1,
            mouse_drag_update: None,
            mouse_drag_release: None,
            key_trie: OpaqueBox::new(KeyTrie::default()),
            input: OpaqueBox::new(Vec::new()),
            native: OpaqueBox::new(TtyNative::new()),
        }
    }

    pub(crate) fn output_len(&self) -> usize {
        self.output
            .len(
                self.native
                    .progress
                    .as_deref(),
            )
    }

    #[cfg(test)]
    pub(crate) fn output_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.output_len());
        for chunk in self
            .output
            .chunks()
        {
            bytes.extend_from_slice(chunk);
        }
        bytes
    }

    pub(crate) fn submit_output(&mut self) {
        self.output
            .submit(
                self.native
                    .output(),
                self.native
                    .progress
                    .as_deref(),
            );
    }

    pub(crate) fn term(&self) -> &TermCaps {
        self.term
            .as_deref()
            .expect("opened tty has no terminal description")
    }

    /// Requests startup on the next transport-driver turn.
    pub(crate) fn request_start(&mut self) {
        self.native
            .request_start();
    }

    /// Records the outer terminal's reported cell and pixel dimensions without clamping them.
    pub(crate) fn set_size(&mut self, size: Size, cell_pixels: Size) {
        self.width = size.width;
        self.height = size.height;
        self.xpixel = cell_pixels.width;
        self.ypixel = cell_pixels.height;
    }

    pub(crate) fn term_mut(&mut self) -> &mut TermCaps {
        self.term
            .as_deref_mut()
            .expect("opened tty has no terminal description")
    }

    pub(crate) fn set_client_identity(&mut self, model: CoreHandle, client_key: ClientKey) {
        self.model = Some(model);
        self.client_key = Some(client_key);
    }

    pub(crate) fn client_access<'a>(&self, core: &'a crate::app::core::CoreState) -> TtyClientHandle<'a> {
        TtyClientHandle::new(core, self.client_key())
    }

    pub(crate) fn core(&self) -> CoreHandle {
        self.model
            .expect("TTY missing core handle")
    }

    pub(crate) fn client_key(&self) -> ClientKey {
        self.client_key
            .expect("TTY missing client identity")
    }

    pub(crate) fn client_name(&self, core: &crate::app::core::CoreState) -> Vec<u8> {
        self.client_access(core)
            .read(|client| {
                client
                    .name()
                    .to_vec()
            })
    }

    pub(super) fn last_column(&self) -> Option<u32> {
        self.width
            .checked_sub(1)
    }

    pub(super) fn last_row(&self) -> Option<u32> {
        self.height
            .checked_sub(1)
    }

    pub(super) fn full_width(&self, context: &TtyCommandContext) -> bool {
        context
            .terminal_offset()
            .x
            == 0
            && context
                .size()
                .width
                >= self.width
    }

    pub fn initialize_from_fd(&mut self, fd: BorrowedFd<'_>) -> i32 {
        if !nix::unistd::isatty(fd).unwrap_or(false) {
            return -1;
        }
        self.cursor
            .set_style(CursorStyle::Default);
        self.cursor
            .set_colour(Colour::Unset);
        self.bg = None;
        self.fg = None;
        self.mouse_last_pane = -1;
        let Ok(termios) = nix_tcgetattr(fd) else {
            return -1;
        };
        *self.tio = Some(termios);
        0
    }

    /// Removes the current epoch's deadlines synchronously; an unregistered terminal has none.
    pub(crate) fn retire_deadlines(&self, core: &crate::app::core::CoreState) {
        if let (Some(resource), Some(source)) = (
            self.native
                .resource,
            self.native
                .source,
        ) {
            core.remove_deadline_owner(DeadlineOwner::Tty {
                resource,
                epoch: source.epoch(),
            });
        }
    }

    pub(super) fn stop(
        &mut self,
        core: &crate::app::core::CoreState,
        clear_on_attach: bool,
        client_flags: ClientFlags,
    ) {
        if !self
            .flags
            .contains(TtyFlags::STARTED)
        {
            self.retire_deadlines(core);
            return;
        }
        self.flags
            .remove(TtyFlags::STARTED | TtyFlags::BLOCK);
        self.retire_deadlines(core);
        let restore_plan = lifecycle::tty_restore_plan(self, clear_on_attach, client_flags);
        self.native
            .prepare_restore(restore_plan);
        self.native
            .requested_stop = Some(QuiesceIntent::Suspend);
    }

    pub(super) fn request_close(
        &mut self,
        core: &crate::app::core::CoreState,
        clear_on_attach: bool,
        client_flags: ClientFlags,
        notify_peer: bool,
    ) {
        if self
            .native
            .lifecycle
            == TtyNativeLifecycle::Closed
        {
            return;
        }
        if self
            .flags
            .contains(TtyFlags::STARTED)
        {
            self.stop(core, clear_on_attach, client_flags);
        } else if !self
            .native
            .has_restore_plan()
        {
            let plan = lifecycle::tty_restore_plan(self, clear_on_attach, client_flags);
            self.native
                .prepare_restore(plan);
        }
        self.native
            .request_close(notify_peer);
    }

    pub(super) fn send_requests(&mut self, out: &mut TtyOutputContext<'_>, now: i64) {
        if !self
            .flags
            .contains(TtyFlags::STARTED)
        {
            return;
        }
        if self
            .term()
            .flags
            .contains(TermFlags::VT100_LIKE)
        {
            for (received, query) in [
                (TtyFlags::HAVE_DA, b"\x1b[c".as_slice()),
                (TtyFlags::HAVE_DA2, b"\x1b[>c"),
                (TtyFlags::HAVE_XDA, b"\x1b[>q"),
                (TtyFlags::HAVE_SYNC, b"\x1b[?2026$p"),
            ] {
                if !self
                    .flags
                    .contains(received)
                {
                    self.put_bytes(out, query);
                }
            }
            self.put_bytes(out, requests::COLOUR_QUERIES);
            self.flags
                .insert(TtyFlags::WAIT_BACKGROUND | TtyFlags::WAIT_FOREGROUND);
        } else {
            self.flags
                .insert(TtyFlags::ALL_REQUESTS);
        }
        self.last_requests = now;
    }

    fn start_output(&mut self, out: &mut TtyOutputContext<'_>, clear_on_attach: bool) {
        if clear_on_attach {
            self.put_code(out, TtyCode::TTYC_SMCUP);
            self.put_code(out, TtyCode::TTYC_CLEAR);
        } else if let Some(last_row) = self.last_row() {
            // The outer terminal can report u32::MAX rows in a size reply.
            let scrolled_rows = self
                .height
                .wrapping_add(1);
            self.put_code_ii(out, TtyCode::TTYC_CSR, 0, last_row as i32);
            self.put_code_ii(out, TtyCode::TTYC_CUP, 0, last_row as i32);
            if self
                .term()
                .has(TtyCode::TTYC_INDN)
            {
                self.put_code_i(out, TtyCode::TTYC_INDN, scrolled_rows as i32);
            } else if self
                .term()
                .has(TtyCode::TTYC_IND)
            {
                for _ in 0..scrolled_rows {
                    self.put_code(out, TtyCode::TTYC_IND);
                }
            } else {
                self.put_code(out, TtyCode::TTYC_CLEAR);
            }
        } else {
            self.put_code(out, TtyCode::TTYC_CLEAR);
        }
        self.put_code(out, TtyCode::TTYC_SMKX);
        if crate::terminal::tty_acs::tty_acs_needed_for(self, out.flags()) {
            crate::log_debug!("{}: using capabilities for ACS", LogBytes(out.name()));
            self.put_code(out, TtyCode::TTYC_ENACS);
        } else {
            crate::log_debug!("{}: using UTF-8 for ACS", LogBytes(out.name()));
        }
        self.put_code(out, TtyCode::TTYC_CNORM);
        if self
            .term()
            .has(TtyCode::TTYC_KMOUS)
        {
            self.put_bytes(out, b"\x1b[?1000l\x1b[?1002l\x1b[?1003l");
            self.put_bytes(out, b"\x1b[?1006l\x1b[?1005l");
        }
        if self
            .term()
            .has(TtyCode::TTYC_ENBP)
        {
            self.put_code(out, TtyCode::TTYC_ENBP);
        }
        if self
            .term()
            .flags
            .contains(TermFlags::VT100_LIKE)
        {
            self.put_bytes(out, b"\x1b[?2031h\x1b[?996n");
        }
        crate::log_debug!("{}: start timer started", LogBytes(out.name()));
        self.flags
            .insert(TtyFlags::STARTED);
        cursor::tty_invalidate_output(self, out);
        if self
            .cursor
            .colour()
            != Colour::Unset
        {
            cursor::tty_force_cursor_colour_output(self, out, Colour::Unset);
        }
        self.mouse_drag_flag = 0;
        self.mouse_drag_update = None;
        self.mouse_drag_release = None;
    }

    fn feature_output(&mut self, out: &mut TtyOutputContext<'_>, extended_keys: bool, focus_events: bool) {
        if self
            .term()
            .flags
            .contains(TermFlags::DECSLRM)
        {
            self.put_code(out, TtyCode::TTYC_ENMG);
        }
        if extended_keys {
            self.put_code(out, TtyCode::TTYC_ENEKS);
        }
        if focus_events {
            self.put_code(out, TtyCode::TTYC_ENFCS);
        }
        if self
            .term()
            .flags
            .contains(TermFlags::VT100_LIKE)
        {
            self.put_bytes(out, b"\x1b[?7727h");
        }
        out.redraw();
        cursor::tty_invalidate_output(self, out);
    }

    fn resize_output(&mut self, out: &mut TtyOutputContext<'_>, size: Size, cell_pixels: Size, queryable: bool) {
        if queryable
            && (cell_pixels.width == 0 || cell_pixels.height == 0)
            && self
                .flags
                .contains(TtyFlags::OPENED)
            && !self
                .flags
                .contains(TtyFlags::WINSIZE_QUERY)
            && self
                .term()
                .flags
                .contains(TermFlags::VT100_LIKE)
        {
            self.put_bytes(out, b"\x1b[18t\x1b[14t");
            self.flags
                .insert(TtyFlags::WINSIZE_QUERY);
        }
        crate::log_debug!(
            "tty_resize: {} now {}x{} ({}x{})",
            LogBytes(out.name()),
            size.width,
            size.height,
            cell_pixels.width,
            cell_pixels.height
        );
        self.set_size(size, cell_pixels);
        cursor::tty_invalidate_output(self, out);
    }

    pub(super) fn repeat_requests(&mut self, out: &mut TtyOutputContext<'_>, now: i64, force: bool) -> bool {
        // A backward wall-clock step keeps C's unsigned elapsed-seconds comparison.
        let seconds = (now - self.last_requests) as u32;
        if !self
            .flags
            .contains(TtyFlags::STARTED)
        {
            return false;
        }
        if !force && seconds <= requests::TTY_REQUEST_LIMIT {
            crate::log_debug!("{}: not repeating requests ({seconds} seconds)", LogBytes(out.name()));
            return false;
        }
        crate::log_debug!(
            "{}: {}repeating requests ({seconds} seconds)",
            LogBytes(out.name()),
            if force { "(force) " } else { "" }
        );
        self.last_requests = now;
        if self
            .term()
            .flags
            .contains(TermFlags::VT100_LIKE)
        {
            self.put_bytes(out, requests::COLOUR_QUERIES);
            self.flags
                .insert(TtyFlags::WAIT_BACKGROUND | TtyFlags::WAIT_FOREGROUND);
        }
        crate::log_debug!("{}: start timer started", LogBytes(out.name()));
        true
    }

    pub(super) fn clipboard_query(&mut self, out: &mut TtyOutputContext<'_>) -> bool {
        if !self
            .flags
            .contains(TtyFlags::STARTED)
            || self
                .flags
                .contains(TtyFlags::OSC52_QUERY)
        {
            return false;
        }
        self.put_code_ss(out, TtyCode::TTYC_MS, b"", b"?");
        self.flags
            .insert(TtyFlags::OSC52_QUERY);
        true
    }

    /// Disarms one deadline without retiring the other deadlines of this terminal epoch.
    pub(crate) fn cancel_deadline(&self, core: &crate::app::core::CoreState, kind: DeadlineKind) {
        let owner = deadlines::TtyDeadlines::owner(&self.native);
        core.disarm(owner, kind);
    }

    pub(crate) fn arm_deadline(
        &mut self,
        core: &crate::app::core::CoreState,
        kind: DeadlineKind,
        delay: Duration,
    ) {
        let owner = deadlines::TtyDeadlines::owner(&self.native);
        let order = self
            .deadlines
            .order(core, kind);
        core.try_arm(owner, kind, order, Instant::now() + delay)
            .unwrap_or_else(|_| crate::fatalx!("TTY deadline registration failed"));
    }

    pub(super) fn finish_close(&mut self, core: &crate::app::core::CoreState) {
        self.retire_deadlines(core);
        if self
            .flags
            .contains(TtyFlags::OPENED)
        {
            drop(
                self.term
                    .take(),
            );
            *self.key_trie = KeyTrie::default();
            self.flags &= !TtyFlags::OPENED;
        }
        self.r
            .ranges = Vec::new();
        self.input
            .clear();
        self.output
            .clear();
    }
}

impl Tty {
    pub(crate) fn fake_bce(&self, cell: &Cell, background: Colour) -> bool {
        !self
            .term()
            .flag(TtyCode::TTYC_BCE)
            && (!background.is_default_or_terminal()
                || !cell
                    .background
                    .is_default_or_terminal())
    }

    fn needs_codeset(cell: &Cell) -> bool {
        !(cell
            .character
            .len()
            == 1
            && cell
                .character
                .first_byte()
                < 0x7f)
            && !cell
                .flags
                .contains(CellFlags::TAB)
    }

    pub(crate) fn check_codeset_for(&self, cell: &Cell, flags: ClientFlags) -> Cell {
        if !Self::needs_codeset(cell) || flags.intersects(ClientFlags::UTF8) {
            return *cell;
        }
        let mut drawn = *cell;
        if let Some(acs) = tty_acs_reverse_get(&cell.character) {
            drawn.character = Utf8Char::from_byte(acs);
            drawn
                .attributes
                .insert(CellAttributes::CHARSET);
            return drawn;
        }
        let underscores = usize::from(
            cell.character
                .width(),
        )
        .min(Utf8Char::CAPACITY);
        drawn
            .character
            .set_bytes(&[b'_'; Utf8Char::CAPACITY][..underscores]);
        drawn
    }

    pub(super) fn dim_default_colour_for(&self, colour: Colour, foreground: bool, theme: ClientTheme) -> Colour {
        if !colour.is_default_or_terminal() {
            return colour;
        }
        if let Some(reported) = if foreground { self.fg } else { self.bg } {
            return reported;
        }
        let (light, dark) = (Colour::Basic(AnsiColour::White), Colour::Basic(AnsiColour::Black));
        if theme.0 == ClientTheme::THEME_DARK.0 {
            return if foreground { light } else { dark };
        }
        if theme.0 == ClientTheme::THEME_LIGHT.0 {
            return if foreground { dark } else { light };
        }
        colour
    }

    /// Copies the current viewport without exposing the terminal's cached fields.
    pub(crate) fn window_view(&self) -> (bool, Rect) {
        let viewport = self.viewport();
        (viewport.window_bigger, viewport.area)
    }

    pub(crate) fn viewport(&self) -> TtyViewport {
        TtyViewport {
            window_bigger: self.window_bigger,
            area: Rect {
                origin: Point {
                    x: self.offset_x,
                    y: self.offset_y,
                },
                size: Size {
                    width: self.offset_width,
                    height: self.offset_height,
                },
            },
        }
    }

    /// Whether the terminal will wrap to the requested pane position without an explicit cursor move.
    pub(super) fn will_wrap(&self, context: &TtyCommandContext, position: Point) -> bool {
        let term = self.term();
        let offset = context.terminal_offset();
        context.flags.contains(TtyContextFlags::WRAPPED)
            && self.full_width(context)
            && !term.flags.contains(TermFlags::NO_AM)
            && offset.x + position.x as i32 == 0
            && i64::from(offset.y + position.y as i32) == i64::from(self.cursor.row().map_or(0, |row| row + 1))
            // C also treats its unknown-column sentinel as past the right edge.
            && self.cursor_x.is_none_or(|x| x >= self.width)
            && self.cursor.row() != Some(self.cursor.region().lower)
    }

    pub(super) fn advance_cursor(&mut self, width: u32) {
        let end = match self.cursor_x {
            // Terminal-reported dimensions can wrap independently of bounded pane sizes.
            Some(x) => x.wrapping_add(width),
            None => {
                let Some(end) = width.checked_sub(1) else { return };
                end
            }
        };
        if end > self.width {
            let next_x = end - self.width;
            if next_x > self.width {
                self.cursor_x = None;
                self.cursor
                    .set_row(None);
            } else {
                self.cursor_x = Some(next_x);
                // The outer terminal may report u32::MAX rows.
                self.cursor
                    .set_row(Some(
                        self.cursor
                            .row()
                            .map_or(0, |row| row.wrapping_add(1)),
                    ));
            }
        } else {
            self.cursor_x = Some(end);
        }
    }
}

bitflags::bitflags! {
    /// A client terminal's state (tmux `TTY_*`). The bit values are tmux's.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct TtyFlags: u32 {
        /// Keep the cursor hidden whatever the screen asks for.
        const NO_CURSOR = 0x1;
        /// Do not redraw: something (a message, a menu) holds the terminal.
        const FREEZE = 0x2;
        /// A partial key sequence is waiting for its escape timer.
        const KEY_TIMER = 0x4;
        /// Output that must not be discarded (a clipboard set, a raw string)
        /// is queued: skip the blocking check until the backlog drains.
        const NO_BLOCK = 0x8;
        const STARTED = 0x10;
        const OPENED = 0x20;
        /// An OSC 52 clipboard query is waiting for its reply.
        const OSC52_QUERY = 0x40;
        /// Too much output is pending: discard until the terminal catches up.
        const BLOCK = 0x80;
        /// The primary device attributes (DA) reply has arrived.
        const HAVE_DA = 0x100;
        /// The extended device attributes (XDA) reply has arrived.
        const HAVE_XDA = 0x200;
        /// A synchronized update is open on the terminal.
        const SYNCING = 0x400;
        /// The secondary device attributes (DA2) reply has arrived.
        const HAVE_DA2 = 0x800;
        /// A window size query is waiting for its reply.
        const WINSIZE_QUERY = 0x1000;
        /// Waiting for the terminal's foreground colour report.
        const WAIT_FOREGROUND = 0x2000;
        /// Waiting for the terminal's background colour report.
        const WAIT_BACKGROUND = 0x4000;
        /// The terminal is inside a bracketed paste.
        const BRACKET_PASTE = 0x8000;
        /// The synchronized output mode (DECRQM 2026) reply has arrived.
        const HAVE_SYNC = 0x10000;
        /// Every reply to the startup requests has arrived.
        const ALL_REQUESTS = Self::HAVE_DA.bits()
            | Self::HAVE_DA2.bits()
            | Self::HAVE_XDA.bits()
            | Self::HAVE_SYNC.bits();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod reported_size {
        use super::*;

        /// Given a terminal size reply, when recorded, then all dimensions stay unmodified, including zero.
        #[test]
        fn dimensions_are_not_clamped() {
            // Given
            let mut tty = Tty::new();
            let size = Size {
                width: 0,
                height: u32::MAX,
            };
            let cell_pixels = Size {
                width: 7,
                height: 13,
            };
            // When
            tty.set_size(size, cell_pixels);
            // Then
            assert_eq!((tty.width, tty.height), (size.width, size.height), "reported size {size:?}");
            assert_eq!((tty.xpixel, tty.ypixel), (7, 13), "reported cell pixels {cell_pixels:?}");
        }
    }

    #[test]
    fn new_tty_preserves_unopened_state() {
        let tty = Tty::new();
        assert_eq!((tty.width, tty.height, tty.xpixel, tty.ypixel), (80, 24, 0, 0));
        assert_eq!(
            (
                tty.cursor_x,
                tty.cursor
                    .row()
            ),
            (None, None)
        );
        assert_eq!(
            tty.cursor
                .style(),
            CursorStyle::Default
        );
        assert_eq!(
            tty.cursor
                .colour(),
            Colour::Unset
        );
        assert_eq!((tty.fg, tty.bg), (None, None));
        assert!(
            tty.flags
                .is_empty()
        );
        assert!(
            tty.mode
                .is_empty()
        );
        assert_eq!(
            *tty.attributes
                .current(),
            Cell::ZEROED
        );
        assert_eq!(
            *tty.attributes
                .last(),
            Cell::ZEROED
        );
        assert_eq!(
            tty.attributes
                .current()
                .underline_colour,
            Cell::ZEROED.underline_colour
        );
        assert_ne!(
            *tty.attributes
                .current(),
            grid_default_cell
        );
        assert!(
            tty.term
                .is_none()
        );
        assert!(
            tty.tio
                .is_none()
        );
        assert!(
            tty.input
                .is_empty()
        );
        assert!(
            tty.r
                .ranges
                .is_empty()
        );
        assert_eq!(tty.mouse_last_pane, -1);
        assert_eq!(
            tty.native
                .lifecycle,
            TtyNativeLifecycle::Unregistered
        );
        assert!(
            tty.native
                .resource
                .is_none()
        );
        assert!(
            tty.output
                .chunks()
                .is_empty()
        );
        assert_eq!(tty.output_len(), 0);
    }
}
