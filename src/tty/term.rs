use crate::config::options::ArrayKey;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::error::{Result, TtyError};
use crate::platform::fnmatch;
use crate::text::strtonum;
use crate::text::strunvis;
use crate::text::vis::{VisFlags, strnvis};
use crate::tty::TermId;
use crate::tty::client_terminal::ClientTerminal;
use crate::tty::features::{TERM_FEATURES, TerminalFeatures, feature_bit, tty_get_features};
use crate::tty::terminfo::load;
use crate::tty::terminfo::tparm::{Param, Variables};
use crate::tty::tty_state::TtyState;
use bstr::BString;
use std::ffi::{CStr, CString};

use crate::platform::log::LogBytes;

/// Valid index into the fixed terminal capability/description tables, mirroring tmux's `tty_code_code`.
/// Named constants and `all()` construct codes in table order; the wrapped index is not publicly mutable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TtyCode(u32);

impl TtyCode {
    /// Index in the terminal capability table and its descriptions.
    pub fn index(self) -> usize {
        self.0 as usize
    }

    /// Every table code in order, including those without a named constant.
    pub fn all() -> impl ExactSizeIterator<Item = Self> {
        (0..TERM_CAPABILITY_COUNT as u32).map(Self)
    }

    pub const TTYC_ACSC: Self = Self(0);
    pub const TTYC_AM: Self = Self(1);
    pub const TTYC_AX: Self = Self(2);
    pub const TTYC_BCE: Self = Self(3);
    pub const TTYC_BEL: Self = Self(4);
    pub const TTYC_BIDI: Self = Self(5);
    pub const TTYC_BLINK: Self = Self(6);
    pub const TTYC_BOLD: Self = Self(7);
    pub const TTYC_CIVIS: Self = Self(8);
    pub const TTYC_CLEAR: Self = Self(9);
    pub const TTYC_CLMG: Self = Self(10);
    pub const TTYC_CMG: Self = Self(11);
    pub const TTYC_CNORM: Self = Self(12);
    pub const TTYC_COLORS: Self = Self(13);
    pub const TTYC_CR: Self = Self(14);
    pub const TTYC_CS: Self = Self(15);
    pub const TTYC_CSR: Self = Self(16);
    pub const TTYC_CUB: Self = Self(17);
    pub const TTYC_CUB1: Self = Self(18);
    pub const TTYC_CUD: Self = Self(19);
    pub const TTYC_CUD1: Self = Self(20);
    pub const TTYC_CUF: Self = Self(21);
    pub const TTYC_CUF1: Self = Self(22);
    pub const TTYC_CUP: Self = Self(23);
    pub const TTYC_CUU: Self = Self(24);
    pub const TTYC_CUU1: Self = Self(25);
    pub const TTYC_CVVIS: Self = Self(26);
    pub const TTYC_DCH: Self = Self(27);
    pub const TTYC_DCH1: Self = Self(28);
    pub const TTYC_DIM: Self = Self(29);
    pub const TTYC_DL: Self = Self(30);
    pub const TTYC_DL1: Self = Self(31);
    pub const TTYC_DSBP: Self = Self(32);
    pub const TTYC_DSEKS: Self = Self(33);
    /// `Dsesc`: disables application escape key mode when supported.
    pub const TTYC_DSESC: Self = Self(34);
    pub const TTYC_DSFCS: Self = Self(35);
    pub const TTYC_DSMG: Self = Self(36);
    pub const TTYC_ECH: Self = Self(38);
    pub const TTYC_ED: Self = Self(39);
    pub const TTYC_EL: Self = Self(40);
    pub const TTYC_EL1: Self = Self(41);
    pub const TTYC_ENACS: Self = Self(42);
    pub const TTYC_ENBP: Self = Self(43);
    pub const TTYC_ENEKS: Self = Self(44);
    /// `Enesc`: enables application escape key mode when supported.
    pub const TTYC_ENESC: Self = Self(45);
    pub const TTYC_ENFCS: Self = Self(46);
    pub const TTYC_ENMG: Self = Self(47);
    pub const TTYC_FSL: Self = Self(48);
    pub const TTYC_HLS: Self = Self(49);
    pub const TTYC_HOME: Self = Self(50);
    pub const TTYC_HPA: Self = Self(51);
    pub const TTYC_ICH: Self = Self(52);
    pub const TTYC_ICH1: Self = Self(53);
    pub const TTYC_IL: Self = Self(54);
    pub const TTYC_IL1: Self = Self(55);
    pub const TTYC_IND: Self = Self(56);
    pub const TTYC_INDN: Self = Self(57);
    pub const TTYC_INVIS: Self = Self(58);
    pub const TTYC_KCBT: Self = Self(59);
    pub const TTYC_KCUB1: Self = Self(60);
    pub const TTYC_KCUD1: Self = Self(61);
    pub const TTYC_KCUF1: Self = Self(62);
    pub const TTYC_KCUU1: Self = Self(63);
    pub const TTYC_KDC2: Self = Self(64);
    pub const TTYC_KDC3: Self = Self(65);
    pub const TTYC_KDC4: Self = Self(66);
    pub const TTYC_KDC5: Self = Self(67);
    pub const TTYC_KDC6: Self = Self(68);
    pub const TTYC_KDC7: Self = Self(69);
    pub const TTYC_KDCH1: Self = Self(70);
    pub const TTYC_KDN2: Self = Self(71);
    pub const TTYC_KDN3: Self = Self(72);
    pub const TTYC_KDN4: Self = Self(73);
    pub const TTYC_KDN5: Self = Self(74);
    pub const TTYC_KDN6: Self = Self(75);
    pub const TTYC_KDN7: Self = Self(76);
    pub const TTYC_KEND: Self = Self(77);
    pub const TTYC_KEND2: Self = Self(78);
    pub const TTYC_KEND3: Self = Self(79);
    pub const TTYC_KEND4: Self = Self(80);
    pub const TTYC_KEND5: Self = Self(81);
    pub const TTYC_KEND6: Self = Self(82);
    pub const TTYC_KEND7: Self = Self(83);
    pub const TTYC_KF1: Self = Self(84);
    pub const TTYC_KF10: Self = Self(85);
    pub const TTYC_KF11: Self = Self(86);
    pub const TTYC_KF12: Self = Self(87);
    pub const TTYC_KF13: Self = Self(88);
    pub const TTYC_KF14: Self = Self(89);
    pub const TTYC_KF15: Self = Self(90);
    pub const TTYC_KF16: Self = Self(91);
    pub const TTYC_KF17: Self = Self(92);
    pub const TTYC_KF18: Self = Self(93);
    pub const TTYC_KF19: Self = Self(94);
    pub const TTYC_KF2: Self = Self(95);
    pub const TTYC_KF20: Self = Self(96);
    pub const TTYC_KF21: Self = Self(97);
    pub const TTYC_KF22: Self = Self(98);
    pub const TTYC_KF23: Self = Self(99);
    pub const TTYC_KF24: Self = Self(100);
    pub const TTYC_KF25: Self = Self(101);
    pub const TTYC_KF26: Self = Self(102);
    pub const TTYC_KF27: Self = Self(103);
    pub const TTYC_KF28: Self = Self(104);
    pub const TTYC_KF29: Self = Self(105);
    pub const TTYC_KF3: Self = Self(106);
    pub const TTYC_KF30: Self = Self(107);
    pub const TTYC_KF31: Self = Self(108);
    pub const TTYC_KF32: Self = Self(109);
    pub const TTYC_KF33: Self = Self(110);
    pub const TTYC_KF34: Self = Self(111);
    pub const TTYC_KF35: Self = Self(112);
    pub const TTYC_KF36: Self = Self(113);
    pub const TTYC_KF37: Self = Self(114);
    pub const TTYC_KF38: Self = Self(115);
    pub const TTYC_KF39: Self = Self(116);
    pub const TTYC_KF4: Self = Self(117);
    pub const TTYC_KF40: Self = Self(118);
    pub const TTYC_KF41: Self = Self(119);
    pub const TTYC_KF42: Self = Self(120);
    pub const TTYC_KF43: Self = Self(121);
    pub const TTYC_KF44: Self = Self(122);
    pub const TTYC_KF45: Self = Self(123);
    pub const TTYC_KF46: Self = Self(124);
    pub const TTYC_KF47: Self = Self(125);
    pub const TTYC_KF48: Self = Self(126);
    pub const TTYC_KF49: Self = Self(127);
    pub const TTYC_KF5: Self = Self(128);
    pub const TTYC_KF50: Self = Self(129);
    pub const TTYC_KF51: Self = Self(130);
    pub const TTYC_KF52: Self = Self(131);
    pub const TTYC_KF53: Self = Self(132);
    pub const TTYC_KF54: Self = Self(133);
    pub const TTYC_KF55: Self = Self(134);
    pub const TTYC_KF56: Self = Self(135);
    pub const TTYC_KF57: Self = Self(136);
    pub const TTYC_KF58: Self = Self(137);
    pub const TTYC_KF59: Self = Self(138);
    pub const TTYC_KF6: Self = Self(139);
    pub const TTYC_KF60: Self = Self(140);
    pub const TTYC_KF61: Self = Self(141);
    pub const TTYC_KF62: Self = Self(142);
    pub const TTYC_KF63: Self = Self(143);
    pub const TTYC_KF7: Self = Self(144);
    pub const TTYC_KF8: Self = Self(145);
    pub const TTYC_KF9: Self = Self(146);
    pub const TTYC_KHOM2: Self = Self(147);
    pub const TTYC_KHOM3: Self = Self(148);
    pub const TTYC_KHOM4: Self = Self(149);
    pub const TTYC_KHOM5: Self = Self(150);
    pub const TTYC_KHOM6: Self = Self(151);
    pub const TTYC_KHOM7: Self = Self(152);
    pub const TTYC_KHOME: Self = Self(153);
    pub const TTYC_KIC2: Self = Self(154);
    pub const TTYC_KIC3: Self = Self(155);
    pub const TTYC_KIC4: Self = Self(156);
    pub const TTYC_KIC5: Self = Self(157);
    pub const TTYC_KIC6: Self = Self(158);
    pub const TTYC_KIC7: Self = Self(159);
    pub const TTYC_KICH1: Self = Self(160);
    pub const TTYC_KIND: Self = Self(161);
    pub const TTYC_KLFT2: Self = Self(162);
    pub const TTYC_KLFT3: Self = Self(163);
    pub const TTYC_KLFT4: Self = Self(164);
    pub const TTYC_KLFT5: Self = Self(165);
    pub const TTYC_KLFT6: Self = Self(166);
    pub const TTYC_KLFT7: Self = Self(167);
    pub const TTYC_KMOUS: Self = Self(168);
    pub const TTYC_KNP: Self = Self(169);
    pub const TTYC_KNXT2: Self = Self(170);
    pub const TTYC_KNXT3: Self = Self(171);
    pub const TTYC_KNXT4: Self = Self(172);
    pub const TTYC_KNXT5: Self = Self(173);
    pub const TTYC_KNXT6: Self = Self(174);
    pub const TTYC_KNXT7: Self = Self(175);
    pub const TTYC_KPP: Self = Self(176);
    pub const TTYC_KPRV2: Self = Self(177);
    pub const TTYC_KPRV3: Self = Self(178);
    pub const TTYC_KPRV4: Self = Self(179);
    pub const TTYC_KPRV5: Self = Self(180);
    pub const TTYC_KPRV6: Self = Self(181);
    pub const TTYC_KPRV7: Self = Self(182);
    pub const TTYC_KRI: Self = Self(183);
    pub const TTYC_KRIT2: Self = Self(184);
    pub const TTYC_KRIT3: Self = Self(185);
    pub const TTYC_KRIT4: Self = Self(186);
    pub const TTYC_KRIT5: Self = Self(187);
    pub const TTYC_KRIT6: Self = Self(188);
    pub const TTYC_KRIT7: Self = Self(189);
    pub const TTYC_KUP2: Self = Self(190);
    pub const TTYC_KUP3: Self = Self(191);
    pub const TTYC_KUP4: Self = Self(192);
    pub const TTYC_KUP5: Self = Self(193);
    pub const TTYC_KUP6: Self = Self(194);
    pub const TTYC_KUP7: Self = Self(195);
    pub const TTYC_MS: Self = Self(196);
    pub const TTYC_NOBR: Self = Self(197);
    pub const TTYC_OL: Self = Self(198);
    pub const TTYC_RECT: Self = Self(200);
    pub const TTYC_REV: Self = Self(201);
    pub const TTYC_RGB: Self = Self(202);
    pub const TTYC_RI: Self = Self(203);
    pub const TTYC_RIN: Self = Self(204);
    pub const TTYC_RMACS: Self = Self(205);
    pub const TTYC_RMCUP: Self = Self(206);
    pub const TTYC_RMKX: Self = Self(207);
    pub const TTYC_SE: Self = Self(208);
    pub const TTYC_SETAB: Self = Self(209);
    pub const TTYC_SETAF: Self = Self(210);
    pub const TTYC_SETAL: Self = Self(211);
    pub const TTYC_SETRGBB: Self = Self(212);
    pub const TTYC_SETRGBF: Self = Self(213);
    pub const TTYC_SETULC: Self = Self(214);
    pub const TTYC_SETULC1: Self = Self(215);
    pub const TTYC_SGR0: Self = Self(216);
    pub const TTYC_SITM: Self = Self(217);
    pub const TTYC_SMACS: Self = Self(218);
    pub const TTYC_SMCUP: Self = Self(219);
    pub const TTYC_SMKX: Self = Self(220);
    pub const TTYC_SMOL: Self = Self(221);
    pub const TTYC_SMSO: Self = Self(222);
    pub const TTYC_SMUL: Self = Self(223);
    pub const TTYC_SMULX: Self = Self(224);
    pub const TTYC_SMXX: Self = Self(225);
    pub const TTYC_SPB: Self = Self(226);
    pub const TTYC_SS: Self = Self(228);
    pub const TTYC_SWD: Self = Self(229);
    pub const TTYC_SYNC: Self = Self(230);
    pub const TTYC_TC: Self = Self(231);
    pub const TTYC_TSL: Self = Self(232);
    pub const TTYC_U8: Self = Self(233);
    pub const TTYC_VPA: Self = Self(234);
    pub const TTYC_XT: Self = Self(235);
}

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
        /// Feature application policy, never included in a terminal's recorded flags.
        const NO_REPLACE = 0x100;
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

