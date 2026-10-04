use crate::app::core::CoreState;
use crate::app::core::TermId;
use crate::app::server_client::ClientFlags;
use crate::error::TtyError;
use crate::mux::model::ClientKey;
use crate::platform::compat::{strtonum::strtonum, unvis::strunvis, vis::strnvis};
use crate::platform::fnmatch;
use crate::terminal::terminfo::tparm::{Param, Variables, expand};
pub use crate::terminal::tty::TtyCode;
use crate::terminal::tty_features::{TERM_FEATURES, TerminalFeatures, feature_bit, tty_get_features};
use bstr::BString;
use std::ffi::{CStr, CString};
use std::sync::Weak;

use crate::app::log::LogBytes;
use crate::platform::compat::vis::VisFlags;

bitflags::bitflags! {
    /// What a terminal supports beyond its capability strings (tmux `TERM_*`),
    /// derived from its capabilities and the features applied to it.
    ///
    /// The bit values are tmux's; `show-messages -T` prints them.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct TermFlags: u32 {
        const COLOURS_256 = 0x1;
        /// No automatic margins: writing the last column does not wrap.
        const NO_AM = 0x2;
        /// Left and right margins (DECSLRM).
        const DECSLRM = 0x4;
        /// Rectangular area fill (DECFRA).
        const DECFRA = 0x8;
        const RGB_COLOURS = 0x10;
        const VT100_LIKE = 0x20;
        const SIXEL = 0x40;
        /// `Ms` was dropped because it could not produce a clipboard sequence.
        const INVALID_MS = 0x80;
    }
}

/// The value one capability code currently holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum TermCapValue {
    /// The terminal lacks the capability, or an override removed it.
    #[default]
    Missing,
    String(CString),
    Number(i32),
    /// A flag the description mentions; `false` when it was given as off.
    Flag(bool),
}

/// A client terminal's capabilities: its terminfo snapshot with
/// `terminal-features` and `terminal-overrides` applied (tmux `struct tty_term`).
///
/// The tty owns it in a [`Box`]; dropping it removes it from the list
/// `show-messages -T` prints.
pub struct TermCaps {
    name: BString,
    client: Option<ClientKey>,
    /// The role whose `show-messages -T` list holds this terminal, and its entry there.
    registration: Option<(Weak<CoreState>, TermId)>,
    /// Features applied so far, one bit per feature table index.
    applied_features: TerminalFeatures,
    /// ACS translation: `acs[c]` is the byte the terminal draws `c` with, or 0
    /// when `acsc` does not map `c`.
    acs: [u8; 256],
    flags: TermFlags,
    capabilities: [TermCapValue; TERM_CAPABILITY_COUNT],
}

impl TermCaps {
    pub(crate) fn new(
        client: Option<ClientKey>,
        name: &[u8],
        registration: Option<(Weak<CoreState>, TermId)>,
    ) -> Self {
        Self {
            name: name.into(),
            client,
            registration,
            applied_features: TerminalFeatures::empty(),
            acs: [0; 256],
            flags: TermFlags::empty(),
            capabilities: [const { TermCapValue::Missing }; TERM_CAPABILITY_COUNT],
        }
    }

    /// The terminal name from its client's snapshot, without decoding its bytes.
    pub fn name(&self) -> &[u8] {
        &self.name
    }

    /// This terminal's entry in its role's `show-messages -T` list.
    pub(crate) fn term_id(&self) -> Option<TermId> {
        self.registration
            .as_ref()
            .map(|(_, term)| *term)
    }

    /// Support derived from capabilities, overrides and applied features.
    pub fn flags(&self) -> TermFlags {
        self.flags
    }

    /// Features already applied, so later updates do not apply them twice.
    pub fn applied_features(&self) -> TerminalFeatures {
        self.applied_features
    }

    /// The terminal's mapped ACS byte, absent when `acsc` does not map it.
    pub fn acs_mapping(&self, character: u8) -> Option<u8> {
        let mapped = self.acs[usize::from(character)];
        (mapped != 0).then_some(mapped)
    }

    /// U8=0 requires the terminal's ACS mapping even for a UTF-8 client.
    pub(crate) fn needs_acs(&self, flags: ClientFlags) -> bool {
        self.number(TtyCode::TTYC_U8) == Some(0) || !flags.contains(ClientFlags::UTF8)
    }

    /// Applies new feature capabilities and flags, returning (changed, newly enabled UTF-8).
    /// Changed capabilities need terminal overrides reapplied by the caller.
    pub fn apply_features(&mut self, features: TerminalFeatures) -> (bool, bool) {
        if features.is_empty() {
            return (false, false);
        }
        crate::log_debug!("applying terminal features: {}", LogBytes(tty_get_features(features).to_bytes()));
        let pending = features.difference(self.applied_features);
        if pending.is_empty() {
            return (false, false);
        }
        let mut enable_utf8 = false;
        for (index, feature) in TERM_FEATURES
            .iter()
            .enumerate()
        {
            if !pending.contains(feature_bit(index)) {
                continue;
            }
            let name = feature
                .name()
                .to_bytes();
            crate::log_debug!("applying terminal feature: {}", LogBytes(name));
            for capability in feature.capabilities() {
                crate::log_debug!("adding capability: {}", LogBytes(capability.to_bytes()));
                self.apply(capability.to_bytes(), true);
            }
            self.flags |= feature.flags();
            if name == b"utf8" {
                enable_utf8 = true;
            }
        }
        self.applied_features |= features;
        (true, enable_utf8)
    }

    pub(crate) fn client_name(&self, core: &CoreState) -> BString {
        core.with_registry(|registry| {
            let client = registry
                .client(
                    self.client
                        .expect("registered terminal has a client"),
                )
                .expect("terminal client is live");
            client
                .name()
                .into()
        })
    }

    /// The value `code` currently holds.
    #[inline]
    #[must_use]
    pub fn capability(&self, code: TtyCode) -> &TermCapValue {
        &self.capabilities[code.index()]
    }

    /// Whether `code` holds a value.
    #[inline]
    #[must_use]
    pub fn has(&self, code: TtyCode) -> bool {
        *self.capability(code) != TermCapValue::Missing
    }

    /// The string `code` holds, empty when it is missing. Asking a number or
    /// flag code for a string is a programming error and fatal, as in tmux.
    #[must_use]
    pub fn string(&self, code: TtyCode) -> &CStr {
        match self.capability(code) {
            TermCapValue::Missing => c"",
            TermCapValue::String(value) => value,
            _ => crate::fatalx!("not a string: {}", code.index()),
        }
    }

    /// The number `code` holds, absent when it is missing; fatal for other kinds.
    #[must_use]
    pub fn number(&self, code: TtyCode) -> Option<i32> {
        match self.capability(code) {
            TermCapValue::Missing => None,
            TermCapValue::Number(number) => Some(*number),
            _ => crate::fatalx!("not a number: {}", code.index()),
        }
    }

    /// The flag `code` holds, false when it is missing; fatal for other kinds.
    #[must_use]
    pub fn flag(&self, code: TtyCode) -> bool {
        match self.capability(code) {
            TermCapValue::Missing => false,
            TermCapValue::Flag(flag) => *flag,
            _ => crate::fatalx!("not a flag: {}", code.index()),
        }
    }
}

impl Drop for TermCaps {
    fn drop(&mut self) {
        crate::log_debug!(
            "removing term {}",
            LogBytes(
                self.name
                    .as_slice()
            )
        );
        if let Some((owner, term)) = &self.registration
            && let Some(core) = owner.upgrade()
        {
            core.deregister_term(*term);
        }
    }
}

/// The kind of value a capability code holds.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TermCapKind {
    String,
    Number,
    Flag,
}

/// One capability code: its terminfo name and the kind of value it holds.
struct TermCapDefinition {
    kind: TermCapKind,
    name: &'static CStr,
}

const fn string(name: &'static CStr) -> TermCapDefinition {
    TermCapDefinition {
        kind: TermCapKind::String,
        name,
    }
}

const fn number(name: &'static CStr) -> TermCapDefinition {
    TermCapDefinition {
        kind: TermCapKind::Number,
        name,
    }
}

const fn flag(name: &'static CStr) -> TermCapDefinition {
    TermCapDefinition {
        kind: TermCapKind::Flag,
        name,
    }
}

/// Number of capability codes, one per `TtyCode`.
pub const TERM_CAPABILITY_COUNT: usize = 234;

