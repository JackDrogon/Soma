use std::cell::RefCell;
use std::fs::File;
use std::io::Write;
use std::time::Duration;

use soma_kernel::client_flags::ClientFlags;
use soma_kernel::colour::colour::{Colour, ThemeColour};
use soma_kernel::theme::ClientTheme;
use soma_platform::log::log_bytes::LogBytes;
use soma_terminfo::tparm::Variables;
use tokio::time::Instant;

use super::tty_output::TtyOutput;
use super::tty_output_options::TtyOutputOptions;
use crate::tty_state::TtyState;

/// How long output stays blocked after the terminal falls behind (C `TTY_BLOCK_INTERVAL`).
const TTY_BLOCK_INTERVAL: Duration = Duration::from_micros(100_000);

/// Effects are applied in their original order after the output projection ends.
#[derive(Clone, Copy, Debug, Default)]
pub struct TtyEffects {
    /// Requests a full client redraw after the output projection releases its borrows.
    pub redraw: bool,
    /// Latest target redraw interval as a zero-based starting row and row count.
    pub target_redraw: Option<(u32, u32)>,
    /// Absolute instant at which the terminal's blocked-output policy should be rechecked.
    pub block_deadline: Option<Instant>,
}

/// Disjoint client fields used by output. No root, client borrow, or callback may enter a leaf.
pub struct TtyOutputContext<'a> {
    name: &'a [u8],
    flags: ClientFlags,
    theme: ClientTheme,
    theme_colours: &'a [Colour; ThemeColour::COUNT],
    written: &'a mut usize,
    discarded: &'a mut usize,
    options: TtyOutputOptions,
    log: &'a RefCell<Option<File>>,
    variables: &'a Variables,
    effects: TtyEffects,
}

impl<'a> TtyOutputContext<'a> {
    /// Borrows disjoint output fields and role-owned logging/expansion state for synchronous emission.
    /// Counters are `(written, discarded)`; effects start empty and must be applied after this borrow ends.
    pub fn new(
        tty: &'a TtyState,
        name: &'a [u8],
        flags: ClientFlags,
        theme: ClientTheme,
        theme_colours: &'a [Colour; ThemeColour::COUNT],
        counters: (&'a mut usize, &'a mut usize),
        options: TtyOutputOptions,
    ) -> Self {
        Self {
            name,
            flags,
            theme,
            theme_colours,
            written: counters.0,
            discarded: counters.1,
            options,
            log: tty.tty_log(),
            variables: tty.tparm_variables(),
            effects: TtyEffects::default(),
        }
    }

    /// Borrows role-shared parameter variables; uppercase values persist across capability expansions.
    pub(super) fn tparm_variables(&self) -> &Variables {
        self.variables
    }

    // Capability bytes borrow a different Tty field. Sharing this accounting boundary avoids
    // cloning those strings just to pass the entire terminal to Tty::add.
    /// Queues bytes under the block policy, then accounts and logs only accepted output.
    /// Debug text stops at NUL, but queued/log-file bytes do not; short or failed log writes are
    /// intentionally ignored as in `tty_add()`. No client lookup occurs inside this boundary.
    pub(super) fn add(&mut self, output: &mut TtyOutput, blocked: bool, bytes: &[u8]) {
        if !output.queue(bytes, blocked) {
            return;
        }
        let debug_bytes = bytes
            .split(|&byte| byte == 0)
            .next()
            .unwrap_or_default();
        soma_platform::log_debug!("{}: {}", LogBytes::new(self.name), LogBytes::new(debug_bytes));
        *self.written += bytes.len();
        if let Some(log) = self
            .log
            .borrow_mut()
            .as_mut()
        {
            // C ignores short and failed log writes.
            let _ = log.write(bytes);
        }
    }

    /// Client policy bits sampled when this synchronous output projection was created.
    pub(crate) fn flags(&self) -> ClientFlags {
        self.flags
    }
    /// Borrows the raw client name used to prefix output diagnostics for this projection.
    pub(super) fn name(&self) -> &[u8] {
        self.name
    }
    /// Theme classification sampled for resolving terminal-default colours during this output.
    pub(super) fn theme(&self) -> ClientTheme {
        self.theme
    }
    /// Copies the theme palette used by this output projection, indexed by `ThemeColour`.
    pub(super) fn theme_colours(&self) -> [Colour; ThemeColour::COUNT] {
        *self.theme_colours
    }
    /// Resolves a theme colour reference against the sampled palette; literal colours are unchanged.
    pub(super) fn map_theme_colour(&self, colour: Colour) -> Colour {
        super::colours::resolve_theme_colour(colour, Some(*self.theme_colours))
    }
    /// Whether the configured default terminal requires screen's standout-instead-of-italics fallback.
    pub(super) fn default_terminal_is_screen(&self) -> bool {
        self.options
            .default_terminal_is_screen
    }
    /// Charges discarded bytes to the client without queuing output or touching the debug log.
    pub(super) fn discard(&mut self, bytes: usize) {
        *self.discarded += bytes;
    }
    /// Records a full redraw request to apply after the output borrow ends.
    pub(super) fn redraw(&mut self) {
        self.effects
            .redraw = true;
    }
    /// Records the latest target row interval for deferred redraw, replacing any previous interval.
    pub(super) fn redraw_target(&mut self, row: u32, count: u32) {
        self.effects
            .target_redraw = Some((row, count));
    }
    /// Samples a new block retry deadline now; the caller installs it after releasing output fields.
    pub(super) fn rearm_block(&mut self) {
        self.effects
            .block_deadline = Some(Instant::now() + TTY_BLOCK_INTERVAL);
    }
    /// Copies deferred effects without clearing them; apply them only after this projection ends.
    pub fn effects(&self) -> TtyEffects {
        self.effects
    }
}