/// Non-cloneable credential consumed by the owner at explicit terminal release, never by `Drop`.
#[must_use = "the owner must explicitly release the terminal registration"]
pub(crate) struct TermRegistration(TermId);

impl TermRegistration {
    /// Wraps the identity of a terminal registered in the role's diagnostic list.
    pub(crate) fn new(term: TermId) -> Self {
        Self(term)
    }

    /// Consumes the release credential and returns its registered terminal identity.
    pub(crate) fn into_inner(self) -> TermId {
        self.0
    }
}

/// Concrete creation inputs borrowed only during terminal discovery.
pub struct TermDiscoveryInput<'a> {
    pub client_name: &'a [u8],
    pub name: &'a [u8],
    pub capabilities: &'a [BString],
    pub colorterm: Option<&'a [u8]>,
    pub configured_features: Vec<(ArrayKey, BString)>,
    pub overrides: Vec<(ArrayKey, BString)>,
}

/// Discovery retains terminal feature mutations even on error; UTF-8 belongs to the client caller.
#[must_use]
pub struct TermDiscovery {
    pub term: Result<Box<TermCaps>>,
    pub enable_utf8: bool,
}

/// A client terminal's capabilities: its terminfo snapshot with
/// `terminal-features` and `terminal-overrides` applied (tmux `struct tty_term`).
///
/// The tty owns it in a [`Box`]; its owner explicitly releases the registration
/// before dropping capabilities. Role-wide shutdown needs no cross-store cleanup.
pub struct TermCaps {
    name: BString,
    /// Credential for this terminal's entry in its role's `show-messages -T` list.
    registration: Option<TermRegistration>,
    /// Features applied so far, one bit per feature table index.
    applied_features: TerminalFeatures,
    /// ACS translation: `acs[c]` is the byte the terminal draws `c` with, or 0
    /// when `acsc` does not map `c`.
    acs: [u8; 256],
    flags: TermFlags,
    capabilities: [TermCapValue; TERM_CAPABILITY_COUNT],
}