/// Every capability code, indexed by `TtyCode`.
static TERM_CAPABILITIES: [TermCapDefinition; TERM_CAPABILITY_COUNT] = [
    string(c"acsc"),
    flag(c"am"),
    flag(c"AX"),
    flag(c"bce"),
    string(c"bel"),
    string(c"Bidi"),
    string(c"blink"),
    string(c"bold"),
    string(c"civis"),
    string(c"clear"),
    string(c"Clmg"),
    string(c"Cmg"),
    string(c"cnorm"),
    number(c"colors"),
    string(c"Cr"),
    string(c"Cs"),
    string(c"csr"),
    string(c"cub"),
    string(c"cub1"),
    string(c"cud"),
    string(c"cud1"),
    string(c"cuf"),
    string(c"cuf1"),
    string(c"cup"),
    string(c"cuu"),
    string(c"cuu1"),
    string(c"cvvis"),
    string(c"dch"),
    string(c"dch1"),
    string(c"dim"),
    string(c"dl"),
    string(c"dl1"),
    string(c"Dsbp"),
    string(c"Dseks"),
    string(c"Dsfcs"),
    string(c"Dsmg"),
    string(c"E3"),
    string(c"ech"),
    string(c"ed"),
    string(c"el"),
    string(c"el1"),
    string(c"enacs"),
    string(c"Enbp"),
    string(c"Eneks"),
    string(c"Enfcs"),
    string(c"Enmg"),
    string(c"fsl"),
    string(c"Hls"),
    string(c"home"),
    string(c"hpa"),
    string(c"ich"),
    string(c"ich1"),
    string(c"il"),
    string(c"il1"),
    string(c"ind"),
    string(c"indn"),
    string(c"invis"),
    string(c"kcbt"),
    string(c"kcub1"),
    string(c"kcud1"),
    string(c"kcuf1"),
    string(c"kcuu1"),
    string(c"kDC"),
    string(c"kDC3"),
    string(c"kDC4"),
    string(c"kDC5"),
    string(c"kDC6"),
    string(c"kDC7"),
    string(c"kdch1"),
    string(c"kDN"),
    string(c"kDN3"),
    string(c"kDN4"),
    string(c"kDN5"),
    string(c"kDN6"),
    string(c"kDN7"),
    string(c"kend"),
    string(c"kEND"),
    string(c"kEND3"),
    string(c"kEND4"),
    string(c"kEND5"),
    string(c"kEND6"),
    string(c"kEND7"),
    string(c"kf1"),
    string(c"kf10"),
    string(c"kf11"),
    string(c"kf12"),
    string(c"kf13"),
    string(c"kf14"),
    string(c"kf15"),
    string(c"kf16"),
    string(c"kf17"),
    string(c"kf18"),
    string(c"kf19"),
    string(c"kf2"),
    string(c"kf20"),
    string(c"kf21"),
    string(c"kf22"),
    string(c"kf23"),
    string(c"kf24"),
    string(c"kf25"),
    string(c"kf26"),
    string(c"kf27"),
    string(c"kf28"),
    string(c"kf29"),
    string(c"kf3"),
    string(c"kf30"),
    string(c"kf31"),
    string(c"kf32"),
    string(c"kf33"),
    string(c"kf34"),
    string(c"kf35"),
    string(c"kf36"),
    string(c"kf37"),
    string(c"kf38"),
    string(c"kf39"),
    string(c"kf4"),
    string(c"kf40"),
    string(c"kf41"),
    string(c"kf42"),
    string(c"kf43"),
    string(c"kf44"),
    string(c"kf45"),
    string(c"kf46"),
    string(c"kf47"),
    string(c"kf48"),
    string(c"kf49"),
    string(c"kf5"),
    string(c"kf50"),
    string(c"kf51"),
    string(c"kf52"),
    string(c"kf53"),
    string(c"kf54"),
    string(c"kf55"),
    string(c"kf56"),
    string(c"kf57"),
    string(c"kf58"),
    string(c"kf59"),
    string(c"kf6"),
    string(c"kf60"),
    string(c"kf61"),
    string(c"kf62"),
    string(c"kf63"),
    string(c"kf7"),
    string(c"kf8"),
    string(c"kf9"),
    string(c"kHOM"),
    string(c"kHOM3"),
    string(c"kHOM4"),
    string(c"kHOM5"),
    string(c"kHOM6"),
    string(c"kHOM7"),
    string(c"khome"),
    string(c"kIC"),
    string(c"kIC3"),
    string(c"kIC4"),
    string(c"kIC5"),
    string(c"kIC6"),
    string(c"kIC7"),
    string(c"kich1"),
    string(c"kind"),
    string(c"kLFT"),
    string(c"kLFT3"),
    string(c"kLFT4"),
    string(c"kLFT5"),
    string(c"kLFT6"),
    string(c"kLFT7"),
    string(c"kmous"),
    string(c"knp"),
    string(c"kNXT"),
    string(c"kNXT3"),
    string(c"kNXT4"),
    string(c"kNXT5"),
    string(c"kNXT6"),
    string(c"kNXT7"),
    string(c"kpp"),
    string(c"kPRV"),
    string(c"kPRV3"),
    string(c"kPRV4"),
    string(c"kPRV5"),
    string(c"kPRV6"),
    string(c"kPRV7"),
    string(c"kri"),
    string(c"kRIT"),
    string(c"kRIT3"),
    string(c"kRIT4"),
    string(c"kRIT5"),
    string(c"kRIT6"),
    string(c"kRIT7"),
    string(c"kUP"),
    string(c"kUP3"),
    string(c"kUP4"),
    string(c"kUP5"),
    string(c"kUP6"),
    string(c"kUP7"),
    string(c"Ms"),
    string(c"Nobr"),
    string(c"ol"),
    string(c"op"),
    string(c"Rect"),
    string(c"rev"),
    flag(c"RGB"),
    string(c"ri"),
    string(c"rin"),
    string(c"rmacs"),
    string(c"rmcup"),
    string(c"rmkx"),
    string(c"Se"),
    string(c"setab"),
    string(c"setaf"),
    string(c"setal"),
    string(c"setrgbb"),
    string(c"setrgbf"),
    string(c"Setulc"),
    string(c"Setulc1"),
    string(c"sgr0"),
    string(c"sitm"),
    string(c"smacs"),
    string(c"smcup"),
    string(c"smkx"),
    string(c"Smol"),
    string(c"smso"),
    string(c"smul"),
    string(c"Smulx"),
    string(c"smxx"),
    string(c"Spb"),
    flag(c"Sxl"),
    string(c"Ss"),
    string(c"Swd"),
    string(c"Sync"),
    flag(c"Tc"),
    string(c"tsl"),
    number(c"U8"),
    string(c"vpa"),
    flag(c"XT"),
];

/// The capability code named exactly `name`.
fn capability_code(name: &[u8]) -> Option<TtyCode> {
    TtyCode::all().find(|&code| capability_name(code) == name)
}

/// The terminfo name of `code`, for logs and `show-messages -T`.
#[inline]
fn capability_name(code: TtyCode) -> &'static [u8] {
    TERM_CAPABILITIES[code.index()]
        .name
        .to_bytes()
}

/// tmux copies a capability value or override field through an 8192-byte
/// buffer; this many bytes fit before its terminator.
const VALUE_LIMIT: usize = 8191;

/// `value` without its `$<..>` padding delays, cut to [`VALUE_LIMIT`] bytes.
///
/// As in tmux, the byte right after a delay is kept without being checked for
/// another delay, and an unterminated delay ends the value.
fn strip_padding(value: &[u8]) -> Vec<u8> {
    if !value.contains(&b'$') {
        return value.to_vec();
    }
    let mut stripped = Vec::new();
    let mut index = 0;
    while index < value.len() {
        if value[index] == b'$' && value.get(index + 1) == Some(&b'<') {
            index = match value[index..]
                .iter()
                .position(|&byte| byte == b'>')
            {
                Some(end) => index + end + 1,
                None => value.len(),
            };
            if index == value.len() {
                break;
            }
        }
        stripped.push(value[index]);
        if stripped.len() == VALUE_LIMIT {
            break;
        }
        index += 1;
    }
    stripped
}

/// The `:`-separated fields of a `terminal-overrides` or `terminal-features`
/// entry, with `::` read as a literal `:`.
///
/// Iteration stops at the end of the entry or at a field of [`VALUE_LIMIT`]
/// bytes or more, which tmux gives up on.
struct OverrideFields<'a> {
    entry: &'a [u8],
    offset: usize,
}

impl<'a> OverrideFields<'a> {
    fn new(entry: &'a [u8]) -> Self {
        Self {
            entry,
            offset: 0,
        }
    }

    /// The part of the entry after the fields read so far.
    fn remainder(&self) -> &'a [u8] {
        &self.entry[self.offset..]
    }
}

impl Iterator for OverrideFields<'_> {
    type Item = Vec<u8>;

    fn next(&mut self) -> Option<Vec<u8>> {
        let entry = self.entry;
        let mut at = self.offset;
        if at == entry.len() {
            return None;
        }
        let mut field = Vec::new();
        while at < entry.len() {
            if entry[at] == b':' {
                if entry.get(at + 1) != Some(&b':') {
                    break;
                }
                field.push(b':');
                at += 2;
            } else {
                field.push(entry[at]);
                at += 1;
            }
            if field.len() == VALUE_LIMIT {
                return None;
            }
        }
        // Step over the separator, if the field ended at one.
        self.offset = if at < entry.len() { at + 1 } else { at };
        Some(field)
    }
}

/// Whether the first field of `entry` is a pattern matching terminal `name`;
/// if so, the rest of the entry.
fn entry_for_terminal<'a>(entry: &'a [u8], name: &[u8]) -> Option<&'a [u8]> {
    let mut fields = OverrideFields::new(entry);
    let pattern = fields.next()?;
    fnmatch::matches(&pattern, name, false).then(|| fields.remainder())
}

/// What one override field does to a capability.
enum Override {
    /// `name@`: remove the capability.
    Remove,
    /// `name=value` or a bare `name` (an empty value): set it.
    Set(Vec<u8>),
}

/// Splits one override field into the capability name and what to do to it.
/// The value after `=` is `vis`-decoded, or kept as written if it does not
/// decode, and like the C string it was it ends at its first NUL.
fn parse_override(field: &[u8]) -> (&[u8], Override) {
    if let Some(equals) = field
        .iter()
        .position(|&byte| byte == b'=')
    {
        let written = &field[equals + 1..];
        let mut value = strunvis(written).unwrap_or_else(|| written.to_vec());
        if let Some(end) = value
            .iter()
            .position(|&byte| byte == 0)
        {
            value.truncate(end);
        }
        return (&field[..equals], Override::Set(value));
    }
    match field.strip_suffix(b"@") {
        Some(name) => (name, Override::Remove),
        None => (field, Override::Set(Vec::new())),
    }
}

