//! Terminal state for a server-side client: identity and capabilities reported during identify,
//! the owned `Tty`, and output accounting. The client aggregate composes this state and keeps
//! resource registration, terminal close, and cross-component orchestration outside it.

use bstr::{BStr, BString};
use soma_kernel::geometry::Size;

use crate::client_tty::tty::{Tty, TtyFlags};
use crate::features::{TerminalFeatures, default_features, tty_parse_features};
use crate::term::{TermFlags, TtyCode};

/// Terminal identity, capabilities, owned TTY, and output counters for one server-side client.
pub struct ClientTerminal {
    term_name: Option<BString>,
    term_features: TerminalFeatures,
    term_nofeatures: TerminalFeatures,
    term_type: Option<BString>,
    term_caps: Vec<BString>,
    ttyname: Option<BString>,
    tty: Tty,
    written: usize,
    discarded: usize,
}

impl ClientTerminal {
    /// Creates unidentified terminal state with one unopened TTY and no output charge.
    pub fn new() -> Self {
        Self {
            term_name: None,
            term_features: TerminalFeatures::empty(),
            term_nofeatures: TerminalFeatures::empty(),
            term_type: None,
            term_caps: Vec::new(),
            ttyname: None,
            tty: Tty::new(),
            written: 0,
            discarded: 0,
        }
    }

    /// Borrows the client's TERM name as identified, distinct from a terminal
    /// reply's type. Missing identification/teardown returns `None`.
    pub fn term_name(&self) -> Option<&BStr> {
        self.term_name
            .as_ref()
            .map(|name| BStr::new(name.as_slice()))
    }

    /// Commits the TERM bytes supplied by identify or its caller's unknown-name fallback.
    pub fn set_term_name(&mut self, term_name: BString) {
        self.term_name = Some(term_name);
    }

    /// Borrows terminal-type reply bytes used for feature matching, or `None`
    /// before a reply/after teardown; the identified TERM name is independent.
    pub fn term_type(&self) -> Option<&BStr> {
        self.term_type
            .as_ref()
            .map(|name| BStr::new(name.as_slice()))
    }

    /// Takes ownership of a terminal-type reply for subsequent feature matching, independently of TERM.
    pub(crate) fn set_term_type(&mut self, term_type: BString) {
        self.term_type = Some(term_type);
    }

    /// Borrows the identified terminal path, or empty bytes when none was
    /// supplied or teardown has released it; no descriptor ownership transfers.
    pub fn tty_name(&self) -> &[u8] {
        self.ttyname
            .as_ref()
            .map_or(b"", |name| name.as_slice())
    }

    /// Commits the raw terminal path reported during identify without owning its descriptor.
    pub fn set_ttyname(&mut self, ttyname: BString) {
        self.ttyname = Some(ttyname);
    }

    /// Releases the terminal path at the root's teardown step before clipboard cleanup.
    pub fn clear_ttyname(&mut self) {
        self.ttyname = None;
    }

    /// Borrows the client's raw identify capability snapshot in receive order.
    pub fn term_caps(&self) -> &[BString] {
        &self.term_caps
    }

    /// Appends one capability from the client's identify snapshot in receive order.
    pub fn push_term_cap(&mut self, capability: BString) {
        self.term_caps
            .push(capability);
    }

    /// Enabled feature bits after explicit exclusions, without modifying either stored mask.
    pub fn effective_features(&self) -> TerminalFeatures {
        self.term_features
            .difference(self.term_nofeatures)
    }

    /// Keeps explicit exclusions alongside additions, using the caller's existing list separator.
    pub(crate) fn add_terminal_features(&mut self, names: &[u8], separators: &[u8]) {
        tty_parse_features(names, separators, &mut self.term_features, Some(&mut self.term_nofeatures));
    }

    /// Features as added, before explicit exclusions are removed (C `c->term_features`).
    pub fn term_features(&self) -> TerminalFeatures {
        self.term_features
    }

    /// Adds the raw identify feature bits without discarding unknown bits or explicit exclusions.
    pub fn add_features(&mut self, features: TerminalFeatures) {
        self.term_features
            .insert(features);
    }

    /// Adds the built-in features for a terminal identified by its reply name and version.
    pub(crate) fn apply_default_features(&mut self, name: &[u8], version: u32) {
        default_features(name, version, &mut self.term_features, &mut self.term_nofeatures);
    }

    /// Borrows the owned terminal, including its unopened or suspended state.
    pub fn tty(&self) -> &Tty {
        &self.tty
    }

    /// Exclusively borrows terminal state; lifecycle orchestration remains the caller's responsibility.
    pub fn tty_mut(&mut self) -> &mut Tty {
        &mut self.tty
    }

    /// Whether startup has committed the terminal's active modes, rather than merely identifying it.
    pub fn started(&self) -> bool {
        self.tty
            .flags()
            .contains(TtyFlags::STARTED)
    }