impl TermCaps {
    /// Creates an empty capability owner from a terminal name and optional existing role-list registration.
    /// All codes start missing and feature/ACS state starts empty; registration carries no role reference.
    /// No database or client lookup occurs here.
    pub(crate) fn new(name: &[u8], registration: Option<TermRegistration>) -> Self {
        Self {
            name: name.into(),
            registration,
            applied_features: TerminalFeatures::empty(),
            acs: [0; 256],
            flags: TermFlags::empty(),
            capabilities: [const { TermCapValue::Missing }; TERM_CAPABILITY_COUNT],
        }
    }

    /// Snapshot-loading phase of `tty_term_create()`; ignores entries without an exact known name and `=`.
    /// Parses values in receive order, so later duplicates replace earlier capabilities as upstream does.
    fn load_snapshot(&mut self, capabilities: &[BString]) {
        for entry in capabilities {
            let Some(equals) = entry
                .iter()
                .position(|&byte| byte == b'=')
            else {
                continue;
            };
            if let Some(index) = capability_code(&entry[..equals]).map(TtyCode::index) {
                self.capabilities[index] = TERM_CAPABILITIES[index].parse_value(&entry[equals + 1..]);
            }
        }
    }

    /// Required-drawing-capability phase of `tty_term_create()`, after configured overrides have been applied.
    ///
    /// # Errors
    /// Reports missing clear before missing cursor position, preserving upstream failure precedence.
    fn require_drawing_capabilities(&self) -> Result<()> {
        if !self.has(TtyCode::TTYC_CLEAR) {
            return Err(TtyError::CapabilitiesClearMissing.into());
        }
        if !self.has(TtyCode::TTYC_CUP) {
            return Err(TtyError::CapabilitiesCupMissing.into());
        }
        Ok(())
    }

    /// VT100-discovery phase of `tty_term_create()`: XT or a CSI clear sequence enables safe query defaults.
    /// Commits the capability flag before the caller applies the corresponding client feature names.
    fn infer_vt100_features(&mut self) -> bool {
        let vt100 = self.flag(TtyCode::TTYC_XT)
            || self
                .string(TtyCode::TTYC_CLEAR)
                .to_bytes()
                .starts_with(b"\x1b[");
        if vt100 {
            self.flags
                .insert(TermFlags::VT100_LIKE);
        }
        vt100
    }

    /// RGB-discovery rule from `tty_term_create()`, after overrides and VT100 feature discovery.
    /// TC/RGB claims need the RGB feature only when either explicit RGB colour-setting capability is missing.
    fn needs_rgb_feature(&self) -> bool {
        (self.flag(TtyCode::TTYC_TC) || self.has(TtyCode::TTYC_RGB))
            && !(self.has(TtyCode::TTYC_SETRGBF) && self.has(TtyCode::TTYC_SETRGBB))
    }

    /// The terminal name from its client's snapshot, without decoding its bytes.
    pub fn name(&self) -> &[u8] {
        &self.name
    }

    /// This terminal's entry in its role's `show-messages -T` list.
    pub fn term_id(&self) -> Option<TermId> {
        self.registration
            .as_ref()
            .map(|registration| registration.0)
    }

    /// Consumes capabilities and their registration at the owner's original release point.
    pub fn release(mut self: Box<Self>, tty: &TtyState) {
        if let Some(registration) = self
            .registration
            .take()
        {
            tty.release_term(registration);
        }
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
        crate::log_debug!(
            "applying terminal features: {}",
            LogBytes::new(tty_get_features(features).to_bytes())
        );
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
            crate::log_debug!("applying terminal feature: {}", LogBytes::new(name));
            for capability in feature.capabilities() {
                crate::log_debug!("adding capability: {}", LogBytes::new(capability.to_bytes()));
                self.apply_capabilities(capability.to_bytes(), true, feature.flags());
            }
            self.flags |= feature
                .flags()
                .difference(TermFlags::NO_REPLACE);
            if name == b"utf8" {
                enable_utf8 = true;
            }
        }
        self.applied_features |= features;
        (true, enable_utf8)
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

    /// Applies colon-separated overrides, ignoring unknown names and optionally suppressing their log.
    pub fn apply(&mut self, capabilities: &[u8], quiet: bool) {
        self.apply_capabilities(capabilities, quiet, TermFlags::empty());
    }