impl TermCaps {
    /// Applies colon-separated overrides, ignoring unknown names and optionally suppressing their log.
    pub fn apply(&mut self, capabilities: &[u8], quiet: bool) {
        for field in OverrideFields::new(capabilities) {
            if field.is_empty() {
                continue;
            }
            let (name, change) = parse_override(&field);
            if !quiet {
                let term_name = LogBytes(
                    self.name
                        .as_slice(),
                );
                match &change {
                    Override::Remove => {
                        crate::log_debug!("{term_name} override: {}@", LogBytes(name), term_name = term_name)
                    }
                    Override::Set(value) if value.is_empty() => {
                        crate::log_debug!("{term_name} override: {}", LogBytes(name), term_name = term_name);
                    }
                    Override::Set(value) => {
                        crate::log_debug!(
                            "{term_name} override: {}={}",
                            LogBytes(name),
                            LogBytes(value),
                            term_name = term_name
                        );
                    }
                }
            }

            let Some(index) = capability_code(name).map(TtyCode::index) else {
                continue;
            };
            let capability = &mut self.capabilities[index];
            let Override::Set(value) = change else {
                *capability = TermCapValue::Missing;
                continue;
            };
            match TERM_CAPABILITIES[index].kind {
                TermCapKind::String => {
                    *capability = TermCapValue::String(CString::new(value).expect("cut at its first NUL"));
                }
                TermCapKind::Number => {
                    // An override that is not a number leaves the value as it was.
                    if let Ok(number) = strtonum(&value, 0, i64::from(i32::MAX)) {
                        *capability = TermCapValue::Number(number as i32);
                    }
                }
                TermCapKind::Flag => *capability = TermCapValue::Flag(true),
            }
        }
    }
}
/// The rest of every entry of array option `name` whose first field matches
/// terminal `term_name`, in option order.
pub(crate) fn entries_for_terminal(core: &CoreState, name: &[u8], term_name: &[u8]) -> Vec<Vec<u8>> {
    let entries = core
        .global_options()
        .borrow()
        .array_items(name);
    let mut matching = Vec::new();
    for (_, entry) in entries {
        if let Some(rest) = entry_for_terminal(&entry, term_name) {
            matching.push(rest.to_vec());
        }
    }
    matching
}

/// VT100 line drawing, used when the terminal has no `acsc`.
const DEFAULT_ACSC: &[u8] = b"a#j+k+l+m+n+o-p-q-r-s-t+u+v+w+x|y<z>~.";

impl TermCaps {
    /// Applies matching configured overrides, then recomputes flags, ACS and `Ms`.
    pub(crate) fn apply_configured_overrides(&mut self, core: &CoreState) {
        let entries = entries_for_terminal(core, b"terminal-overrides", &self.name);
        self.apply_overrides(core.tparm_variables(), &entries);
    }
}

impl TermCaps {
    /// Applies a prepared option snapshot without borrowing the root during terminal mutation.
    pub(crate) fn apply_overrides(&mut self, variables: &Variables, entries: &[Vec<u8>]) {
        let term = self;
        for rest in entries {
            term.apply(rest, false);
        }

        let log_flag = |label: &str, flags: TermFlags, flag: TermFlags| {
            crate::log_debug!("{label} flag is {}", i32::from(flags.contains(flag)));
        };
        log_flag("SIXEL", term.flags, TermFlags::SIXEL);
        let rgb = term.has(TtyCode::TTYC_SETRGBF) && term.has(TtyCode::TTYC_SETRGBB);
        term.flags
            .set(TermFlags::RGB_COLOURS, rgb);
        log_flag("RGBCOLOURS", term.flags, TermFlags::RGB_COLOURS);
        let margins = term.has(TtyCode::TTYC_CMG) && term.has(TtyCode::TTYC_CLMG);
        term.flags
            .set(TermFlags::DECSLRM, margins);
        log_flag("DECSLRM", term.flags, TermFlags::DECSLRM);
        let rectangle_fill = term.has(TtyCode::TTYC_RECT);
        term.flags
            .set(TermFlags::DECFRA, rectangle_fill);
        log_flag("DECFRA", term.flags, TermFlags::DECFRA);
        let no_auto_margins = !term.flag(TtyCode::TTYC_AM);
        term.flags
            .set(TermFlags::NO_AM, no_auto_margins);
        log_flag("NOAM", term.flags, TermFlags::NO_AM);

        // `acsc` lists pairs of (character, what the terminal draws it with); an
        // odd byte at the end has no pair and is ignored.
        let acsc = if term.has(TtyCode::TTYC_ACSC) {
            term.string(TtyCode::TTYC_ACSC)
                .to_bytes()
        } else {
            DEFAULT_ACSC
        };
        let mut mappings = [0; 256];
        for &[character, mapped] in acsc
            .as_chunks::<2>()
            .0
        {
            mappings[usize::from(character)] = mapped;
        }
        term.acs = mappings;

        // An empty expansion cannot set the clipboard, so do not advertise Ms.
        if !matches!(term.capability(TtyCode::TTYC_MS), TermCapValue::String(_)) {
            return;
        }
        if !term
            .string_ss(variables, TtyCode::TTYC_MS, b"c", b"?")
            .is_empty()
        {
            term.flags
                .remove(TermFlags::INVALID_MS);
            return;
        }
        crate::log_debug!("removing invalid Ms capability");
        term.flags
            .insert(TermFlags::INVALID_MS);
        term.capabilities[TtyCode::TTYC_MS.index()] = TermCapValue::Missing;
    }
}

impl TermCapDefinition {
    /// Decodes a client's snapshot value according to this capability's kind.
    fn parse_value(&self, value: &[u8]) -> TermCapValue {
        match self.kind {
            TermCapKind::String => {
                TermCapValue::String(CString::new(strip_padding(value)).expect("a C string holds no NUL"))
            }
            TermCapKind::Number => match strtonum(value, 0, i64::from(i32::MAX)) {
                Ok(number) => TermCapValue::Number(number as i32),
                Err(error) => {
                    crate::log_debug!(
                        "{}: {}",
                        LogBytes(
                            self.name
                                .to_bytes()
                        ),
                        LogBytes(error.as_bytes())
                    );
                    TermCapValue::Missing
                }
            },
            TermCapKind::Flag => TermCapValue::Flag(value.first() == Some(&b'1')),
        }
    }
}

/// Builds the description of the client's terminal from its capability
/// snapshot (`name=value` entries), `terminal-features`, `COLORTERM` and
/// `terminal-overrides`, and adds it to the list `show-messages -T` prints.
///
/// Fails with the message for the client when the terminal cannot clear the
/// screen or move the cursor.
pub(crate) fn tty_term_create(
    core: &CoreState,
    client: ClientKey,
    name: &[u8],
    capabilities: &[BString],
) -> crate::error::Result<Box<TermCaps>> {
    crate::log_debug!("adding term {}", LogBytes(name));
    let registration = (core.cleanup_token(), core.register_term());
    let mut term = Box::new(TermCaps::new(Some(client), name, Some(registration)));
    let term_ref = term.as_mut();

    // Step 1: the client's snapshot. An entry without `=` names nothing, as
    // does an empty name.
    for entry in capabilities {
        let Some(equals) = entry
            .iter()
            .position(|&byte| byte == b'=')
        else {
            continue;
        };
        if let Some(index) = capability_code(&entry[..equals]).map(TtyCode::index) {
            term_ref.capabilities[index] = TERM_CAPABILITIES[index].parse_value(&entry[equals + 1..]);
        }
    }

    // Step 2: features from the options and the client's environment.
    let add_features = |features: &[u8], separators: &[u8]| {
        core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(client)
                .expect("identified client is live");
            client.add_terminal_features(features, separators)
        });
    };
    for rest in entries_for_terminal(core, b"terminal-features", name) {
        add_features(&rest, b":");
    }
    // A cleared COLORTERM names no colours; C would have passed NULL on.
    let client_name = term_ref.client_name(core);
    let colorterm = core.with_registry(|registry| {
        let client = registry
            .client(client)
            .expect("identified client is live");
        let found = client
            .environ()
            .find(b"COLORTERM");
        found.and_then(|entry| entry.value())
    });
    if let Some(colorterm) = colorterm {
        crate::log_debug!("{} COLORTERM={}", LogBytes(&client_name), LogBytes(&colorterm));
        if colorterm.eq_ignore_ascii_case(b"truecolor") || colorterm.eq_ignore_ascii_case(b"24bit") {
            add_features(b"RGB", b",");
        } else if colorterm
            .windows(3)
            .any(|window| window == b"256")
        {
            add_features(b"256", b",");
        }
    }

    // Step 3: overrides, then the capabilities tmux cannot work without.
    term_ref.apply_configured_overrides(core);
    if !term_ref.has(TtyCode::TTYC_CLEAR) {
        return Err(TtyError::CapabilitiesClearMissing.into());
    }
    if !term_ref.has(TtyCode::TTYC_CUP) {
        return Err(TtyError::CapabilitiesCupMissing.into());
    }

    // Step 4: features implied by the capabilities, applied with the
    // overrides again on top.
    if term_ref.flag(TtyCode::TTYC_XT)
        || term_ref
            .string(TtyCode::TTYC_CLEAR)
            .to_bytes()
            .starts_with(b"\x1b[")
    {
        term_ref
            .flags
            .insert(TermFlags::VT100_LIKE);
        add_features(b"bpaste,focus,title", b",");
    }
    if (term_ref.flag(TtyCode::TTYC_TC) || term_ref.has(TtyCode::TTYC_RGB))
        && !(term_ref.has(TtyCode::TTYC_SETRGBF) && term_ref.has(TtyCode::TTYC_SETRGBB))
    {
        add_features(b"RGB", b",");
    }
    let features = core.with_registry(|registry| {
        let client = registry
            .client(client)
            .expect("identified client is live");
        client.effective_features()
    });
    let (changed, enable_utf8) = term_ref.apply_features(features);
    if enable_utf8 {
        core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(client)
                .expect("identified client is live");
            client.mark_utf8()
        });
    }
    if changed {
        term_ref.apply_configured_overrides(core);
    }
    for code in TtyCode::all() {
        crate::log_debug!("{}{}", LogBytes(name), LogBytes(&term_ref.describe(code)));
    }
    Ok(term)
}
impl TermCaps {
    /// Reads the client's terminfo entry into ordered `name=value` identify payloads.
    pub(crate) fn identify_capabilities(name: &CStr) -> crate::error::Result<Vec<CString>> {
        let database = crate::terminal::terminfo::load(name)?;
        let mut capabilities = Vec::with_capacity(TERM_CAPABILITY_COUNT);
        for definition in &TERM_CAPABILITIES {
            let key = definition.name;
            let value = match definition.kind {
                TermCapKind::String => database
                    .string(key)
                    .map(<[u8]>::to_vec),
                TermCapKind::Number => database
                    .number(key)
                    .map(|value| {
                        value
                            .to_string()
                            .into_bytes()
                    }),
                TermCapKind::Flag => database
                    .flag(key)
                    .map(|flag| vec![if flag { b'1' } else { b'0' }]),
            };
            let Some(value) = value else { continue };
            let mut entry = Vec::with_capacity(
                key.to_bytes()
                    .len()
                    + 1
                    + value.len(),
            );
            entry.extend_from_slice(key.to_bytes());
            entry.push(b'=');
            entry.extend_from_slice(&value);
            capabilities.push(CString::new(entry).expect("NUL-free terminfo value"));
        }
        Ok(capabilities)
    }
}

