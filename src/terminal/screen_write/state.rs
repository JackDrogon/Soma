use super::*;

/// One screen line's collected output (tmux `struct screen_write_cline`): the
/// text bytes collected at each column, and the runs and clears waiting to be
/// sent, in column order and never overlapping.
#[derive(Debug, Default)]
pub struct WriteLine {
    /// One byte per column, allocated the first time text is collected here.
    pub(super) data: Vec<u8>,
    pub(super) items: Vec<CollectItem>,
}

/// A run of collected text or a clear on one line (tmux `struct
/// screen_write_citem`), covering columns `x..x + used`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct CollectItem {
    pub(super) x: u32,
    pub(super) used: u32,
    /// A text run that continues the line above, which wrapped into this one.
    pub(super) wrapped: bool,
    pub(super) kind: CollectKind,
    /// The cell every character of a text run is drawn with.
    pub(super) cell: Cell,
}

/// `repr(u8)` makes all-zero memory `Text`, so a zeroed writer holds a valid
/// pending item (see [`ScreenWriter`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum CollectKind {
    /// The characters are the line's collected bytes at the item's columns.
    #[default]
    Text,
    Clear {
        background: Colour,
    },
}

bitflags::bitflags! {
    /// What a writer has already done or found out (tmux `SCREEN_WRITE_*`).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(super) struct WriterFlags: u8 {
        /// Synchronized output has been started on the terminals written to.
        const SYNC = 0x1;
        /// The pane is off its window or under a floating pane.
        const OBSCURED = 0x2;
        /// `OBSCURED` has been worked out.
        const CHECKED_IF_OBSCURED = 0x4;
    }
}

/// The exact screen owner used when a non-pane writer prepares terminal output.
#[derive(Clone, Debug, Default)]
pub(crate) enum WriterTarget {
    #[default]
    Detached,
    PaneBase(PaneKey),
    Mode(PaneKey, ModeInstance),
    Popup(PopupWriterTarget),
}

#[derive(Clone)]
pub(crate) struct PopupWriterTarget {
    pub(crate) core: CoreHandle,
    pub(crate) client: ClientKey,
    pub(crate) job: JobId,
    pub(crate) defaults: Cell,
    pub(crate) palette: Rc<ColourPalette>,
    pub(crate) borderless: bool,
    pub(crate) x: u32,
    pub(crate) y: u32,
}

impl std::fmt::Debug for PopupWriterTarget {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PopupWriterTarget")
            .field("core", &self.core)
            .field("client", &self.client)
            .field("job", &self.job)
            .field("defaults", &self.defaults)
            .field("borderless", &self.borderless)
            .field("x", &self.x)
            .field("y", &self.y)
            .finish_non_exhaustive()
    }
}

/// Fills in the `tty_ctx` of a writer that draws somewhere other than a pane.
pub(crate) type InitTtyContext = unsafe fn(WriterTarget, *mut TtyCommandContext);

/// Writer state that may outlive one borrow of its target screen.
#[derive(Debug, Default)]
pub struct WriterState {
    pub(super) model: Option<CoreHandle>,
    pub(super) pane: Option<PaneKey>,
    pub(super) target: WriterTarget,
    pub(super) flags: WriterFlags,
    pub(super) init_tty_context: Option<InitTtyContext>,
    /// The text run being collected at the cursor.
    pub(super) pending_item: CollectItem,
    /// Lines scrolled since the last flush.
    pub(super) scrolled: u32,
    pub(super) background: Colour,
}

/// A local writer that exclusively borrows the screen it updates.
pub struct ScreenWriter<'screen> {
    pub(super) state: WriterState,
    pub screen: &'screen mut Screen,
}

impl Deref for ScreenWriter<'_> {
    type Target = WriterState;

    fn deref(&self) -> &Self::Target {
        &self.state
    }
}

impl DerefMut for ScreenWriter<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.state
    }
}

/// A `tty_ctx` with every field empty, for [`ScreenWriter::init_tty_context`] to fill
/// in, as the C `memset` left it.
pub(super) fn empty_tty_context() -> TtyCommandContext {
    TtyCommandContext {
        screen: Default::default(),
        redraw: None,
        set_client: None,
        target: TtyCommandTarget::Detached,
        cell: None,
        flags: TtyContextFlags::empty(),
        argument: TtyCommandArgument::None,
        cursor_x: 0,
        cursor_y: 0,
        scroll_upper: 0,
        scroll_lower: 0,
        offset_x: 0,
        offset_y: 0,
        window_offset_x: 0,
        window_offset_y: 0,
        width: 0,
        height: 0,
        background: Colour::Basic(AnsiColour::Black),
        defaults: Cell::ZEROED,
        style: TtyCommandStyle::default(),
        visible_x: 0,
        visible_y: 0,
        visible_width: 0,
        visible_height: 0,
    }
}
