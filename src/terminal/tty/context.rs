use super::*;

/// One drawing command on its way to every client showing a screen (tmux
/// `struct tty_ctx`): the screen state before the change, where the target
/// region sits, and the callbacks that place it on each client.
pub struct TtyCommandContext {
    pub(crate) screen: TtyDrawingScreen,
    /// Redraws the target whole when a command cannot be applied in place.
    pub redraw: TtyRedrawCallback,
    /// Whether a client is sent the command, placing the target on its terminal.
    pub set_client: TtySetClientCallback,
    /// Stable identity passed to callbacks instead of an object address.
    pub(crate) target: TtyCommandTarget,
    pub cell: Option<Cell>,
    pub flags: TtyContextFlags,
    pub argument: TtyCommandArgument,
    /// Cursor and scroll region before the screen was updated: where the
    /// command applies, as the screen already holds the new values.
    pub cursor_x: u32,
    pub cursor_y: u32,
    pub scroll_upper: u32,
    pub scroll_lower: u32,
    /// Where the target region (usually a pane) starts, moved down past a
    /// status line at the top.
    pub offset_x: i32,
    pub offset_y: i32,
    /// Where the target region starts in its window, without that move.
    pub window_offset_x: i32,
    pub window_offset_y: i32,
    /// The target region's size.
    pub width: u32,
    pub height: u32,
    /// The colour used for clearing.
    pub background: Colour,
    pub defaults: Cell,
    pub(crate) style: TtyCommandStyle,
    /// The part of the containing region (usually the window) the client's
    /// terminal shows.
    pub visible_x: u32,
    pub visible_y: u32,
    pub visible_width: u32,
    pub visible_height: u32,
}

#[derive(Clone, Copy, Default)]
pub(crate) enum TtyCommandTarget {
    #[default]
    Detached,
    Pane {
        core: CoreHandle,
        pane: PaneKey,
    },
    Popup {
        core: CoreHandle,
        client: ClientKey,
        job: JobId,
        borderless: bool,
        x: u32,
        y: u32,
    },
}

bitflags::bitflags! {
    /// How a tty command is sent (tmux `TTY_CTX_*`). The bit values are tmux's.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct TtyContextFlags: u32 {
        /// The text continues a line that wrapped into this one.
        const WRAPPED = 0x1;
        /// Also send to clients whose current window does not show the pane.
        const INVISIBLE_PANES = 0x2;
        /// The window is bigger than the client's terminal.
        const WINDOW_BIGGER = 0x4;
        /// Start synchronized output for the command.
        const SYNC = 0x8;
        /// Synchronize only when the command is also marked `SYNC`.
        const OVERLAY_SYNC = 0x10;
        /// Forget the terminal's cell state around the cell.
        const CELL_INVALIDATE = 0x20;
        /// Other panes cover part of the target pane.
        const PANE_OBSCURED = 0x40;
    }
}

/// The command-specific part of a [`tty_ctx`] (the C union): which member a
/// command reads is fixed by the command.
///
/// Byte arguments are owned because dispatch may re-enter their original
/// screen owner before every client has consumed the command.
#[derive(Clone, Debug, Default)]
pub enum TtyCommandArgument {
    /// Nothing set; read as a count this is 0, as the zeroed C union was.
    #[default]
    None,
    /// Cells or lines to insert, delete, clear, redraw or scroll.
    Count(u32),
    /// Bytes for the cells and raw string commands.
    Bytes(Vec<u8>),
    /// An OSC 52 clipboard (`clip` selects which) and its new contents.
    Selection {
        clip: Vec<u8>,
        data: Vec<u8>,
    },
}

impl TtyCommandContext {
    pub(super) fn style_context(&self) -> TtyStyleContext {
        TtyStyleContext {
            defaults: ptr::from_ref(&self.defaults),
            palette: self
                .style
                .palette
                .as_deref()
                .map_or(ptr::null_mut(), |palette| ptr::from_ref(palette).cast_mut()),
            dim: self
                .style
                .dim,
            hyperlinks: self
                .style
                .hyperlinks
                .as_ref()
                .map_or(ptr::null(), ptr::from_ref),
        }
    }

    pub(super) fn snapshot_screen(&mut self, source: &Screen, first_row: u32, last_row: u32) {
        self.screen = TtyDrawingScreen::capture(source, first_row, last_row);
    }

    /// Where column `x` of the target region is on the client's terminal.
    pub(super) fn terminal_x(&self, x: u32) -> Option<u32> {
        u32::try_from(self.offset_x + x as i32 - self.visible_x as i32).ok()
    }

    /// Where row `y` of the target region is on the client's terminal.
    pub(super) fn terminal_y(&self, y: u32) -> Option<u32> {
        u32::try_from(self.offset_y + y as i32 - self.visible_y as i32).ok()
    }
}

impl TtyCommandArgument {
    /// The count of a count command.
    #[must_use]
    pub fn count(&self) -> u32 {
        match self {
            Self::None => 0,
            Self::Count(count) => *count,
            Self::Bytes(_)
            | Self::Selection {
                ..
            } => {
                unreachable!("a count command was given bytes")
            }
        }
    }

    /// The bytes of the cells or raw string command.
    pub(super) fn bytes(&self) -> &[u8] {
        let Self::Bytes(data) = self else {
            unreachable!("a bytes command was given no bytes")
        };
        data
    }
}

#[derive(Default)]
pub(crate) struct TtyCommandStyle {
    palette: Option<Rc<ColourPalette>>,
    pub dim: u32,
    hyperlinks: Option<Hyperlinks>,
}

impl TtyCommandStyle {
    pub(crate) fn set_palette(&mut self, palette: &ColourPalette) {
        self.palette = Some(tty_palette_snapshot(palette));
    }

    pub(crate) fn set_palette_snapshot(&mut self, palette: Rc<ColourPalette>) {
        self.palette = Some(palette);
    }

    pub(crate) fn set_hyperlinks(&mut self, hyperlinks: Option<&Hyperlinks>) {
        self.hyperlinks = hyperlinks.cloned();
    }

    pub(crate) fn palette(&self) -> Option<&ColourPalette> {
        self.palette
            .as_deref()
    }
}

/// The palette a queued command draws with. Taken for every command, so it is
/// a plain copy: the tables are usually absent and cost nothing to clone.
pub(crate) fn tty_palette_snapshot(palette: &ColourPalette) -> Rc<ColourPalette> {
    Rc::new(palette.clone())
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct TtyStyleContext {
    pub defaults: *const Cell,
    pub palette: *mut ColourPalette,
    pub dim: u32,
    pub hyperlinks: *const Hyperlinks,
}

pub type TtySetClientCallback = Option<unsafe fn(&mut TtyCommandContext, *mut Client) -> i32>;
pub type TtyRedrawCallback = Option<unsafe fn(&TtyCommandContext)>;

/// A tty command (`tty_cmd_*`) that [`tty_write`] sends to each client.
pub type TtyCommand = unsafe fn(*mut Tty, *const TtyCommandContext);