impl TermCaps {
    /// Whether the exact capability name holds a value; false for unknown names.
    #[must_use]
    pub fn has_name(&self, name: &[u8]) -> bool {
        capability_code(name).is_some_and(|code| self.has(code))
    }

    /// Expands a capability, logging invalid parameters and returning no output on failure.
    fn expand_capability(&self, variables: &Variables, code: TtyCode, params: &[Param<'_>]) -> Vec<u8> {
        expand(
            variables,
            self.string(code)
                .to_bytes(),
            params,
        )
        .unwrap_or_else(|| {
            crate::log_debug!("could not expand {}", LogBytes(capability_name(code)));
            Vec::new()
        })
    }

    /// `code` expanded with one number.
    #[must_use]
    pub(crate) fn string_i(&self, variables: &Variables, code: TtyCode, a: i32) -> Vec<u8> {
        self.expand_capability(variables, code, &[Param::Number(a)])
    }

    /// `code` expanded with two numbers.
    #[must_use]
    pub(crate) fn string_ii(&self, variables: &Variables, code: TtyCode, a: i32, b: i32) -> Vec<u8> {
        self.expand_capability(variables, code, &[Param::Number(a), Param::Number(b)])
    }

    /// `code` expanded with three numbers.
    #[must_use]
    pub(crate) fn string_iii(&self, variables: &Variables, code: TtyCode, a: i32, b: i32, c: i32) -> Vec<u8> {
        self.expand_capability(variables, code, &[Param::Number(a), Param::Number(b), Param::Number(c)])
    }

    /// `code` expanded with one string.
    #[must_use]
    pub(crate) fn string_s(&self, variables: &Variables, code: TtyCode, a: &[u8]) -> Vec<u8> {
        self.expand_capability(variables, code, &[Param::String(a)])
    }

    /// `code` expanded with two strings.
    #[must_use]
    pub(crate) fn string_ss(&self, variables: &Variables, code: TtyCode, a: &[u8], b: &[u8]) -> Vec<u8> {
        self.expand_capability(variables, code, &[Param::String(a), Param::String(b)])
    }
}

/// `show-messages -T` escapes at most this many bytes of a string value,
/// less its terminator.
const DESCRIBED_STRING_SIZE: usize = 128;

impl TermCaps {
    /// One bounded line of `show-messages -T`: the code, its name and its value.
    #[must_use]
    pub fn describe(&self, code: TtyCode) -> Vec<u8> {
        let mut description = format!("{:4}: ", code.index()).into_bytes();
        description.extend_from_slice(capability_name(code));
        match self.capability(code) {
            TermCapValue::Missing => description.extend_from_slice(b": [missing]"),
            TermCapValue::String(value) => {
                description.extend_from_slice(b": (string) ");
                let (escaped, _) = strnvis(
                    value.to_bytes(),
                    DESCRIBED_STRING_SIZE,
                    VisFlags::OCTAL | VisFlags::CSTYLE | VisFlags::TAB | VisFlags::NL,
                );
                description.extend_from_slice(&escaped);
            }
            TermCapValue::Number(number) => {
                description.extend_from_slice(format!(": (number) {number}").as_bytes())
            }
            TermCapValue::Flag(flag) => description.extend_from_slice(format!(": (flag) {flag}").as_bytes()),
        }
        description
    }
}

#[cfg(test)]
mod tests {
    mod capability_lookup {
        use super::super::*;

        /// Given known and unknown names, when queried, then only exact names with values are present.
        #[test]
        fn names_are_exact_and_unknown_capabilities_stay_missing() {
            // Given
            let mut term = TermCaps::new(None, b"lookup", None);
            // When / Then
            for (index, expected) in [
                (36, b"  36: E3: [missing]".as_slice()),
                (197, b" 197: op: [missing]"),
                (225, b" 225: Sxl: [missing]"),
            ] {
                let code = TtyCode::all()
                    .nth(index)
                    .unwrap();
                assert_eq!(term.describe(code), expected, "unnamed code {index}");
            }
            term.apply(b"setaf=foreground:setab=background:E3=erase:op=reset:Sxl", true);
            // When / Then
            for name in [b"setaf".as_slice(), b"setab", b"E3", b"op", b"Sxl"] {
                assert!(term.has_name(name), "present capability {name:?}");
            }
            for name in [b"".as_slice(), b"SETAF", b"setaf\0", b"setaf\xff", b"bogus", b"colors"] {
                assert!(!term.has_name(name), "missing capability {name:?}");
            }
            term.apply(b"setaf@:op@:bogus=1", true);
            assert!(!term.has_name(b"setaf"), "removed foreground capability");
            assert!(!term.has_name(b"op"), "removed unnamed capability");
            assert!(!term.has_name(b"bogus"), "unknown override was accepted");
        }
    }

    mod role_variables {
        use super::super::*;
        use crate::app::core::test_support::test_core;

        /// Given two terminal descriptions, when one writes an uppercase variable, then the other reads it later.
        #[test]
        fn uppercase_variables_are_shared_between_terminal_expansions() {
            // Given
            let core = test_core();
            let mut writer = TermCaps::new(None, b"writer", None);
            writer.apply(b"setaf=%p1%PA", true);
            let mut reader = TermCaps::new(None, b"reader", None);
            reader.apply(b"setaf=%p1%Pa%gA%d", true);
            // When
            let written = writer.string_i(core.tparm_variables(), TtyCode::TTYC_SETAF, 73);
            let read = reader.string_i(core.tparm_variables(), TtyCode::TTYC_SETAF, 0);
            // Then
            assert!(written.is_empty(), "variable assignment emitted bytes: {written:?}");
            assert_eq!(read, b"73", "terminal descriptions did not share the role variable");
        }

        /// Given a saved uppercase variable, when parameter validation fails, then it remains unchanged.
        #[test]
        fn rejected_expansion_preserves_uppercase_variables() {
            // Given
            let core = test_core();
            let mut term = TermCaps::new(None, b"validation", None);
            term.apply(b"setaf=%p1%PA:cup=%{99}%PA%p1%d;%p2%d:setab=%p1%Pa%gA%d", true);
            assert!(
                term.string_i(core.tparm_variables(), TtyCode::TTYC_SETAF, 41)
                    .is_empty()
            );
            // When
            let rejected = term.string_i(core.tparm_variables(), TtyCode::TTYC_CUP, 1);
            // Then
            assert!(rejected.is_empty(), "invalid parameters emitted bytes: {rejected:?}");
            assert_eq!(
                term.string_i(core.tparm_variables(), TtyCode::TTYC_SETAB, 0),
                b"41",
                "rejected expansion changed role state"
            );
        }

        /// Given a lowercase assignment, when another capability expands, then the lowercase value starts at zero.
        #[test]
        fn lowercase_variables_remain_local_to_each_expansion() {
            // Given
            let core = test_core();
            let mut term = TermCaps::new(None, b"local", None);
            term.apply(b"setaf=%p1%Pa:setab=%p1%Pb%ga%d", true);
            // When
            assert!(
                term.string_i(core.tparm_variables(), TtyCode::TTYC_SETAF, 17)
                    .is_empty()
            );
            // Then
            assert_eq!(
                term.string_i(core.tparm_variables(), TtyCode::TTYC_SETAB, 0),
                b"0",
                "lowercase variable survived expansion"
            );
        }