    /// Cell pixels are available only after startup, even when identify supplied geometry earlier.
    pub fn cell_pixels(&self) -> Option<Size> {
        self.started()
            .then(|| {
                self.tty
                    .cell_pixels()
            })
    }

    /// Height requires startup; the separately exposed width does not.
    pub fn height(&self) -> Option<u32> {
        self.started()
            .then(|| {
                self.tty
                    .size()
                    .height
            })
    }

    /// RGB wins over 256-colour support; plain capability counts retain the 2/8/16 thresholds.
    pub fn colours(&self) -> Option<u32> {
        if !self.started() {
            return None;
        }
        let term = self
            .tty
            .term();
        let colours = if term
            .flags()
            .contains(TermFlags::RGB_COLOURS)
        {
            16_777_216
        } else if term
            .flags()
            .contains(TermFlags::COLOURS_256)
        {
            256
        } else {
            match term.number(TtyCode::TTYC_COLORS) {
                None | Some(0..=7) => 2,
                Some(8..=15) => 8,
                Some(_) => 16,
            }
        };
        Some(colours)
    }

    /// Whether capabilities are installed, even if terminal startup has not completed.
    pub fn has_term(&self) -> bool {
        self.tty
            .has_term()
    }

    /// The caller must already hold a terminal description, independently of STARTED.
    pub fn has_capability(&self, name: &[u8]) -> bool {
        self.tty
            .term()
            .has_name(name)
    }

    /// Total bytes accepted for output, including bytes not yet written by the transport.
    pub fn written(&self) -> usize {
        self.written
    }

    /// Total discarded output bytes charged to this client by output and transport cleanup.
    pub fn discarded(&self) -> usize {
        self.discarded
    }

    /// Borrows the TTY and its `(written, discarded)` counters together for synchronous output.
    pub fn output_parts(&mut self) -> (&mut Tty, &mut usize, &mut usize) {
        (&mut self.tty, &mut self.written, &mut self.discarded)
    }

    /// Releases only terminal identity during loss; TTY cleanup remains the caller's responsibility.
    pub fn clear_identity(&mut self) {
        self.ttyname = None;
        self.term_name = None;
        self.term_type = None;
        self.term_caps
            .clear();
    }
}

impl Default for ClientTerminal {
    fn default() -> Self {
        Self::new()
    }
}

/// Test hooks other crates' tests use; nothing here is widened for them.
#[cfg(test)]
pub mod test_hooks {
    use super::ClientTerminal;

    /// `ClientTerminal::add_terminal_features`: additions and explicit exclusions from a feature list.
    pub fn add_terminal_features(terminal: &mut ClientTerminal, names: &[u8], separators: &[u8]) {
        terminal.add_terminal_features(names, separators);
    }

    /// `ClientTerminal::apply_default_features`: the built-in features of a reply name and version.
    pub fn apply_default_features(terminal: &mut ClientTerminal, name: &[u8], version: u32) {
        terminal.apply_default_features(name, version);
    }
}

#[cfg(test)]
mod tests {
    use bstr::{BStr, BString};

    use super::ClientTerminal;
    use crate::features::{TerminalFeatures, tty_parse_features};

    #[test]
    fn new_has_unidentified_terminal_defaults() {
        let terminal = ClientTerminal::new();

        assert_eq!(terminal.term_name(), None);
        assert_eq!(terminal.term_type(), None);
        assert_eq!(terminal.ttyname, None);
        assert_eq!(terminal.tty_name(), b"");
        assert!(
            terminal
                .term_caps()
                .is_empty()
        );
        assert_eq!(terminal.term_features(), TerminalFeatures::default());
        assert_eq!(terminal.term_nofeatures, TerminalFeatures::default());
        assert_eq!(terminal.effective_features(), TerminalFeatures::default());
        assert_eq!((terminal.written(), terminal.discarded()), (0, 0));
        assert!(
            !terminal
                .tty()
                .has_term()
        );
        assert!(
            terminal
                .tty()
                .input()
                .is_empty()
        );
    }

    #[test]
    fn identity_and_tty_accessors_round_trip_raw_bytes() {
        let mut terminal = ClientTerminal::new();
        terminal.set_term_name(BString::from(b"xterm-\xff"));
        terminal.set_term_type(BString::from(b"reply-\xfe"));
        terminal.set_ttyname(BString::from(b"/dev/pts/7"));
        terminal.push_term_cap(BString::from(b"cols=80"));
        terminal.push_term_cap(BString::from(b"clear=\x1b[H\xff"));
        terminal
            .tty_mut()
            .feed_input(b"\x1b[");

        assert_eq!(terminal.term_name(), Some(BStr::new(b"xterm-\xff")));
        assert_eq!(terminal.term_type(), Some(BStr::new(b"reply-\xfe")));
        assert_eq!(terminal.tty_name(), b"/dev/pts/7");
        assert_eq!(terminal.term_caps(), &[BString::from(b"cols=80"), BString::from(b"clear=\x1b[H\xff")]);
        assert_eq!(
            terminal
                .tty()
                .input(),
            b"\x1b["
        );

        terminal.set_term_name(BString::default());
        terminal.set_term_type(BString::default());
        terminal.set_ttyname(BString::default());
        assert_eq!(terminal.term_name(), Some(BStr::new(b"")));
        assert_eq!(terminal.term_type(), Some(BStr::new(b"")));
        assert_eq!(terminal.ttyname, Some(BString::default()));
        assert_eq!(terminal.tty_name(), b"");
    }

