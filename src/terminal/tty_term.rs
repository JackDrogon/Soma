use crate::app::core::CoreState;
use crate::mux::model::ClientKey;
use crate::platform::compat::{strtonum::strtonum, unvis::strunvis, vis::strnvis};
use crate::platform::fnmatch;
use crate::terminal::terminfo::tparm::{Param, expand};
pub use crate::terminal::tty::TtyCode;
use crate::terminal::tty_features::{TerminalFeatures, tty_apply_features, tty_parse_features};
use bstr::BString;
use std::ffi::{CStr, CString};
use std::ptr::NonNull;
use std::sync::Weak;

use crate::app::log::LogBytes;
use crate::platform::libc_bindings::{VIS_CSTYLE, VIS_NL, VIS_OCTAL, VIS_TAB};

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
    pub name: BString,
    client: Option<ClientKey>,
    registry_owner: Option<Weak<CoreState>>,
    /// Features applied so far, one bit per feature table index.
    pub applied_features: TerminalFeatures,
    /// ACS translation: `acs[c]` is the byte the terminal draws `c` with, or 0
    /// when `acsc` does not map `c`.
    pub acs: [u8; 256],
    pub flags: TermFlags,
    capabilities: [TermCapValue; TERM_CAPABILITY_COUNT],
}

impl TermCaps {
    fn new(client: Option<ClientKey>, name: &[u8], registry_owner: Option<Weak<CoreState>>) -> Self {
        Self {
            name: name.into(),
            client,
            registry_owner,
            applied_features: TerminalFeatures::empty(),
            acs: [0; 256],
            flags: TermFlags::empty(),
            capabilities: [const { TermCapValue::Missing }; TERM_CAPABILITY_COUNT],
        }
    }