        /// Given two role roots on one thread, when one saves a variable, then the other retains its own zero state.
        #[test]
        fn separate_roles_do_not_share_uppercase_variables() {
            // Given
            let first = test_core();
            let second = test_core();
            let mut term = TermCaps::new(None, b"roles", None);
            term.apply(b"setaf=%p1%PA:setab=%p1%Pa%gA%d", true);
            // When
            assert!(
                term.string_i(first.tparm_variables(), TtyCode::TTYC_SETAF, 29)
                    .is_empty()
            );
            // Then
            assert_eq!(
                term.string_i(second.tparm_variables(), TtyCode::TTYC_SETAB, 0),
                b"0",
                "role state leaked"
            );
            assert_eq!(
                term.string_i(first.tparm_variables(), TtyCode::TTYC_SETAB, 0),
                b"29",
                "role state was lost"
            );
        }
    }

    mod parameter_bytes {
        use super::super::*;

        /// Given binary string parameters, when expanded, then every non-NUL byte survives unchanged.
        #[test]
        fn string_parameters_preserve_non_utf8_bytes() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut term = TermCaps::new(None, b"binary", None);
            term.apply(b"Hls=%p1%s|%p2%s:Cs=%p1%s", true);
            // When / Then
            assert_eq!(
                term.string_ss(core.tparm_variables(), TtyCode::TTYC_HLS, b"\xff", b"\xfe"),
                b"\xff|\xfe"
            );
            assert_eq!(term.string_s(core.tparm_variables(), TtyCode::TTYC_CS, b"\xff"), b"\xff");
        }