    #[test]
    fn raw_identify_features_preserve_unknown_bits_and_explicit_exclusions() {
        let mut terminal = ClientTerminal::new();
        let mut mouse = TerminalFeatures::empty();
        tty_parse_features(b"mouse", b",", &mut mouse, None);
        let unknown = TerminalFeatures::from_bits_retain(1 << 30);
        terminal.add_terminal_features(b"mouse@", b",");

        terminal.add_features(mouse | unknown);

        assert_eq!(terminal.term_features(), mouse | unknown);
        assert_eq!(terminal.term_nofeatures, mouse);
        assert_eq!(terminal.effective_features(), unknown);
    }

    #[test]
    fn default_features_keep_explicit_exclusions() {
        let mut terminal = ClientTerminal::new();
        let mut mouse = TerminalFeatures::empty();
        tty_parse_features(b"mouse", b",", &mut mouse, None);
        let mut rgb = TerminalFeatures::empty();
        tty_parse_features(b"RGB", b",", &mut rgb, None);
        terminal.add_terminal_features(b"mouse@:RGB", b":");
        assert_eq!(terminal.term_features(), rgb);

        terminal.apply_default_features(b"tmux", 0);
        terminal.add_terminal_features(b"mouse", b",");

        assert!(
            terminal
                .term_features()
                .contains(rgb)
        );
        assert!(
            !terminal
                .term_features()
                .intersects(mouse)
        );
        assert_eq!(terminal.term_nofeatures, mouse);
        assert_eq!(terminal.effective_features(), terminal.term_features());
    }

    #[test]
    fn output_parts_allow_simultaneous_disjoint_writes() {
        let mut terminal = ClientTerminal::new();
        let (tty, written, discarded) = terminal.output_parts();

        let _ = (tty.feed_input(b"output-parts"), *written = 17, *discarded = 5);

        assert_eq!(
            terminal
                .tty()
                .input(),
            b"output-parts"
        );
        assert_eq!((terminal.written(), terminal.discarded()), (17, 5));
    }

    #[test]
    fn clear_identity_preserves_features_counters_and_tty() {
        let mut terminal = ClientTerminal::new();
        terminal.set_term_name(BString::from(b"xterm"));
        terminal.set_term_type(BString::from(b"tmux"));
        terminal.set_ttyname(BString::from(b"/dev/pts/8"));
        terminal.push_term_cap(BString::from(b"cols=132"));
        terminal.add_terminal_features(b"RGB,mouse@", b",");
        let features = terminal.term_features();
        let nofeatures = terminal.term_nofeatures;
        let effective = terminal.effective_features();
        let (tty, written, discarded) = terminal.output_parts();
        let _ = (tty.feed_input(b"pending"), *written = 41, *discarded = 9);

        terminal.clear_identity();

        assert_eq!(terminal.term_name(), None);
        assert_eq!(terminal.term_type(), None);
        assert_eq!(terminal.ttyname, None);
        assert!(
            terminal
                .term_caps()
                .is_empty()
        );
        assert_eq!(terminal.term_features(), features);
        assert_eq!(terminal.term_nofeatures, nofeatures);
        assert_eq!(terminal.effective_features(), effective);
        assert_eq!((terminal.written(), terminal.discarded()), (41, 9));
        assert_eq!(
            terminal
                .tty()
                .input(),
            b"pending"
        );
    }

    #[test]
    fn disabled_features_are_excluded_without_mutating_the_masks() {
        for (enabled, disabled, expected) in [(0, 0, 0), (0b1011, 0b1010, 1), (0b11, 0b100, 0b11)] {
            let mut terminal = ClientTerminal::new();
            terminal.term_features = TerminalFeatures::from_bits_retain(enabled);
            terminal.term_nofeatures = TerminalFeatures::from_bits_retain(disabled);

            let effective = terminal.effective_features();

            assert_eq!(effective.bits(), expected, "enabled {enabled:b}, disabled {disabled:b}");
            assert_eq!(
                terminal
                    .term_features()
                    .bits(),
                enabled,
                "enabled mask changed"
            );
            assert_eq!(
                terminal
                    .term_nofeatures
                    .bits(),
                disabled,
                "disabled mask changed"
            );
        }
    }
}