    #[cfg(test)]
    pub(crate) fn unregistered_for_test() -> Box<Self> {
        Box::new(Self::new(None, b"test", None))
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
        &self.capabilities[code.0 as usize]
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
            _ => crate::fatalx!("not a string: {}", code.0),
        }
    }

    /// The number `code` holds, 0 when it is missing; fatal for other kinds.
    #[must_use]
    pub fn number(&self, code: TtyCode) -> i32 {
        match self.capability(code) {
            TermCapValue::Missing => 0,
            TermCapValue::Number(number) => *number,
            _ => crate::fatalx!("not a number: {}", code.0),
        }
    }

    /// The flag `code` holds, false when it is missing; fatal for other kinds.
    #[must_use]
    pub fn flag(&self, code: TtyCode) -> bool {
        match self.capability(code) {
            TermCapValue::Missing => false,
            TermCapValue::Flag(flag) => *flag,
            _ => crate::fatalx!("not a flag: {}", code.0),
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
        if let Some(owner) = &self.registry_owner
            && let Some(core) = owner.upgrade()
        {
            core.deregister_term(NonNull::from(self));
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
fn capability_index(name: &[u8]) -> Option<usize> {
    TERM_CAPABILITIES
        .iter()
        .position(|definition| {
            definition
                .name
                .to_bytes()
                == name
        })
}

/// The terminfo name of `code`, for logs and `show-messages -T`.
#[inline]
fn capability_name(code: TtyCode) -> &'static [u8] {
    TERM_CAPABILITIES[code.0 as usize]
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

/// Applies `terminal-overrides` style fields (`name`, `name@`, `name=value`,
/// separated by `:`) to the description; unknown names are ignored. `quiet`
/// leaves the fields out of the log.
pub fn tty_term_apply(term: &mut TermCaps, capabilities: &[u8], quiet: bool) {
    for field in OverrideFields::new(capabilities) {
        if field.is_empty() {
            continue;
        }
        let (name, change) = parse_override(&field);
        if !quiet {
            let term_name = LogBytes(
                term.name
                    .as_slice(),
            );
            match &change {
                Override::Remove => {
                    crate::log_debug!("{term_name} override: {}@", LogBytes(name));
                }
                Override::Set(value) if value.is_empty() => {
                    crate::log_debug!("{term_name} override: {}", LogBytes(name));
                }
                Override::Set(value) => {
                    crate::log_debug!("{term_name} override: {}={}", LogBytes(name), LogBytes(value))
                }
            }
        }

        let Some(index) = capability_index(name) else {
            continue;
        };
        let capability = &mut term.capabilities[index];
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

/// Applies the matching `terminal-overrides` entries, then recomputes what
/// depends on the capabilities: the flags, the ACS table and `Ms`.
pub fn tty_term_apply_overrides(core: &CoreState, term: &mut TermCaps) {
    let entries = entries_for_terminal(
        core,
        b"terminal-overrides",
        term.name
            .as_slice(),
    );
    term.apply_overrides(&entries);
}

impl TermCaps {
    /// Applies a prepared option snapshot without borrowing the root during terminal mutation.
    pub(crate) fn apply_overrides(&mut self, entries: &[Vec<u8>]) {
        let term = self;
        for rest in entries {
            tty_term_apply(term, rest, false);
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

        tty_term_validate(term);
    }
}

/// Drops `Ms` when it expands to nothing, so the clipboard is not set through it.
fn tty_term_validate(term: &mut TermCaps) {
    if !matches!(term.capability(TtyCode::TTYC_MS), TermCapValue::String(_)) {
        return;
    }
    if !tty_term_string_ss(term, TtyCode::TTYC_MS, b"c", b"?").is_empty() {
        term.flags
            .remove(TermFlags::INVALID_MS);
        return;
    }
    crate::log_debug!("removing invalid Ms capability");
    term.flags
        .insert(TermFlags::INVALID_MS);
    term.capabilities[TtyCode::TTYC_MS.0 as usize] = TermCapValue::Missing;
}
/// The value a client's `name=value` capability entry gives its code.
fn capability_value(definition: &TermCapDefinition, value: &[u8]) -> TermCapValue {
    match definition.kind {
        TermCapKind::String => {
            TermCapValue::String(CString::new(strip_padding(value)).expect("a C string holds no NUL"))
        }
        TermCapKind::Number => match strtonum(value, 0, i64::from(i32::MAX)) {
            Ok(number) => TermCapValue::Number(number as i32),
            Err(error) => {
                let capability = definition.name;
                crate::log_debug!("{}: {}", LogBytes(capability.to_bytes()), LogBytes(error.as_bytes()));
                TermCapValue::Missing
            }
        },
        TermCapKind::Flag => TermCapValue::Flag(value.first() == Some(&b'1')),
    }
}

/// Builds the description of the client's terminal from its capability
/// snapshot (`name=value` entries), `terminal-features`, `COLORTERM` and
/// `terminal-overrides`, and adds it to the list `show-messages -T` prints.
///
/// Fails with the message for the client when the terminal cannot clear the
/// screen or move the cursor.
pub fn tty_term_create(
    core: &CoreState,
    client: ClientKey,
    name: &[u8],
    capabilities: &[BString],
) -> Result<Box<TermCaps>, &'static CStr> {
    crate::log_debug!("adding term {}", LogBytes(name));
    let mut term = Box::new(TermCaps::new(Some(client), name, Some(core.cleanup_token())));
    core.register_term(NonNull::from(term.as_mut()));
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
        if let Some(index) = capability_index(&entry[..equals]) {
            term_ref.capabilities[index] = capability_value(&TERM_CAPABILITIES[index], &entry[equals + 1..]);
        }
    }

    // Step 2: features from the options and the client's environment.
    let add_features = |features: &[u8], separators: &[u8]| {
        core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(client)
                .expect("identified client is live");
            tty_parse_features(
                features,
                separators,
                &mut client.term_features,
                Some(&mut client.term_nofeatures),
            )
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
            .environ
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
    tty_term_apply_overrides(core, term_ref);
    if !term_ref.has(TtyCode::TTYC_CLEAR) {
        return Err(c"terminal does not support clear");
    }
    if !term_ref.has(TtyCode::TTYC_CUP) {
        return Err(c"terminal does not support cup");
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
        client
            .term_features
            .difference(client.term_nofeatures)
    });
    let (changed, enable_utf8) = tty_apply_features(term_ref, features);
    if enable_utf8 {
        core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(client)
                .expect("identified client is live");
            client
                .flags
                .insert(crate::app::server_client::ClientFlags::UTF8)
        });
    }
    if changed {
        tty_term_apply_overrides(core, term_ref);
    }
    for code in 0..TERM_CAPABILITY_COUNT as u32 {
        crate::log_debug!("{}{}", LogBytes(name), LogBytes(&tty_term_describe(term_ref, TtyCode(code))));
    }
    Ok(term)
}
impl TermCaps {
    /// Reads the client's terminfo entry into ordered `name=value` identify payloads.
    pub(crate) fn identify_capabilities(name: &CStr) -> Result<Vec<CString>, BString> {
        let database = match crate::terminal::terminfo::load(name) {
            Ok(database) => database,
            Err(error) => {
                let prefix: &[u8] = match error {
                    crate::terminal::terminfo::LoadError::Hardcopy => b"can't use hardcopy terminal: ",
                    crate::terminal::terminfo::LoadError::Missing => b"missing or unsuitable terminal: ",
                    crate::terminal::terminfo::LoadError::NoDatabase => b"can't find terminfo database",
                };
                let mut message = BString::from(prefix);
                if !matches!(error, crate::terminal::terminfo::LoadError::NoDatabase) {
                    message.extend_from_slice(name.to_bytes());
                }
                return Err(message);
            }
        };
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

/// Whether the capability named exactly `name` holds a value; false for a
/// name tmux does not know.
#[must_use]
pub fn tty_term_has_name(term: &TermCaps, name: &[u8]) -> bool {
    capability_index(name).is_some_and(|index| term.has(TtyCode(index as u32)))
}

/// The string `code` holds, expanded with `params`; empty (and logged) when
/// it does not take them.
fn expand_capability(term: &TermCaps, code: TtyCode, params: &[Param<'_>]) -> Vec<u8> {
    expand(
        term.string(code)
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
pub fn tty_term_string_i(term: &TermCaps, code: TtyCode, a: i32) -> Vec<u8> {
    expand_capability(term, code, &[Param::Number(a)])
}

/// `code` expanded with two numbers.
#[must_use]
pub fn tty_term_string_ii(term: &TermCaps, code: TtyCode, a: i32, b: i32) -> Vec<u8> {
    expand_capability(term, code, &[Param::Number(a), Param::Number(b)])
}

/// `code` expanded with three numbers.
#[must_use]
pub fn tty_term_string_iii(term: &TermCaps, code: TtyCode, a: i32, b: i32, c: i32) -> Vec<u8> {
    expand_capability(term, code, &[Param::Number(a), Param::Number(b), Param::Number(c)])
}

/// `code` expanded with one string.
#[must_use]
pub fn tty_term_string_s(term: &TermCaps, code: TtyCode, a: &[u8]) -> Vec<u8> {
    expand_capability(term, code, &[Param::String(a)])
}

/// `code` expanded with two strings.
#[must_use]
pub fn tty_term_string_ss(term: &TermCaps, code: TtyCode, a: &[u8], b: &[u8]) -> Vec<u8> {
    expand_capability(term, code, &[Param::String(a), Param::String(b)])
}

/// `show-messages -T` escapes at most this many bytes of a string value,
/// less its terminator.
const DESCRIBED_STRING_SIZE: usize = 128;

/// One line of `show-messages -T`: the code, its name and its value. The
/// longest line stays far below the 256 bytes tmux formatted it into.
#[must_use]
pub fn tty_term_describe(term: &TermCaps, code: TtyCode) -> Vec<u8> {
    let mut description = format!("{:4}: ", code.0).into_bytes();
    description.extend_from_slice(capability_name(code));
    match term.capability(code) {
        TermCapValue::Missing => description.extend_from_slice(b": [missing]"),
        TermCapValue::String(value) => {
            description.extend_from_slice(b": (string) ");
            let (escaped, _) =
                strnvis(value.to_bytes(), DESCRIBED_STRING_SIZE, VIS_OCTAL | VIS_CSTYLE | VIS_TAB | VIS_NL);
            description.extend_from_slice(&escaped);
        }
        TermCapValue::Number(number) => description.extend_from_slice(format!(": (number) {number}").as_bytes()),
        TermCapValue::Flag(flag) => description.extend_from_slice(format!(": (flag) {flag}").as_bytes()),
    }
    description
}

#[cfg(test)]
mod tests {
    mod identify_capabilities {
        use super::super::*;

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

        use bstr::BString;
        use std::ffi::{CStr, CString};
        use std::fmt::Write as _;

        use crate::app::core::CoreState;
        use crate::app::server::tests::message::global_options_guard;
        use crate::app::server_client::Client;
        use crate::config::options::OptionDef;
        use crate::terminal::tty::{Tty, TtyCode};
        use crate::terminal::tty_features::{
            TerminalFeatures, default_features, tty_apply_features, tty_feature_present, tty_get_features,
            tty_parse_features,
        };

        use super::super::{
            TERM_CAPABILITY_COUNT, TermCaps, tty_term_apply_overrides, tty_term_create, tty_term_describe,
            tty_term_has_name, tty_term_string_i, tty_term_string_ii, tty_term_string_iii, tty_term_string_s,
            tty_term_string_ss,
        };

        /// The FNV-1a hash of the transcript the C-shaped `tty_term` produced.
        const EXPECTED_TRANSCRIPT_HASH: u64 = 364_515_847_631_910_471;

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

        type Expander = fn(&TermCaps, TtyCode) -> Vec<u8>;

        /// Parameterised string capabilities and the arguments they are expanded with.
        fn expansions() -> Vec<(&'static str, TtyCode, Expander)> {
            vec![
                ("cup 3 4", TtyCode::TTYC_CUP, |term, code| tty_term_string_ii(term, code, 3, 4)),
                ("csr 0 23", TtyCode::TTYC_CSR, |term, code| tty_term_string_ii(term, code, 0, 23)),
                ("setaf 1", TtyCode::TTYC_SETAF, |term, code| tty_term_string_i(term, code, 1)),
                ("setaf 12", TtyCode::TTYC_SETAF, |term, code| tty_term_string_i(term, code, 12)),
                ("setaf 200", TtyCode::TTYC_SETAF, |term, code| tty_term_string_i(term, code, 200)),
                ("setab 3", TtyCode::TTYC_SETAB, |term, code| tty_term_string_i(term, code, 3)),
                ("setrgbf 1 2 3", TtyCode::TTYC_SETRGBF, |term, code| tty_term_string_iii(term, code, 1, 2, 3)),
                ("setrgbb 255 0 128", TtyCode::TTYC_SETRGBB, |term, code| {
                    tty_term_string_iii(term, code, 255, 0, 128)
                }),
                ("Ms c YWJj", TtyCode::TTYC_MS, |term, code| tty_term_string_ss(term, code, b"c", b"YWJj")),
                ("Cs red", TtyCode::TTYC_CS, |term, code| tty_term_string_s(term, code, b"red")),
                ("Smulx 3", TtyCode::TTYC_SMULX, |term, code| tty_term_string_i(term, code, 3)),
                ("Setulc 0x123456", TtyCode::TTYC_SETULC, |term, code| tty_term_string_i(term, code, 0x123456)),
                ("Setulc1 5", TtyCode::TTYC_SETULC1, |term, code| tty_term_string_i(term, code, 5)),
                ("Sync 1", TtyCode::TTYC_SYNC, |term, code| tty_term_string_i(term, code, 1)),
                ("Sync 2", TtyCode::TTYC_SYNC, |term, code| tty_term_string_i(term, code, 2)),
                ("Ss 4", TtyCode::TTYC_SS, |term, code| tty_term_string_i(term, code, 4)),
                ("Hls id1 url", TtyCode::TTYC_HLS, |term, code| {
                    tty_term_string_ss(term, code, b"id1", b"https://x")
                }),
                ("Spb 1 50", TtyCode::TTYC_SPB, |term, code| tty_term_string_ii(term, code, 1, 50)),
                ("Cmg 0 79", TtyCode::TTYC_CMG, |term, code| tty_term_string_ii(term, code, 0, 79)),
                ("ech 5", TtyCode::TTYC_ECH, |term, code| tty_term_string_i(term, code, 5)),
                ("indn 2", TtyCode::TTYC_INDN, |term, code| tty_term_string_i(term, code, 2)),
                ("tsl", TtyCode::TTYC_TSL, |term, code| {
                    term.string(code)
                        .to_bytes()
                        .to_vec()
                }),
                ("smcup", TtyCode::TTYC_SMCUP, |term, code| {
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
                    .find(|term| std::ptr::NonNull::from(term.as_ref()) == registered)
                    .expect("registered terminal is owned by the corpus");
                names.push(term_name(term));
            }
            names
        }

        struct Terminal<'a> {
            core: &'a CoreState,
            tty: Box<Tty>,
        }

        impl<'a> Terminal<'a> {
            fn new(core: &'a CoreState, colorterm: Option<&CStr>) -> Self {
                let core_handle = core.handle();
                let mut client = Box::new(Client::empty());
                client.name = Some(BString::from(b"snapshot"));
                client.core_handle = Some(core_handle);
                if let Some(value) = colorterm {
                    client
                        .environ
                        .set(b"COLORTERM", value.to_bytes(), false);
                }
                let key = core
                    .with_registry_mut(|registry| registry.try_insert_client(client))
                    .unwrap_or_else(|_| panic!("test client registry is full"));
                let mut tty = Box::new(Tty::new());
                tty.set_client_identity(core_handle, key);
                Self {
                    core,
                    tty,
                }
            }

            fn read_client<R>(&self, read: impl FnOnce(&Client) -> R) -> R {
                self.tty
                    .client_access(self.core)
                    .read(read)
            }

            fn update_client<R>(&self, update: impl FnOnce(&mut Client) -> R) -> R {
                self.tty
                    .client_access(self.core)
                    .update(update)
            }
        }

        fn render_term(out: &mut String, terminal: &mut Terminal, term: &TermCaps) {
            let (client_features, client_no_features, client_flags) =
                terminal.read_client(|client| (client.term_features, client.term_nofeatures, client.flags));
            let _ = writeln!(
                out,
                "term {} flags=0x{:x} applied=0x{:x} features=0x{:x} nofeatures=0x{:x} client_flags=0x{:x}",
                term_name(term),
                term_flags(term),
                term.applied_features
                    .bits(),
                client_features.bits(),
                client_no_features.bits(),
                client_flags.bits(),
            );
            for code in 0..TERM_CAPABILITY_COUNT as u32 {
                let _ = writeln!(out, "{}", escaped(&tty_term_describe(term, TtyCode(code))));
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
                    let _ = writeln!(out, "expand {label}: {}", escaped(&expand(term, code)));
                }
            }
            let _ = write!(out, "has_name:");
            for name in [c"clear", c"Tc", c"kf1", c"Ms", c"nonexistent", c"KF1"] {
                let _ = write!(
                    out,
                    " {}={}",
                    name.to_str()
                        .unwrap(),
                    i32::from(tty_term_has_name(term, name.to_bytes()))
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
                terminal
                    .tty
                    .client_key(),
                case.name
                    .to_bytes(),
                &capabilities,
            ) {
                Ok(term) => term,
                Err(cause) => {
                    let _ = writeln!(out, "cause: {}", escaped(cause.to_bytes()));
                    return None;
                }
            };
            render_term(out, terminal, &term);

            let features = terminal.update_client(|client| {
                tty_parse_features(
                    b"sync,title@,utf8",
                    b",",
                    &mut client.term_features,
                    Some(&mut client.term_nofeatures),
                );
                client
                    .term_features
                    .difference(client.term_nofeatures)
            });
            let (changed, enable_utf8) = tty_apply_features(&mut term, features);
            if enable_utf8 {
                terminal.update_client(|client| {
                    client
                        .flags
                        .insert(crate::app::server_client::ClientFlags::UTF8)
                });
            }
            if changed {
                tty_term_apply_overrides(core, &mut term);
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
                    let terminal = Terminal::new(core, None);
                    let features = terminal.update_client(|client| {
                        default_features(
                            name.to_bytes(),
                            version,
                            &mut client.term_features,
                            &mut client.term_nofeatures,
                        );
                        client.term_features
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
            let core = crate::app::core::test_core();
            install_options(&core);

            let mut transcript = String::new();
            let cases = corpus();
            let mut terminals: Vec<Terminal> = Vec::new();
            let mut terms = Vec::new();
            for case in &cases {
                let mut terminal = Terminal::new(&core, case.colorterm);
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

        /// DIFF.md: a snapshot entry without `=` and a cleared `COLORTERM` are
        /// ignored, where C read past the entry's terminator or passed NULL on.
        #[test]
        fn entries_without_equals_and_a_cleared_colorterm_are_ignored() {
            let _guard = global_options_guard();
            let core = crate::app::core::test_core();
            install_options(&core);

            let mut unset = Terminal::new(&core, None);
            let mut cleared = Terminal::new(&core, None);
            cleared.update_client(|client| {
                client
                    .environ
                    .clear(b"COLORTERM")
            });
            let mut terms = Vec::new();
            for terminal in [&mut unset, &mut cleared] {
                let capabilities =
                    [BString::from(b"colors"), BString::from(b"clear=x"), BString::from(b"cup=y")];
                let term = tty_term_create(
                    &core,
                    terminal
                        .tty
                        .client_key(),
                    c"no-equals".to_bytes(),
                    &capabilities,
                )
                .expect("terminal description");
                assert!(!term.has(TtyCode::TTYC_COLORS));
                assert!(term.has(TtyCode::TTYC_CLEAR));
                terms.push(term);
            }
            let cleared_features = cleared.read_client(|client| client.term_features);
            let unset_features = unset.read_client(|client| client.term_features);
            assert_eq!(cleared_features, unset_features);

            for term in terms {
                drop(term);
            }
            drop(unset);
            drop(cleared);
        }
    }

    // `strip_padding`, `OverrideFields`, `tty_term_apply` and `tty_term_describe`
    // replaced the C-shaped buffer code after a differential run against it
    // (200,031 strip inputs, 150,032 override entries (fields,
    // offsets and the applied capabilities) and 93,600 described values, fixed
    // corpora plus xorshift-generated ones), all identical. These cases pin the
    // rules that run exercised.
    mod padding_and_overrides {
        use std::ffi::CString;

        use crate::terminal::tty::TtyCode;

        use super::super::{
            OverrideFields, TermCapValue, TermCaps, capability_index, strip_padding, tty_term_apply,
            tty_term_describe,
        };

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
                term.capability(TtyCode(capability_index(name).unwrap() as u32))
                    .clone()
            };
            let string = |bytes: &[u8]| TermCapValue::String(CString::new(bytes).unwrap());
            tty_term_apply(&mut term, b"colors=88:smso=a\\000b:kf1=\\q:Tc:U8=abc:bogus=1:smul=\\E[4m", true);
            assert_eq!(value(&term, b"colors"), TermCapValue::Number(88));
            // A decoded NUL ends the value, as it ended the C string.
            assert_eq!(value(&term, b"smso"), string(b"a"));
            // A value that does not decode is kept as written.
            assert_eq!(value(&term, b"kf1"), string(b"\\q"));
            assert_eq!(value(&term, b"Tc"), TermCapValue::Flag(true));
            // Not a number: the value stays as it was.
            assert_eq!(value(&term, b"U8"), TermCapValue::Missing);
            assert_eq!(value(&term, b"smul"), string(b"\x1b[4m"));

            tty_term_apply(&mut term, b"colors=-1:smso@:Tc@:acsc", true);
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
                term.capabilities[capability_index(name).unwrap()] = value;
            };
            set(&mut term, b"colors", TermCapValue::Number(-5));
            set(&mut term, b"am", TermCapValue::Flag(false));
            let bold = c"\x1b[1m\t\\".to_owned();
            set(&mut term, b"bold", TermCapValue::String(bold));
            let long = [b"\x01".as_slice(), &[b'x'; 200]].concat();
            let long = CString::new(long).unwrap();
            set(&mut term, b"smso", TermCapValue::String(long));
            let describe = |name: &[u8]| {
                let code = TtyCode(capability_index(name).unwrap() as u32);
                String::from_utf8(tty_term_describe(&term, code)).unwrap()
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