        /// Given a numeric capability, when supplied string parameters, then expansion fails without output.
        #[test]
        fn wrong_parameter_types_leave_output_empty() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut term = TermCaps::new(None, b"numeric", None);
            term.apply(b"cup=%p1%d;%p2%d", true);
            // When / Then
            assert!(
                term.string_ss(core.tparm_variables(), TtyCode::TTYC_CUP, b"x", b"y")
                    .is_empty()
            );
            assert!(!term.has_name(b"unknown\xff"));
        }
    }

    mod capability_state {
        use super::super::*;

        /// Given missing or explicit U8, when choosing ACS, then only explicit zero overrides UTF-8.
        #[test]
        fn missing_numeric_capabilities_do_not_imply_explicit_zero() {
            // Given
            let mut term = TermCaps::new(None, b"test", None);
            // When / Then
            assert_eq!(term.number(TtyCode::TTYC_U8), None, "missing U8 became a number");
            assert!(!term.needs_acs(ClientFlags::UTF8), "missing U8 forced ACS");
            assert!(term.needs_acs(ClientFlags::empty()), "non-UTF-8 client skipped ACS");
            term.apply(b"U8=0", true);
            assert_eq!(term.number(TtyCode::TTYC_U8), Some(0), "explicit zero became absent");
            assert!(term.needs_acs(ClientFlags::UTF8), "explicit zero did not force ACS");
            term.apply(b"U8=1", true);
            assert_eq!(term.number(TtyCode::TTYC_U8), Some(1), "nonzero U8 changed");
            assert!(!term.needs_acs(ClientFlags::UTF8), "nonzero U8 forced ACS");
            term.apply(b"U8@", true);
            assert_eq!(term.number(TtyCode::TTYC_U8), None, "removed U8 stayed numeric");
            assert!(!term.needs_acs(ClientFlags::UTF8), "removed U8 forced ACS");
        }

        /// Given terminal capabilities, when overrides are applied, then flags and ACS reflect those bytes.
        #[test]
        fn capabilities_determine_flags_and_acs() {
            // Given
            let mut term = TermCaps::new(None, b"test", None);

            // When
            term.apply(b"am:setrgbf=F:setrgbb=B:acsc=qZ", true);
            term.apply_overrides(&Variables::default(), &[]);

            // Then
            assert!(
                term.flags()
                    .contains(TermFlags::RGB_COLOURS),
                "RGB capabilities were ignored"
            );
            assert!(
                !term
                    .flags()
                    .contains(TermFlags::NO_AM),
                "automatic margins were ignored"
            );
            assert_eq!(term.acs_mapping(b'q'), Some(b'Z'), "ACS mapping changed");
            assert_eq!(term.acs_mapping(b'x'), None, "absent ACS mapping was invented");
        }
    }

    mod feature_application {
        use super::super::*;
        use crate::terminal::tty_features::tty_parse_features;

        /// Given RGB and UTF-8 features, when applied twice, then only the first application changes the terminal.
        #[test]
        fn repeated_features_preserve_capabilities_and_enable_utf8_once() {
            // Given
            let mut term = TermCaps::new(None, b"test\xff", None);
            let mut features = TerminalFeatures::empty();
            tty_parse_features(b"RGB,utf8", b",", &mut features, None);
            // When / Then
            assert_eq!(term.apply_features(features), (true, true), "first application");
            assert!(
                term.flags
                    .contains(TermFlags::RGB_COLOURS),
                "RGB flags missing"
            );
            let capability = term
                .capability(TtyCode::TTYC_SETRGBF)
                .clone();
            assert_eq!(term.apply_features(features), (false, false), "repeated application");
            assert_eq!(term.capability(TtyCode::TTYC_SETRGBF), &capability, "RGB capability changed");
            assert_eq!(term.apply_features(TerminalFeatures::empty()), (false, false), "empty set");
            assert_eq!(
                term.name
                    .as_slice(),
                b"test\xff",
                "terminal name bytes changed"
            );
        }
    }

    mod identify_capabilities {
        use super::super::*;
        use crate::error::Message;

        /// Given an invalid raw terminal name, when identified, then the diagnostic keeps every name byte.
        #[test]
        fn missing_name_keeps_bytes() {
            let name = CString::new(b"missing:\xff".as_slice()).unwrap();
            let error = TermCaps::identify_capabilities(&name).unwrap_err();
            assert_eq!(error.message(), b"missing or unsuitable terminal: missing:\xff");
        }

        /// Given an overlong terminal name, when identified, then no name is appended to the database error.
        #[test]
        fn database_error_omits_name() {
            let name = CString::new(vec![b'x'; 513]).unwrap();
            let error = TermCaps::identify_capabilities(&name).unwrap_err();
            assert_eq!(error.message(), b"can't find terminfo database");
        }

        /// Given a usable database entry, when identifying it, then every capability keeps database order and bytes.
        #[test]
        fn identify_list_matches_the_database_snapshot() {
            // Given
            let database = crate::terminal::terminfo::load(c"xterm").expect("xterm database");
            // When
            let result = TermCaps::identify_capabilities(c"xterm");
            // Then
            assert!(result.is_ok(), "usable xterm entry: {result:?}");
            let caps = result.unwrap();
            let actual: Vec<Vec<u8>> = caps
                .iter()
                .map(|entry| {
                    entry
                        .as_bytes()
                        .to_vec()
                })
                .collect();
            let mut expected = Vec::new();
            for definition in &TERM_CAPABILITIES {
                let value = match definition.kind {
                    TermCapKind::String => database
                        .string(definition.name)
                        .map(<[u8]>::to_vec),
                    TermCapKind::Number => database
                        .number(definition.name)
                        .map(|value| {
                            value
                                .to_string()
                                .into_bytes()
                        }),
                    TermCapKind::Flag => database
                        .flag(definition.name)
                        .map(|value| vec![if value { b'1' } else { b'0' }]),
                };
                if let Some(value) = value {
                    expected.push(
                        [
                            definition
                                .name
                                .to_bytes(),
                            b"=",
                            &value,
                        ]
                        .concat(),
                    );
                }
            }
            assert_eq!(actual, expected, "identify payload changed");
        }
    }

    mod capability_snapshot {
        //! What a terminal description ends up holding for a fixed corpus of client
        //! capability snapshots, `terminal-overrides` and `terminal-features`.
        //!
        //! Every observable result (each code as `show-messages -T` describes it,
        //! flags, applied features, the ACS table, parameterised expansions, feature
        //! queries, a later feature update and the registry order) is rendered into
        //! one transcript whose hash is pinned. The hash was recorded from the
        //! C-shaped `tty_term` before its representation changed.

        use crate::error::Message;
        use bstr::BString;
        use std::ffi::{CStr, CString};
        use std::fmt::Write as _;

        use crate::app::core::CoreState;
        use crate::app::server::tests::message::global_options_guard;
        use crate::app::server_client::Client;
        use crate::config::options::OptionDef;
        use crate::mux::model::ClientKey;
        use crate::terminal::terminfo::tparm::Variables;
        use crate::terminal::tty::{TtyClientHandle, TtyCode};
        use crate::terminal::tty_features::{
            TerminalFeatures, tty_feature_present, tty_get_features, tty_parse_features,
        };

        use super::super::{TermCaps, tty_term_create};

        /// The FNV-1a hash of the transcript the C-shaped `tty_term` produced.
        const EXPECTED_TRANSCRIPT_HASH: u64 = 4_445_391_350_391_980_099;

        /// Set to a file path to keep the transcript for inspection.
        const TRANSCRIPT_ENV: &str = "SOMA_TTY_TERM_SNAPSHOT_TRANSCRIPT";

        const FEATURE_NAMES: [&CStr; 24] = [
            c"256",
            c"bpaste",
            c"ccolour",
            c"clipboard",
            c"hyperlinks",
            c"cstyle",
            c"extkeys",
            c"focus",
            c"ignorefkeys",
            c"margins",
            c"mouse",
            c"osc7",
            c"overline",
            c"progressbar",
            c"rectfill",
            c"RGB",
            c"sixel",
            c"strikethrough",
            c"sync",
            c"title",
            c"usstyle",
            c"utf8",
            c"rgb",
            c"nonsense",
        ];

        const OVERRIDES: [&CStr; 8] = [
            c"snap-*:colors=88:U8=0",
            c"snap-over*:Tc:Ms@:Cs=\\E]12;%p1%s\\007:smso=a::b:kf1@:bogus=1",
            c"snap-over*:acsc=jxqyzz:colors=abc:am@:Rect::",
            c"snap-over*:setrgbf=\\E[38;2;%p1%d;%p2%d;%p3%dm:setrgbb=\\E[48;2;%p1%d;%p2%d;%p3%dm",
            c"snap-over*:Cmg=\\E[%i%p1%d;%p2%ds:Clmg=\\E[s:rmcup=bad\\",
            c"[unterminated:colors=1",
            c"snap-full:Ms=:Sync@",
            c"snap-malformed:blink=\\E[5m:ich@",
        ];

        const FEATURES: [&CStr; 3] = [
            c"snap-feat*:sync:usstyle:margins:rectfill:hyperlinks",
            c"snap-feat*:title@:bogusfeature:mouse",
            c"snap-feat-sixel:sixel:RGB",
        ];

        struct Case {
            name: &'static CStr,
            colorterm: Option<&'static CStr>,
            capabilities: Vec<Vec<u8>>,
        }

        fn case(name: &'static CStr, colorterm: Option<&'static CStr>, capabilities: &[&[u8]]) -> Case {
            Case {
                name,
                colorterm,
                capabilities: capabilities
                    .iter()
                    .map(|value| value.to_vec())
                    .collect(),
            }
        }

        const XTERM_CAPABILITIES: &[&[u8]] = &[
            b"am=1",
            b"bce=1",
            b"colors=256",
            b"clear=\x1b[H\x1b[2J",
            b"cup=\x1b[%i%p1%d;%p2%dH",
            b"csr=\x1b[%i%p1%d;%p2%dr",
            b"acsc=``aaffggiijjkkllmmnnooppqqrrssttuuvvwwxxyyzz{{||}}~~",
            b"smacs=\x1b(0",
            b"rmacs=\x1b(B",
            b"setaf=\x1b[%?%p1%{8}%<%t3%p1%d%e%p1%{16}%<%t9%p1%{8}%-%d%e38;5;%p1%d%;m",
            b"setab=\x1b[%?%p1%{8}%<%t4%p1%d%e%p1%{16}%<%t10%p1%{8}%-%d%e48;5;%p1%d%;m",
            b"sgr0=\x1b(B\x1b[m",
            b"bold=\x1b[1m",
            b"smcup=\x1b[?1049h\x1b[22;0;0t",
            b"rmcup=\x1b[?1049l\x1b[23;0;0t",
            b"kmous=\x1b[M",
            b"el=\x1b[K",
            b"el1=\x1b[1K",
            b"ech=\x1b[%p1%dX",
            b"indn=\x1b[%p1%dS",
            b"cnorm=\x1b[?12l\x1b[?25h",
            b"civis=\x1b[?25l",
            b"smkx=\x1b[?1h\x1b=",
            b"rmkx=\x1b[?1l\x1b>",
            b"kcuu1=\x1bOA",
            b"kf1=\x1bOP",
            b"kf63=\x1b[1;4R",
            b"XT=1",
        ];

        fn corpus() -> Vec<Case> {
            // Longer than `show-messages -T` shows of a string.
            let long_value = [b"smso=\x01".as_slice(), &[b'x'; 300]].concat();
            let mut malformed = case(
                c"snap-malformed",
                None,
                &[
                    b"clear=\x1b[H\x1b[J",
                    b"cup=\x1b[%i%p1%d;%p2%dH",
                    b"colors=8",
                    b"colors=16",
                    b"=novalue",
                    b"U8=abc",
                    b"cols=-1",
                    b"it=99999999999",
                    b"am=0",
                    b"bce=yes",
                    b"unknowncap=1",
                    b"smcup=a$<5>b$<10/>c",
                    b"rmcup=x$<unterminated",
                    b"sgr0=$",
                    b"bold=\t\n\x01\x7f\xe9\\",
                    b"ich=\x1b[%p1%d@",
                    b"Ms=\x1b]52;%p1%s;%p2%s\x07",
                ],
            );
            malformed
                .capabilities
                .push(long_value);
            vec![
                case(c"xterm-256color", None, XTERM_CAPABILITIES),
                case(
                    c"screen",
                    None,
                    &[
                        b"am=1",
                        b"AX=1",
                        b"colors=8",
                        b"clear=\x1b[H\x1b[J",
                        b"cup=\x1b[%i%p1%d;%p2%dH",
                        b"acsc=++,,--..00``aaffgghhiijjkkllmmnnooppqqrrssttuuvvwwxxyyzz{{||}}~~",
                        b"smso=\x1b[3m",
                        b"setaf=\x1b[3%p1%dm",
                        b"setab=\x1b[4%p1%dm",
                    ],
                ),
                case(c"dumb", None, &[b"am=1", b"bel=\x07", b"cud1=\n"]),
                case(c"snap-nocup", None, &[b"clear=\x0c"]),
                case(
                    c"snap-rgb",
                    Some(c"truecolor"),
                    &[b"clear=\x1b[H\x1b[2J", b"cup=\x1b[%i%p1%d;%p2%dH", b"colors=256", b"Tc=1"],
                ),
                case(
                    c"snap-full",
                    Some(c"256color"),
                    &[
                        b"clear=\x1b[H\x1b[2J",
                        b"cup=\x1b[%i%p1%d;%p2%dH",
                        b"Sync=\x1b[?2026%?%p1%{1}%-%tl%eh%;",
                        b"Ms=\x1b]52;%p1%s;%p2%s\x07",
                        b"Smulx=\x1b[4::%p1%dm",
                        b"Setulc=\x1b[58::2::%p1%{65536}%/%d::%p1%{256}%/%{255}%&%d::%p1%{255}%&%d%;m",
                        b"Setulc1=\x1b[58::5::%p1%dm",
                        b"Cs=\x1b]12;%p1%s\x07",
                        b"Cr=\x1b]112\x07",
                        b"Ss=\x1b[%p1%d q",
                        b"Se=\x1b[2 q",
                        b"Cmg=\x1b[%i%p1%d;%p2%ds",
                        b"Clmg=\x1b[s",
                        b"Enmg=\x1b[?69h",
                        b"Dsmg=\x1b[?69l",
                        b"Rect=\x1b[%p1%d;%p2%d;%p3%d;%p4%d;%p5%d$x",
                        b"setrgbf=\x1b[38;2;%p1%d;%p2%d;%p3%dm",
                        b"setrgbb=\x1b[48;2;%p1%d;%p2%d;%p3%dm",
                        b"Hls=\x1b]8;%?%p1%l%tid=%p1%s%;;%p2%s\x1b\\",
                        b"Spb=\x1b]9;4;%p1%d;%p2%d\x1b\\",
                        b"Swd=\x1b]7;",
                        b"tsl=\x1b]0;",
                        b"fsl=\x07",
                        b"Sxl=1",
                        b"Bidi=\x1b[8l",
                        b"E3=\x1b[3J",
                        b"Smol=\x1b[53m",
                        b"smxx=\x1b[9m",
                        b"U8=0",
                        b"kmous=\x1b[<",
                        b"Enbp=\x1b[?2004h",
                        b"Dsbp=\x1b[?2004l",
                        b"Enfcs=\x1b[?1004h",
                        b"Dsfcs=\x1b[?1004l",
                        b"Eneks=\x1b[>4;2m",
                        b"Dseks=\x1b[>4m",
                        b"ech=\x1b[%p1%dX",
                        b"indn=\x1b[%p1%dS",
                    ],
                ),
                malformed,
                case(
                    c"snap-overrides",
                    None,
                    &[
                        b"clear=\x1b[H\x1b[2J",
                        b"cup=\x1b[%i%p1%d;%p2%dH",
                        b"Ms=\x1b]52;%p1%s;%p2%s\x07",
                        b"kf1=\x1bOP",
                        b"am=1",
                        b"rmcup=\x1b[?1049l",
                    ],
                ),
                case(
                    c"snap-feat-sixel",
                    None,
                    &[b"clear=\x1b[H\x1b[2J", b"cup=\x1b[%i%p1%d;%p2%dH", b"colors=8"],
                ),
                case(c"rxvt-unicode-256color", None, XTERM_CAPABILITIES),
            ]
        }

        type Expander = fn(&Variables, &TermCaps, TtyCode) -> Vec<u8>;

        /// Parameterised string capabilities and the arguments they are expanded with.
        fn expansions() -> Vec<(&'static str, TtyCode, Expander)> {
            vec![
                ("cup 3 4", TtyCode::TTYC_CUP, |vars, term, code| term.string_ii(vars, code, 3, 4)),
                ("csr 0 23", TtyCode::TTYC_CSR, |vars, term, code| term.string_ii(vars, code, 0, 23)),
                ("setaf 1", TtyCode::TTYC_SETAF, |vars, term, code| term.string_i(vars, code, 1)),
                ("setaf 12", TtyCode::TTYC_SETAF, |vars, term, code| term.string_i(vars, code, 12)),
                ("setaf 200", TtyCode::TTYC_SETAF, |vars, term, code| term.string_i(vars, code, 200)),
                ("setab 3", TtyCode::TTYC_SETAB, |vars, term, code| term.string_i(vars, code, 3)),
                ("setrgbf 1 2 3", TtyCode::TTYC_SETRGBF, |vars, term, code| {
                    term.string_iii(vars, code, 1, 2, 3)
                }),
                ("setrgbb 255 0 128", TtyCode::TTYC_SETRGBB, |vars, term, code| {
                    term.string_iii(vars, code, 255, 0, 128)
                }),
                ("Ms c YWJj", TtyCode::TTYC_MS, |vars, term, code| term.string_ss(vars, code, b"c", b"YWJj")),
                ("Cs red", TtyCode::TTYC_CS, |vars, term, code| term.string_s(vars, code, b"red")),
                ("Smulx 3", TtyCode::TTYC_SMULX, |vars, term, code| term.string_i(vars, code, 3)),
                ("Setulc 0x123456", TtyCode::TTYC_SETULC, |vars, term, code| {
                    term.string_i(vars, code, 0x123456)
                }),
                ("Setulc1 5", TtyCode::TTYC_SETULC1, |vars, term, code| term.string_i(vars, code, 5)),
                ("Sync 1", TtyCode::TTYC_SYNC, |vars, term, code| term.string_i(vars, code, 1)),
                ("Sync 2", TtyCode::TTYC_SYNC, |vars, term, code| term.string_i(vars, code, 2)),
                ("Ss 4", TtyCode::TTYC_SS, |vars, term, code| term.string_i(vars, code, 4)),
                ("Hls id1 url", TtyCode::TTYC_HLS, |vars, term, code| {
                    term.string_ss(vars, code, b"id1", b"https://x")
                }),
                ("Spb 1 50", TtyCode::TTYC_SPB, |vars, term, code| term.string_ii(vars, code, 1, 50)),
                ("Cmg 0 79", TtyCode::TTYC_CMG, |vars, term, code| term.string_ii(vars, code, 0, 79)),
                ("ech 5", TtyCode::TTYC_ECH, |vars, term, code| term.string_i(vars, code, 5)),
                ("indn 2", TtyCode::TTYC_INDN, |vars, term, code| term.string_i(vars, code, 2)),
                ("tsl", TtyCode::TTYC_TSL, |_, term, code| {
                    term.string(code)
                        .to_bytes()
                        .to_vec()
                }),
                ("smcup", TtyCode::TTYC_SMCUP, |_, term, code| {
                    term.string(code)
                        .to_bytes()
                        .to_vec()
                }),
            ]
        }

        fn escaped(bytes: &[u8]) -> String {
            bytes
                .iter()
                .flat_map(|byte| std::ascii::escape_default(*byte))
                .map(char::from)
                .collect()
        }

        fn term_name(term: &TermCaps) -> String {
            escaped(
                term.name
                    .as_slice(),
            )
        }

        fn term_flags(term: &TermCaps) -> u32 {
            term.flags
                .bits()
        }

        /// Registered terminal names, in the order `show-messages -T` lists them.
        fn registered_names(core: &CoreState, terms: &[Box<TermCaps>]) -> Vec<String> {
            let mut names = Vec::new();
            for registered in core.terms_newest_first() {
                let term = terms
                    .iter()
                    .find(|term| term.term_id() == Some(registered))
                    .expect("registered terminal is owned by the corpus");
                names.push(term_name(term));
            }
            names
        }

        struct Terminal<'a> {
            core: &'a CoreState,
            client: ClientKey,
        }

        impl<'a> Terminal<'a> {
            fn new(core: &'a CoreState) -> Self {
                let key = crate::app::server_client::test_support::register_test_client(core, b"snapshot");
                Self {
                    core,
                    client: key,
                }
            }

            fn read_client<R>(&self, read: impl FnOnce(&Client) -> R) -> R {
                TtyClientHandle::new(self.core, self.client).read(read)
            }

            fn update_client<R>(&self, update: impl FnOnce(&mut Client) -> R) -> R {
                TtyClientHandle::new(self.core, self.client).update(update)
            }
        }

        fn render_term(out: &mut String, terminal: &mut Terminal, term: &TermCaps) {
            let (client_features, client_effective_features, client_flags) = terminal
                .read_client(|client| (client.term_features(), client.effective_features(), client.flags()));
            let _ = writeln!(
                out,
                "term {} flags=0x{:x} applied=0x{:x} features=0x{:x} effective=0x{:x} client_flags=0x{:x}",
                term_name(term),
                term_flags(term),
                term.applied_features
                    .bits(),
                client_features.bits(),
                client_effective_features.bits(),
                client_flags.bits(),
            );
            for code in TtyCode::all() {
                let _ = writeln!(out, "{}", escaped(&term.describe(code)));
            }
            let _ = write!(out, "acs:");
            for (character, drawn) in term
                .acs
                .iter()
                .enumerate()
            {
                if *drawn != 0 {
                    let _ = write!(out, " {character:02x}={drawn:02x}");
                }
            }
            let _ = writeln!(out);
            for (label, code, expand) in expansions() {
                if term.has(code) {
                    let _ = writeln!(
                        out,
                        "expand {label}: {}",
                        escaped(&expand(
                            terminal
                                .core
                                .tparm_variables(),
                            term,
                            code
                        ))
                    );
                }
            }
            let _ = write!(out, "has_name:");
            for name in [c"clear", c"Tc", c"kf1", c"Ms", c"nonexistent", c"KF1"] {
                let _ = write!(
                    out,
                    " {}={}",
                    name.to_str()
                        .unwrap(),
                    i32::from(term.has_name(name.to_bytes()))
                );
            }
            let _ = writeln!(out);
            let _ = write!(out, "present:");
            for name in FEATURE_NAMES {
                let _ = write!(
                    out,
                    " {}={}",
                    name.to_str()
                        .unwrap(),
                    i32::from(tty_feature_present(term, client_flags, name.to_bytes()))
                );
            }
            let _ = writeln!(out);
            let _ = writeln!(out, "client features: {}", escaped(tty_get_features(client_features).to_bytes()));
        }

        /// Builds the case's terminal, renders it, then applies a later feature
        /// update the way `tty_update_features` does and renders it again.
        fn run(
            core: &CoreState,
            out: &mut String,
            case: &Case,
            terminal: &mut Terminal,
        ) -> Option<Box<TermCaps>> {
            let _ = writeln!(
                out,
                "== {} ==",
                case.name
                    .to_str()
                    .unwrap()
            );
            let capabilities: Vec<BString> = case
                .capabilities
                .iter()
                .map(|value| BString::from(value.as_slice()))
                .collect();
            let mut term = match tty_term_create(
                core,
                terminal.client,
                case.name
                    .to_bytes(),
                &capabilities,
            ) {
                Ok(term) => term,
                Err(cause) => {
                    let _ = writeln!(out, "cause: {}", escaped(&cause.message()));
                    return None;
                }
            };
            render_term(out, terminal, &term);

            let features = terminal.update_client(|client| {
                client.add_terminal_features(b"sync,title@,utf8", b",");
                client.effective_features()
            });
            let (changed, enable_utf8) = term.apply_features(features);
            if enable_utf8 {
                terminal.update_client(Client::mark_utf8);
            }
            if changed {
                term.apply_configured_overrides(core);
            }
            let _ = writeln!(out, "-- update changed={} --", i32::from(changed));
            render_term(out, terminal, &term);
            Some(term)
        }

        fn render_default_features(core: &CoreState, out: &mut String) {
            let names = [
                c"mintty",
                c"tmux",
                c"rxvt-unicode",
                c"iTerm2",
                c"foot",
                c"WezTerm",
                c"ghostty",
                c"Rio",
                c"XTerm",
                c"xterm",
                c"unknown",
            ];
            for name in names {
                for version in [0, 5] {
                    let terminal = Terminal::new(core);
                    let features = terminal.update_client(|client| {
                        client.apply_default_features(name.to_bytes(), version);
                        client.term_features()
                    });
                    let _ = writeln!(
                        out,
                        "default {} {version}: 0x{:x} {}",
                        name.to_str()
                            .unwrap(),
                        features.bits(),
                        escaped(tty_get_features(features).to_bytes()),
                    );
                }
            }
        }

        fn render_parse_features(out: &mut String) {
            let inputs: [(&CStr, &CStr, i32, Option<i32>); 8] = [
                (c"RGB,256", c",", 0, None),
                (c"rgb,SYNC", c",", 0, Some(0)),
                (c"title,bogus,mouse", c",", 0, Some(0)),
                (c"mouse@,title", c",", 0x400, Some(0)),
                (c",,title,", c",", 0, None),
                (c"title", c",", 0, Some(1 << 19)),
                (c"sync:usstyle@:margins", c":", 1 << 20, Some(0)),
                (c"@", c",", 0, Some(0)),
            ];
            for (text, separator, enabled, disabled) in inputs {
                let mut enabled = TerminalFeatures::from_bits_retain(enabled);
                let mut disabled_value = TerminalFeatures::from_bits_retain(disabled.unwrap_or(0));
                let disabled_reference = if disabled.is_some() {
                    Some(&mut disabled_value)
                } else {
                    None
                };
                tty_parse_features(text.to_bytes(), separator.to_bytes(), &mut enabled, disabled_reference);
                let _ = writeln!(
                    out,
                    "parse {:?} {:?}: enabled=0x{:x} disabled=0x{:x}",
                    text,
                    separator,
                    enabled.bits(),
                    disabled_value.bits()
                );
            }
        }

        /// The process-wide options the terminal description reads, set for the corpus.
        fn install_options(core: &CoreState) {
            let mut global_options = core
                .global_options()
                .borrow_mut();
            for (name, values, first) in
                [(c"terminal-overrides", &OVERRIDES[..], 1), (c"terminal-features", &FEATURES[..], 3)]
            {
                let definition = OptionDef::find(name.to_bytes()).expect("terminal option is in the schema");
                let entry = global_options.set_default(core, definition);
                for (index, value) in values
                    .iter()
                    .enumerate()
                {
                    let key = CString::new((first + index).to_string()).unwrap();
                    entry
                        .array_set(core, key.as_bytes(), value.to_bytes(), false)
                        .unwrap();
                }
            }
        }

        fn fnv1a(bytes: &[u8]) -> u64 {
            bytes
                .iter()
                .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
                    // FNV-1a mix is modular by definition.
                    (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
                })
        }

        #[test]
        fn corpus_transcript_matches_the_c_shaped_term() {
            let _guard = global_options_guard();
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            install_options(&core);
            let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();

            let mut transcript = String::new();
            let cases = corpus();
            let mut terminals: Vec<Terminal> = Vec::new();
            let mut terms = Vec::new();
            for case in &cases {
                let mut terminal = Terminal::new(&core);
                if let Some(value) = case.colorterm {
                    let entry = [b"COLORTERM=", value.to_bytes_with_nul()].concat();
                    let key = terminal.client;
                    crate::app::server_client::test_support::identify_environment(&mut driver, key, &entry);
                }
                let term = run(&core, &mut transcript, case, &mut terminal);
                if let Some(term) = term {
                    terms.push(term);
                }
                terminals.push(terminal);
            }

            let _ = writeln!(transcript, "registered: {:?}", registered_names(&core, &terms));
            let middle = terms.remove(terms.len() / 2);
            drop(middle);
            let _ = writeln!(transcript, "after one free: {:?}", registered_names(&core, &terms));
            terms.clear();
            let _ = writeln!(transcript, "after all freed: {:?}", registered_names(&core, &terms));
            drop(terminals);

            render_default_features(&core, &mut transcript);
            render_parse_features(&mut transcript);

            if let Some(path) = std::env::var_os(TRANSCRIPT_ENV) {
                std::fs::write(path, &transcript).expect("failed to write the transcript");
            }
            assert_eq!(
                fnv1a(transcript.as_bytes()),
                EXPECTED_TRANSCRIPT_HASH,
                "terminal description transcript changed; set {TRANSCRIPT_ENV} to inspect it",
            );
        }

        /// DIFF.md: a snapshot entry without `=` is ignored, where C read past the entry's terminator.
        /// (A client environment never holds a cleared `COLORTERM`: identify stores only `name=value`.)
        #[test]
        fn entries_without_equals_are_ignored() {
            let _guard = global_options_guard();
            let core = crate::app::core::test_support::test_core();
            install_options(&core);

            let terminal = Terminal::new(&core);
            let capabilities = [BString::from(b"colors"), BString::from(b"clear=x"), BString::from(b"cup=y")];
            let term = tty_term_create(&core, terminal.client, c"no-equals".to_bytes(), &capabilities)
                .expect("terminal description");
            assert!(!term.has(TtyCode::TTYC_COLORS));
            assert!(term.has(TtyCode::TTYC_CLEAR));
            drop(term);
        }
    }

    // `strip_padding`, `OverrideFields`, `TermCaps::apply` and `TermCaps::describe`
    // replaced the C-shaped buffer code after a differential run against it
    // (200,031 strip inputs, 150,032 override entries (fields,
    // offsets and the applied capabilities) and 93,600 described values, fixed
    // corpora plus xorshift-generated ones), all identical. These cases pin the
    // rules that run exercised.
    mod padding_and_overrides {
        use std::ffi::CString;

        use super::super::{OverrideFields, TermCapValue, TermCaps, capability_code, strip_padding};

        #[test]
        fn padding_delays_are_stripped_like_tmux() {
            assert_eq!(strip_padding(b"\x1b[2J$<50>"), b"\x1b[2J");
            assert_eq!(strip_padding(b"a$<5/>b$<10*>c"), b"abc");
            // The byte after a delay is kept unchecked, so a second delay stays.
            assert_eq!(strip_padding(b"a$<5>$<10>b"), b"a$<10>b");
            // An unterminated delay ends the value.
            assert_eq!(strip_padding(b"x$<5"), b"x");
            assert_eq!(strip_padding(b"a$b$"), b"a$b$");
            // Only a value with a `$` goes through the 8192-byte buffer.
            assert_eq!(strip_padding(&[b'x'; 9000]).len(), 9000);
            let long = [&[b'x'; 9000][..], b"$<1>"].concat();
            assert_eq!(strip_padding(&long).len(), 8191);
        }

        fn fields(entry: &[u8]) -> Vec<(Vec<u8>, usize)> {
            let mut fields = OverrideFields::new(entry);
            let mut read = Vec::new();
            while let Some(field) = fields.next() {
                read.push((
                    field,
                    entry.len()
                        - fields
                            .remainder()
                            .len(),
                ));
            }
            read
        }

        #[test]
        fn override_fields_unescape_double_colons() {
            assert_eq!(fields(b""), []);
            assert_eq!(fields(b"a:"), [(b"a".to_vec(), 2)]);
            assert_eq!(fields(b"a:::b"), [(b"a:".to_vec(), 4), (b"b".to_vec(), 5)]);
            assert_eq!(fields(b"::a:"), [(b":a".to_vec(), 4)]);
            assert_eq!(fields(b":x"), [(b"".to_vec(), 1), (b"x".to_vec(), 2)]);
            // tmux gives up on a field that fills its buffer, and on the rest.
            let long = [b"am@:".as_slice(), &[b'y'; 8191], b":Tc"].concat();
            assert_eq!(fields(&long), [(b"am@".to_vec(), 4)]);
            let fits = [
                b"y".repeat(8190)
                    .as_slice(),
                b":Tc",
            ]
            .concat();
            assert_eq!(fields(&fits).len(), 2);
        }

        #[test]
        fn overrides_set_remove_and_decode() {
            let mut term = TermCaps::new(None, b"override", None);
            let value = |term: &TermCaps, name: &[u8]| {
                term.capability(capability_code(name).unwrap())
                    .clone()
            };
            let string = |bytes: &[u8]| TermCapValue::String(CString::new(bytes).unwrap());
            term.apply(b"colors=88:smso=a\\000b:kf1=\\q:Tc:U8=abc:bogus=1:smul=\\E[4m", true);
            assert_eq!(value(&term, b"colors"), TermCapValue::Number(88));
            // A decoded NUL ends the value, as it ended the C string.
            assert_eq!(value(&term, b"smso"), string(b"a"));
            // A value that does not decode is kept as written.
            assert_eq!(value(&term, b"kf1"), string(b"\\q"));
            assert_eq!(value(&term, b"Tc"), TermCapValue::Flag(true));
            // Not a number: the value stays as it was.
            assert_eq!(value(&term, b"U8"), TermCapValue::Missing);
            assert_eq!(value(&term, b"smul"), string(b"\x1b[4m"));

            term.apply(b"colors=-1:smso@:Tc@:acsc", true);
            assert_eq!(value(&term, b"colors"), TermCapValue::Number(88));
            assert_eq!(value(&term, b"smso"), TermCapValue::Missing);
            assert_eq!(value(&term, b"Tc"), TermCapValue::Missing);
            // A bare string name sets it empty.
            assert_eq!(value(&term, b"acsc"), string(b""));
        }

        #[test]
        fn describe_formats_each_kind() {
            let mut term = TermCaps::new(None, b"describe", None);
            let set = |term: &mut TermCaps, name: &[u8], value| {
                term.capabilities[capability_code(name)
                    .unwrap()
                    .index()] = value;
            };
            set(&mut term, b"colors", TermCapValue::Number(-5));
            set(&mut term, b"am", TermCapValue::Flag(false));
            let bold = c"\x1b[1m\t\\".to_owned();
            set(&mut term, b"bold", TermCapValue::String(bold));
            let long = [b"\x01".as_slice(), &[b'x'; 200]].concat();
            let long = CString::new(long).unwrap();
            set(&mut term, b"smso", TermCapValue::String(long));
            let describe = |name: &[u8]| {
                let code = capability_code(name).unwrap();
                String::from_utf8(term.describe(code)).unwrap()
            };
            assert_eq!(describe(b"acsc"), "   0: acsc: [missing]");
            assert_eq!(describe(b"colors"), "  13: colors: (number) -5");
            assert_eq!(describe(b"am"), "   1: am: (flag) false");
            assert_eq!(describe(b"bold"), "   7: bold: (string) \\033[1m\\t\\\\");
            // At most 127 escaped bytes, whole escapes only.
            let smso = describe(b"smso");
            assert!(smso.starts_with(" 220: smso: (string) \\001xxx"), "{smso}");
            assert_eq!(smso.len() - " 220: smso: (string) ".len(), 127);
        }
    }
}