    /// Features may fill missing capabilities without replacing terminal-specific sequences.
    fn apply_capabilities(&mut self, capabilities: &[u8], quiet: bool, flags: TermFlags) {
        for field in OverrideFields::new(capabilities) {
            if field.is_empty() {
                continue;
            }
            let (name, change) = parse_override(&field);
            if !quiet {
                let term_name = LogBytes::new(
                    self.name
                        .as_slice(),
                );
                match &change {
                    Override::Remove => {
                        crate::log_debug!(
                            "{term_name} override: {}@",
                            LogBytes::new(name),
                            term_name = term_name
                        )
                    }
                    Override::Set(value) if value.is_empty() => {
                        crate::log_debug!(
                            "{term_name} override: {}",
                            LogBytes::new(name),
                            term_name = term_name
                        );
                    }
                    Override::Set(value) => {
                        crate::log_debug!(
                            "{term_name} override: {}={}",
                            LogBytes::new(name),
                            LogBytes::new(value),
                            term_name = term_name
                        );
                    }
                }
            }

            let Some(index) = capability_code(name).map(TtyCode::index) else {
                continue;
            };
            let capability = &mut self.capabilities[index];
            if flags.contains(TermFlags::NO_REPLACE) && *capability != TermCapValue::Missing {
                continue;
            }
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

    /// Applies matching overrides from an ordered option snapshot, then recomputes flags, ACS and `Ms`.
    pub(crate) fn apply_configured_overrides(
        &mut self,
        variables: &Variables,
        entries: Vec<(ArrayKey, BString)>,
    ) {
        let entries = entries_for_terminal(entries, &self.name);
        self.apply_overrides(variables, &entries);
    }

    /// Applies a prepared option snapshot without borrowing the root during terminal mutation.
    pub fn apply_overrides(&mut self, variables: &Variables, entries: &[Vec<u8>]) {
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

    /// Reads the client's terminfo entry into ordered `name=value` identify payloads.
    pub fn identify_capabilities(name: &CStr) -> Result<Vec<CString>> {
        let database = load(name)?;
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

    /// Whether the exact capability name holds a value; false for unknown names.
    #[must_use]
    pub fn has_name(&self, name: &[u8]) -> bool {
        capability_code(name).is_some_and(|code| self.has(code))
    }

    /// Expands a capability, logging invalid parameters and returning no output on failure.
    fn expand_capability(&self, variables: &Variables, code: TtyCode, params: &[Param<'_>]) -> Vec<u8> {
        let mut output = Vec::new();
        self.expand_into(variables, code, params, &mut output);
        output
    }

    /// Expands into reusable terminal output storage, leaving it empty for an invalid signature.
    pub(crate) fn expand_into(
        &self,
        variables: &Variables,
        code: TtyCode,
        params: &[Param<'_>],
        output: &mut Vec<u8>,
    ) {
        if crate::tty::terminfo::tparm::expand_into(
            variables,
            self.string(code)
                .to_bytes(),
            params,
            output,
        )
        .is_none()
        {
            crate::log_debug!("could not expand {}", LogBytes::new(capability_name(code)));
        }
    }

    /// `code` expanded with one number.
    #[must_use]
    pub(crate) fn string_i(&self, variables: &Variables, code: TtyCode, a: i32) -> Vec<u8> {
        self.expand_capability(variables, code, &[Param::Number(a)])
    }

    /// `code` expanded with two strings.
    #[must_use]
    pub(crate) fn string_ss(&self, variables: &Variables, code: TtyCode, a: &[u8], b: &[u8]) -> Vec<u8> {
        self.expand_capability(variables, code, &[Param::String(a), Param::String(b)])
    }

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

impl Drop for TermCaps {
    /// Logs local capability destruction without accessing another store.
    fn drop(&mut self) {
        crate::log_debug!(
            "removing term {}",
            LogBytes::new(
                self.name
                    .as_slice()
            )
        );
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

/// Declares a fixed capability-table entry whose snapshot/override value is a byte string.
const fn string(name: &'static CStr) -> TermCapDefinition {
    TermCapDefinition {
        kind: TermCapKind::String,
        name,
    }
}

/// Declares a fixed capability-table entry whose value is a nonnegative terminal number.
const fn number(name: &'static CStr) -> TermCapDefinition {
    TermCapDefinition {
        kind: TermCapKind::Number,
        name,
    }
}

/// Declares a fixed capability-table entry whose presence/state is queried as a terminal flag.
const fn flag(name: &'static CStr) -> TermCapDefinition {
    TermCapDefinition {
        kind: TermCapKind::Flag,
        name,
    }
}

/// Number of capability codes, one per `TtyCode`.
pub const TERM_CAPABILITY_COUNT: usize = 236;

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
    string(c"Dsesc"),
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
    string(c"Enesc"),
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
    /// Borrows an override entry at its first colon-separated field without decoding or copying it.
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

    /// Copies the next field, decoding doubled colons and advancing past its separator.
    /// Port of `tty_term_override_next()`; end of input or a field reaching `VALUE_LIMIT` returns `None`.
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

/// The rest of every entry in an ordered option snapshot whose first field matches terminal `term_name`.
pub fn entries_for_terminal(entries: Vec<(ArrayKey, BString)>, term_name: &[u8]) -> Vec<Vec<u8>> {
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
                        LogBytes::new(
                            self.name
                                .to_bytes()
                        ),
                        LogBytes::new(error.as_bytes())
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
/// Port of `tty_term_create()`; capabilities come from the client snapshot rather than native curses state.
/// Failure explicitly releases its registration; success transfers that release obligation to the owner.
/// Already-applied client feature mutations remain on failure.
pub fn tty_term_create(
    tty: &TtyState,
    terminal: &mut ClientTerminal,
    input: TermDiscoveryInput<'_>,
) -> TermDiscovery {
    let TermDiscoveryInput {
        client_name,
        name,
        capabilities,
        colorterm,
        configured_features,
        overrides,
    } = input;
    crate::log_debug!("adding term {}", LogBytes::new(name));
    let mut term = Box::new(TermCaps::new(name, Some(tty.register_term())));

    // Step 1: the client's snapshot. An entry without `=` names nothing, as
    // does an empty name.
    term.load_snapshot(capabilities);

    // Step 2: features from the options and the client's environment.
    for rest in entries_for_terminal(configured_features, name) {
        terminal.add_terminal_features(&rest, b":");
    }
    // A cleared COLORTERM names no colours; C would have passed NULL on.
    if let Some(colorterm) = colorterm
        && let Some(feature) = colorterm_feature(client_name, colorterm)
    {
        terminal.add_terminal_features(feature, b",");
    }

    // Step 3: overrides, then the capabilities tmux cannot work without.
    term.apply_configured_overrides(tty.tparm_variables(), overrides.clone());
    if let Err(error) = term.require_drawing_capabilities() {
        term.release(tty);
        return TermDiscovery {
            term: Err(error),
            enable_utf8: false,
        };
    }

    // Step 4: features implied by the capabilities, applied with the
    // overrides again on top.
    if term.infer_vt100_features() {
        terminal.add_terminal_features(b"bpaste,focus,title", b",");
    }
    if term.needs_rgb_feature() {
        terminal.add_terminal_features(b"RGB", b",");
    }
    let (changed, enable_utf8) = term.apply_features(terminal.effective_features());
    if changed {
        term.apply_configured_overrides(tty.tparm_variables(), overrides);
    }
    for code in TtyCode::all() {
        crate::log_debug!("{}{}", LogBytes::new(name), LogBytes::new(&term.describe(code)));
    }
    TermDiscovery {
        term: Ok(term),
        enable_utf8,
    }
}

/// COLORTERM-discovery phase of `tty_term_create()`, logging the raw hint before classifying it.
/// Exact truecolour aliases win over a contained `256`; unknown values add no feature.
fn colorterm_feature(client_name: &[u8], colorterm: &[u8]) -> Option<&'static [u8]> {
    crate::log_debug!("{} COLORTERM={}", LogBytes::new(client_name), LogBytes::new(colorterm));
    if colorterm.eq_ignore_ascii_case(b"truecolor") || colorterm.eq_ignore_ascii_case(b"24bit") {
        return Some(b"RGB");
    }
    colorterm
        .windows(3)
        .any(|window| window == b"256")
        .then_some(b"256".as_slice())
}

/// `show-messages -T` escapes at most this many bytes of a string value,
/// less its terminator.
const DESCRIBED_STRING_SIZE: usize = 128;

#[cfg(test)]
mod tests {
    use super::{TERM_CAPABILITY_COUNT, TtyCode};

    mod retirement {
        use crate::app::core::test_support::test_core;
        use crate::client::test_support::register_test_client;
        use crate::config::options::OptionDef;
        use crate::kernel::error::Message;
        use crate::server::client_terminal::create_term;
        use crate::tty::features::tty_get_features;
        use bstr::BString;
        use std::sync::Arc;

        #[test]
        fn detached_and_taken_terms_retire_immediately_while_the_root_is_live() {
            let core = test_core();
            let client = register_test_client(&core, b"retirement");
            let clients = core.client_borrow();
            let capabilities = [BString::from(b"clear=clear"), BString::from(b"cup=cursor")];
            for install in [false, true] {
                let mut term = create_term(core.server_borrow(), client, b"retirement", &capabilities)
                    .expect("usable terminal");
                let id = term
                    .term_id()
                    .unwrap();
                if install {
                    term = clients.with_clients_mut(|clients| {
                        let tty = clients
                            .client_mut(client)
                            .unwrap()
                            .tty_mut();
                        tty.install_term(term);
                        tty.take_term()
                            .expect("installed terminal")
                    });
                }
                assert_eq!(
                    clients
                        .tty()
                        .terms_newest_first(),
                    [id]
                );
                term.release(clients.tty());
                assert!(
                    clients
                        .tty()
                        .terms_newest_first()
                        .is_empty()
                );
            }
        }

        /// C tty-term.c:713 removes only the replaced owner; installing its replacement retains both until release.
        #[test]
        fn replacing_installed_term_returns_the_previous_registration_for_release() {
            let core = test_core();
            let client = register_test_client(&core, b"replacement");
            let clients = core.client_borrow();
            let create = |name: &[u8]| {
                create_term(
                    core.server_borrow(),
                    client,
                    name,
                    &[BString::from(b"clear=clear"), BString::from(b"cup=cursor")],
                )
                .unwrap()
            };
            let first = create(b"first");
            let first_id = first
                .term_id()
                .unwrap();
            clients.with_clients_mut(|clients| {
                let tty = clients
                    .client_mut(client)
                    .unwrap()
                    .tty_mut();
                tty.install_term(first);
            });
            let replacement = create(b"replacement");
            let replacement_id = replacement
                .term_id()
                .unwrap();

            let previous = clients.with_clients_mut(|clients| {
                let tty = clients
                    .client_mut(client)
                    .unwrap()
                    .tty_mut();
                tty.install_term(replacement)
                    .unwrap()
            });

            assert_eq!(previous.term_id(), Some(first_id));
            assert_eq!(
                clients
                    .tty()
                    .terms_newest_first(),
                [replacement_id, first_id]
            );
            previous.release(clients.tty());
            assert_eq!(
                clients
                    .tty()
                    .terms_newest_first(),
                [replacement_id]
            );
            let replacement = clients.with_clients_mut(|clients| {
                let tty = clients
                    .client_mut(client)
                    .unwrap()
                    .tty_mut();
                tty.take_term()
                    .unwrap()
            });
            replacement.release(clients.tty());
            assert!(
                clients
                    .tty()
                    .terms_newest_first()
                    .is_empty()
            );
        }

        #[test]
        fn missing_required_capabilities_leave_no_registered_id() {
            let core = test_core();
            let client = register_test_client(&core, b"incomplete");
            let tty = core
                .client_borrow()
                .tty();
            for (capability, message) in [
                (b"cup=cursor".as_slice(), b"terminal does not support clear".as_slice()),
                (b"clear=clear", b"terminal does not support cup"),
            ] {
                let result =
                    create_term(core.server_borrow(), client, b"incomplete", &[BString::from(capability)]);
                let Err(error) = result else {
                    panic!("incomplete terminal unexpectedly succeeded");
                };
                assert_eq!(error.message(), message);
                assert!(
                    tty.terms_newest_first()
                        .is_empty()
                );
            }
        }

        /// C tty-term.c:576,618-658,696,713 keeps failed-discovery features but removes only its list entry.
        #[test]
        fn failed_discovery_keeps_features_and_surviving_term_order() {
            let core = test_core();
            let client = register_test_client(&core, b"retirement");
            let clients = core.client_borrow();
            let create = |name: &[u8], capabilities: &[BString]| {
                create_term(core.server_borrow(), client, name, capabilities)
            };
            let capabilities = [BString::from(b"clear=clear"), BString::from(b"cup=cursor")];
            let first = create(b"first", &capabilities).unwrap();
            let middle = create(b"middle", &capabilities).unwrap();
            let newest = create(b"newest", &capabilities).unwrap();
            let ids = [
                newest
                    .term_id()
                    .unwrap(),
                middle
                    .term_id()
                    .unwrap(),
                first
                    .term_id()
                    .unwrap(),
            ];
            assert_eq!(
                clients
                    .tty()
                    .terms_newest_first(),
                ids
            );
            {
                let globals = core
                    .mux_borrow()
                    .globals();
                let mut options = globals
                    .global_options()
                    .borrow_mut();
                let definition = OptionDef::find(b"terminal-features").unwrap();
                options
                    .set_default(definition, None)
                    .array_set(b"0", b"failed:RGB:sync", false)
                    .unwrap();
            }

            let Err(error) = create(b"failed", &[BString::from(b"cup=cursor")]) else {
                panic!("incomplete terminal unexpectedly succeeded");
            };
            assert_eq!(error.message(), b"terminal does not support clear");
            clients.with_clients(|clients| {
                let client = clients
                    .client(client)
                    .unwrap();
                assert_eq!(tty_get_features(client.term_features()).to_bytes(), b"RGB,sync");
                assert_eq!(client.effective_features(), client.term_features());
                assert!(
                    !client
                        .tty()
                        .has_term(),
                    "failed discovery installed capabilities"
                );
            });
            assert_eq!(
                clients
                    .tty()
                    .terms_newest_first(),
                ids,
                "failed registration leaked or reordered terms"
            );

            middle.release(clients.tty());
            assert_eq!(
                clients
                    .tty()
                    .terms_newest_first(),
                [ids[0], ids[2]]
            );
            first.release(clients.tty());
            assert_eq!(
                clients
                    .tty()
                    .terms_newest_first(),
                [ids[0]]
            );
            newest.release(clients.tty());
            assert!(
                clients
                    .tty()
                    .terms_newest_first()
                    .is_empty()
            );
        }

        #[test]
        fn terminal_owner_does_not_keep_the_root_alive_after_bare_root_drop() {
            let owner = test_core();
            let root = owner.shared_state();
            drop(owner);
            let client = register_test_client(&root, b"external");
            let root_weak = Arc::downgrade(&root);
            let term = create_term(
                root.server_borrow(),
                client,
                b"external",
                &[BString::from(b"clear=clear"), BString::from(b"cup=cursor")],
            )
            .expect("usable external terminal");
            assert_eq!(root_weak.strong_count(), 1, "terminal must not keep the root alive");
            assert!(
                root_weak
                    .upgrade()
                    .is_some()
            );
            drop(root);
            assert!(
                root_weak
                    .upgrade()
                    .is_none()
            );
            drop(term);
        }
    }

    #[test]
    fn application_escape_feature_installs_overridable_capabilities() {
        use super::TermCaps;
        use crate::kernel::client_flags::ClientFlags;
        use crate::tty::features::{TerminalFeatures, tty_feature_present, tty_parse_features};

        let mut term = TermCaps::new(b"appesc", None);
        assert!(!tty_feature_present(&term, ClientFlags::empty(), b"appesc"));
        let mut features = TerminalFeatures::empty();
        tty_parse_features(b"appesc", b",", &mut features, None);
        assert_eq!(term.apply_features(features), (true, false));
        assert_eq!(
            term.string(TtyCode::TTYC_ENESC)
                .to_bytes(),
            b"\x1b[?7727h"
        );
        assert_eq!(
            term.string(TtyCode::TTYC_DSESC)
                .to_bytes(),
            b"\x1b[?7727l"
        );
        assert!(tty_feature_present(&term, ClientFlags::empty(), b"appesc"));
        assert!(
            term.flags()
                .is_empty()
        );
        term.apply(b"Enesc=enable:Dsesc=disable", true);
        assert_eq!(
            term.string(TtyCode::TTYC_ENESC)
                .to_bytes(),
            b"enable"
        );
        assert_eq!(
            term.string(TtyCode::TTYC_DSESC)
                .to_bytes(),
            b"disable"
        );
        term.apply(b"Enesc@:Dsesc@", true);
        assert!(!term.has(TtyCode::TTYC_ENESC));
        assert!(!term.has(TtyCode::TTYC_DSESC));
    }

    #[test]
    fn cursor_style_features_preserve_existing_capabilities_and_fill_missing_ones() {
        use super::TermCaps;
        use crate::tty::features::{TerminalFeatures, tty_parse_features};

        let mut features = TerminalFeatures::empty();
        tty_parse_features(b"cstyle", b",", &mut features, None);
        for (existing, expected_ss, expected_se) in [
            (
                b"Ss=custom-style:Se=custom-reset".as_slice(),
                b"custom-style".as_slice(),
                b"custom-reset".as_slice(),
            ),
            (b"Ss=custom-style", b"custom-style", b"\x1b[2 q"),
            (b"Se=custom-reset", b"\x1b[%p1%d q", b"custom-reset"),
            (b"", b"\x1b[%p1%d q", b"\x1b[2 q"),
            (b"Ss=:Se=", b"", b""),
        ] {
            let mut term = TermCaps::new(b"cursor-style", None);
            term.apply(existing, true);
            assert_eq!(term.apply_features(features), (true, false));
            assert_eq!(
                term.string(TtyCode::TTYC_SS)
                    .to_bytes(),
                expected_ss
            );
            assert_eq!(
                term.string(TtyCode::TTYC_SE)
                    .to_bytes(),
                expected_se
            );
            assert_eq!(
                term.flags()
                    .bits(),
                0,
                "replacement policy is not a terminal flag"
            );
            term.apply(b"Ss=override-style:Se=override-reset", true);
            assert_eq!(
                term.string(TtyCode::TTYC_SS)
                    .to_bytes(),
                b"override-style"
            );
            assert_eq!(
                term.string(TtyCode::TTYC_SE)
                    .to_bytes(),
                b"override-reset"
            );
        }
    }

    mod table_indices {
        use super::*;

        /// Given named capabilities, when used as table indices, then their fixed numbers remain unchanged.
        #[test]
        fn named_capabilities_keep_their_table_indices() {
            // Given
            let cases = [
                (TtyCode::TTYC_ACSC, 0),
                (TtyCode::TTYC_COLORS, 13),
                (TtyCode::TTYC_DSESC, 34),
                (TtyCode::TTYC_ENESC, 45),
                (TtyCode::TTYC_SETAF, 210),
                (TtyCode::TTYC_XT, 235),
            ];
            // When / Then
            for (code, expected) in cases {
                assert_eq!(code.index(), expected, "table index for {code:?}");
            }
        }

        /// Given the whole capability table, when listed, then unnamed codes keep their slots too.
        #[test]
        fn table_order_includes_capabilities_without_named_constants() {
            // Given
            let count = TERM_CAPABILITY_COUNT;
            // When
            let codes: Vec<_> = TtyCode::all().collect();
            // Then
            assert_eq!(codes.len(), 236, "terminal capability count");
            assert_eq!(codes.len(), count, "table size matches its codes");
            for (index, code) in codes
                .iter()
                .enumerate()
            {
                assert_eq!(code.index(), index, "contiguous table order");
            }
        }
    }

    mod capability_lookup {
        use super::super::*;

        /// Given known and unknown names, when queried, then only exact names with values are present.
        #[test]
        fn names_are_exact_and_unknown_capabilities_stay_missing() {
            // Given
            let mut term = TermCaps::new(b"lookup", None);
            // When / Then
            for (index, expected) in [
                (37, b"  37: E3: [missing]".as_slice()),
                (199, b" 199: op: [missing]"),
                (227, b" 227: Sxl: [missing]"),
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
            let tty = core
                .client_borrow()
                .tty();
            let mut writer = TermCaps::new(b"writer", None);
            writer.apply(b"setaf=%p1%PA", true);
            let mut reader = TermCaps::new(b"reader", None);
            reader.apply(b"setaf=%p1%Pa%gA%d", true);
            // When
            let written = writer.string_i(tty.tparm_variables(), TtyCode::TTYC_SETAF, 73);
            let read = reader.string_i(tty.tparm_variables(), TtyCode::TTYC_SETAF, 0);
            // Then
            assert!(written.is_empty(), "variable assignment emitted bytes: {written:?}");
            assert_eq!(read, b"73", "terminal descriptions did not share the role variable");
        }

        /// Given a saved uppercase variable, when parameter validation fails, then it remains unchanged.
        #[test]
        fn rejected_expansion_preserves_uppercase_variables() {
            // Given
            let core = test_core();
            let clients = core.client_borrow();
            let mut term = TermCaps::new(b"validation", None);
            term.apply(b"setaf=%p1%PA:cup=%{99}%PA%p1%d;%p2%d:setab=%p1%Pa%gA%d", true);
            assert!(
                term.string_i(
                    clients
                        .tty()
                        .tparm_variables(),
                    TtyCode::TTYC_SETAF,
                    41
                )
                .is_empty()
            );
            // When
            let rejected = term.string_i(
                clients
                    .tty()
                    .tparm_variables(),
                TtyCode::TTYC_CUP,
                1,
            );
            // Then
            assert!(rejected.is_empty(), "invalid parameters emitted bytes: {rejected:?}");
            assert_eq!(
                term.string_i(
                    clients
                        .tty()
                        .tparm_variables(),
                    TtyCode::TTYC_SETAB,
                    0
                ),
                b"41",
                "rejected expansion changed role state"
            );
        }

        /// Given a lowercase assignment, when another capability expands, then the lowercase value starts at zero.
        #[test]
        fn lowercase_variables_remain_local_to_each_expansion() {
            // Given
            let core = test_core();
            let tty = core
                .client_borrow()
                .tty();
            let mut term = TermCaps::new(b"local", None);
            term.apply(b"setaf=%p1%Pa:setab=%p1%Pb%ga%d", true);
            // When
            assert!(
                term.string_i(tty.tparm_variables(), TtyCode::TTYC_SETAF, 17)
                    .is_empty()
            );
            // Then
            assert_eq!(
                term.string_i(tty.tparm_variables(), TtyCode::TTYC_SETAB, 0),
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
            let first_tty = first
                .client_borrow()
                .tty();
            let second_tty = second
                .client_borrow()
                .tty();
            let mut term = TermCaps::new(b"roles", None);
            term.apply(b"setaf=%p1%PA:setab=%p1%Pa%gA%d", true);
            // When
            assert!(
                term.string_i(first_tty.tparm_variables(), TtyCode::TTYC_SETAF, 29)
                    .is_empty()
            );
            // Then
            assert_eq!(
                term.string_i(second_tty.tparm_variables(), TtyCode::TTYC_SETAB, 0),
                b"0",
                "role state leaked"
            );
            assert_eq!(
                term.string_i(first_tty.tparm_variables(), TtyCode::TTYC_SETAB, 0),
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
            let tty = core
                .client_borrow()
                .tty();
            let mut term = TermCaps::new(b"binary", None);
            term.apply(b"Hls=%p1%s|%p2%s:Cs=%p1%s", true);
            // When / Then
            assert_eq!(term.string_ss(tty.tparm_variables(), TtyCode::TTYC_HLS, b"\xff", b"\xfe"), b"\xff|\xfe");
            assert_eq!(
                term.expand_capability(tty.tparm_variables(), TtyCode::TTYC_CS, &[Param::String(b"\xff")]),
                b"\xff"
            );
        }

        /// Given a numeric capability, when supplied string parameters, then expansion fails without output.
        #[test]
        fn wrong_parameter_types_leave_output_empty() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let tty = core
                .client_borrow()
                .tty();
            let mut term = TermCaps::new(b"numeric", None);
            term.apply(b"cup=%p1%d;%p2%d", true);
            // When / Then
            assert!(
                term.string_ss(tty.tparm_variables(), TtyCode::TTYC_CUP, b"x", b"y")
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
            let mut term = TermCaps::new(b"test", None);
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
            let mut term = TermCaps::new(b"test", None);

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

    mod configured_overrides {
        use super::super::*;

        /// Matching preserves snapshot order, sparse keys, escaped colons and raw terminal bytes.
        #[test]
        fn entries_preserve_order_and_terminal_bytes() {
            let entries = vec![
                (ArrayKey::Index(1), BString::from(b"snap-*:colors=8")),
                (ArrayKey::Index(7), BString::from(b"other:colors=16")),
                (ArrayKey::Index(9), BString::from(b"snap-\xff:smso=a::b:colors=88")),
                (ArrayKey::Name(b"last".into()), BString::from(b"snap-\xff:")),
            ];
            assert_eq!(
                entries_for_terminal(entries, b"snap-\xff"),
                [b"colors=8".to_vec(), b"smso=a::b:colors=88".to_vec(), Vec::new()]
            );
            assert!(entries_for_terminal(Vec::new(), b"snap-\xff").is_empty());
        }

        /// Sampled overrides work during an unrelated options borrow and use the original role variables.
        #[test]
        fn sampled_overrides_use_live_role_variables_without_options_access() {
            let core = crate::app::core::test_support::test_core();
            let entries = vec![
                (ArrayKey::Index(1), BString::from(b"sample:colors=8")),
                (ArrayKey::Index(9), BString::from(b"sample:colors=88:Ms=%{73}%PA%p1%s%p2%s")),
            ];
            let mut term = TermCaps::new(b"sample", None);
            let tty = core
                .client_borrow()
                .tty();
            let variables = tty.tparm_variables();
            let globals = core
                .mux_borrow()
                .globals();
            let options = globals
                .global_options()
                .borrow_mut();
            term.apply_configured_overrides(variables, entries);
            drop(options);
            assert_eq!(term.number(TtyCode::TTYC_COLORS), Some(88));
            assert!(term.has(TtyCode::TTYC_MS));
            let mut reader = TermCaps::new(b"reader", None);
            reader.apply(b"setaf=%p1%Pa%gA%d", true);
            assert_eq!(reader.string_i(variables, TtyCode::TTYC_SETAF, 0), b"73");
        }
    }

    mod feature_application {
        use super::super::*;
        use crate::tty::features::tty_parse_features;

        /// Given RGB and UTF-8 features, when applied twice, then only the first application changes the terminal.
        #[test]
        fn repeated_features_preserve_capabilities_and_enable_utf8_once() {
            // Given
            let mut term = TermCaps::new(b"test\xff", None);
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
        use crate::kernel::error::Message;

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
            let database = load(c"xterm").expect("xterm database");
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

        use crate::client::test_support::{identify_environment, register_test_client};
        use crate::kernel::error::Message;
        use crate::kernel::model_key::ClientKey;
        use bstr::BString;
        use std::ffi::{CStr, CString};
        use std::fmt::Write as _;

        use crate::app::core::CoreState;
        use crate::app::role::server::tests::message::global_options_guard;
        use crate::client::Client;
        use crate::config::options::OptionDef;
        use crate::tty::TtyCode;
        use crate::tty::features::{
            TerminalFeatures, tty_feature_present, tty_get_features, tty_parse_features,
        };
        use crate::tty::terminfo::tparm::{Param, Variables};

        use crate::server::client_terminal::create_term;
        use crate::tty::term::TermCaps;

        /// The FNV-1a hash of the transcript the C-shaped `tty_term` produced.
        const EXPECTED_TRANSCRIPT_HASH: u64 = 15_763_162_889_560_861_672;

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
                ("cup 3 4", TtyCode::TTYC_CUP, |vars, term, code| {
                    term.expand_capability(vars, code, &[Param::Number(3), Param::Number(4)])
                }),
                ("csr 0 23", TtyCode::TTYC_CSR, |vars, term, code| {
                    term.expand_capability(vars, code, &[Param::Number(0), Param::Number(23)])
                }),
                ("setaf 1", TtyCode::TTYC_SETAF, |vars, term, code| term.string_i(vars, code, 1)),
                ("setaf 12", TtyCode::TTYC_SETAF, |vars, term, code| term.string_i(vars, code, 12)),
                ("setaf 200", TtyCode::TTYC_SETAF, |vars, term, code| term.string_i(vars, code, 200)),
                ("setab 3", TtyCode::TTYC_SETAB, |vars, term, code| term.string_i(vars, code, 3)),
                ("setrgbf 1 2 3", TtyCode::TTYC_SETRGBF, |vars, term, code| {
                    term.expand_capability(vars, code, &[Param::Number(1), Param::Number(2), Param::Number(3)])
                }),
                ("setrgbb 255 0 128", TtyCode::TTYC_SETRGBB, |vars, term, code| {
                    term.expand_capability(
                        vars,
                        code,
                        &[Param::Number(255), Param::Number(0), Param::Number(128)],
                    )
                }),
                ("Ms c YWJj", TtyCode::TTYC_MS, |vars, term, code| term.string_ss(vars, code, b"c", b"YWJj")),
                ("Cs red", TtyCode::TTYC_CS, |vars, term, code| {
                    term.expand_capability(vars, code, &[Param::String(b"red")])
                }),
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
                ("Spb 1 50", TtyCode::TTYC_SPB, |vars, term, code| {
                    term.expand_capability(vars, code, &[Param::Number(1), Param::Number(50)])
                }),
                ("Cmg 0 79", TtyCode::TTYC_CMG, |vars, term, code| {
                    term.expand_capability(vars, code, &[Param::Number(0), Param::Number(79)])
                }),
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
            let tty = core
                .client_borrow()
                .tty();
            for registered in tty.terms_newest_first() {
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
                let key = register_test_client(core, b"snapshot");
                Self {
                    core,
                    client: key,
                }
            }

            fn read_client<R>(&self, read: impl FnOnce(&Client) -> R) -> R {
                self.core
                    .client_borrow()
                    .with_clients(|clients| {
                        read(
                            clients
                                .client(self.client)
                                .expect("TTY client is not registered"),
                        )
                    })
            }

            fn update_client<R>(&self, update: impl FnOnce(&mut Client) -> R) -> R {
                self.core
                    .client_borrow()
                    .with_clients_mut(|clients| {
                        update(
                            clients
                                .client_mut(self.client)
                                .expect("TTY client is not registered"),
                        )
                    })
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
            let tty = terminal
                .core
                .client_borrow()
                .tty();
            for (label, code, expand) in expansions() {
                if term.has(code) {
                    let _ =
                        writeln!(out, "expand {label}: {}", escaped(&expand(tty.tparm_variables(), term, code)));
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
            let mut term = match create_term(
                core.server_borrow(),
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
                client
                    .terminal_mut()
                    .add_terminal_features(b"sync,title@,utf8", b",");
                client.effective_features()
            });
            let (changed, enable_utf8) = term.apply_features(features);
            if enable_utf8 {
                terminal.update_client(|client| client.mark_utf8());
            }
            if changed {
                let globals = core
                    .mux_borrow()
                    .globals();
                let override_entries = globals
                    .global_options()
                    .borrow()
                    .array_items(b"terminal-overrides");
                let tty = core
                    .client_borrow()
                    .tty();
                term.apply_configured_overrides(tty.tparm_variables(), override_entries);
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
                        client
                            .terminal_mut()
                            .apply_default_features(name.to_bytes(), version);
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
                (c"mouse@,title", c",", 0x800, Some(0)),
                (c",,title,", c",", 0, None),
                (c"title", c",", 0, Some(1 << 20)),
                (c"sync:usstyle@:margins", c":", 1 << 21, Some(0)),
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
            let globals = core
                .mux_borrow()
                .globals();
            let mut global_options = globals
                .global_options()
                .borrow_mut();
            for (name, values, first) in
                [(c"terminal-overrides", &OVERRIDES[..], 1), (c"terminal-features", &FEATURES[..], 3)]
            {
                let definition = OptionDef::find(name.to_bytes()).expect("terminal option is in the schema");
                let entry = global_options.set_default(definition, None);
                for (index, value) in values
                    .iter()
                    .enumerate()
                {
                    let key = CString::new((first + index).to_string()).unwrap();
                    entry
                        .array_set(key.as_bytes(), value.to_bytes(), false)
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
                    identify_environment(&core, &mut driver, key, &entry);
                }
                let term = run(&core, &mut transcript, case, &mut terminal);
                if let Some(term) = term {
                    terms.push(term);
                }
                terminals.push(terminal);
            }

            let _ = writeln!(transcript, "registered: {:?}", registered_names(&core, &terms));
            let middle = terms.remove(terms.len() / 2);
            let tty = core
                .client_borrow()
                .tty();
            middle.release(tty);
            let _ = writeln!(transcript, "after one free: {:?}", registered_names(&core, &terms));
            for term in terms.drain(..) {
                term.release(tty);
            }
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
            let term =
                create_term(core.server_borrow(), terminal.client, c"no-equals".to_bytes(), &capabilities)
                    .expect("terminal description");
            assert!(!term.has(TtyCode::TTYC_COLORS));
            assert!(term.has(TtyCode::TTYC_CLEAR));
            term.release(
                core.client_borrow()
                    .tty(),
            );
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

        use crate::tty::term::{OverrideFields, TermCapValue, TermCaps, capability_code, strip_padding};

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
            let mut term = TermCaps::new(b"override", None);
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
            let mut term = TermCaps::new(b"describe", None);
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
            assert!(smso.starts_with(" 222: smso: (string) \\001xxx"), "{smso}");
            assert_eq!(smso.len() - " 222: smso: (string) ".len(), 127);
        }
    }
}
